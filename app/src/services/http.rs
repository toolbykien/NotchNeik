//! Yêu cầu HTTPS tối thiểu (GET) qua `HttpClient` của WinRT
//! (`Windows.Web.Http`).
//!
//! Mỗi lần gọi sẽ chặn cho đến khi nhận được phản hồi (tiêu đề và nội dung)
//! hoặc hết thời gian chờ, vì vậy chỉ dùng trên luồng dịch vụ, không bao giờ
//! dùng trên luồng UI. Việc chờ không tốn CPU: luồng ngủ trên một kênh được
//! callback `Completed` của tác vụ báo hiệu; khi hết thời gian chờ, tác vụ sẽ
//! bị hủy.
//!
//! [`Client`] giữ một `HttpClient` (và pool kết nối của nó) trong khi đang
//! dùng; dịch vụ lời bài hát sẽ giải phóng nó sau một phút không có yêu cầu (O34).

use std::fmt;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::core::{h, Interface, RuntimeType, HSTRING};
use windows::Foundation::{AsyncOperationWithProgressCompletedHandler, AsyncStatus, IAsyncOperationWithProgress, Uri};
use windows::Storage::Streams::{Buffer, DataReader, IBuffer, InputStreamOptions};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior};
use windows::Web::Http::{HttpClient, HttpCompletionOption, HttpResponseMessage, IHttpContent};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub use pure::parse_retry_after;
use pure::{decode_body, network_detail};

/// Ngân sách thời gian cho một yêu cầu: kết nối + tiêu đề + nội dung.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);

/// Nội dung lớn hơn mức này sẽ bị từ chối (mọi thứ notch yêu cầu đều nhỏ hơn nhiều).
const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

/// Một phản hồi hoàn chỉnh.
#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    /// Nội dung được giải mã dạng UTF-8 (bỏ BOM, thay thế các byte không hợp lệ).
    pub body: String,
    /// Số giây máy chủ yêu cầu chờ (`Retry-After`, khoảng trễ hoặc ngày HTTP).
    pub retry_after_s: Option<u64>,
}

/// Lý do một yêu cầu không nhận được phản hồi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// Không nhận được gì trong thời hạn; yêu cầu đã bị hủy.
    Timeout,
    /// Lỗi DNS, kết nối hoặc TLS: không có đường tới máy chủ.
    Network(String),
    /// Bất kỳ lỗi nào khác (URL sai, lỗi COM, nội dung quá lớn hoặc không đọc được…).
    Other(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Timeout => f.write_str("timed out"),
            FetchError::Network(s) | FetchError::Other(s) => f.write_str(s),
        }
    }
}

/// Giữ luồng trong COM multithreaded apartment suốt vòng đời của guard.
/// Cân bằng: `CoUninitialize` chỉ được gọi trong `drop` nếu `CoInitializeEx`
/// tương ứng thành công (`S_OK` hoặc `S_FALSE`). Luồng vốn đã là
/// single-threaded (`RPC_E_CHANGED_MODE`) sẽ được giữ nguyên; WinRT vẫn chạy
/// ở đó, nhưng đó sẽ là luồng UI và không được phép chặn.
pub struct MtaGuard {
    initialized: bool,
}

impl MtaGuard {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            crate::pwarn!("http: called on a single-threaded apartment thread; requests block this thread");
        } else if let Err(e) = hr.ok() {
            crate::pwarn!("http: CoInitializeEx failed ({e})");
        }
        Self { initialized: hr.is_ok() }
    }
}

impl Default for MtaGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MtaGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

/// Một HTTP client tái sử dụng gửi `User-Agent` cố định.
///
/// Được tạo và sử dụng trên luồng dịch vụ đang ở trong một COM apartment
/// (xem [`MtaGuard`]); phải được giải phóng trước khi rời apartment đó.
///
/// Không dùng bộ nhớ đệm HTTP hay cookie của WinINet (O34): lời bài hát đã có
/// bộ nhớ đệm trên đĩa, thêm một bản sao bên dưới chỉ tốn chỗ; lần thử lại
/// phải đi tới được máy chủ. Có giải nén nếu máy chủ nén dữ liệu.
pub struct Client {
    http: HttpClient,
}

