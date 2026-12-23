//! Lời bài hát đồng bộ từ LRCLIB, có bộ nhớ đệm trên đĩa và giữ lịch sự với
//! máy chủ.
//!
//! Một luồng `notch-lyrics` ngủ trên biến điều kiện cho đến khi app yêu cầu
//! lời một bài hát ([`LyricsService::request`]); yêu cầu mới nhất sẽ thắng và
//! lượt tìm đang chạy cho bài khác sẽ bỏ ở bước kế tiếp. Mỗi bước ([`lookup_plan`])
//! dừng ở phản hồi đầu tiên dùng được: cache còn mới, `/api/get` có và không
//! có album, `/api/search` và, trên trình duyệt, các cách đọc thay thế tiêu đề
//! video. Phản hồi chỉ có lời thường sẽ được lưu tạm và tiếp tục tìm bản đồng bộ.
//!
//! Lịch sự với máy chủ: cách tối thiểu 1 giây giữa các yêu cầu, tôn trọng
//! `429`/`Retry-After` (tối đa 15 phút), hạn 8 giây cho mỗi yêu cầu; sau lỗi
//! mạng sẽ thử lại sau 30 giây và 120 giây miễn bài hát vẫn đang phát, không
//! quá hai lần. Không gửi yêu cầu ra ngoài `lrclib.net` (`NOTCHNEIK_LYRICS_API`
//! đổi URL gốc phục vụ kiểm thử).

use crate::events::{AppEvent, EventSink, LyricsResult};
use crate::services::http::{self, Client, FetchError};
use crate::state::MediaSession;
use notchneik_core::lrclib::{self, LrclibRecord, TrackQuery, API_BASE};
use notchneik_core::lyrics_cache::{breaker_wait, duration_secs, is_fresh, lyrics_for, prune_victims, retry_delay, usable, CacheEntry};
use notchneik_core::lyrics_lookup::{lookup_plan, Step};
use notchneik_core::nowplaying;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Danh tính bên gửi yêu cầu theo quy định của LRCLIB (tên, phiên bản và liên hệ).
/// Chưa có repository công khai (mục A3 trong lộ trình). Cố ý không dấu: các
/// header HTTP phải dùng ASCII.
const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; sin URL publica aun)");
const SOURCE: &str = "LRCLIB";
/// Khoảng cách tối thiểu giữa hai yêu cầu.
const MIN_GAP: Duration = Duration::from_secs(1);
/// Thời gian chờ sau mã 429 không có `Retry-After`, và mức tối đa chấp nhận.
const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// Khoảng chờ dài hơn mức này sẽ không đợi đồng bộ: trả về lỗi kèm lịch thử lại.
const MAX_INLINE_WAIT: Duration = Duration::from_secs(5);
/// Số lần thử lại trễ theo từng bài hát (ở 30 s và 120 s).
const MAX_RETRIES: u32 = 2;
/// Dọn dẹp bộ nhớ đệm sau mỗi chừng này lần ghi, và ở lần ghi đầu tiên.
const PRUNE_EVERY_WRITES: u32 = 50;
/// Không có yêu cầu trong khoảng này, HTTP client (và các kết nối) sẽ được giải phóng (O34).
const CLIENT_IDLE: Duration = Duration::from_secs(60);
const CACHE_MAX: usize = 2000;
const CACHE_KEEP: usize = 1600;
const MSG_BUSY: &str = "LRCLIB is busy";

// ----------------------------------------------------------------- dịch vụ

pub struct LyricsService {
    shared: Arc<Shared>,
}

impl LyricsService {
    pub fn start(sink: EventSink) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("notchneik-lyrics".into())
            .spawn(move || worker_main(worker, sink))?;
        Ok(Self { shared })
    }

    /// Bật hoặc tắt các yêu cầu gửi tới LRCLIB (bộ nhớ đệm vẫn phục vụ bình thường).
    pub fn set_online(&self, on: bool) {
        self.shared.offline.store(!on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tìm lời bài hát cho `session`. Yêu cầu mới nhất sẽ thắng; lượt tìm
    /// đang chạy của bài hát khác sẽ dừng ở bước tiếp theo.
    pub fn request(&self, session: &MediaSession) {
        let job = Job {
            track_key: session.track_key.clone(),
            query: TrackQuery {
                title: session.title.clone(),
                artist: session.artist.clone(),
                album: session.album.clone(),
                duration_s: duration_secs(session.timeline.duration_s),
            },
            browser: nowplaying::is_browser(&session.app_id),
            attempt: 0,
        };
        let mut q = self.shared.lock();
        q.newest_key = job.track_key.clone();
        q.retry = None;
        q.pending = Some(job);
        drop(q);
        self.shared.cv.notify_all();
    }
}

impl Drop for LyricsService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.cv.notify_all();
    }
}

