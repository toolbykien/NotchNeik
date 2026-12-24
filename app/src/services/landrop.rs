//! Dịch vụ LAN Drop cục bộ: máy chủ HTTP nhỏ gọn thuần `std::net` phục vụ tải tệp
//! hoặc thư mục (tự đóng gói `.zip` Store method 0), nút tải lần lượt tất cả từ Shelf
//! xuống điện thoại kèm dấu tích xanh đã tải, và tải nhiều tệp từ điện thoại thẳng lên Shelf qua mã QR.
//! Không cần tài khoản, không cần cloud, không dùng crate ngoài.

use crate::events::{AppEvent, EventSink};
use crate::paths;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_UPLOAD_BYTES: u64 = 200 * 1024 * 1024;
const MAX_ZIP_FILES: usize = 2_000;
const MAX_ZIP_BYTES: u64 = 500 * 1024 * 1024;
const IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const CHUNK_SIZE: usize = 64 * 1024;
const ZIP_UTF8_FLAG: u16 = 0x0800;
const ZIP_DOS_DATE: u16 = 0x5421; // 2022-01-01

/// Một mục (tệp hoặc thư mục) trên Shelf được chia sẻ qua LAN Drop.
#[derive(Clone, Debug)]
pub struct SharedFile {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// Máy chủ HTTP tạm thời cho LAN Drop.
pub struct LanDropServer {
    url: String,
    stop: Arc<AtomicBool>,
    files: Arc<Mutex<Vec<SharedFile>>>,
    thread: Option<JoinHandle<()>>,
}

impl LanDropServer {
    pub fn start(files: Vec<SharedFile>, sink: EventSink) -> std::io::Result<Self> {
        let listener = TcpListener::bind("0.0.0.0:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let ip = detect_lan_ip();
        let url = format!("http://{ip}:{port}/");
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(files));

        let stop_bg = Arc::clone(&stop);
        let shared_bg = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("notchneik-landrop".into()).spawn(move || {
            crate::services::background_thread();
            run_server(listener, stop_bg, shared_bg, sink);
        })?;

        crate::pinfo!("landrop: started at {url}");
        Ok(Self {
            url,
            stop,
            files: shared,
            thread: Some(thread),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn update_files(&self, files: Vec<SharedFile>) {
        if let Ok(mut guard) = self.files.lock() {
            *guard = files;
        }
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
            crate::pinfo!("landrop: stopped");
        }
    }
}

impl Drop for LanDropServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Dò địa chỉ IPv4 mạng LAN bằng cách mở socket UDP ảo (không gửi gói tin nào).
fn detect_lan_ip() -> String {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return "127.0.0.1".into();
    };
    if sock.connect("8.8.8.8:80").is_ok() {
        if let Ok(addr) = sock.local_addr() {
            let ip = addr.ip();
            if ip.is_ipv4() && !ip.is_loopback() {
                return ip.to_string();
            }
        }
    }
    "127.0.0.1".into()
}

fn run_server(listener: TcpListener, stop: Arc<AtomicBool>, files: Arc<Mutex<Vec<SharedFile>>>, sink: EventSink) {
    let mut last_active = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if last_active.elapsed() > IDLE_TIMEOUT {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                last_active = Instant::now();
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
                handle_client(stream, &files, &sink);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
}

fn handle_client(stream: TcpStream, files: &Arc<Mutex<Vec<SharedFile>>>, sink: &EventSink) {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");

    let mut content_length: u64 = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<u64>().unwrap_or(0);
            }
        }
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            let list = files.lock().map(|g| g.clone()).unwrap_or_default();
            let html = build_index_html(&list);
            let mut stream = reader.into_inner();
            let _ = write_response(&mut stream, "200 OK", "text/html; charset=utf-8", html.as_bytes());
        }
        ("GET", p) if p.starts_with("/dl/") => {
            let id = p.trim_start_matches("/dl/").parse::<u64>().ok();
            let found = id.and_then(|id| files.lock().ok().and_then(|g| g.iter().find(|f| f.id == id).cloned()));
            let mut stream = reader.into_inner();
            match found {
                Some(file) if file.path.is_dir() => send_folder_zip(&mut stream, &file),
                Some(file) if file.path.is_file() => send_file(&mut stream, &file),
                _ => {
                    let _ = write_response(&mut stream, "404 Not Found", "text/plain", b"File not found");
                }
            }
        }
        ("POST", "/upload") => {
            if content_length == 0 || content_length > MAX_UPLOAD_BYTES {
                let mut stream = reader.into_inner();
                let status = if content_length > MAX_UPLOAD_BYTES {
                    "413 Payload Too Large"
                } else {
                    "400 Bad Request"
                };
                let _ = write_response(&mut stream, status, "text/plain", b"Invalid upload size");
                return;
            }
            let raw_name = query_param(query, "name").unwrap_or_else(|| "upload.bin".into());
            let clean_name = sanitize_filename(&percent_decode(&raw_name));
            let dir = paths::landrop_dir();
            if fs::create_dir_all(&dir).is_err() {
                let mut stream = reader.into_inner();
                let _ = write_response(&mut stream, "500 Internal Server Error", "text/plain", b"Storage error");
                return;
            }
            let dest = unique_dest_path(&dir, &clean_name);
            let ok = copy_body_to_file(&mut reader, &dest, content_length);
            let mut stream = reader.into_inner();
            if ok {
                let path_str = dest.to_string_lossy().to_string();
                sink.send(AppEvent::LanDropReceived(path_str));
                let _ = write_response(&mut stream, "200 OK", "text/plain", b"OK");
            } else {
                let _ = fs::remove_file(&dest);
                let _ = write_response(&mut stream, "500 Internal Server Error", "text/plain", b"Upload failed");
            }
        }
        _ => {
            let mut stream = reader.into_inner();
            let _ = write_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        }
    }
}

