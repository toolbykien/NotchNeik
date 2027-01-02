//! Lời bài hát đồng bộ từ LRCLIB + dự phòng NetEase Cloud Music + căn chỉnh
//! MV YouTube qua SponsorBlock (`music_offtopic`), kèm bộ nhớ đệm đĩa nguyên
//! tử LRU 5 MB (14 ngày positive / 3 ngày negative / fallback offline).

use crate::events::{AppEvent, EventSink, LyricsResult};
use crate::services::http::{self, Client, FetchError};
use crate::state::MediaSession;
use notchneik_core::lrclib::{self, LrclibRecord, SpeedVariant, TrackQuery, API_BASE};
use notchneik_core::lyrics_cache::{
    breaker_wait, build_all_entry_sources, duration_secs, is_fresh, lyrics_from_record, prune_victims_by_bytes, retry_delay, usable,
    CacheEntry, CachedLyricOption, CACHE_MAX_BYTES,
};
use notchneik_core::lyrics_lookup::{lookup_plan, Step};
use notchneik_core::netease::{self, NeteaseLyricPayload};
use notchneik_core::nowplaying;
use notchneik_core::sponsorblock;
use notchneik_core::unison::{
    self, build_ytm_timed_lyrics_body, extract_ytm_lyrics_browse_id, parse_unison_response, parse_ytm_timed_lyrics, unison_lookup_url,
    ANDROID_MUSIC_CLIENT_NAME, ANDROID_MUSIC_UA, SOURCE_UNISON, SOURCE_YTM_TIMED, YTM_TIMED_LYRICS_URL,
};
use notchneik_core::urlenc::encode as url_encode;
use notchneik_core::ytmusic::{
    build_next_body, build_search_body, parse_search_songs, YtSearchFilter, WEB_REMIX_UA, YTM_NEXT_URL, YTM_ORIGIN, YTM_SEARCH_URL,
};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Danh tính bên gửi yêu cầu theo quy định của LRCLIB.
const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; NotchNeik)");
const SOURCE_LRCLIB: &str = "LRCLIB";
const NETEASE_REFERER: &str = "https://music.163.com/";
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
const PRUNE_EVERY_WRITES: u32 = 25;
/// Không có yêu cầu trong khoảng này, HTTP client (và các kết nối) sẽ được giải phóng (O34).
const CLIENT_IDLE: Duration = Duration::from_secs(60);
const MSG_BUSY: &str = "LRCLIB is busy";
const SB_TIMEOUT: Duration = Duration::from_secs(3);
const NETEASE_TIMEOUT: Duration = Duration::from_secs(4);
const UNISON_TIMEOUT: Duration = Duration::from_secs(4);
const YTM_LYRICS_TIMEOUT: Duration = Duration::from_secs(5);
const YT_SEARCH_TIMEOUT: Duration = Duration::from_secs(3);
const YT_SEARCH_MAX_BYTES: usize = 256 * 1024;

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

    /// Bật/tắt online LRCLIB (giữ nguyên cờ SponsorBlock và NetEase).
    pub fn set_online(&self, on: bool) {
        self.shared.offline.store(!on, Ordering::Relaxed);
    }

    /// Bật/tắt online LRCLIB, SponsorBlock MV và nguồn dự phòng NetEase.
    pub fn set_options(&self, online: bool, sponsorblock: bool, netease: bool) {
        let changed = self.shared.offline.swap(!online, Ordering::Relaxed) != !online
            || self.shared.sponsorblock.swap(sponsorblock, Ordering::Relaxed) != sponsorblock
            || self.shared.netease.swap(netease, Ordering::Relaxed) != netease;
        if changed {
            self.shared.reset_backoff.store(true, Ordering::Relaxed);
            self.shared.cv.notify_all();
        }
    }

    /// Tìm lời bài hát kèm `video_id` YouTube đã biết (từ Music Hub) để căn chỉnh SponsorBlock & lọc tiêu đề MV.
    pub fn request_with_video(&self, session: &MediaSession, video_id: Option<String>) {
        let clean_vid = video_id.filter(|v| !v.trim().is_empty());
        let job = Job {
            track_key: session.track_key.clone(),
            app_id: session.app_id.clone(),
            query: TrackQuery {
                title: session.title.clone(),
                artist: session.artist.clone(),
                album: session.album.clone(),
                duration_s: duration_secs(session.timeline.duration_s),
            },
            browser: clean_vid.is_some() || nowplaying::is_browser(&session.app_id),
            is_video: session.is_video(),
            video_id: clean_vid,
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
    app_id: String,
    query: TrackQuery,
    browser: bool,
    is_video: bool,
    video_id: Option<String>,
    attempt: u32,
}

#[derive(Default)]
struct Queue {
    pending: Option<Job>,
    retry: Option<(Instant, Job)>,
    newest_key: String,
    shutdown: bool,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    offline: AtomicBool,
    sponsorblock: AtomicBool,
    netease: AtomicBool,
    reset_backoff: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            offline: AtomicBool::new(false),
            sponsorblock: AtomicBool::new(true),
            netease: AtomicBool::new(true),
            reset_backoff: AtomicBool::new(false),
        }
    }
}