#[derive(Clone)]
struct Job {
    track_key: String,
    query: TrackQuery,
    /// Tab trình duyệt: tiêu đề là tiêu đề của một video ("Nghệ sĩ - Bài hát").
    browser: bool,
    /// 0 cho yêu cầu mới, n cho lần thử lại trễ thứ n.
    attempt: u32,
}

#[derive(Default)]
struct Queue {
    /// Tác vụ tiếp theo; một yêu cầu mới sẽ thay thế nó.
    pending: Option<Job>,
    /// Lần thử lại trễ của bài hát hiện tại, khi tới giờ.
    retry: Option<(Instant, Job)>,
    /// Khóa của yêu cầu mới nhất; các khóa khác đều đã lỗi thời.
    newest_key: String,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    /// Khi tắt lời bài hát trong cài đặt: chỉ dùng bộ nhớ đệm, không gửi
    /// yêu cầu nào tới LRCLIB (D105).
    offline: std::sync::atomic::AtomicBool,
}

impl Shared {
    /// Hàng đợi là dữ liệu thuần: lỗi ở luồng khác không làm nó mất nhất
    /// quán, nên phục hồi luôn từ trạng thái poisoned.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.q.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn wait_for<'a>(&self, g: MutexGuard<'a, Queue>, timeout: Option<Duration>) -> MutexGuard<'a, Queue> {
        match timeout {
            Some(d) => match self.cv.wait_timeout(g, d) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            },
            None => self.cv.wait(g).unwrap_or_else(|p| p.into_inner()),
        }
    }
}

// ----------------------------------------------------------------- luồng

/// Lý do một lượt tìm dừng lại mà không có kết quả.
enum Halt {
    /// Đã bị bài hát mới hơn thay thế hoặc đang tắt: không báo gì cả.
    Abandoned,
    /// Hiển thị `msg`; thử lại lúc `retry_at` nếu bài hát vẫn đang là bài hiện tại.
    Failed { msg: String, retry_at: Option<Instant> },
}

enum Fetched {
    Found(LrclibRecord),
    Missing,
}

fn worker_main(shared: Arc<Shared>, sink: EventSink) {
    crate::services::background_thread();
    // Khai báo trước để được giải phóng sau cùng, sau HTTP client.
    let _com = http::MtaGuard::new();
    let cache_dir = crate::paths::lyrics_cache_dir();
    if let Err(e) = fs::create_dir_all(&cache_dir) {
        crate::pwarn!("lyrics cache: cannot create {}: {e}", cache_dir.display());
    }
    // Dọn dẹp được chạy ở lần ghi đầu tiên chứ không phải lúc khởi động (O33):
    // một phiên chỉ đọc cache sẽ không quét thư mục.
    let api_base = std::env::var("NOTCHNEIK_LYRICS_API")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| API_BASE.to_string());
    let mut w = Worker {
        shared,
        sink,
        cache_dir,
        api_base,
        client: None,
        last_request: None,
        blocked_until: None,
        server_fails: 0,
        writes: PRUNE_EVERY_WRITES - 1,
    };
    while let Some(job) = w.next_job() {
        w.process(job);
    }
}

struct Worker {
    shared: Arc<Shared>,
    sink: EventSink,
    cache_dir: PathBuf,
    api_base: String,
    /// Được tạo ở lần dùng đầu tiên và tái sử dụng (pool kết nối).
    client: Option<Client>,
    /// Thời điểm yêu cầu cuối tới LRCLIB kết thúc.
    last_request: Option<Instant>,
    /// Không gửi yêu cầu trước thời điểm này (máy chủ yêu cầu chờ hoặc đang lỗi).
    blocked_until: Option<Instant>,
    /// Số lỗi liên tiếp từ máy chủ hoặc mạng mà không có phản hồi tốt ở giữa:
    /// mở cầu dao (`breaker_wait`, O4).
    server_fails: u32,
    /// Số lần ghi vào bộ nhớ đệm kể từ lần dọn dẹp gần nhất.
    writes: u32,
}

