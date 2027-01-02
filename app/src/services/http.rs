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
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::core::{h, Interface, RuntimeType, HSTRING};
use windows::Foundation::{AsyncOperationWithProgressCompletedHandler, AsyncStatus, IAsyncOperationWithProgress, Uri};
use windows::Storage::Streams::{Buffer, DataReader, IBuffer, InputStreamOptions, UnicodeEncoding};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior};
use windows::Web::Http::{
    HttpClient, HttpCompletionOption, HttpMethod, HttpRequestMessage, HttpResponseMessage, HttpStringContent, IHttpContent,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub use pure::parse_retry_after;
use pure::{decode_body, network_detail, parse_curl_response};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

/// Kết quả đọc một trang bảo mật (không tự động đi theo redirect sang giao thức không mã hóa).
#[derive(Clone, Debug)]
pub enum Page {
    Body(Vec<u8>),
    Moved(String),
    Status(u16),
    TooBig,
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
    user_agent: String,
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
        Ok(Self {
            http,
            user_agent: user_agent.to_string(),
        })
    }

    /// Dành cho các URL chứa token bí mật (như lịch iCal `.ics`): không tự động theo dõi
    /// HTTP redirect (để kiểm tra đích luôn là `https://`), không bật hộp thoại xác thực
    /// và không bao giờ gọi `curl.exe` để tránh lộ URL qua đối số dòng lệnh tiến trình.
    pub fn for_secrets(user_agent: &str) -> Result<Self, FetchError> {
        let http = filter()
            .and_then(|f| {
                f.SetAllowAutoRedirect(false)?;
                f.SetAllowUI(false)?;
                HttpClient::Create(&f)
            })
            .map_err(|e| other("could not create an HTTP client", &e))?;
        let headers = http
            .DefaultRequestHeaders()
            .map_err(|e| other("could not set request headers", &e))?;
        let ua = HSTRING::from(user_agent);
        let parsed = headers.UserAgent().and_then(|c| c.TryParseAdd(&ua)).unwrap_or(false);
        if !parsed && !headers.TryAppendWithoutValidation(h!("User-Agent"), &ua).unwrap_or(false) {
            crate::pwarn!("http: could not set the User-Agent header");
        }
        Ok(Self {
            http,
            user_agent: user_agent.to_string(),
        })
    }

    /// GET tối đa `max_bytes` dữ liệu nhị phân mà không tự động theo redirect.
    pub fn get_page(&self, url: &str, timeout: Duration, max_bytes: u64) -> Result<Page, FetchError> {
        const CHUNK: u32 = 64 * 1024;
        let deadline = Instant::now() + timeout;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let op = self
            .http
            .GetWithOptionAsync(&uri, HttpCompletionOption::ResponseHeadersRead)
            .map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = (|| {
            let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
            let status = status.0.clamp(0, u16::MAX as i32) as u16;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let to = header(&resp, "Location")
                    .and_then(|loc| Uri::CreateWithRelativeUri(&uri.AbsoluteUri().ok()?, &HSTRING::from(loc)).ok())
                    .and_then(|u| u.AbsoluteUri().ok());
                return Ok(to.map_or(Page::Status(status), |u| Page::Moved(u.to_string_lossy())));
            }
            if status != 200 {
                return Ok(Page::Status(status));
            }
            let content = resp.Content().map_err(|e| other("response without a body", &e))?;
            if let Ok(len) = content.Headers().and_then(|h| h.ContentLength()).and_then(|r| r.Value()) {
                if len > max_bytes {
                    let _ = content.Close();
                    return Ok(Page::TooBig);
                }
            }
            let stream = wait(&content.ReadAsInputStreamAsync().map_err(classify)?, deadline)?;
            let res = (|| {
                let buf = Buffer::Create(CHUNK).map_err(classify)?;
                let ibuf: IBuffer = buf.cast().map_err(classify)?;
                let mut body = Vec::new();
                loop {
                    let read_op = stream.ReadAsync(&ibuf, CHUNK, InputStreamOptions::Partial).map_err(classify)?;
                    let chunk = wait(&read_op, deadline)?;
                    let len = chunk.Length().unwrap_or(0);
                    if len == 0 {
                        break;
                    }
                    if body.len() as u64 + u64::from(len) > max_bytes {
                        return Ok(Page::TooBig);
                    }
                    body.extend_from_slice(&buffer_bytes(&chunk)?);
                }
                Ok(Page::Body(body))
            })();
            let _ = stream.Close();
            let _ = content.Close();
            res
        })();
        let _ = resp.Close();
        out
    }

    /// GET `url` kèm các header tùy chỉnh (ví dụ `Referer` cho NetEase).
    pub fn get_with_headers(&self, url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Response, FetchError> {
        let res = (|| {
            let deadline = Instant::now() + timeout;
            let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
            let method = HttpMethod::Get().map_err(classify)?;
            let req = HttpRequestMessage::Create(&method, &uri).map_err(classify)?;
            if let Ok(h) = req.Headers() {
                for (k, v) in headers {
                    let _ = h.TryAppendWithoutValidation(&HSTRING::from(*k), &HSTRING::from(*v));
                }
            }
            let op = self.http.SendRequestAsync(&req).map_err(classify)?;
            let resp = wait(&op, deadline)?;
            let out = read_response(&resp, deadline);
            let _ = resp.Close();
            out
        })();
        match res {
            Err(orig @ FetchError::Network(_)) => match curl_get_fallback(url, &self.user_agent, headers, timeout) {
                Some(Ok(resp)) => Ok(resp),
                Some(Err(ce)) => {
                    crate::pdebug!("http: curl fallback failed ({ce})");
                    Err(orig)
                }
                None => Err(orig),
            },
            other => other,
        }
    }

    /// POST dữ liệu `application/x-www-form-urlencoded` (phục vụ nhận diện bài hát AudD).
    pub fn post_form(&self, url: &str, form_body: &str, timeout: Duration) -> Result<Response, FetchError> {
        self.post_with_content_type(url, "application/x-www-form-urlencoded", form_body, &[], timeout)
    }

    /// POST dữ liệu `application/json` kèm các header tùy chỉnh (phục vụ Shazam).
    pub fn post_json_with_headers(
        &self,
        url: &str,
        json_body: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Response, FetchError> {
        self.post_with_content_type(url, "application/json", json_body, headers, timeout)
    }

    fn post_with_content_type(
        &self,
        url: &str,
        content_type: &str,
        body: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Response, FetchError> {
        let res = (|| {
            let deadline = Instant::now() + timeout;
            let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
            let method = HttpMethod::Post().map_err(classify)?;
            let req = HttpRequestMessage::Create(&method, &uri).map_err(classify)?;
            if let Ok(h) = req.Headers() {
                for (k, v) in headers {
                    let _ = h.TryAppendWithoutValidation(&HSTRING::from(*k), &HSTRING::from(*v));
                }
            }
            let content = HttpStringContent::CreateFromStringWithEncodingAndMediaType(
                &HSTRING::from(body),
                UnicodeEncoding::Utf8,
                &HSTRING::from(content_type),
            )
            .map_err(classify)?;
            let icontent: IHttpContent = content.cast().map_err(classify)?;
            req.SetContent(&icontent).map_err(classify)?;
            let op = self.http.SendRequestAsync(&req).map_err(classify)?;
            let resp = wait(&op, deadline)?;
            let out = read_response(&resp, deadline);
            let _ = resp.Close();
            out
        })();
        match res {
            Err(orig @ FetchError::Network(_)) => match curl_post_fallback(url, &self.user_agent, content_type, headers, body, timeout) {
                Some(Ok(resp)) => Ok(resp),
                Some(Err(ce)) => {
                    crate::pdebug!("http: curl POST fallback failed ({ce})");
                    Err(orig)
                }
                None => Err(orig),
            },
            other => other,
        }
    }

    /// GET `url` nhưng chỉ đọc tối đa `max_bytes` đầu (phục vụ fallback tìm
    /// nhanh Video ID trên HTML YouTube mà không tốn băng thông/RAM).
    pub fn get_prefix(&self, url: &str, timeout: Duration, max_bytes: usize) -> Result<Response, FetchError> {
        let deadline = Instant::now() + timeout;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let op = self
            .http
            .GetWithOptionAsync(&uri, HttpCompletionOption::ResponseHeadersRead)
            .map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = (|| {
            let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
            let status = status.0.clamp(0, u16::MAX as i32) as u16;
            let retry_after_s = resp
                .Headers()
                .ok()
                .and_then(|h| h.RetryAfter().ok())
                .and_then(|r| r.Delta().ok())
                .and_then(|d| d.Value().ok())
                .and_then(|ts| (ts.Duration > 0).then_some((ts.Duration / 10_000_000) as u64));
            let Ok(content) = resp.Content() else {
                return Ok(Response {
                    status,
                    body: String::new(),
                    retry_after_s,
                });
            };
            let stream_op = content.ReadAsInputStreamAsync().map_err(classify)?;
            let stream = wait(&stream_op, deadline)?;
            let buf = Buffer::Create(32_768).map_err(classify)?;
            let ibuf: IBuffer = buf.cast().map_err(classify)?;
            let mut bytes = Vec::with_capacity(max_bytes.min(256 * 1024));
            while bytes.len() < max_bytes {
                let want = (max_bytes - bytes.len()).min(32_768) as u32;
                let read_op = stream.ReadAsync(&ibuf, want, InputStreamOptions::Partial).map_err(classify)?;
                let got = match wait(&read_op, deadline) {
                    Ok(g) => g,
                    Err(_) => break,
                };
                let n = got.Length().unwrap_or(0);
                if n == 0 {
                    break;
                }
                let reader = DataReader::FromBuffer(&got).map_err(classify)?;
                let mut chunk = vec![0u8; n as usize];
                reader.ReadBytes(&mut chunk).map_err(classify)?;
                bytes.extend_from_slice(&chunk);
            }
            let _ = stream.Close();
            Ok(Response {
                status,
                body: decode_body(&bytes),
                retry_after_s,
            })
        })();
        let _ = resp.Close();
        out
    }

    /// GET `url`. Mọi mã trạng thái HTTP đều tính là có phản hồi; chỉ khi
    /// không nhận được phản hồi mới coi là lỗi.
    pub fn get(&self, url: &str, timeout: Duration) -> Result<Response, FetchError> {
        let res = (|| {
            let deadline = Instant::now() + timeout;
            let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
            let op = self.http.GetAsync(&uri).map_err(classify)?;
            let resp = wait(&op, deadline)?;
            let out = read_response(&resp, deadline);
            let _ = resp.Close();
            out
        })();
        match res {
            Err(orig @ FetchError::Network(_)) => match curl_get_fallback(url, &self.user_agent, &[], timeout) {
                Some(Ok(resp)) => Ok(resp),
                Some(Err(ce)) => {
                    crate::pdebug!("http: curl fallback failed ({ce})");
                    Err(orig)
                }
                None => Err(orig),
            },
            other => other,
        }
    }

    /// GET `url` và trả về `(status, bytes)` cho các tệp nhị phân (ví dụ tệp zip cập nhật).
    #[allow(dead_code)]
    pub fn get_bytes(&self, url: &str, timeout: Duration, max_bytes: u64) -> Result<(u16, Vec<u8>), FetchError> {
        self.get_bytes_with_progress(url, timeout, max_bytes, |_, _| {})
    }

    /// GET một khoảng byte (`Range: bytes=start-end`) từ `url`, trả về `(status, bytes, total_len)`.
    /// `total_len` được lấy từ `Content-Range` (khi HTTP 206) hoặc `Content-Length` (khi HTTP 200).
    pub fn get_range_bytes(
        &self,
        url: &str,
        start: u64,
        end: u64,
        timeout: Duration,
        max_bytes: u64,
    ) -> Result<(u16, Vec<u8>, Option<u64>), FetchError> {
        const CHUNK_BYTES: u32 = 65_536;
        let deadline = Instant::now() + timeout;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let method = HttpMethod::Get().map_err(classify)?;
        let req = HttpRequestMessage::Create(&method, &uri).map_err(classify)?;
        if let Ok(h) = req.Headers() {
            let range_val = format!("bytes={start}-{end}");
            let _ = h.TryAppendWithoutValidation(h!("Range"), &HSTRING::from(range_val));
        }
        let op = self
            .http
            .SendRequestWithOptionAsync(&req, HttpCompletionOption::ResponseHeadersRead)
            .map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = (|| {
            let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
            let status = status.0.clamp(0, u16::MAX as i32) as u16;
            let Ok(content) = resp.Content() else {
                return Ok((status, Vec::new(), None));
            };
            let res = (|| {
                let mut total_len = content
                    .Headers()
                    .ok()
                    .and_then(|h| h.ContentRange().ok())
                    .and_then(|cr| cr.Length().ok())
                    .and_then(|r| r.Value().ok());
                let content_len = content.Headers().and_then(|h| h.ContentLength()).and_then(|r| r.Value()).ok();
                if total_len.is_none() && status == 200 {
                    total_len = content_len;
                }
                if let Some(len) = content_len {
                    if len > max_bytes {
                        return Err(FetchError::Other(format!("response too large ({len} bytes)")));
                    }
                }
                let stream_op = content.ReadAsInputStreamAsync().map_err(classify)?;
                let stream = wait(&stream_op, deadline)?;
                let stream_res = (|| {
                    let buf = Buffer::Create(CHUNK_BYTES).map_err(classify)?;
                    let ibuf: IBuffer = buf.cast().map_err(classify)?;
                    let cap = content_len.map_or(0, |t| t.min(max_bytes) as usize);
                    let mut out = Vec::with_capacity(cap);
                    loop {
                        let read_op = stream
                            .ReadAsync(&ibuf, CHUNK_BYTES, InputStreamOptions::Partial)
                            .map_err(classify)?;
                        let chunk = wait(&read_op, deadline)?;
                        let len = chunk.Length().unwrap_or(0);
                        if len == 0 {
                            break;
                        }
                        if out.len() as u64 + u64::from(len) > max_bytes {
                            return Err(FetchError::Other(format!("response too large (>{max_bytes} bytes)")));
                        }
                        let piece = buffer_bytes(&chunk)?;
                        out.extend_from_slice(&piece);
                    }
                    Ok((status, out, total_len))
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

/// Trả về đường dẫn tuyệt đối tới `curl.exe` tích hợp trong `System32` (không dò PATH).
fn system_curl() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let path = PathBuf::from(root).join("System32").join("curl.exe");
    path.is_file().then_some(path)
}

/// Dự phòng bằng `System32\curl.exe` khi WinRT `HttpClient` lỗi mạng/TLS (vd. `0x80072F8F`).
/// Luôn giữ nguyên kiểm tra chứng chỉ TLS (không dùng `-k`/`--insecure`).
fn curl_get_fallback(url: &str, user_agent: &str, headers: &[(&str, &str)], timeout: Duration) -> Option<Result<Response, FetchError>> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let curl = system_curl()?;
    let max_s = timeout.as_secs().max(1);
    let connect_s = max_s.min(8);
    let connect_arg = connect_s.to_string();
    let max_arg = max_s.to_string();
    let mut cmd = Command::new(curl);
    cmd.args(["-sSL", "--connect-timeout", &connect_arg, "--max-time", &max_arg, "-A", user_agent]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.args(["-w", "\n%{http_code}", "--", url])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null());

    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return Some(Err(FetchError::Other(format!("curl exec: {e}")))),
    };
    if !out.status.success() {
        let err = match out.status.code() {
            Some(28) => FetchError::Timeout,
            Some(c) => FetchError::Network(format!("curl exited with {c}")),
            None => FetchError::Network("curl interrupted".to_string()),
        };
        return Some(Err(err));
    }
    let Some((status, body)) = parse_curl_response(&out.stdout) else {
        return Some(Err(FetchError::Network("invalid curl response".to_string())));
    };
    Some(Ok(Response {
        status,
        body,
        retry_after_s: None,
    }))
}

/// Dự phòng POST bằng `System32\curl.exe` khi WinRT `HttpClient` lỗi mạng/TLS (vd. `0x80072F8F`).
/// Luôn giữ nguyên kiểm tra chứng chỉ TLS (không dùng `-k`/`--insecure`).
fn curl_post_fallback(
    url: &str,
    user_agent: &str,
    content_type: &str,
    headers: &[(&str, &str)],
    body: &str,
    timeout: Duration,
) -> Option<Result<Response, FetchError>> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let curl = system_curl()?;
    let max_s = timeout.as_secs().max(1);
    let connect_s = max_s.min(8);
    let connect_arg = connect_s.to_string();
    let max_arg = max_s.to_string();
    let ct_header = format!("Content-Type: {content_type}");
    let mut cmd = Command::new(curl);
    cmd.args([
        "-sSL",
        "--connect-timeout",
        &connect_arg,
        "--max-time",
        &max_arg,
        "-X",
        "POST",
        "-A",
        user_agent,
        "-H",
        "Expect:",
        "-H",
        &ct_header,
    ]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.args(["--data-binary", "@-", "-w", "\n%{http_code}", "--", url])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Some(Err(FetchError::Other(format!("curl spawn: {e}")))),
    };
    let writer = child.stdin.take().map(|mut stdin| {
        let payload = body.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&payload);
        })
    });
    let out = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => {
            if let Some(h) = writer {
                let _ = h.join();
            }
            return Some(Err(FetchError::Other(format!("curl wait: {e}"))));
        }
    };
    if let Some(h) = writer {
        let _ = h.join();
    }
    if !out.status.success() {
        let err = match out.status.code() {
            Some(28) => FetchError::Timeout,
            Some(c) => FetchError::Network(format!("curl exited with {c}")),
            None => FetchError::Network("curl interrupted".to_string()),
        };
        return Some(Err(err));
    }
    let Some((status, resp_body)) = parse_curl_response(&out.stdout) else {
        return Some(Err(FetchError::Network("invalid curl response".to_string())));
    };
    Some(Ok(Response {
        status,
        body: resp_body,
        retry_after_s: None,
    }))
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

    /// Tách phần thân và mã HTTP 3 chữ số ở cuối output của `curl -w "\n%{http_code}"`.
    pub fn parse_curl_response(raw: &[u8]) -> Option<(u16, String)> {
        let trimmed = raw
            .iter()
            .rposition(|&b| b != b'\r' && b != b'\n')
            .map_or(&[][..], |end| &raw[..=end]);
        let (body, code_bytes) = match trimmed.iter().rposition(|&b| b == b'\n') {
            Some(idx) => (&trimmed[..idx], &trimmed[idx + 1..]),
            None => (&[][..], trimmed),
        };
        let code_bytes = code_bytes.trim_ascii();
        if code_bytes.len() != 3 || !code_bytes.iter().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let status = std::str::from_utf8(code_bytes).ok()?.parse::<u16>().ok()?;
        Some((status, decode_body(body)))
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

        #[test]
        fn parses_curl_status_and_body() {
            assert_eq!(parse_curl_response(b"{\"ok\":true}\n200"), Some((200, "{\"ok\":true}".to_string())));
            assert_eq!(
                parse_curl_response(b"\xEF\xBB\xBFline1\nline2\n404\r\n"),
                Some((404, "line1\nline2".to_string()))
            );
            assert_eq!(parse_curl_response(b"204\n"), Some((204, String::new())));
            assert_eq!(parse_curl_response(b"oops\n20"), None);
            assert_eq!(parse_curl_response(b""), None);
        }
    }
}