/// Bộ lọc của client: không cache, không cookie và bật giải nén. Tùy chọn nào
/// phiên bản Windows cũ không hỗ trợ sẽ được giữ nguyên.
fn filter() -> windows::core::Result<HttpBaseProtocolFilter> {
    let f = HttpBaseProtocolFilter::new()?;
    if let Ok(cache) = f.CacheControl() {
        let _ = cache.SetReadBehavior(HttpCacheReadBehavior::NoCache);
        let _ = cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache);
    }
    let _ = f.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies);
    let _ = f.SetAutomaticDecompression(true);
    Ok(f)
}

impl Client {
    pub fn new(user_agent: &str) -> Result<Self, FetchError> {
        let http = match filter() {
            Ok(f) => HttpClient::Create(&f),
            Err(_) => HttpClient::new(),
        }
        .map_err(|e| other("could not create an HTTP client", &e))?;
        let headers = http
            .DefaultRequestHeaders()
            .map_err(|e| other("could not set request headers", &e))?;
        let ua = HSTRING::from(user_agent);
        // Bộ sưu tập định kiểu kiểm tra định dạng "product/version (comment)"; nếu một UA
        // trong tương lai không đạt, gửi trực tiếp header dạng thô.
        let parsed = headers.UserAgent().and_then(|c| c.TryParseAdd(&ua)).unwrap_or(false);
        if !parsed && !headers.TryAppendWithoutValidation(h!("User-Agent"), &ua).unwrap_or(false) {
            crate::pwarn!("http: could not set the User-Agent header");
        }
        Ok(Self { http })
    }

    /// GET `url`. Mọi mã trạng thái HTTP đều tính là có phản hồi; chỉ khi
    /// không nhận được phản hồi mới coi là lỗi.
    pub fn get(&self, url: &str, timeout: Duration) -> Result<Response, FetchError> {
        let deadline = Instant::now() + timeout;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let op = self.http.GetAsync(&uri).map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = read_response(&resp, deadline);
        let _ = resp.Close();
        out
    }

    /// GET `url` và trả về `(status, bytes)` cho các tệp nhị phân (ví dụ tệp zip cập nhật).
    #[allow(dead_code)]
    pub fn get_bytes(&self, url: &str, timeout: Duration, max_bytes: u64) -> Result<(u16, Vec<u8>), FetchError> {
        self.get_bytes_with_progress(url, timeout, max_bytes, |_, _| {})
    }