impl Worker {
    /// Ngủ cho tới khi có việc: một yêu cầu trong hàng đợi hoặc một lần thử
    /// lại đã đến giờ; `None` khi tắt. Nếu một phút không có yêu cầu thì
    /// giải phóng HTTP client (O34).
    fn next_job(&mut self) -> Option<Job> {
        let shared = Arc::clone(&self.shared);
        let mut q = shared.lock();
        loop {
            if q.shutdown {
                return None;
            }
            if let Some(job) = q.pending.take() {
                return Some(job);
            }
            let timeout = match &q.retry {
                Some((at, _)) => {
                    let now = Instant::now();
                    if *at <= now {
                        return q.retry.take().map(|(_, job)| job);
                    }
                    Some(*at - now)
                }
                None => None,
            };
            let timeout = match self.client.as_ref().map(|_| client_left(self.last_request.map(|t| t.elapsed()))) {
                Some(None) => {
                    self.client = None;
                    crate::pdebug!("lyrics: HTTP client released");
                    timeout
                }
                Some(Some(left)) => Some(timeout.map_or(left, |t| t.min(left))),
                None => timeout,
            };
            q = shared.wait_for(q, timeout);
        }
    }

    fn is_current(&self, job: &Job) -> bool {
        let q = self.shared.lock();
        !q.shutdown && q.newest_key == job.track_key
    }

    fn deliver(&self, job: &Job, result: LyricsResult) {
        if self.is_current(job) {
            self.sink.send(AppEvent::Lyrics {
                track_key: job.track_key.clone(),
                result,
            });
        }
    }

    fn process(&mut self, job: Job) {
        match self.lookup(&job) {
            Ok(result) => self.deliver(&job, result),
            Err(Halt::Abandoned) => {}
            Err(Halt::Failed { msg, retry_at }) => {
                self.deliver(&job, LyricsResult::Error(msg));
                if let Some(at) = retry_at {
                    self.schedule_retry(job, at);
                }
            }
        }
    }

    fn schedule_retry(&self, job: Job, at: Instant) {
        if job.attempt >= MAX_RETRIES {
            return;
        }
        let mut q = self.shared.lock();
        if q.shutdown || q.newest_key != job.track_key || q.pending.is_some() {
            return;
        }
        crate::pinfo!(
            "lyrics: retry {} in {} s",
            job.attempt + 1,
            at.saturating_duration_since(Instant::now()).as_secs()
        );
        q.retry = Some((
            at,
            Job {
                attempt: job.attempt + 1,
                ..job
            },
        ));
        // Người duy nhất chờ là chính luồng này, và hiện tại nó không đang chờ.
    }

    fn lookup(&mut self, job: &Job) -> Result<LyricsResult, Halt> {
        let q = lrclib::normalize_query(&job.query);
        if q.title.trim().is_empty() {
            // Không có gì để tìm; trả lời ngay để UI không bị kẹt ở trạng thái "đang tải".
            return Ok(LyricsResult::NotFound);
        }
        let key = lrclib::cache_key(&q);
        let path = self.cache_dir.join(format!("{key}.json"));
        let cached = read_cache(&path);
        if let Some(entry) = &cached {
            if is_fresh(entry, crate::clock::unix_now()) {
                crate::pdebug!("lyrics {key}: from cache");
                return Ok(to_result(entry.record.as_ref(), job));
            }
        }
        if self.shared.offline.load(std::sync::atomic::Ordering::Relaxed) {
            // Không có mạng do cài đặt: trả về những gì có trong cache, dù đã
            // hết hạn, hoặc không có gì.
            crate::pinfo!("lyrics {key}: offline (settings)");
            return Ok(to_result(cached.as_ref().and_then(|e| e.record.as_ref()), job));
        }
        match self.fetch(job, &q) {
            Ok(Fetched::Found(record)) => {
                crate::pinfo!(
                    "lyrics {key}: {}",
                    if record.instrumental {
                        "instrumental"
                    } else if record.has_synced() {
                        "synced"
                    } else {
                        "plain"
                    }
                );
                self.store(&path, &CacheEntry::new(Some(record.clone()), crate::clock::unix_now()));
                Ok(to_result(Some(&record), job))
            }
            Ok(Fetched::Missing) => {
                crate::pinfo!("lyrics {key}: not on LRCLIB");
                self.store(&path, &CacheEntry::new(None, crate::clock::unix_now()));
                Ok(LyricsResult::NotFound)
            }
            Err(Halt::Failed { msg, retry_at }) => match cached.as_ref().and_then(|e| e.record.as_ref()) {
                // Một kết quả hết hạn còn hơn là báo lỗi.
                Some(record) => Ok(to_result(Some(record), job)),
                None => Err(Halt::Failed { msg, retry_at }),
            },
            Err(Halt::Abandoned) => Err(Halt::Abandoned),
        }
    }