fn copy_body_to_file(reader: &mut BufReader<TcpStream>, dest: &Path, len: u64) -> bool {
    let Ok(mut out) = File::create(dest) else {
        return false;
    };
    let mut remaining = len;
    let mut buf = vec![0u8; CHUNK_SIZE];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        match reader.read(&mut buf[..to_read]) {
            Ok(0) => return false,
            Ok(n) => {
                if out.write_all(&buf[..n]).is_err() {
                    return false;
                }
                remaining -= n as u64;
            }
            Err(_) => return false,
        }
    }
    out.flush().is_ok()
}

fn send_file(stream: &mut TcpStream, file: &SharedFile) {
    let Ok(mut f) = File::open(&file.path) else {
        let _ = write_response(stream, "404 Not Found", "text/plain", b"File unavailable");
        return;
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let safe_disp = sanitize_header_name(&file.name);
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nContent-Disposition: attachment; filename=\"{safe_disp}\"\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let _ = stream.flush();
}

// ------------------------------------------------------------ ZIP (Store, method 0)

#[derive(Clone, Debug)]
struct ZipEntry {
    /// Đường dẫn tương đối bên trong tệp `.zip`, phân cách bằng `/`.
    name: String,
    /// `None` nếu là mục thư mục rỗng.
    path: Option<PathBuf>,
    size: u32,
    crc: u32,
}

fn send_folder_zip(stream: &mut TcpStream, folder: &SharedFile) {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let prefix = sanitize_zip_segment(&folder.name);
    collect_dir_entries(&folder.path, &prefix, &mut entries, &mut total_bytes);
    if entries.is_empty() {
        entries.push(ZipEntry {
            name: format!("{prefix}/"),
            path: None,
            size: 0,
            crc: 0,
        });
    }
    let zip_name = format!("{}.zip", folder.name);
    send_zip_response(stream, &zip_name, &entries);
}

fn send_zip_response(stream: &mut TcpStream, zip_name: &str, entries: &[ZipEntry]) {
    let total_len = compute_zip_len(entries);
    let safe_disp = sanitize_header_name(zip_name);
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {total_len}\r\nContent-Disposition: attachment; filename=\"{safe_disp}\"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    let _ = stream_zip_archive(stream, entries);
    let _ = stream.flush();
}

fn collect_dir_entries(dir: &Path, prefix: &str, out: &mut Vec<ZipEntry>, total_bytes: &mut u64) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = rd.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    let mut had_child = false;
    for entry in children {
        if out.len() >= MAX_ZIP_FILES || *total_bytes >= MAX_ZIP_BYTES {
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        had_child = true;
        let child_name = entry.file_name().to_string_lossy().to_string();
        let entry_name = format!("{prefix}/{}", sanitize_zip_segment(&child_name));
        let path = entry.path();
        if ft.is_dir() {
            collect_dir_entries(&path, &entry_name, out, total_bytes);
        } else if ft.is_file() {
            if let Ok((size, crc)) = inspect_file_for_zip(&path) {
                if *total_bytes + size as u64 <= MAX_ZIP_BYTES {
                    *total_bytes += size as u64;
                    out.push(ZipEntry {
                        name: entry_name,
                        path: Some(path),
                        size,
                        crc,
                    });
                }
            }
        }
    }
    if !had_child && out.len() < MAX_ZIP_FILES {
        out.push(ZipEntry {
            name: format!("{prefix}/"),
            path: None,
            size: 0,
            crc: 0,
        });
    }
}

fn inspect_file_for_zip(path: &Path) -> std::io::Result<(u32, u32)> {
    let mut f = File::open(path)?;
    let mut crc = 0xFFFF_FFFFu32;
    let mut size = 0u64;
    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_ZIP_BYTES {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file too large"));
        }
        crc = crc32_update(crc, &buf[..n]);
    }
    Ok((size as u32, !crc))
}