    /// GET `url` và trả về `(status, bytes)` theo luồng (streaming), đồng thời
    /// gọi `on_progress(downloaded, total)` ngay khi có từng khối dữ liệu.
    pub fn get_bytes_with_progress<F>(
        &self,
        url: &str,
        timeout: Duration,
        max_bytes: u64,
        on_progress: F,
    ) -> Result<(u16, Vec<u8>), FetchError>
    where
        F: Fn(u64, Option<u64>) + Send + 'static,
    {
        const CHUNK_BYTES: u32 = 65_536;
        const HEADER_TIMEOUT: Duration = Duration::from_secs(20);
        const STALL_TIMEOUT: Duration = Duration::from_secs(25);

        let deadline = Instant::now() + timeout;
        let header_deadline = (Instant::now() + HEADER_TIMEOUT).min(deadline);
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let op = self
            .http
            .GetWithOptionAsync(&uri, HttpCompletionOption::ResponseHeadersRead)
            .map_err(classify)?;
        let resp = wait(&op, header_deadline)?;
        let out = (|| {
            let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
            let status = status.0.clamp(0, u16::MAX as i32) as u16;
            let Ok(content) = resp.Content() else {
                on_progress(0, None);
                return Ok((status, Vec::new()));
            };
            let res = (|| {
                let total = content.Headers().and_then(|h| h.ContentLength()).and_then(|r| r.Value()).ok();
                if let Some(len) = total {
                    if len > max_bytes {
                        return Err(FetchError::Other(format!("response too large ({len} bytes)")));
                    }
                }
                on_progress(0, total);
                let stream_op = content.ReadAsInputStreamAsync().map_err(classify)?;
                let stream = wait(&stream_op, (Instant::now() + STALL_TIMEOUT).min(deadline))?;
                let stream_res = (|| {
                    let buf = Buffer::Create(CHUNK_BYTES).map_err(classify)?;
                    let ibuf: IBuffer = buf.cast().map_err(classify)?;
                    let mut out = Vec::with_capacity(total.map_or(0, |t| t.min(max_bytes) as usize));
                    loop {
                        let chunk_deadline = (Instant::now() + STALL_TIMEOUT).min(deadline);
                        let read_op = stream
                            .ReadAsync(&ibuf, CHUNK_BYTES, InputStreamOptions::Partial)
                            .map_err(classify)?;
                        let chunk = wait(&read_op, chunk_deadline)?;
                        let len = chunk.Length().unwrap_or(0);
                        if len == 0 {
                            break;
                        }
                        if out.len() as u64 + u64::from(len) > max_bytes {
                            return Err(FetchError::Other(format!("response too large (>{max_bytes} bytes)")));
                        }
                        let piece = buffer_bytes(&chunk)?;
                        out.extend_from_slice(&piece);
                        on_progress(out.len() as u64, total);
                    }
                    Ok((status, out))
                })();
                let _ = stream.Close();
                stream_res
            })();
            let _ = content.Close();
            res
        })();
        let _ = resp.Close();
        out
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.http.Close();
    }
}

fn read_response(resp: &HttpResponseMessage, deadline: Instant) -> Result<Response, FetchError> {
    let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
    let status = status.0.clamp(0, u16::MAX as i32) as u16;
    let retry_after_s = header(resp, "Retry-After").and_then(|v| parse_retry_after(&v, crate::clock::unix_now()));
    let body = match resp.Content() {
        Ok(content) => {
            let body = read_body(&content, deadline);
            let _ = content.Close();
            body?
        }
        // Không có đối tượng nội dung (một số phản hồi 204/304).
        Err(_) => String::new(),
    };
    Ok(Response {
        status,
        body,
        retry_after_s,
    })
}

fn read_body(content: &IHttpContent, deadline: Instant) -> Result<String, FetchError> {
    let bytes = read_body_bytes(content, deadline, MAX_BODY_BYTES)?;
    Ok(decode_body(&bytes))
}

fn read_body_bytes(content: &IHttpContent, deadline: Instant, max_bytes: u64) -> Result<Vec<u8>, FetchError> {
    if let Ok(len) = content.Headers().and_then(|h| h.ContentLength()).and_then(|r| r.Value()) {
        if len > max_bytes {
            return Err(FetchError::Other(format!("response too large ({len} bytes)")));
        }
    }
    let op = content.ReadAsBufferAsync().map_err(classify)?;
    let buf = wait(&op, deadline)?;
    let len = buf.Length().unwrap_or(0);
    if u64::from(len) > max_bytes {
        return Err(FetchError::Other(format!("response too large ({len} bytes)")));
    }
    buffer_bytes(&buf)
}

fn buffer_bytes(buf: &IBuffer) -> Result<Vec<u8>, FetchError> {
    let len = buf.Length().map_err(|e| other("unreadable response body", &e))?;
    if len == 0 {
        return Ok(Vec::new());
    }
    let reader = DataReader::FromBuffer(buf).map_err(|e| other("unreadable response body", &e))?;
    let mut bytes = vec![0u8; len as usize];
    reader.ReadBytes(&mut bytes).map_err(|e| other("unreadable response body", &e))?;
    // Trả về buffer thay vì đóng nó cùng với reader.
    let _ = reader.DetachBuffer();
    Ok(bytes)
}