    fn store(&mut self, path: &Path, entry: &CacheEntry) {
        write_cache(path, entry);
        self.writes += 1;
        if self.writes >= PRUNE_EVERY_WRITES {
            self.writes = 0;
            prune_cache(&self.cache_dir);
        }
    }

    /// Đi qua các bước trong kế hoạch sau bộ nhớ đệm. Phản hồi chỉ có lời thường
    /// được giữ lại và tiếp tục tìm bản đồng bộ; lỗi 5xx được ghi nhận lại và
    /// nếu cuối cùng không có gì thì trả về lỗi (không lưu lỗi vào cache).
    fn fetch(&mut self, job: &Job, q: &TrackQuery) -> Result<Fetched, Halt> {
        let mut server_failed = None;
        let mut plain: Option<LrclibRecord> = None;
        let guesses = lrclib::title_guesses(q);
        for step in lookup_plan(q, job.browser) {
            let found = match step {
                Step::Cache => continue,
                // `/api/get` cần có tên nghệ sĩ.
                Step::Get { .. } if q.artist.is_empty() => continue,
                Step::Get { with_album } => {
                    let gq = if with_album {
                        q.clone()
                    } else {
                        TrackQuery {
                            album: String::new(),
                            ..q.clone()
                        }
                    };
                    match self.get(job, &gq, &mut server_failed)? {
                        GetOutcome::Record(r) => Some(r),
                        GetOutcome::Missing => None,
                        // LRCLIB từ chối dạng truy vấn: get không album cũng sẽ thất bại tương tự.
                        GetOutcome::Rejected => None,
                    }
                }
                Step::Search => self.search(job, q, false, &mut server_failed)?,
                Step::SearchTitle => self.search(job, q, true, &mut server_failed)?,
                Step::Guess(n) => match guesses.get(n) {
                    Some(gq) => self.search(job, gq, false, &mut server_failed)?,
                    None => None,
                },
            };
            if let Some(record) = found {
                if complete(&record) {
                    return Ok(Fetched::Found(record));
                }
                plain.get_or_insert(record);
            }
        }
        match plain {
            Some(record) => Ok(Fetched::Found(record)),
            None => server_failed.map_or(Ok(Fetched::Missing), Err),
        }
    }