fn compute_zip_len(entries: &[ZipEntry]) -> u64 {
    let mut len = 22u64; // End of Central Directory
    for e in entries {
        let name_len = e.name.len() as u64;
        len += 30 + name_len + e.size as u64; // Local File Header + data
        len += 46 + name_len; // Central Directory Header
    }
    len
}

fn stream_zip_archive<W: Write>(w: &mut W, entries: &[ZipEntry]) -> std::io::Result<()> {
    let mut offset = 0u32;
    let mut cd_entries: Vec<(&ZipEntry, u32)> = Vec::with_capacity(entries.len());
    let mut buf = vec![0u8; CHUNK_SIZE];

    for e in entries {
        let name_bytes = e.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        cd_entries.push((e, offset));

        // Local File Header (30 byte) + filename.
        let mut lfh = [0u8; 30];
        lfh[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        lfh[4..6].copy_from_slice(&20u16.to_le_bytes());
        lfh[6..8].copy_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        lfh[8..10].copy_from_slice(&0u16.to_le_bytes()); // Store
        lfh[10..12].copy_from_slice(&0u16.to_le_bytes());
        lfh[12..14].copy_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        lfh[14..18].copy_from_slice(&e.crc.to_le_bytes());
        lfh[18..22].copy_from_slice(&e.size.to_le_bytes());
        lfh[22..26].copy_from_slice(&e.size.to_le_bytes());
        lfh[26..28].copy_from_slice(&name_len.to_le_bytes());
        lfh[28..30].copy_from_slice(&0u16.to_le_bytes());
        w.write_all(&lfh)?;
        w.write_all(name_bytes)?;
        offset = offset.wrapping_add(30 + name_bytes.len() as u32);

        if let Some(path) = &e.path {
            let mut f = File::open(path)?;
            let mut remaining = e.size as usize;
            while remaining > 0 {
                let to_read = remaining.min(buf.len());
                let n = f.read(&mut buf[..to_read])?;
                if n == 0 {
                    break;
                }
                w.write_all(&buf[..n])?;
                remaining -= n;
            }
            offset = offset.wrapping_add(e.size);
        }
    }

    let cd_start = offset;
    let mut cd_size = 0u32;
    for (e, local_off) in cd_entries {
        let name_bytes = e.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        let ext_attr = if e.path.is_none() { 0x10u32 } else { 0x20u32 };

        let mut cdh = [0u8; 46];
        cdh[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
        cdh[4..6].copy_from_slice(&20u16.to_le_bytes());
        cdh[6..8].copy_from_slice(&20u16.to_le_bytes());
        cdh[8..10].copy_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        cdh[10..12].copy_from_slice(&0u16.to_le_bytes());
        cdh[12..14].copy_from_slice(&0u16.to_le_bytes());
        cdh[14..16].copy_from_slice(&ZIP_DOS_DATE.to_le_bytes());
        cdh[16..20].copy_from_slice(&e.crc.to_le_bytes());
        cdh[20..24].copy_from_slice(&e.size.to_le_bytes());
        cdh[24..28].copy_from_slice(&e.size.to_le_bytes());
        cdh[28..30].copy_from_slice(&name_len.to_le_bytes());
        cdh[30..32].copy_from_slice(&0u16.to_le_bytes());
        cdh[32..34].copy_from_slice(&0u16.to_le_bytes());
        cdh[34..36].copy_from_slice(&0u16.to_le_bytes());
        cdh[36..38].copy_from_slice(&0u16.to_le_bytes());
        cdh[38..42].copy_from_slice(&ext_attr.to_le_bytes());
        cdh[42..46].copy_from_slice(&local_off.to_le_bytes());
        w.write_all(&cdh)?;
        w.write_all(name_bytes)?;
        cd_size = cd_size.wrapping_add(46 + name_bytes.len() as u32);
    }

    let count = entries.len() as u16;
    let mut eocd = [0u8; 22];
    eocd[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd[4..6].copy_from_slice(&0u16.to_le_bytes());
    eocd[6..8].copy_from_slice(&0u16.to_le_bytes());
    eocd[8..10].copy_from_slice(&count.to_le_bytes());
    eocd[10..12].copy_from_slice(&count.to_le_bytes());
    eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
    eocd[16..20].copy_from_slice(&cd_start.to_le_bytes());
    eocd[20..22].copy_from_slice(&0u16.to_le_bytes());
    w.write_all(&eocd)?;
    Ok(())
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

#[cfg(test)]
fn crc32(data: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, data)
}

fn sanitize_zip_segment(name: &str) -> String {
    let s = name.replace(['\\', '/'], "_");
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "item".into()
    } else {
        trimmed.to_string()
    }
}

fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("upload.bin");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "upload.bin".into()
    } else {
        trimmed.chars().take(120).collect()
    }
}