impl Shared {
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

enum Halt {
    Abandoned,
    Failed { msg: String, retry_at: Option<Instant> },
}

enum Fetched {
    Found(LrclibRecord),
    Missing,
}

fn worker_main(shared: Arc<Shared>, sink: EventSink) {
    crate::services::background_thread();
    let _com = http::MtaGuard::new();
    let cache_dir = crate::paths::lyrics_cache_dir();
    if let Err(e) = fs::create_dir_all(&cache_dir) {
        crate::pwarn!("lyrics cache: cannot create {}: {e}", cache_dir.display());
    }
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
        last_lrclib_request: None,
        blocked_until: None,
        server_fails: 0,
        sb_blocked_until: None,
        netease_blocked_until: None,
        netease_fails: 0,
        unison_blocked_until: None,
        unison_fails: 0,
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
    client: Option<Client>,
    last_request: Option<Instant>,
    last_lrclib_request: Option<Instant>,
    blocked_until: Option<Instant>,
    server_fails: u32,
    sb_blocked_until: Option<Instant>,
    netease_blocked_until: Option<Instant>,
    netease_fails: u32,
    unison_blocked_until: Option<Instant>,
    unison_fails: u32,
    writes: u32,
}

impl Worker {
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

    fn process(&mut self, mut job: Job) {
        if self.shared.reset_backoff.swap(false, Ordering::Relaxed) {
            self.blocked_until = None;
            self.server_fails = 0;
            self.netease_blocked_until = None;
            self.netease_fails = 0;
            self.unison_blocked_until = None;
            self.unison_fails = 0;
        }
        match self.lookup(&mut job) {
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
    }

    fn ensure_client(&mut self, job: &Job) -> Result<Client, Halt> {
        match self.client.take() {
            Some(c) => Ok(c),
            None => Client::new(USER_AGENT).map_err(|e| {
                crate::pwarn!("lyrics: {e}");
                Halt::Failed {
                    msg: "Lyrics are unavailable".into(),
                    retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                }
            }),
        }
    }

    fn lookup(&mut self, job: &mut Job) -> Result<LyricsResult, Halt> {
        let variant = lrclib::detect_speed_variant(&job.query.title);
        let q = lrclib::normalize_query(&job.query);
        if q.title.trim().is_empty() {
            return Ok(LyricsResult::NotFound);
        }

        let offline = self.shared.offline.load(Ordering::Relaxed);
        let sb_on = self.shared.sponsorblock.load(Ordering::Relaxed);
        let netease_on = self.shared.netease.load(Ordering::Relaxed);

        // 1. Trích xuất YouTube Video ID (phục vụ Unison, YouTube Music Timed Lyrics và SponsorBlock;
        // giữ lại qua các lần retry và không áp dụng tìm kiếm HTML cho Spotify Web / trang nhạc studio khác).
        let video_id = if job.video_id.is_some() {
            job.video_id.clone()
        } else if job.browser {
            match crate::shell::active_browser_media_source(&job.app_id, &job.query.title) {
                crate::shell::BrowserMediaSource::YouTube(id) => Some(id),
                crate::shell::BrowserMediaSource::NonYouTube => None,
                crate::shell::BrowserMediaSource::Unknown => {
                    if sb_on
                        && !offline
                        && self.is_current(job)
                        && looks_like_youtube_media(job.is_video, &job.query.title, &job.query.artist)
                    {
                        self.search_youtube_video_id(job, &q)
                    } else {
                        None
                    }
                }
            }
        } else {
            None
        };
        if video_id.is_some() {
            job.video_id = video_id.clone();
        }

        let key = lrclib::cache_key_scoped(&q, variant, video_id.as_deref());
        let path = self.cache_dir.join(format!("{key}.json"));
        let cached = read_cache(&path);
        if let Some(entry) = &cached {
            if is_fresh(entry, crate::clock::unix_now()) {
                touch_mtime(&path);
                crate::pdebug!("lyrics {key}: from cache ({})", entry.source);
                return Ok(entry_to_result(entry, job.query.duration_s));
            }
        }
        if offline {
            crate::pinfo!("lyrics {key}: offline (settings)");
            return Ok(cached
                .as_ref()
                .map(|e| entry_to_result(e, job.query.duration_s))
                .unwrap_or(LyricsResult::NotFound));
        }

        // 2. Lấy đoạn music_offtopic từ SponsorBlock nếu là MV YouTube.
        let offtopic_segments = match (&video_id, sb_on) {
            (Some(id), true) if self.is_current(job) => self.fetch_sponsorblock(job, id),
            _ => Vec::new(),
        };
        let offtopic_s = sponsorblock::total_offtopic_s(&offtopic_segments);
        let effective_duration = if q.duration_s > 0 && offtopic_s > 0.0 {
            (q.duration_s as f64 - offtopic_s).max(0.0).round() as u32
        } else {
            q.duration_s
        };
        let query_eff = TrackQuery {
            duration_s: effective_duration,
            ..q.clone()
        };

        let mut candidates: Vec<CachedLyricOption> = Vec::new();
        let mut delivered_preview = false;

        // 3. Nguồn Unison (TTML đồng bộ từng từ / âm tiết + bản dịch song ngữ).
        if self.is_current(job) {
            if let Some((u_lyr, u_dur)) = self.fetch_unison(job, video_id.as_deref(), &query_eff, variant) {
                let is_word = u_lyr.is_word_synced();
                candidates.push(CachedLyricOption {
                    source: SOURCE_UNISON.to_string(),
                    lyrics: u_lyr,
                    duration_s: u_dur,
                });
                if is_word {
                    let preview_entry =
                        CacheEntry::from_candidates(candidates.clone(), offtopic_segments.clone(), variant, crate::clock::unix_now());
                    self.deliver(job, entry_to_result(&preview_entry, job.query.duration_s));
                    delivered_preview = true;
                }
            }
        }

        // 4. Nguồn chính: LRCLIB.
        let (lrclib_res, use_offtopic) = if offtopic_segments.is_empty() {
            (self.fetch(job, &q, variant), false)
        } else {
            self.fetch_for_mv(job, &q, &query_eff, variant, &offtopic_segments)
        };
        let entry_offtopic = if use_offtopic || !offtopic_segments.is_empty() {
            offtopic_segments.clone()
        } else {
            Vec::new()
        };
        let (mut lrclib_record, mut lrclib_dur, mut lrclib_err) = match lrclib_res {
            Ok(Fetched::Found(record)) => {
                if record.instrumental && candidates.is_empty() {
                    let entry =
                        CacheEntry::new(Some(record), crate::clock::unix_now()).with_metadata(SOURCE_LRCLIB, None, entry_offtopic, variant);
                    self.store(&path, &entry);
                    return Ok(LyricsResult::Instrumental);
                }
                let dur = record.duration;
                if let Some(lyr) = lyrics_from_record(&record) {
                    candidates.push(CachedLyricOption {
                        source: SOURCE_LRCLIB.to_string(),
                        lyrics: lyr,
                        duration_s: dur,
                    });
                }
                (Some(record), dur, None)
            }
            Ok(Fetched::Missing) => (None, None, None),
            Err(Halt::Abandoned) => return Err(Halt::Abandoned),
            Err(e) => (None, None, Some(e)),
        };

        // Gửi ngay bản xem trước nếu đã có ít nhất 1 nguồn lời để người dùng không phải chờ các nguồn phụ.
        if !delivered_preview && !candidates.is_empty() && self.is_current(job) {
            let preview_entry = CacheEntry::from_candidates(candidates.clone(), entry_offtopic.clone(), variant, crate::clock::unix_now());
            self.deliver(job, entry_to_result(&preview_entry, job.query.duration_s));
            delivered_preview = true;
        }

        // 5. Nguồn YouTube Music Official Timed Lyrics (`ANDROID_MUSIC` `/browse` `MPLY...`) khi có `video_id`.
        if let Some(ref vid) = video_id {
            if self.is_current(job) {
                if let Some(yt_lyr) = self.fetch_ytm_timed_lyrics(job, vid) {
                    candidates.push(CachedLyricOption {
                        source: SOURCE_YTM_TIMED.to_string(),
                        lyrics: yt_lyr,
                        duration_s: (q.duration_s > 0).then_some(q.duration_s as f64),
                    });
                    lrclib_err = None;
                }
            }
        }

        // 6. Nguồn dự phòng NetEase Cloud Music (`yrc/lrc/tlyric`) khi bật trong Cài đặt.
        let mut netease_payload: Option<NeteaseLyricPayload> = None;
        let has_word_already = candidates.iter().any(|c| c.lyrics.is_word_synced());
        if netease_on && (!has_word_already || candidates.len() < 2) && self.is_current(job) {
            if let Some((payload, ne_dur)) = self.fetch_netease(job, &query_eff, variant) {
                if let Some(ne_lyr) = netease::build_lyrics(&payload) {
                    candidates.push(CachedLyricOption {
                        source: "NetEase".to_string(),
                        lyrics: ne_lyr,
                        duration_s: ne_dur,
                    });
                    if lrclib_dur.is_none() {
                        lrclib_dur = ne_dur;
                    }
                    netease_payload = Some(payload);
                    lrclib_err = None;
                }
            }
        }

        // 7. Dự phòng cuối cho bài từ Zing MP3 / Spotify / nhạc cục bộ (không có sẵn `video_id`):
        // tìm bài hát tương ứng trên YouTube Music để lấy lời đồng bộ chính thức (`YT Music`).
        if candidates.is_empty() && video_id.is_none() && self.is_current(job) {
            if let Some(ytm_vid) = self.search_ytm_song_video_id(job, &query_eff) {
                if self.is_current(job) {
                    if let Some(yt_lyr) = self.fetch_ytm_timed_lyrics(job, &ytm_vid) {
                        candidates.push(CachedLyricOption {
                            source: SOURCE_YTM_TIMED.to_string(),
                            lyrics: yt_lyr,
                            duration_s: (q.duration_s > 0).then_some(q.duration_s as f64),
                        });
                        lrclib_err = None;
                    }
                }
            }
        }

        if !candidates.is_empty() {
            let mut final_entry = CacheEntry::from_candidates(candidates, entry_offtopic, variant, crate::clock::unix_now());
            final_entry.record = lrclib_record.take();
            final_entry.netease = netease_payload;
            if final_entry.duration_s.is_none() {
                final_entry.duration_s = lrclib_dur;
            }
            let res = entry_to_result(&final_entry, job.query.duration_s);
            if let LyricsResult::Found {
                ref source,
                ref alternatives,
                ..
            } = res
            {
                crate::pinfo!("lyrics {key}: selected {} ({} source(s) available)", source, alternatives.len());
                final_entry.source = source.clone();
            }
            self.store(&path, &final_entry);
            return Ok(res);
        }

        if let Some(err) = lrclib_err {
            if delivered_preview {
                return Err(Halt::Abandoned);
            }
            return match cached.as_ref().filter(|e| e.is_positive()) {
                Some(stale) => Ok(entry_to_result(stale, job.query.duration_s)),
                None => Err(err),
            };
        }

        crate::pinfo!("lyrics {key}: not found");
        let miss = CacheEntry::new(None, crate::clock::unix_now());
        self.store(&path, &miss);
        Ok(LyricsResult::NotFound)
    }

    fn store(&mut self, path: &Path, entry: &CacheEntry) {
        write_cache(path, entry);
        self.writes += 1;
        if self.writes >= PRUNE_EVERY_WRITES {
            self.writes = 0;
            prune_cache(&self.cache_dir);
        }
    }

    /// Tìm nhanh `video_id` bài hát tương ứng trên YouTube Music (`WEB_REMIX /search`)
    /// cho các bài từ Zing MP3 / nhạc cục bộ / Spotify khi các kho lời khác không có.
    fn search_ytm_song_video_id(&mut self, job: &Job, q: &TrackQuery) -> Option<String> {
        let term = if q.artist.trim().is_empty() {
            q.title.trim().to_string()
        } else {
            format!("{} {}", q.title.trim(), q.artist.trim())
        };
        if term.is_empty() {
            return None;
        }
        let body = build_search_body(&term, YtSearchFilter::Songs, notchneik_core::i18n::Lang::Vi);
        let client = self.ensure_client(job).ok()?;
        let res = client.post_json_with_headers(
            YTM_SEARCH_URL,
            &body,
            &[
                ("User-Agent", WEB_REMIX_UA),
                ("Origin", YTM_ORIGIN),
                ("X-Origin", YTM_ORIGIN),
                ("Referer", "https://music.youtube.com/"),
                ("X-YouTube-Client-Name", "67"),
                ("X-YouTube-Client-Version", "1.20250115.01.00"),
            ],
            YTM_LYRICS_TIMEOUT,
        );
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        let resp = res.ok()?;
        if resp.status != 200 {
            return None;
        }
        let songs = parse_search_songs(&resp.body);
        if songs.is_empty() {
            return None;
        }
        let target_dur = q.duration_s;
        let picked = songs
            .iter()
            .filter(|s| !s.video_id.is_empty())
            .find(|s| target_dur == 0 || s.duration_s == 0 || s.duration_s.abs_diff(target_dur) <= 12)
            .or_else(|| songs.iter().find(|s| !s.video_id.is_empty()))?;
        Some(picked.video_id.clone())
    }

    /// Fallback nhẹ tìm YouTube Video ID khi tab YouTube chạy nền.
    fn search_youtube_video_id(&mut self, job: &Job, q: &TrackQuery) -> Option<String> {
        let term = if looks_like_youtube_media(false, &job.query.title, "") {
            job.query.title.trim().to_string()
        } else if q.artist.trim().is_empty() {
            q.title.trim().to_string()
        } else {
            format!("{} {}", q.artist.trim(), q.title.trim())
        };
        if term.is_empty() {
            return None;
        }
        let url = format!(
            "https://www.youtube.com/results?search_query={}&sp=EgIQAQ%253D%253D",
            url_encode(&term)
        );
        let client = self.ensure_client(job).ok()?;
        let res = client.get_prefix(&url, YT_SEARCH_TIMEOUT, YT_SEARCH_MAX_BYTES);
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        let resp = res.ok()?;
        if resp.status != 200 {
            return None;
        }
        extract_first_matching_yt_id(&resp.body, &job.query.title, &q.title)
    }

    /// Gọi SponsorBlock k-anonymity 4-hex prefix cho `music_offtopic`.
    fn fetch_sponsorblock(&mut self, job: &Job, video_id: &str) -> Vec<(f64, f64)> {
        if let Some(until) = self.sb_blocked_until {
            if Instant::now() < until {
                return Vec::new();
            }
        }
        let Ok(client) = self.ensure_client(job) else {
            return Vec::new();
        };
        let url = sponsorblock::api_url(video_id);
        let res = client.get(&url, SB_TIMEOUT);
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        match res {
            Ok(r) if r.status == 200 => {
                self.sb_blocked_until = None;
                let segs = sponsorblock::parse_segments(&r.body, video_id);
                if !segs.is_empty() {
                    crate::pinfo!(
                        "sponsorblock: {} segment(s), {:.1} s offtopic",
                        segs.len(),
                        sponsorblock::total_offtopic_s(&segs)
                    );
                }
                segs
            }
            Ok(r) if r.status == 404 => {
                self.sb_blocked_until = None;
                Vec::new()
            }
            Ok(r) if r.status == 429 || r.status >= 500 => {
                let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(Duration::from_secs(60));
                self.sb_blocked_until = Some(Instant::now() + wait.min(Duration::from_secs(300)));
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Nguồn dự phòng NetEase Cloud Music (`search` → `lyric` với `yrc/lrc/tlyric`).
    fn fetch_netease(&mut self, job: &Job, q: &TrackQuery, variant: SpeedVariant) -> Option<(NeteaseLyricPayload, Option<f64>)> {
        if let Some(until) = self.netease_blocked_until {
            if Instant::now() < until {
                return None;
            }
        }
        let headers = [("Referer", NETEASE_REFERER)];
        let search_url = netease::search_url(q);
        let client = self.ensure_client(job).ok()?;
        let sres = client.get_with_headers(&search_url, &headers, NETEASE_TIMEOUT);
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        let sresp = match sres {
            Ok(r) if r.status == 200 => r,
            Ok(r) if r.status == 429 || r.status >= 500 => {
                self.netease_failed(r.retry_after_s);
                return None;
            }
            Err(_) => {
                self.netease_failed(None);
                return None;
            }
            _ => return None,
        };
        let songs = match netease::parse_search(&sresp.body) {
            Ok(s) => {
                self.netease_fails = 0;
                s
            }
            Err(e) => {
                crate::pdebug!("lyrics: NetEase search parse failed ({e})");
                self.netease_failed(None);
                return None;
            }
        };
        let best = netease::best_match(&songs, q, variant)?;
        let song_id = best.id;
        let song_dur = (best.duration_s > 0.0).then_some(best.duration_s);
        if !self.is_current(job) {
            return None;
        }
        let lyric_url = netease::lyric_url(song_id);
        let client = self.ensure_client(job).ok()?;
        let lres = client.get_with_headers(&lyric_url, &headers, NETEASE_TIMEOUT);
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        let lresp = lres.ok()?;
        if lresp.status != 200 {
            if lresp.status == 429 || lresp.status >= 500 {
                self.netease_failed(lresp.retry_after_s);
            }
            return None;
        }
        let payload = netease::parse_lyric_payload(&lresp.body).ok()?;
        netease::build_lyrics(&payload)?;
        Some((payload, song_dur))
    }

    fn netease_failed(&mut self, retry_after_s: Option<u64>) {
        self.netease_fails += 1;
        if let Some(wait) = breaker_wait(self.netease_fails, retry_after_s) {
            let until = Instant::now() + wait;
            self.netease_blocked_until = Some(self.netease_blocked_until.map_or(until, |b| b.max(until)));
            crate::pwarn!("lyrics: NetEase backoff {} s", wait.as_secs());
        }
    }

    /// Nguồn lời bài hát cộng đồng Unison (`unison.betterlyrics.org/lyrics`, hỗ trợ TTML word-sync).
    fn fetch_unison(
        &mut self,
        job: &Job,
        video_id: Option<&str>,
        q: &TrackQuery,
        variant: SpeedVariant,
    ) -> Option<(notchneik_core::lrc::Lyrics, Option<f64>)> {
        if let Some(until) = self.unison_blocked_until {
            if Instant::now() < until {
                return None;
            }
        }
        let url = unison_lookup_url(video_id, q);
        let client = self.ensure_client(job).ok()?;
        let res = client.get(&url, UNISON_TIMEOUT);
        self.client = Some(client);
        self.last_request = Some(Instant::now());
        match res {
            Ok(r) if r.status == 200 => {
                self.unison_fails = 0;
                parse_unison_response(&r.body, video_id, q, variant)
            }
            Ok(r) if r.status == 404 => {
                self.unison_fails = 0;
                None
            }
            Ok(r) if r.status == 429 || r.status >= 500 => {
                self.unison_fails += 1;
                if let Some(wait) = breaker_wait(self.unison_fails, r.retry_after_s) {
                    let until = Instant::now() + wait;
                    self.unison_blocked_until = Some(self.unison_blocked_until.map_or(until, |b| b.max(until)));
                }
                None
            }
            Err(_) => {
                self.unison_fails += 1;
                if let Some(wait) = breaker_wait(self.unison_fails, None) {
                    let until = Instant::now() + wait;
                    self.unison_blocked_until = Some(self.unison_blocked_until.map_or(until, |b| b.max(until)));
                }
                None
            }
            _ => None,
        }
    }

    /// Nguồn lời bài hát đồng bộ dòng chính chủ YouTube Music (`YTM_NEXT_URL` -> `MPLY...` -> `ANDROID_MUSIC` `/browse`).
    fn fetch_ytm_timed_lyrics(&mut self, job: &Job, video_id: &str) -> Option<notchneik_core::lrc::Lyrics> {
        let vid = video_id.trim();
        if vid.is_empty() {
            return None;
        }
        let web_client = Client::new(WEB_REMIX_UA).ok()?;
        let next_body = build_next_body(vid, notchneik_core::i18n::lang());
        let next_resp = web_client
            .post_json_with_headers(
                YTM_NEXT_URL,
                &next_body,
                &[("Origin", YTM_ORIGIN), ("Referer", "https://music.youtube.com/")],
                YTM_LYRICS_TIMEOUT,
            )
            .ok()?;
        if next_resp.status != 200 || !self.is_current(job) {
            return None;
        }
        let browse_id = extract_ytm_lyrics_browse_id(&next_resp.body)?;
        let android_client = Client::new(ANDROID_MUSIC_UA).ok()?;
        let browse_body = build_ytm_timed_lyrics_body(&browse_id);
        let browse_resp = android_client
            .post_json_with_headers(
                YTM_TIMED_LYRICS_URL,
                &browse_body,
                &[
                    ("X-YouTube-Client-Name", ANDROID_MUSIC_CLIENT_NAME),
                    ("X-YouTube-Client-Version", unison::ANDROID_MUSIC_CLIENT_VERSION),
                ],
                YTM_LYRICS_TIMEOUT,
            )
            .ok()?;
        if browse_resp.status != 200 {
            return None;
        }
        parse_ytm_timed_lyrics(&browse_resp.body)
    }

    fn fetch(&mut self, job: &Job, q: &TrackQuery, variant: SpeedVariant) -> Result<Fetched, Halt> {
        self.fetch_with_opts(job, q, variant, false)
    }

    /// Chiến lược ưu tiên cho MV có đoạn SponsorBlock `music_offtopic`:
    /// 1. Kiểm tra `/api/get` ở đúng thời lượng MV (`q.duration_s`): nếu bản ghi
    ///    đã canh sẵn theo MV (không rơi vào intro/hội thoại), dùng luôn không dịch chuyển.
    /// 2. Nếu không, tìm bản studio qua `/api/search` (bỏ `Step::Get` trên thời lượng ước lượng
    ///    để tránh kéo nhầm bản cắt sai như `Wake Me Up` 236s).
    fn fetch_for_mv(
        &mut self,
        job: &Job,
        q: &TrackQuery,
        query_eff: &TrackQuery,
        variant: SpeedVariant,
        offtopic_segments: &[(f64, f64)],
    ) -> (Result<Fetched, Halt>, bool) {
        let mut server_failed = None;
        let mut mv_mislabeled_fallback: Option<LrclibRecord> = None;

        if variant == SpeedVariant::Normal && !q.artist.is_empty() && q.duration_s > 0 {
            let mut mv_synced: Option<LrclibRecord> = None;
            let tries = if q.album.is_empty() {
                vec![TrackQuery {
                    album: String::new(),
                    ..q.clone()
                }]
            } else {
                vec![
                    q.clone(),
                    TrackQuery {
                        album: String::new(),
                        ..q.clone()
                    },
                ]
            };
            for gq in tries {
                match self.get(job, &gq, &mut server_failed) {
                    Ok(GetOutcome::Record(rec)) => {
                        let mv_ok = lyrics_from_record(&rec)
                            .is_some_and(|l| sponsorblock::lyrics_look_mv_timed(&l, rec.duration, q.duration_s, offtopic_segments));
                        if mv_ok {
                            if is_word_complete(&rec) {
                                crate::pinfo!("lyrics: matched MV-timed word-synced record id={}", rec.id);
                                return (Ok(Fetched::Found(rec)), false);
                            }
                            mv_synced = Some(rec);
                            break;
                        } else if rec.has_full_synced() {
                            mv_mislabeled_fallback.get_or_insert(rec);
                        }
                    }
                    Ok(GetOutcome::Missing | GetOutcome::Rejected) => {}
                    Err(Halt::Abandoned) => return (Err(Halt::Abandoned), false),
                    Err(e) => {
                        server_failed.get_or_insert(e);
                        break;
                    }
                }
            }
            if let Some(mut best) = mv_synced {
                if let Ok(Some(cand)) = self.search(job, q, variant, false, &mut server_failed) {
                    let cand_mv_ok = lyrics_from_record(&cand)
                        .is_some_and(|l| sponsorblock::lyrics_look_mv_timed(&l, cand.duration, q.duration_s, offtopic_segments));
                    if cand_mv_ok && is_word_complete(&cand) {
                        best = cand;
                    }
                }
                crate::pinfo!("lyrics: matched MV-timed record id={}", best.id);
                return (Ok(Fetched::Found(best)), false);
            }
        }

        match self.fetch_with_opts(job, query_eff, variant, true) {
            Ok(Fetched::Missing) => {
                if let Some(rec) = mv_mislabeled_fallback {
                    (Ok(Fetched::Found(rec)), true)
                } else {
                    (Ok(Fetched::Missing), true)
                }
            }
            other => (other, true),
        }
    }

    fn fetch_with_opts(&mut self, job: &Job, q: &TrackQuery, variant: SpeedVariant, skip_get: bool) -> Result<Fetched, Halt> {
        let mut server_failed = None;
        let mut best_synced: Option<LrclibRecord> = None;
        let mut plain: Option<LrclibRecord> = None;
        let guesses = lrclib::title_guesses(q);
        for step in lookup_plan(q, job.browser) {
            match step {
                Step::Cache => continue,
                Step::Get { .. } if skip_get || q.artist.is_empty() || variant != SpeedVariant::Normal => continue,
                Step::Get { with_album } => {
                    if best_synced.is_some() {
                        continue;
                    }
                    let gq = if with_album {
                        q.clone()
                    } else {
                        TrackQuery {
                            album: String::new(),
                            ..q.clone()
                        }
                    };
                    if let GetOutcome::Record(record) = self.get(job, &gq, &mut server_failed)? {
                        if is_word_complete(&record) {
                            return Ok(Fetched::Found(record));
                        }
                        if record.has_full_synced() {
                            best_synced = Some(record);
                        } else {
                            plain.get_or_insert(record);
                        }
                    }
                }
                Step::Search => {
                    let res = self.search(job, q, variant, false, &mut server_failed);
                    match res {
                        Err(Halt::Abandoned) => return Err(Halt::Abandoned),
                        Err(err) => {
                            if let Some(prev) = best_synced.take() {
                                return Ok(Fetched::Found(prev));
                            }
                            return Err(err);
                        }
                        Ok(Some(record)) => {
                            if is_word_complete(&record) {
                                return Ok(Fetched::Found(record));
                            }
                            if record.has_full_synced() {
                                if let Some(prev) = best_synced.take() {
                                    let winner = lrclib::best_match_variant(&[prev, record], q, variant).cloned();
                                    if let Some(w) = winner {
                                        return Ok(Fetched::Found(w));
                                    }
                                } else {
                                    return Ok(Fetched::Found(record));
                                }
                            } else {
                                plain.get_or_insert(record);
                            }
                        }
                        Ok(None) => {}
                    }
                    if let Some(prev) = best_synced.take() {
                        return Ok(Fetched::Found(prev));
                    }
                }
                Step::SearchTitle => {
                    if let Some(record) = self.search(job, q, variant, true, &mut server_failed)? {
                        if record.instrumental || record.has_full_synced() {
                            return Ok(Fetched::Found(record));
                        }
                        plain.get_or_insert(record);
                    }
                }
                Step::Guess(n) => {
                    if let Some(gq) = guesses.get(n) {
                        if let Some(record) = self.search(job, gq, variant, false, &mut server_failed)? {
                            if record.instrumental || record.has_full_synced() {
                                return Ok(Fetched::Found(record));
                            }
                            plain.get_or_insert(record);
                        }
                    }
                }
            }
        }
        match best_synced.or(plain) {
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
            404 => Ok(GetOutcome::Missing),
            400 => Ok(GetOutcome::Rejected),
            s if s >= 500 => {
                server_failed.get_or_insert(self.http_error(job, s));
                Ok(GetOutcome::Missing)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    fn search(
        &mut self,
        job: &Job,
        q: &TrackQuery,
        variant: SpeedVariant,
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
                        lrclib::best_title_match_variant(&records, q, variant)
                    } else {
                        lrclib::best_match_variant(&records, q, variant)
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

    /// Thực hiện một yêu cầu LRCLIB kèm `429 Retry-After` và retry `502..=504`.
    fn call(&mut self, job: &Job, url: &str) -> Result<http::Response, Halt> {
        let url = url.replacen(API_BASE, &self.api_base, 1);
        for attempt in 0..2 {
            self.pace(job)?;
            let client = self.ensure_client(job)?;
            let res = client.get(&url, http::DEFAULT_TIMEOUT);
            self.client = Some(client);
            let now = Instant::now();
            self.last_request = Some(now);
            self.last_lrclib_request = Some(now);
            match res {
                Ok(r) if r.status == 429 => {
                    let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(DEFAULT_BACKOFF).min(MAX_BACKOFF);
                    crate::pwarn!("lyrics: LRCLIB rate limit, backing off {} s", wait.as_secs());
                    self.blocked_until = Some(Instant::now() + wait);
                }
                Ok(r) if (502..=504).contains(&r.status) && attempt == 0 => {
                    crate::pwarn!("lyrics: LRCLIB HTTP {}, retrying once", r.status);
                    let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(MIN_GAP).min(MAX_INLINE_WAIT);
                    self.blocked_until = Some(Instant::now() + wait);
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

    fn pace(&self, job: &Job) -> Result<(), Halt> {
        let mut until = self.last_lrclib_request.map(|t| t + MIN_GAP);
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
        let retry_at = (status >= 500).then(|| Instant::now() + retry_delay(job.attempt));
        Halt::Failed {
            msg: format!("LRCLIB error {status}"),
            retry_at,
        }
    }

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

fn is_word_complete(r: &LrclibRecord) -> bool {
    r.instrumental || (r.has_full_synced() && r.is_word_synced())
}

fn entry_to_result(entry: &CacheEntry, playing_s: u32) -> LyricsResult {
    if entry.record.as_ref().is_some_and(|r| r.instrumental) && entry.alternatives.is_empty() {
        return LyricsResult::Instrumental;
    }
    let all = build_all_entry_sources(entry, playing_s);
    match all.first().cloned() {
        Some((source, lyrics)) => LyricsResult::Found {
            lyrics,
            source,
            alternatives: all,
        },
        None => LyricsResult::NotFound,
    }
}

/// Phỏng đoán xem phiên trình duyệt có dấu hiệu là MV/video YouTube hay không
/// (tránh chạy tìm kiếm YouTube cho bản thu studio từ Spotify Web / Apple Music).
fn looks_like_youtube_media(is_video: bool, raw_title: &str, raw_artist: &str) -> bool {
    if is_video {
        return true;
    }
    let t = raw_title.to_lowercase();
    let a = raw_artist.to_lowercase();
    for marker in [
        "official",
        "m/v",
        " mv",
        "(mv)",
        "[mv]",
        "music video",
        "lyric video",
        "|",
        " - ",
        " \u{2013} ",
        " \u{2014} ",
    ] {
        if t.contains(marker) {
            return true;
        }
    }
    a.contains("vevo") || a.contains(" - topic")
}

/// Tìm `"videoId":"<11chars>"` đầu tiên từ HTML kết quả tìm kiếm YouTube có
/// tiêu đề liền kề khớp tiêu đề gốc (>= 50% từ) hoặc chứa đủ từ của tên bài sạch.
fn extract_first_matching_yt_id(html: &str, raw_title: &str, clean_title: &str) -> Option<String> {
    let want_raw = lrclib::fold(raw_title);
    let want_clean = lrclib::fold(clean_title);
    let clean_tokens: Vec<&str> = want_clean.split_whitespace().collect();
    let marker = "\"videoRenderer\":{\"videoId\":\"";
    let mut rest = html;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let id = after.get(..11)?;
        if sponsorblock::is_valid_video_id(id) {
            let window = after.get(..600.min(after.len())).unwrap_or(after);
            if let Some(tp) = window.find("\"text\":\"") {
                let tstart = &window[tp + 8..];
                if let Some(tend) = tstart.find('"') {
                    let cand = lrclib::fold(&tstart[..tend]);
                    let raw_ok = lrclib::title_token_overlap(&want_raw, &cand) >= 0.5;
                    let clean_ok = !clean_tokens.is_empty() && clean_tokens.iter().all(|tok| cand.split_whitespace().any(|c| c == *tok));
                    if raw_ok || clean_ok {
                        return Some(id.to_string());
                    }
                }
            }
        }
        rest = &after[11..];
    }
    None
}

// ------------------------------------------------------------------ bộ nhớ đệm

fn touch_mtime(path: &Path) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

fn read_cache(path: &Path) -> Option<CacheEntry> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            crate::pwarn!("lyrics cache: cannot read {}: {e}", path.display());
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

fn client_left(idle: Option<Duration>) -> Option<Duration> {
    CLIENT_IDLE.checked_sub(idle?).filter(|d| !d.is_zero())
}

fn write_cache(path: &Path, entry: &CacheEntry) {
    if let Err(e) = notchneik_core::store::write_json_atomic(path, entry) {
        crate::pwarn!("lyrics cache: cannot write {}: {e}", path.display());
    }
}

/// Dọn dẹp tệp `.tmp` sót lại và cắt bớt theo tổng dung lượng **5 MB LRU**.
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
                let meta = entry.metadata().ok();
                let modified = meta.as_ref().and_then(|m| m.modified().ok());
                let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                files.push((modified, size, path));
            }
            _ => {}
        }
    }
    let victims = prune_victims_by_bytes(files, CACHE_MAX_BYTES);
    if !victims.is_empty() {
        crate::pinfo!("lyrics cache: pruning {} old entries (5 MB LRU)", victims.len());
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
        assert_eq!(client_left(None), None);
    }

    #[test]
    fn extracts_matching_video_id_from_yt_html() {
        let html = r#"{"videoRenderer":{"videoId":"abc_DEF-123","title":{"runs":[{"text":"Paper Boats Official MV"}]}}}"#;
        assert_eq!(
            extract_first_matching_yt_id(html, "Paper Boats", "Paper Boats"),
            Some("abc_DEF-123".into())
        );
        assert_eq!(extract_first_matching_yt_id(html, "Unrelated Song", "Unrelated Song"), None);
        let mv_html =
            r#"{"videoRenderer":{"videoId":"xyz_123-ABC","title":{"runs":[{"text":"SON TUNG M-TP | SUPERCAR | OFFICIAL MUSIC VIDEO"}]}}}"#;
        assert_eq!(
            extract_first_matching_yt_id(mv_html, "SON TUNG M-TP | SUPERCAR | OFFICIAL MUSIC VIDEO", "SUPERCAR"),
            Some("xyz_123-ABC".into())
        );
        assert!(!looks_like_youtube_media(false, "SUPERCAR", "Sơn Tùng M-TP"));
        assert!(looks_like_youtube_media(true, "SUPERCAR", "Sơn Tùng M-TP"));
        assert!(looks_like_youtube_media(
            false,
            "SON TUNG M-TP | SUPERCAR | OFFICIAL MUSIC VIDEO",
            "Sơn Tùng M-TP Official"
        ));
    }

    #[test]
    fn user_agent_names_the_product_in_ascii() {
        assert!(USER_AGENT.starts_with(concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " ")));
        assert!(USER_AGENT.is_ascii());
    }
}