fn header(resp: &HttpResponseMessage, name: &str) -> Option<String> {
    let headers = resp.Headers().ok()?;
    let key = HSTRING::from(name);
    // `Lookup` sẽ lỗi nếu khóa không tồn tại, nên kiểm tra trước.
    if !headers.HasKey(&key).unwrap_or(false) {
        return None;
    }
    headers.Lookup(&key).ok().map(|v| v.to_string_lossy())
}

/// Chặn cho đến khi `op` kết thúc hoặc quá `deadline` (khi đó sẽ hủy tác vụ).
fn wait<T, P>(op: &IAsyncOperationWithProgress<T, P>, deadline: Instant) -> Result<T, FetchError>
where
    T: RuntimeType + 'static,
    P: RuntimeType + 'static,
{
    if op.Status().map_err(classify)? == AsyncStatus::Started {
        let (tx, rx) = mpsc::channel::<()>();
        // Chạy trên luồng của pool, hoặc chạy ngay lập tức nếu `op` đã xong.
        let done = AsyncOperationWithProgressCompletedHandler::new(move |_, _| {
            let _ = tx.send(());
            Ok(())
        });
        op.SetCompleted(&done).map_err(classify)?;
        let left = deadline.saturating_duration_since(Instant::now());
        if let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(left) {
            let _ = op.Cancel();
            return Err(FetchError::Timeout);
        }
    }
    match op.Status().map_err(classify)? {
        // Với `Error`, GetResults trả về mã lỗi của tác vụ.
        AsyncStatus::Completed | AsyncStatus::Error => op.GetResults().map_err(classify),
        AsyncStatus::Canceled => Err(FetchError::Other("request cancelled".into())),
        _ => {
            // Handler hoàn tất đã biến mất mà không kích hoạt.
            let _ = op.Cancel();
            Err(FetchError::Timeout)
        }
    }
}

fn classify(e: windows::core::Error) -> FetchError {
    let code = e.code().0 as u32;
    // Lỗi WinINet / WinHTTP là các mã Win32 12001..=12199 (HRESULT 0x80072EE1..).
    let win32 = if code & 0xFFFF_0000 == 0x8007_0000 { code & 0xFFFF } else { 0 };
    match win32 {
        12002 => FetchError::Timeout,
        12001..=12199 => FetchError::Network(format!("{} (0x{code:08X})", network_detail(win32))),
        _ => other("request failed", &e),
    }
}

fn other(what: &str, e: &windows::core::Error) -> FetchError {
    let msg = e.message();
    let msg = msg.trim();
    if msg.is_empty() {
        FetchError::Other(format!("{what} (0x{:08X})", e.code().0 as u32))
    } else {
        FetchError::Other(format!("{what}: {msg} (0x{:08X})", e.code().0 as u32))
    }
}

/// Các hàm hỗ trợ không phụ thuộc hệ điều hành (có test trên mọi máy chủ).
mod pure {
    use notchneik_core::datetime::{days_from_civil, days_in_month};

    /// Số giây chờ theo giá trị `Retry-After`: khoảng trễ tính bằng giây
    /// (`"120"`) hoặc ngày HTTP (IMF-fixdate hoặc dạng cũ RFC 850),
    /// tính tương đối theo `now_unix`. Ngày trong quá khứ nghĩa là "ngay bây giờ" (0).
    pub fn parse_retry_after(value: &str, now_unix: i64) -> Option<u64> {
        let v = value.trim();
        if v.is_empty() {
            return None;
        }
        if v.bytes().all(|b| b.is_ascii_digit()) {
            // Khoảng trễ quá lớn sẽ bão hòa; bên gọi vẫn sẽ giới hạn lại.
            return Some(v.parse::<u64>().unwrap_or(u64::MAX));
        }
        let at = parse_http_date(v)?;
        Some(at.saturating_sub(now_unix).max(0) as u64)
    }