fn sanitize_header_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn unique_dest_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    for n in 1..10_000 {
        let alt = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let p = dir.join(alt);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem}-copy"))
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn build_index_html(files: &[SharedFile]) -> String {
    let mut items = String::new();
    let mut count = 0usize;
    for f in files {
        let exists_dir = f.is_dir || f.path.is_dir();
        if exists_dir && f.path.exists() {
            let name = escape_html(&f.name);
            let dl_name = escape_html(&format!("{}.zip", f.name));
            items.push_str(&format!(
                "<a class=\"file\" data-dl=\"1\" data-name=\"{dl_name}\" href=\"/dl/{}\"><span class=\"fname\">[Folder] {name}</span><span class=\"badge dir\">Folder .zip</span></a>",
                f.id
            ));
            count += 1;
        } else if f.path.is_file() {
            let name = escape_html(&f.name);
            items.push_str(&format!(
                "<a class=\"file\" data-dl=\"1\" data-name=\"{name}\" href=\"/dl/{}\"><span class=\"fname\">{name}</span><span class=\"badge\">Download</span></a>",
                f.id
            ));
            count += 1;
        }
    }
    let list_section = if count == 0 {
        "<div class=\"empty\">No files or folders on Shelf yet</div>".to_string()
    } else {
        format!("<button id=\"dlall\" class=\"btn dlall\" type=\"button\">Download all</button><div id=\"dlstatus\"></div>{items}")
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>NotchNeik LAN Drop</title><style>\
body{{margin:0;padding:20px;background:#0f1115;color:#eef2f7;font-family:-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,sans-serif}}\
.wrap{{max-width:480px;margin:0 auto}}\
h1{{font-size:20px;margin:0 0 4px;font-weight:700}}\
.sub{{color:#8e96a4;font-size:13px;margin:0 0 18px}}\
.card{{background:#181c24;border:1px solid #262c38;border-radius:14px;padding:16px;margin-bottom:14px}}\
.ctitle{{font-size:12px;text-transform:uppercase;letter-spacing:.06em;color:#8e96a4;margin:0 0 10px}}\
.file{{display:flex;align-items:center;justify-content:space-between;gap:10px;padding:11px 12px;border-radius:10px;background:#202632;border:1px solid transparent;color:#eef2f7;text-decoration:none;margin-bottom:8px;transition:border-color .15s,background .15s}}\
.file:last-child{{margin-bottom:0}}\
.file.done{{border-color:#22c55e;background:#162820}}\
.fname{{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:14px}}\
.badge{{background:#0a84ff;color:#fff;font-size:12px;font-weight:600;padding:4px 10px;border-radius:99px;flex-shrink:0}}\
.badge.dir{{background:#2f8f6b}}\
.file.done .badge{{background:#16a34a}}\
.empty{{color:#788191;font-size:13px;text-align:center;padding:10px 0}}\
.btn{{display:block;width:100%;box-sizing:border-box;text-align:center;background:#7c5cff;color:#fff;border:0;border-radius:10px;padding:13px;font-size:15px;font-weight:600;cursor:pointer;text-decoration:none}}\
.btn:disabled{{opacity:.6;cursor:default}}\
.btn.dlall{{background:#0a84ff;margin-bottom:8px;padding:11px;font-size:14px}}\
#status,#dlstatus{{font-size:13px;color:#9aa3b2;text-align:center}}\
#status{{margin-top:10px;min-height:18px}}\
#dlstatus{{margin-bottom:10px;min-height:16px}}\
#dlstatus:empty{{display:none}}\
input[type=file]{{display:none}}\
</style></head><body><div class=\"wrap\">\
<h1>NotchNeik LAN Drop</h1><p class=\"sub\">Direct local Wi-Fi transfer</p>\
<div class=\"card\"><div class=\"ctitle\">Send to PC Shelf</div>\
<label class=\"btn\" for=\"pick\">Choose files to send</label>\
<input id=\"pick\" type=\"file\" multiple>\
<div id=\"status\"></div></div>\
<div class=\"card\"><div class=\"ctitle\">Files from PC Shelf</div>{list_section}</div>\
</div><script>\
const pick=document.getElementById('pick'),st=document.getElementById('status');\
pick.addEventListener('change',async()=>{{const fs=Array.from(pick.files||[]);if(!fs.length)return;\
let ok=0;for(let i=0;i<fs.length;i++){{const f=fs[i];st.textContent='Sending '+(i+1)+'/'+fs.length+': '+f.name;\
try{{const r=await fetch('/upload?name='+encodeURIComponent(f.name),{{method:'POST',body:f}});if(r.ok)ok++;}}catch(e){{}}}}\
st.textContent='Sent '+ok+'/'+fs.length+' file(s) to Shelf!';pick.value='';}});\
function markDone(el){{el.classList.add('done');const b=el.querySelector('.badge');if(b)b.innerHTML='&#10003; Done';}}\
const links=Array.from(document.querySelectorAll('.file[data-dl=\"1\"]'));\
for(const el of links){{el.addEventListener('click',()=>markDone(el));}}\
const sleep=(ms)=>new Promise((r)=>setTimeout(r,ms));\
async function downloadOne(el){{\
const name=el.dataset.name||'file';\
try{{\
const r=await fetch(el.href);\
if(!r.ok)return false;\
const blob=await r.blob();\
const url=URL.createObjectURL(blob);\
const a=document.createElement('a');\
a.href=url;a.download=name;document.body.appendChild(a);a.click();a.remove();\
setTimeout(()=>URL.revokeObjectURL(url),1000);\
markDone(el);return true;\
}}catch(e){{\
return false;\
}}}}\
const dlall=document.getElementById('dlall'),dlst=document.getElementById('dlstatus');\
if(dlall){{dlall.addEventListener('click',async()=>{{if(!links.length)return;\
dlall.disabled=true;let ok=0;\
for(let i=0;i<links.length;i++){{const el=links[i];\
if(dlst)dlst.textContent='Downloading '+(i+1)+'/'+links.length+': '+(el.dataset.name||'file');\
if(await downloadOne(el))ok++;\
if(i+1<links.length)await sleep(350);}}\
if(dlst)dlst.textContent='Downloaded '+ok+'/'+links.length+'!';\
dlall.disabled=false;}});}}\
</script></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn zip_archive_contains_nested_folder_and_valid_headers() {
        let base = std::env::temp_dir().join(format!("notchneik-landrop-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let sub = base.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(base.join("a.txt"), b"hello").unwrap();
        fs::write(sub.join("b.txt"), b"world!").unwrap();

        let mut entries = Vec::new();
        let mut total_bytes = 0u64;
        collect_dir_entries(&base, "myfolder", &mut entries, &mut total_bytes);
        assert_eq!(entries.len(), 2);

        let mut out = Vec::new();
        stream_zip_archive(&mut out, &entries).unwrap();
        assert_eq!(out.len() as u64, compute_zip_len(&entries));
        assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(out.windows(4).any(|w| w == 0x0201_4b50u32.to_le_bytes()));
        assert_eq!(&out[out.len() - 22..out.len() - 18], &0x0605_4b50u32.to_le_bytes());

        let _ = fs::remove_dir_all(&base);
    }
}