    fn get(&mut self, job: &Job, q: &TrackQuery, server_failed: &mut Option<Halt>) -> Result<GetOutcome, Halt> {
        let resp = self.call(job, &lrclib::get_url(q))?;
        match resp.status {
            200 => match lrclib::parse_get(&resp.body) {
                Ok(record) if usable(&record) => Ok(GetOutcome::Record(record)),
                Ok(_) => Ok(GetOutcome::Missing),
                Err(e) => Err(self.bad_reply(job, "/api/get", &e)),
            },
            // Không có bản ghi đó: thử bước tiếp theo thoáng hơn.
            404 => Ok(GetOutcome::Missing),
            400 => Ok(GetOutcome::Rejected),
            // Bản ghi mà LRCLIB không có sẽ được chuyển sang nguồn ngoài, có thể
            // trả về 503 khi bận; tìm kiếm chỉ đọc cơ sở dữ liệu của chính nó
            // nên thường vẫn hoạt động.
            s if s >= 500 => {
                server_failed.get_or_insert(self.http_error(job, s));
                Ok(GetOutcome::Missing)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// `/api/search` theo tiêu đề và nghệ sĩ chính (hoặc chỉ theo tiêu đề,
    /// `title_only`, D119); lấy kết quả khớp tốt nhất dùng được. Lỗi 5xx được
    /// ghi vào `server_failed` và ở đây coi như không có kết quả.
    fn search(
        &mut self,
        job: &Job,
        q: &TrackQuery,
        title_only: bool,
        server_failed: &mut Option<Halt>,
    ) -> Result<Option<LrclibRecord>, Halt> {
        let search = TrackQuery {
            title: q.title.clone(),
            artist: if title_only {
                String::new()
            } else {
                lrclib::primary_artist(&q.artist)
            },
            album: String::new(),
            duration_s: q.duration_s,
        };
        let resp = self.call(job, &lrclib::search_url(&search))?;
        match resp.status {
            200 => match lrclib::parse_search(&resp.body) {
                Ok(records) => {
                    let best = if title_only {
                        lrclib::best_title_match(&records, q)
                    } else {
                        lrclib::best_match(&records, q)
                    };
                    Ok(best.filter(|r| usable(r)).cloned())
                }
                Err(e) => Err(self.bad_reply(job, "/api/search", &e)),
            },
            400 | 404 => Ok(None),
            s if s >= 500 => {
                let failed = self.http_error(job, s);
                server_failed.get_or_insert(failed);
                Ok(None)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// Thực hiện một yêu cầu kèm khoảng nghỉ lịch sự. Mã 429 thiết lập khoảng
    /// chờ dùng chung; nếu ngắn thì chờ ngay và gửi lại yêu cầu một lần.
    fn call(&mut self, job: &Job, url: &str) -> Result<http::Response, Halt> {
        let url = url.replacen(API_BASE, &self.api_base, 1);
        for _ in 0..2 {
            self.pace(job)?;
            let client = match self.client.take() {
                Some(c) => c,
                None => Client::new(USER_AGENT).map_err(|e| {
                    crate::pwarn!("lyrics: {e}");
                    Halt::Failed {
                        msg: "Lyrics are unavailable".into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    }
                })?,
            };
            let res = client.get(&url, http::DEFAULT_TIMEOUT);
            self.client = Some(client);
            self.last_request = Some(Instant::now());
            match res {
                Ok(r) if r.status == 429 => {
                    let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(DEFAULT_BACKOFF).min(MAX_BACKOFF);
                    crate::pwarn!("lyrics: LRCLIB rate limit, backing off {} s", wait.as_secs());
                    self.blocked_until = Some(Instant::now() + wait);
                    // `pace` sẽ chờ nếu khoảng nghỉ ngắn hoặc báo lỗi kèm lịch thử lại.
                }
                Ok(r) => {
                    if r.status >= 500 {
                        self.server_failed(r.retry_after_s);
                    } else {
                        self.server_fails = 0;
                    }
                    return Ok(r);
                }
                Err(e) => {
                    crate::pwarn!("lyrics: request failed: {e}");
                    self.server_failed(None);
                    let msg = match e {
                        FetchError::Timeout => "LRCLIB didn't answer in time",
                        FetchError::Network(_) => "Can't reach LRCLIB",
                        FetchError::Other(_) => "Lyrics are unavailable",
                    };
                    return Err(Halt::Failed {
                        msg: msg.into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    });
                }
            }
        }
        Err(self.busy())
    }

    /// Chờ khoảng nghỉ lịch sự hoặc khoảng tạm dừng do máy chủ yêu cầu. Hủy
    /// nếu bài hát đổi hoặc dịch vụ tắt; báo lỗi (kèm lịch thử lại) nếu
    /// thời gian chờ quá lâu.
    fn pace(&self, job: &Job) -> Result<(), Halt> {
        let mut until = self.last_request.map(|t| t + MIN_GAP);
        if let Some(b) = self.blocked_until {
            until = Some(until.map_or(b, |u| u.max(b)));
        }
        let Some(until) = until else {
            return if self.is_current(job) { Ok(()) } else { Err(Halt::Abandoned) };
        };
        if until.saturating_duration_since(Instant::now()) > MAX_INLINE_WAIT {
            return Err(self.busy());
        }
        let mut q = self.shared.lock();
        loop {
            if q.shutdown || q.newest_key != job.track_key {
                return Err(Halt::Abandoned);
            }
            let now = Instant::now();
            if now >= until {
                return Ok(());
            }
            q = self.shared.wait_for(q, Some(until - now));
        }
    }

    /// Lỗi máy chủ hoặc mạng: từ lần liên tiếp thứ hai trở đi, không gửi
    /// yêu cầu (của bài này lẫn các bài sau) cho đến khi hết khoảng nghỉ (O4);
    /// các lần thử lại sẽ rơi vào cuối khoảng nghỉ đó với `busy`.
    fn server_failed(&mut self, retry_after_s: Option<u64>) {
        self.server_fails += 1;
        if let Some(wait) = breaker_wait(self.server_fails, retry_after_s) {
            let until = Instant::now() + wait;
            self.blocked_until = Some(self.blocked_until.map_or(until, |b| b.max(until)));
            crate::pwarn!("lyrics: LRCLIB keeps failing; no requests for {} s", wait.as_secs());
        }
    }

    fn busy(&self) -> Halt {
        let at = self.blocked_until.unwrap_or_else(Instant::now).max(Instant::now() + MIN_GAP);
        Halt::Failed {
            msg: MSG_BUSY.into(),
            retry_at: Some(at),
        }
    }

    fn http_error(&self, job: &Job, status: u16) -> Halt {
        crate::pwarn!("lyrics: LRCLIB answered HTTP {status}");
        // Lỗi phía máy chủ đáng thử lại; các lỗi phía client khác thì không.
        let retry_at = (status >= 500).then(|| Instant::now() + retry_delay(job.attempt));
        Halt::Failed {
            msg: format!("LRCLIB error {status}"),
            retry_at,
        }
    }

    /// Mã 200 nhưng không phải JSON của LRCLIB (captive portal, proxy, đổi
    /// API): không bao giờ lưu vào cache như là thất bại.
    fn bad_reply(&self, job: &Job, endpoint: &str, err: &str) -> Halt {
        crate::pwarn!("lyrics: unreadable {endpoint} reply: {err}");
        Halt::Failed {
            msg: "Unexpected reply from LRCLIB".into(),
            retry_at: Some(Instant::now() + retry_delay(job.attempt)),
        }
    }
}

enum GetOutcome {
    Record(LrclibRecord),
    Missing,
    Rejected,
}

/// Bản ghi kết thúc quá trình tìm kiếm: lời đồng bộ hoặc "instrumental".
fn complete(r: &LrclibRecord) -> bool {
    r.instrumental || r.has_full_synced()
}

fn to_result(record: Option<&LrclibRecord>, job: &Job) -> LyricsResult {
    if record.is_some_and(|r| r.instrumental) {
        return LyricsResult::Instrumental;
    }
    match record.and_then(|r| lyrics_for(r, job.query.duration_s)) {
        Some(lyrics) => LyricsResult::Found {
            lyrics,
            source: SOURCE.into(),
        },
        None => LyricsResult::NotFound,
    }
}

// ------------------------------------------------------------------ bộ nhớ đệm

fn read_cache(path: &Path) -> Option<CacheEntry> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            crate::pwarn!("lyrics cache: cannot read {}: {e}", path.display());
            // UTF-8 không hợp lệ là tệp bị hỏng; các lỗi khác có thể chỉ là tạm thời.
            if e.kind() == io::ErrorKind::InvalidData {
                let _ = fs::remove_file(path);
            }
            return None;
        }
    };
    match serde_json::from_str::<CacheEntry>(&text) {
        Ok(entry) if entry.v == CacheEntry::VERSION => Some(entry),
        Ok(_) => None,
        Err(e) => {
            crate::pwarn!("lyrics cache: dropping unreadable {}: {e}", path.display());
            let _ = fs::remove_file(path);
            None
        }
    }
}

/// Thời gian còn lại của HTTP client khi không có yêu cầu trước khi bị giải
/// phóng, hoặc `None` nếu đã đến lúc (kể cả khi chưa từng gửi yêu cầu nào).
fn client_left(idle: Option<Duration>) -> Option<Duration> {
    CLIENT_IDLE.checked_sub(idle?).filter(|d| !d.is_zero())
}

fn write_cache(path: &Path, entry: &CacheEntry) {
    if let Err(e) = notchneik_core::store::write_json_atomic(path, entry) {
        crate::pwarn!("lyrics cache: cannot write {}: {e}", path.display());
    }
}

/// Dọn dẹp phần sót lại của các lần ghi bị gián đoạn và giới hạn kích thước
/// thư mục (các mục cũ nhất bị xóa trước).
fn prune_cache(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("tmp") => {
                let _ = fs::remove_file(&path);
            }
            Some("json") => {
                let modified = entry.metadata().and_then(|m| m.modified()).ok();
                files.push((modified, path));
            }
            _ => {}
        }
    }
    let victims = prune_victims(files, CACHE_MAX, CACHE_KEEP);
    if !victims.is_empty() {
        crate::pinfo!("lyrics cache: pruning {} old entries", victims.len());
    }
    for path in victims {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_http_client_goes_after_a_quiet_minute() {
        assert_eq!(client_left(Some(Duration::from_secs(10))), Some(Duration::from_secs(50)));
        assert_eq!(client_left(Some(CLIENT_IDLE)), None);
        assert_eq!(client_left(Some(Duration::from_secs(600))), None);
        assert_eq!(client_left(None), None, "không có yêu cầu thì không cần giữ");
    }

    #[test]
    fn user_agent_names_the_product_in_ascii() {
        assert!(
            USER_AGENT.starts_with(concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " ")),
            "{USER_AGENT}"
        );
        assert!(USER_AGENT.is_ascii());
    }
}