    /// `"Sun, 06 Nov 1994 08:49:37 GMT"` hoặc `"Sunday, 06-Nov-94 08:49:37 GMT"`
    /// → giây unix.
    pub fn parse_http_date(s: &str) -> Option<i64> {
        let (_weekday, rest) = s.split_once(',')?;
        let mut parts = rest.split_whitespace();
        let first = parts.next()?;
        let (day, mon, year) = if first.contains('-') {
            // RFC 850: 06-Nov-94
            let mut dmy = first.split('-');
            let day = dmy.next()?;
            let mon = dmy.next()?;
            let yy: i32 = dmy.next()?.parse().ok()?;
            let year = if yy < 100 {
                if yy < 70 {
                    2000 + yy
                } else {
                    1900 + yy
                }
            } else {
                yy
            };
            (day, mon, year)
        } else {
            (first, parts.next()?, parts.next()?.parse().ok()?)
        };
        let day: u8 = day.parse().ok()?;
        let month = month_number(mon)?;
        let mut hms = parts.next()?.split(':');
        let hour: i64 = hms.next()?.parse().ok()?;
        let minute: i64 = hms.next()?.parse().ok()?;
        let second: i64 = hms.next()?.parse().ok()?;
        if hms.next().is_some() || !matches!(parts.next()?, "GMT" | "UTC") || parts.next().is_some() {
            return None;
        }
        if !(1970..=9999).contains(&year) || day == 0 || day > days_in_month(year, month) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
    }

    fn month_number(m: &str) -> Option<u8> {
        const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let m = m.to_ascii_lowercase();
        MONTHS.iter().position(|x| *x == m).map(|i| i as u8 + 1)
    }

    /// Byte phản hồi → văn bản: UTF-8 có BOM tùy chọn; các chuỗi byte
    /// không hợp lệ chuyển thành U+FFFD thay vì làm hỏng toàn bộ phản hồi.
    pub fn decode_body(bytes: &[u8]) -> String {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Mô tả ngắn cho lỗi WinINet/WinHTTP (Win32 12001..=12199).
    pub fn network_detail(win32: u32) -> &'static str {
        match win32 {
            12007 => "server not found",
            12029 => "could not connect",
            12030 => "connection aborted",
            12031 => "connection reset",
            12152 => "invalid server response",
            12157 | 12175 => "secure connection failed",
            12037 | 12038 | 12044 | 12045 => "certificate problem",
            _ => "network error",
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn retry_after_delta_seconds() {
            assert_eq!(parse_retry_after("120", 0), Some(120));
            assert_eq!(parse_retry_after("  7 ", 0), Some(7));
            assert_eq!(parse_retry_after("0", 0), Some(0));
            assert_eq!(parse_retry_after("99999999999999999999999", 0), Some(u64::MAX));
            assert_eq!(parse_retry_after("", 0), None);
            assert_eq!(parse_retry_after("-5", 0), None);
            assert_eq!(parse_retry_after("soon", 0), None);
        }

        #[test]
        fn retry_after_http_dates() {
            // Ngày ví dụ trong RFC 9110.
            let t = parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT");
            assert_eq!(t, Some(784_111_777));
            assert_eq!(parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"), Some(784_111_777));
            assert_eq!(parse_retry_after("Sun, 06 Nov 1994 08:49:57 GMT", 784_111_777), Some(20));
            // Đã qua → chờ 0.
            assert_eq!(parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", 784_200_000), Some(0));
            assert_eq!(parse_http_date("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199));
        }

        #[test]
        fn rejects_malformed_dates() {
            assert_eq!(parse_http_date("Sun 06 Nov 1994 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 31 Feb 2023 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 25:00:00 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Foo 1994 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 PST"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49 GMT"), None);
        }

        #[test]
        fn decodes_utf8_with_bom_and_garbage() {
            assert_eq!(decode_body(b"\xEF\xBB\xBF{\"a\":1}"), "{\"a\":1}");
            assert_eq!(decode_body("caf\u{e9}".as_bytes()), "caf\u{e9}");
            assert_eq!(decode_body(b"ok\xFF"), "ok\u{FFFD}");
            assert_eq!(decode_body(b""), "");
        }

        #[test]
        fn names_common_network_errors() {
            assert_eq!(network_detail(12007), "server not found");
            assert_eq!(network_detail(12029), "could not connect");
            assert_eq!(network_detail(12100), "network error");
        }
    }
}
