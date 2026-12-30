//! Dịch vụ Music Hub nền (v3):
//! - Máy chủ loopback đa luồng `127.0.0.1:0` có khóa bí mật phục vụ giao diện HTML/JS và ảnh bìa nhúng của tệp nhạc trên máy.
//! - Tải song song nhiều luồng (`download_parallel_m4a`, ~0.4–0.5s cho toàn bài hát) qua hồ sơ `VISIONOS` + `visitorData` vào bộ nhớ đệm đĩa nguyên tử, dự phòng tự động bằng `yt-dlp.exe`.
//! - Trình phát âm thanh nội bộ thuần Rust `WasapiPlayer` (`symphonia` + Windows `WASAPI`) giải mã trực tiếp DASH `ftypdash` M4A/AAC, MP3, FLAC, WAV, OGG và đồng bộ 2 chiều với thanh Notch tới từng mili-giây.

use crate::commands::MediaCmd;
use crate::events::{AppEvent, EventSink, LyricsResult};
use crate::musichub_window::sp_auth::{self, SpAuthSession};
use crate::musichub_window::yt_auth::{self, YtAuthSession};
use crate::paths;
use crate::services::http::{self, Client};
use crate::services::wasapi_player::{PlayerEvent, WasapiPlayer};
use crate::state::MediaSession;
use notchneik_core::lrc::Lyrics;
use notchneik_core::musichub::{
    annotate_recommendations, extract_local_cover, extract_sc_client_id, extract_zing_bundle_url, extract_zing_client_config,
    extract_zing_playlist_id, normalize_apple_music_url, normalize_nct_playlist_url, normalize_soundcloud_playlist_url,
    parse_apple_music_html, parse_nct_playlist_html, parse_sc_m3u8_segments, parse_sc_playlist_tracks, parse_sc_search_collections,
    parse_sc_search_tracks, parse_zing_chart_songs, parse_zing_playlist_songs, parse_zing_search_collections, parse_zing_search_songs,
    parse_zing_stream_url, scan_local_folders, CollectionKind, HubCollection, HubTrack, MusicHubLibrary, RecommendedTrack, RepeatMode,
    TrackSource, UserPlaylist, ZingClientConfig,
};
use notchneik_core::spotify::{
    extract_spotify_ref, parse_deezer_catalog_as_spotify_bridge, parse_deezer_collection_tracks, parse_deezer_collections,
    parse_spotify_album_tracks, parse_spotify_api_tracks, parse_spotify_artist_top_tracks, parse_spotify_embed_html, parse_spotify_me,
    parse_spotify_user_playlists, parse_spotify_v1_collections, parse_spotify_v1_search, pick_best_bridge_match, score_bridge_candidate,
    SpAccountInfo, SpotifyEmbedResult, SpotifyEntityKind, SpotifyRef, BRIDGE_HIGH_CONFIDENCE_SCORE,
};
use notchneik_core::store::{load_json, save_json_atomic};
use notchneik_core::timeline::Timeline;
use notchneik_core::urlenc;
use notchneik_core::ytmusic::{
    build_account_menu_body, build_browse_body, build_general_search_body, build_next_body, build_sapisidhash, build_search_body,
    extract_playlist_browse_id, extract_visitor_data, parse_account_info, parse_browse_result, parse_library_playlists, parse_next_tracks,
    parse_player_audio_stream, parse_search_collections, parse_search_songs, PlayerProfile, YtAccountInfo, YtSearchFilter, WEB_REMIX_UA,
    YTM_ACCOUNT_MENU_URL, YTM_BROWSE_URL, YTM_NEXT_URL, YTM_ORIGIN, YTM_SEARCH_URL, YTM_SW_DATA_URL, YT_PLAYER_URL,
};
use notchneik_core::{i18n, t, tf};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use symphonia::core::io::MediaSource;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const VISITOR_TTL: Duration = Duration::from_secs(25 * 60);
const YTDLP_RELEASE_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const HUB_APP_ID: &str = "NotchNeik.MusicHub";
const HUB_APP_NAME: &str = "Music Hub";

static VISITOR_CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();

/// Lệnh từ giao diện WebView2 gửi xuống dịch vụ thông qua `postMessage`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubUiCmd {
    Ready,
    Search {
        query: String,
        #[serde(default)]
        filter: String,
    },
    LoadMood {
        mood_id: String,
        query: String,
    },
    Browse {
        browse_id: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        thumbnail_url: String,
    },
    PlayTrack {
        track: HubTrack,
        #[serde(default)]
        context_queue: Option<Vec<HubTrack>>,
    },
    TogglePlay,
    Next,
    Prev,
    Seek {
        position_s: f64,
    },
    SetVolume {
        volume: f32,
    },
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    ToggleAutoplay,
    SetDarkMode {
        dark: bool,
    },
    SetTetTheme {
        enabled: bool,
    },
    Enqueue {
        track: HubTrack,
        #[serde(default)]
        play_next: bool,
    },
    PlayQueueIndex {
        index: usize,
    },
    RemoveQueueIndex {
        index: usize,
    },
    PlayPastIndex {
        index: usize,
    },
    RemovePastIndex {
        index: usize,
    },
    ReorderQueue {
        from: usize,
        to: usize,
    },
    ClearQueue,
    RefreshRecommendations,
    ToggleLike {
        track: HubTrack,
    },
    CreatePlaylist {
        name: String,
    },
    RenamePlaylist {
        playlist_id: String,
        name: String,
    },
    DeletePlaylist {
        playlist_id: String,
    },
    AddToPlaylist {
        playlist_id: String,
        track: HubTrack,
    },
    RemoveFromPlaylist {
        playlist_id: String,
        track_id: String,
    },
    RemoveRecent {
        track_id: String,
    },
    ImportPlaylistUrl {
        url: String,
    },
    RefreshPlaylist {
        playlist_id: String,
    },
    EnrichSpotifyArts {
        track_ids: Vec<String>,
    },
    RefreshYtLibrary,
    RefreshSpLibrary,
    AddLocalFolder,
    RemoveLocalFolder {
        folder: String,
    },
    RescanLocal,
    OpenExternal {
        track: HubTrack,
    },
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LyricWordDto {
    pub time_s: f64,
    pub duration_s: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LyricLineDto {
    pub time_s: f64,
    pub text: String,
    pub translation: Option<String>,
    pub words: Vec<LyricWordDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HubLyricsDto {
    pub track_key: String,
    /// `"idle"` | `"loading"` | `"found"` | `"instrumental"` | `"not_found"`
    pub status: &'static str,
    pub synced: bool,
    pub source: String,
    pub lines: Vec<LyricLineDto>,
}

impl Default for HubLyricsDto {
    fn default() -> Self {
        Self {
            track_key: String::new(),
            status: "idle",
            synced: false,
            source: String::new(),
            lines: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct MostPlayedDto {
    pub track: HubTrack,
    pub play_count: u32,
}

#[derive(Clone, Debug, Serialize)]
struct SpotifyChartDto {
    id: String,
    title: String,
    tracks: Vec<HubTrack>,
}

#[derive(Clone, Debug, Serialize)]
struct HubSnapshot<'a> {
    lang: &'static str,
    dark_mode: bool,
    tet_theme: bool,
    current: Option<HubTrack>,
    playing: bool,
    loading: bool,
    position_s: f64,
    duration_s: f64,
    volume: f32,
    muted: bool,
    shuffle: bool,
    repeat: RepeatMode,
    autoplay: bool,
    past_queue: Vec<HubTrack>,
    queue: Vec<HubTrack>,
    recommendations: Vec<RecommendedTrack>,
    recommendations_loading: bool,
    recent: Vec<HubTrack>,
    has_real_history: bool,
    most_played: Vec<MostPlayedDto>,
    active_mood: &'a str,
    mood_loading: bool,
    home_discovery: Vec<HubTrack>,
    zing_chart: Vec<HubTrack>,
    spotify_charts: &'a [SpotifyChartDto],
    liked: Vec<HubTrack>,
    playlists: Vec<UserPlaylist>,
    local_folders: &'a [String],
    local_tracks: Vec<HubTrack>,
    local_scanning: bool,
    yt_account: Option<&'a YtAccountInfo>,
    yt_playlists: &'a [HubCollection],
    yt_loading: bool,
    sp_account: Option<&'a SpAccountInfo>,
    sp_playlists: &'a [HubCollection],
    sp_loading: bool,
    lyrics: &'a HubLyricsDto,
    lyrics_offset_s: f64,
    toast: Option<&'a str>,
    toast_seq: u64,
}

enum ResolvedAudio {
    File(PathBuf),
    Stream {
        source: Box<dyn MediaSource>,
        duration_s: f64,
        ext: &'static str,
    },
}

enum WorkerMsg {
    Ui(HubUiCmd),
    NotchMedia(MediaCmd),
    SystemVolume {
        level: f32,
        muted: bool,
    },
    SetLyricsOffset(f64),
    WindowOpen(bool),
    SetYtAuth(Option<YtAuthSession>),
    YtLibraryLoaded {
        gen: u64,
        account: Option<YtAccountInfo>,
        playlists: Vec<HubCollection>,
    },
    SetSpAuth(Option<SpAuthSession>),
    SpLibraryLoaded {
        gen: u64,
        account: Option<SpAccountInfo>,
        playlists: Vec<HubCollection>,
        expired: bool,
    },
    PlaylistImported {
        target_playlist_id: Option<String>,
        source_url: String,
        title: String,
        tracks: Vec<HubTrack>,
    },
    LyricsUpdated {
        track_key: String,
        result: LyricsResult,
    },
    ExternalMedia(Option<MediaSession>),
    ExternalTimeline {
        track_key: String,
        timeline: Timeline,
    },
    ExternalArt {
        track_key: String,
        art: Option<crate::gfx::Image>,
    },
    LocalFolderPicked(String),
    LocalScanDone(Vec<HubTrack>),
    DiscoveryDone {
        mood_id: String,
        tracks: Vec<HubTrack>,
    },
    ZingChartDone(Vec<HubTrack>),
    SpotifyChartsDone(Vec<SpotifyChartDto>),
    SpotifyTrackArts(Vec<(String, String)>),
    SearchDone {
        gen: u64,
        query: String,
        filter: String,
        songs: Vec<HubTrack>,
        collections: Vec<HubCollection>,
    },
    BrowseDone {
        gen: u64,
        browse_id: String,
        title: String,
        subtitle: String,
        thumbnail_url: String,
        tracks: Vec<HubTrack>,
    },
    RecommendationsDone {
        gen: u64,
        candidates: Vec<HubTrack>,
    },
    StreamResolved {
        gen: u64,
        track: HubTrack,
        result: Result<ResolvedAudio, String>,
    },
    ArtDecoded {
        track_key: String,
        art: Option<crate::gfx::Image>,
    },
    PlayerOpened {
        duration_s: f64,
    },
    PlayerEnded,
    PlayerFailed(String),
    Shutdown,
}

/// Tay cầm dịch vụ Music Hub sống trong `App` suốt vòng đời ứng dụng.
pub struct MusicHubService {
    tx: Sender<WorkerMsg>,
    app_url: String,
    window_open: Arc<AtomicBool>,
    server_stop: Arc<AtomicBool>,
}

impl MusicHubService {
    pub fn start(sink: EventSink, default_dark: bool) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let token = generate_secret_token(port);
        let base_url = format!("http://127.0.0.1:{port}");
        let app_url = format!("{base_url}/?t={token}");

        let local_art_map: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let ext_art_png: Arc<Mutex<(&'static str, Vec<u8>)>> = Arc::new(Mutex::new(("image/png", Vec::new())));
        let server_stop = Arc::new(AtomicBool::new(false));
        let window_open = Arc::new(AtomicBool::new(false));

        let stop_bg = Arc::clone(&server_stop);
        let art_bg = Arc::clone(&local_art_map);
        let ext_art_bg = Arc::clone(&ext_art_png);
        let tok_bg = token.clone();
        std::thread::Builder::new().name("notchneik-musichub-http".into()).spawn(move || {
            run_loopback_server(listener, stop_bg, art_bg, ext_art_bg, tok_bg);
        })?;

        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let tx_worker = tx.clone();
        let win_open_worker = Arc::clone(&window_open);
        let art_worker = Arc::clone(&local_art_map);
        let ext_art_worker = Arc::clone(&ext_art_png);
        std::thread::Builder::new().name("notchneik-musichub".into()).spawn(move || {
            let _mta = http::MtaGuard::new();
            let mut worker = HubWorker::new(
                sink,
                tx_worker,
                win_open_worker,
                art_worker,
                ext_art_worker,
                base_url,
                token,
                default_dark,
            );
            worker.run(rx);
        })?;

        crate::pinfo!("musichub: service started on loopback port {port}");
        Ok(Self {
            tx,
            app_url,
            window_open,
            server_stop,
        })
    }

    /// Địa chỉ loopback nội bộ để WebView2 điều hướng tới.
    pub fn app_url(&self) -> &str {
        &self.app_url
    }

    pub fn set_window_open(&self, open: bool) {
        self.window_open.store(open, Ordering::Relaxed);
        let _ = self.tx.send(WorkerMsg::WindowOpen(open));
    }

    pub fn send_ui_json(&self, raw_json: &str) {
        match serde_json::from_str::<HubUiCmd>(raw_json) {
            Ok(cmd) => {
                let _ = self.tx.send(WorkerMsg::Ui(cmd));
            }
            Err(e) => {
                crate::pdebug!("musichub: ignored malformed UI command ({e})");
            }
        }
    }

    pub fn media_cmd(&self, cmd: MediaCmd) {
        let _ = self.tx.send(WorkerMsg::NotchMedia(cmd));
    }

    pub fn on_system_volume(&self, level: f32, muted: bool) {
        let _ = self.tx.send(WorkerMsg::SystemVolume { level, muted });
    }

    pub fn set_lyrics_offset(&self, offset_s: f64) {
        let _ = self.tx.send(WorkerMsg::SetLyricsOffset(offset_s));
    }

    pub fn on_lyrics(&self, track_key: String, result: LyricsResult) {
        let _ = self.tx.send(WorkerMsg::LyricsUpdated { track_key, result });
    }

    pub fn set_yt_auth(&self, session: Option<YtAuthSession>) {
        let _ = self.tx.send(WorkerMsg::SetYtAuth(session));
    }

    pub fn set_sp_auth(&self, session: Option<SpAuthSession>) {
        let _ = self.tx.send(WorkerMsg::SetSpAuth(session));
    }

    pub fn on_external_media(&self, session: Option<MediaSession>) {
        let _ = self.tx.send(WorkerMsg::ExternalMedia(session));
    }

    pub fn on_external_timeline(&self, track_key: String, timeline: Timeline) {
        let _ = self.tx.send(WorkerMsg::ExternalTimeline { track_key, timeline });
    }

    pub fn on_external_art(&self, track_key: String, art: Option<crate::gfx::Image>) {
        let _ = self.tx.send(WorkerMsg::ExternalArt { track_key, art });
    }
}

impl Drop for MusicHubService {
    fn drop(&mut self) {
        self.server_stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(WorkerMsg::Shutdown);
    }
}

// ------------------------------------------------------------ Máy chủ Loopback Đa luồng & Range Proxy

fn generate_secret_token(port: u16) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let pid = std::process::id() as u128;
    let addr = (&nanos as *const u128 as usize) as u128;
    let mix = nanos ^ (pid << 48) ^ (addr << 16) ^ (port as u128);
    format!("{mix:032x}")
}

fn run_loopback_server(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    art_map: Arc<Mutex<HashMap<String, String>>>,
    ext_art: Arc<Mutex<(&'static str, Vec<u8>)>>,
    token: String,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, addr)) => {
                if !addr.ip().is_loopback() {
                    continue;
                }
                let art_map = Arc::clone(&art_map);
                let ext_art = Arc::clone(&ext_art);
                let token = token.clone();
                let _ = std::thread::Builder::new().name("notchneik-hub-conn".into()).spawn(move || {
                    let _ = handle_loopback_conn(stream, &art_map, &ext_art, &token);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(80));
            }
        }
    }
}

fn handle_loopback_conn(
    mut stream: TcpStream,
    art_map: &Arc<Mutex<HashMap<String, String>>>,
    ext_art: &Arc<Mutex<(&'static str, Vec<u8>)>>,
    expected_token: &str,
) -> std::io::Result<()> {
    // Trên Windows, socket được `accept()` từ TcpListener ở chế độ non-blocking sẽ kế thừa
    // cờ non-blocking; phải tắt đi để `read_line` và `write_all` (nhất là ảnh nền 40–610 KB)
    // không bị lỗi `WSAEWOULDBLOCK` làm đứt kết nối giữa chừng.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first_line = String::new();
    if reader.read_line(&mut first_line)? == 0 {
        return Ok(());
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }

    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");
    let is_head = method.eq_ignore_ascii_case("HEAD");
    if !method.eq_ignore_ascii_case("GET") && !is_head {
        return write_http(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            b"Method Not Allowed",
            false,
            is_head,
        );
    }

    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let token_ok = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .any(|(k, v)| k == "t" && v == expected_token);
    if !token_ok {
        return write_http(&mut stream, "403 Forbidden", "text/plain", b"Forbidden", false, is_head);
    }

    if path == "/" || path == "/index.html" {
        let html = crate::musichub_window::HUB_HTML.as_bytes();
        return write_http(&mut stream, "200 OK", "text/html; charset=utf-8", html, false, is_head);
    }

    if path == "/bg/dark.jpg" {
        return write_http(
            &mut stream,
            "200 OK",
            "image/jpeg",
            crate::musichub_window::BG_DARK_JPG,
            true,
            is_head,
        );
    }

    if path == "/bg/light.jpg" {
        return write_http(
            &mut stream,
            "200 OK",
            "image/jpeg",
            crate::musichub_window::BG_LIGHT_JPG,
            true,
            is_head,
        );
    }

    if path == "/bg/tet_dark.jpg" {
        return write_http(
            &mut stream,
            "200 OK",
            "image/jpeg",
            crate::musichub_window::BG_TET_DARK_JPG,
            true,
            is_head,
        );
    }

    if path == "/bg/tet_light.jpg" {
        return write_http(
            &mut stream,
            "200 OK",
            "image/jpeg",
            crate::musichub_window::BG_TET_LIGHT_JPG,
            true,
            is_head,
        );
    }

    if path == "/ext-art" {
        let (mime, bytes) = ext_art.lock().ok().map(|g| (g.0, g.1.clone())).unwrap_or(("image/png", Vec::new()));
        if !bytes.is_empty() {
            return write_http(&mut stream, "200 OK", mime, &bytes, false, is_head);
        }
        return write_http(&mut stream, "404 Not Found", "text/plain", b"No Art", false, is_head);
    }

    if let Some(encoded_id) = path.strip_prefix("/art/") {
        let track_id = percent_decode(encoded_id);
        let file_path = art_map.lock().ok().and_then(|m| m.get(&track_id).cloned());
        if let Some(fp) = file_path {
            if let Some((mime, bytes)) = extract_local_cover(&fp) {
                return write_http(&mut stream, "200 OK", mime, &bytes, true, is_head);
            }
        }
        return write_http(&mut stream, "404 Not Found", "text/plain", b"No Cover", false, is_head);
    }

    write_http(&mut stream, "404 Not Found", "text/plain", b"Not Found", false, is_head)
}

fn write_http(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    cacheable: bool,
    is_head: bool,
) -> std::io::Result<()> {
    let cache = if cacheable { "public, max-age=86400" } else { "no-store" };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !is_head {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ------------------------------------------------------------ Luồng điều khiển Music Hub & WasapiPlayer

struct HubWorker {
    sink: EventSink,
    tx: Sender<WorkerMsg>,
    window_open: Arc<AtomicBool>,
    local_art_map: Arc<Mutex<HashMap<String, String>>>,
    ext_art_png: Arc<Mutex<(&'static str, Vec<u8>)>>,
    ext_session: Option<MediaSession>,
    ext_active: bool,
    ext_art_gen: u64,
    ext_has_art: bool,
    base_url: String,
    token: String,

    player: Option<WasapiPlayer>,
    player_ready: bool,
    retried_ytdlp: bool,
    lib: MusicHubLibrary,
    lib_writable: bool,
    lib_dirty: bool,
    last_save: Instant,

    sys_volume: f32,
    sys_muted: bool,
    lyrics_offset_s: f64,

    current: Option<HubTrack>,
    playing: bool,
    loading: bool,
    position_s: f64,
    duration_s: f64,
    sampled_at: f64,
    last_notch_sync: Instant,

    past_stack: Vec<HubTrack>,
    queue: Vec<HubTrack>,
    recommendations: Vec<RecommendedTrack>,
    recommendations_loading: bool,
    active_mood: String,
    mood_loading: bool,
    home_discovery: Vec<HubTrack>,
    discovery_fetched: bool,
    zing_chart: Vec<HubTrack>,
    zing_chart_fetched: bool,
    spotify_charts: Vec<SpotifyChartDto>,
    spotify_charts_fetched: bool,
    local_scanning: bool,
    yt_auth: Option<YtAuthSession>,
    yt_account: Option<YtAccountInfo>,
    yt_playlists: Vec<HubCollection>,
    yt_loading: bool,
    yt_gen: u64,
    sp_auth: Option<SpAuthSession>,
    sp_account: Option<SpAccountInfo>,
    sp_playlists: Vec<HubCollection>,
    sp_loading: bool,
    sp_gen: u64,
    lyrics: HubLyricsDto,
    toast: Option<(String, Instant)>,
    toast_seq: u64,
    consecutive_skip_fails: u8,

    rng_seed: u64,
    play_gen: u64,
    search_gen: u64,
    browse_gen: u64,
    reco_gen: u64,
}

impl HubWorker {
    #[allow(clippy::too_many_arguments)]
    fn new(
        sink: EventSink,
        tx: Sender<WorkerMsg>,
        window_open: Arc<AtomicBool>,
        local_art_map: Arc<Mutex<HashMap<String, String>>>,
        ext_art_png: Arc<Mutex<(&'static str, Vec<u8>)>>,
        base_url: String,
        token: String,
        default_dark: bool,
    ) -> Self {
        let (mut lib, outcome): (MusicHubLibrary, _) = load_json(&paths::musichub_path());
        let lib_writable = outcome.writable() && lib.version <= notchneik_core::musichub::LIBRARY_VERSION;
        if outcome == notchneik_core::store::LoadOutcome::Missing {
            lib.dark_mode = Some(default_dark);
            if let Some(music_dir) = default_windows_music_dir() {
                lib.local_folders.push(music_dir);
            }
        }
        lib.sanitize();

        let player = init_wasapi_player(&tx);
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);

        let w = Self {
            sink,
            tx,
            window_open,
            local_art_map,
            ext_art_png,
            ext_session: None,
            ext_active: false,
            ext_art_gen: 0,
            ext_has_art: false,
            base_url,
            token,
            player,
            player_ready: false,
            retried_ytdlp: false,
            sys_volume: lib.volume,
            sys_muted: false,
            lyrics_offset_s: 0.0,
            lib,
            lib_writable,
            lib_dirty: false,
            last_save: Instant::now(),
            current: None,
            playing: false,
            loading: false,
            position_s: 0.0,
            duration_s: 0.0,
            sampled_at: crate::clock::mono(),
            last_notch_sync: Instant::now(),
            past_stack: Vec::new(),
            queue: Vec::new(),
            recommendations: Vec::new(),
            recommendations_loading: false,
            active_mood: "vpop".to_string(),
            mood_loading: false,
            home_discovery: Vec::new(),
            discovery_fetched: false,
            zing_chart: Vec::new(),
            zing_chart_fetched: false,
            spotify_charts: Vec::new(),
            spotify_charts_fetched: false,
            local_scanning: false,
            yt_auth: yt_auth::load_session(),
            yt_account: None,
            yt_playlists: Vec::new(),
            yt_loading: false,
            yt_gen: 0,
            sp_auth: sp_auth::load_session(),
            sp_account: None,
            sp_playlists: Vec::new(),
            sp_loading: false,
            sp_gen: 0,
            lyrics: HubLyricsDto::default(),
            toast: None,
            toast_seq: 0,
            consecutive_skip_fails: 0,
            rng_seed: seed,
            play_gen: 0,
            search_gen: 0,
            browse_gen: 0,
            reco_gen: 0,
        };
        w.rebuild_local_art_map();
        w
    }

    fn run(&mut self, rx: Receiver<WorkerMsg>) {
        loop {
            let ext_playing = self.ext_active && self.ext_session.as_ref().is_some_and(|s| s.is_playing());
            let timeout = if self.playing || self.loading || ext_playing {
                Duration::from_millis(250)
            } else if self.lib_dirty || self.toast.is_some() {
                Duration::from_millis(450)
            } else {
                Duration::from_secs(30)
            };

            match rx.recv_timeout(timeout) {
                Ok(WorkerMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                    self.flush_library_now();
                    if let Some(p) = self.player.take() {
                        p.pause();
                    }
                    break;
                }
                Ok(msg) => self.handle_msg(msg),
                Err(RecvTimeoutError::Timeout) => {}
            }

            self.periodic_tick();
        }
    }

    fn periodic_tick(&mut self) {
        if let Some((_, exp)) = &self.toast {
            if Instant::now() >= *exp {
                self.toast = None;
                self.push_event_json(json!({ "event": "toast_clear" }));
            }
        }
        if self.lib_dirty && self.last_save.elapsed() >= Duration::from_millis(1200) {
            self.flush_library_now();
        }
        if self.playing && self.player_ready {
            self.sample_player_timeline();
            if self.last_notch_sync.elapsed() >= Duration::from_secs(2) {
                self.publish_notch_timeline();
            }
            self.push_tick();
        } else if self.ext_active {
            if let Some(ext) = &self.ext_session {
                if ext.is_playing() {
                    let now = crate::clock::mono();
                    let pos = ext.timeline.position_at(now);
                    self.push_event_json(json!({
                        "event": "tick",
                        "position_s": pos,
                        "duration_s": ext.timeline.duration_s,
                        "playing": true,
                        "loading": false,
                    }));
                }
            }
        }
    }

    fn push_tick(&self) {
        if self.window_open.load(Ordering::Relaxed) {
            self.push_event_json(json!({
                "event": "tick",
                "position_s": self.position_s,
                "duration_s": self.duration_s,
                "playing": self.playing,
                "loading": self.loading,
            }));
        }
    }

    fn push_event_json(&self, val: serde_json::Value) {
        if self.window_open.load(Ordering::Relaxed) {
            self.sink.send(AppEvent::HubWebPush(val.to_string()));
        }
    }

    fn handle_msg(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Shutdown => {}
            WorkerMsg::WindowOpen(open) => {
                if open {
                    let dark = self.lib.dark_mode.unwrap_or(true);
                    self.sink.send(AppEvent::HubThemeChanged(dark));
                    if !self.discovery_fetched {
                        self.discovery_fetched = true;
                        self.spawn_home_discovery("vpop".into(), String::new());
                    }
                    if !self.zing_chart_fetched {
                        self.zing_chart_fetched = true;
                        self.spawn_zing_chart();
                    }
                    if !self.spotify_charts_fetched {
                        self.spotify_charts_fetched = true;
                        self.spawn_spotify_charts();
                    }
                    if self.lib.local_tracks.is_empty() && !self.lib.local_folders.is_empty() && !self.local_scanning {
                        self.spawn_local_scan();
                    }
                    if self.yt_auth.is_some() && self.yt_account.is_none() && !self.yt_loading {
                        self.spawn_yt_library_fetch();
                    }
                    if self.sp_auth.is_some() && self.sp_account.is_none() && !self.sp_loading {
                        self.spawn_sp_library_fetch();
                    }
                    if self.player_ready {
                        self.sample_player_timeline();
                    }
                    self.push_full_state();
                }
            }
            WorkerMsg::SetYtAuth(session) => {
                self.yt_auth = session;
                self.yt_account = None;
                self.yt_playlists.clear();
                if self.yt_auth.is_some() {
                    self.show_toast(t!("Signed in to YouTube Music", "Đã đăng nhập YouTube Music"));
                    self.spawn_yt_library_fetch();
                } else {
                    self.yt_loading = false;
                    self.show_toast(t!("Signed out of YouTube Music", "Đã đăng xuất YouTube Music"));
                    self.push_full_state();
                }
            }
            WorkerMsg::YtLibraryLoaded { gen, account, playlists } => {
                if gen == self.yt_gen {
                    self.yt_loading = false;
                    if account.is_none() && playlists.is_empty() && self.yt_auth.is_some() {
                        // Phiên cookie đã hết hạn — tự động xóa để người dùng đăng nhập lại.
                        self.yt_auth = None;
                        yt_auth::clear_session();
                        self.show_toast(t!(
                            "YouTube Music session expired, please sign in again",
                            "Phiên YouTube Music đã hết hạn, vui lòng đăng nhập lại"
                        ));
                    } else {
                        self.yt_account = account;
                        self.yt_playlists = playlists;
                    }
                    self.push_full_state();
                }
            }
            WorkerMsg::SetSpAuth(session) => {
                self.sp_auth = session;
                self.sp_account = None;
                self.sp_playlists.clear();
                if self.sp_auth.is_some() {
                    self.show_toast(t!("Signed in to Spotify", "Đã đăng nhập Spotify"));
                    self.spawn_sp_library_fetch();
                } else {
                    self.sp_loading = false;
                    self.show_toast(t!("Signed out of Spotify", "Đã đăng xuất Spotify"));
                    self.push_full_state();
                }
            }
            WorkerMsg::SpLibraryLoaded {
                gen,
                account,
                playlists,
                expired,
            } => {
                if gen == self.sp_gen {
                    self.sp_loading = false;
                    if expired && self.sp_auth.is_some() {
                        // Token Spotify hết hạn sau ~1 giờ; chỉ xóa tệp token (giữ cookie WebView2 để đăng nhập lại trong 1 giây).
                        self.sp_auth = None;
                        sp_auth::clear_token_only();
                        self.show_toast(t!(
                            "Spotify session expired, click Sign in Spotify to refresh",
                            "Phiên Spotify đã hết hạn, bấm Đăng nhập Spotify để làm mới nhanh"
                        ));
                    } else {
                        self.sp_account = account;
                        self.sp_playlists = playlists;
                    }
                    self.push_full_state();
                }
            }
            WorkerMsg::PlaylistImported {
                target_playlist_id,
                source_url,
                title,
                mut tracks,
            } => {
                if tracks.is_empty() {
                    self.show_toast(t!(
                        "Could not load tracks from this playlist link",
                        "Không tải được bài hát từ link playlist này"
                    ));
                    self.push_full_state();
                } else {
                    for trk in &mut tracks {
                        self.decorate_track(trk);
                    }
                    let count = tracks.len();
                    let pl_name = if title.trim().is_empty() {
                        if source_url.contains("spotify.com") {
                            "Spotify Playlist".to_string()
                        } else if source_url.contains("music.apple.com") {
                            "Apple Music Playlist".to_string()
                        } else if source_url.contains("nhaccuatui.com") {
                            "NhacCuaTui Playlist".to_string()
                        } else if source_url.contains("zingmp3.vn") {
                            "Zing MP3 Playlist".to_string()
                        } else if source_url.contains("soundcloud.com") {
                            "SoundCloud Playlist".to_string()
                        } else {
                            "YouTube Playlist".to_string()
                        }
                    } else {
                        title.trim().to_string()
                    };

                    // Chỉ tải ảnh bìa riêng trước cho 20 bài đầu của playlist Spotify;
                    // các bài còn lại sẽ tải lười khi cuộn tới hoặc khi bấm phát để tránh 429.
                    let sp_ids: Vec<String> = tracks
                        .iter()
                        .filter(|t| t.source == TrackSource::Spotify && !t.video_id.is_empty() && !t.video_id.starts_with("cat:"))
                        .take(20)
                        .map(|t| t.video_id.clone())
                        .collect();

                    let resolved_pl_id = if let Some(existing_id) = target_playlist_id {
                        if self.lib.replace_playlist_tracks(&existing_id, Some(&pl_name), tracks) {
                            if !source_url.is_empty() {
                                self.lib.set_playlist_source_url(&existing_id, &source_url);
                            }
                            self.mark_dirty();
                            self.show_toast(&tf!(
                                "Refreshed {} tracks in \"{}\"",
                                "Đã cập nhật {} bài trong \"{}\"",
                                count,
                                pl_name
                            ));
                            Some(existing_id)
                        } else {
                            None
                        }
                    } else {
                        let now = crate::clock::unix_now();
                        if let Some(pl) = self.lib.create_playlist(&pl_name, now) {
                            let pl_id = pl.id;
                            if !source_url.is_empty() {
                                self.lib.set_playlist_source_url(&pl_id, &source_url);
                            }
                            for trk in tracks {
                                self.lib.add_to_playlist(&pl_id, trk);
                            }
                            self.mark_dirty();
                            self.show_toast(&tf!("Imported {} tracks into \"{}\"", "Đã nhập {} bài vào \"{}\"", count, pl_name));
                            Some(pl_id)
                        } else {
                            None
                        }
                    };

                    self.push_full_state();
                    if let Some(pl_id) = resolved_pl_id {
                        self.push_event_json(json!({
                            "event": "playlist_imported",
                            "playlist_id": pl_id,
                        }));
                        if !sp_ids.is_empty() {
                            self.spawn_spotify_art_enrichment(sp_ids);
                        }
                    }
                }
            }
            WorkerMsg::SystemVolume { level, muted } => {
                let clamped = level.clamp(0.0, 1.0);
                if (self.sys_volume - clamped).abs() > 0.004 || self.sys_muted != muted {
                    self.sys_volume = clamped;
                    self.sys_muted = muted;
                    self.lib.volume = clamped;
                    self.push_event_json(json!({
                        "event": "volume",
                        "volume": self.sys_volume,
                        "muted": self.sys_muted,
                    }));
                }
            }
            WorkerMsg::SetLyricsOffset(offset_s) => {
                self.lyrics_offset_s = offset_s;
                self.push_event_json(json!({
                    "event": "lyrics_offset",
                    "lyrics_offset_s": self.lyrics_offset_s,
                }));
            }
            WorkerMsg::Ui(cmd) => self.handle_ui_cmd(cmd),
            WorkerMsg::NotchMedia(cmd) => match cmd {
                MediaCmd::PlayPause => self.toggle_play(),
                MediaCmd::Next => self.play_next_in_flow(false),
                MediaCmd::Prev => self.play_prev(),
                MediaCmd::Seek(s) => self.seek_to(s),
            },
            WorkerMsg::LyricsUpdated { track_key, result } => {
                let matches_cur = if self.ext_active {
                    self.ext_session.as_ref().is_some_and(|e| e.track_key == track_key)
                } else {
                    self.current
                        .as_ref()
                        .is_some_and(|c| MediaSession::make_track_key(&c.title, &c.artist, &c.album) == track_key)
                };
                if matches_cur {
                    self.lyrics = lyrics_result_to_dto(&track_key, &result);
                    self.push_event_json(json!({
                        "event": "lyrics",
                        "lyrics": self.lyrics,
                        "lyrics_offset_s": self.lyrics_offset_s,
                    }));
                }
            }
            WorkerMsg::ExternalMedia(sess) => {
                let prev_key = self.ext_session.as_ref().map(|s| s.track_key.clone());
                match sess {
                    Some(s) => {
                        let key_changed = prev_key.as_deref() != Some(s.track_key.as_str());
                        let raw_art = crate::services::media::latest_raw_art(&s.track_key)
                            .or_else(|| s.art.as_ref().and_then(encode_pbgra_png).map(|b| ("image/png", b)));
                        if let Some((mime, bytes)) = raw_art {
                            if let Ok(mut g) = self.ext_art_png.lock() {
                                *g = (mime, bytes);
                            }
                            self.ext_art_gen = self.ext_art_gen.wrapping_add(1);
                            self.ext_has_art = true;
                        } else if key_changed {
                            if let Ok(mut g) = self.ext_art_png.lock() {
                                g.1.clear();
                            }
                            self.ext_has_art = false;
                        }
                        if key_changed && !self.playing && !self.loading {
                            self.lyrics = HubLyricsDto {
                                track_key: s.track_key.clone(),
                                status: "loading",
                                synced: false,
                                source: String::new(),
                                lines: Vec::new(),
                            };
                        }
                        self.ext_session = Some(s);
                        if !self.playing && !self.loading {
                            self.ext_active = true;
                            self.push_full_state();
                        }
                    }
                    None => {
                        self.ext_session = None;
                        if self.ext_active {
                            self.ext_active = false;
                            self.ext_has_art = false;
                            if let Ok(mut g) = self.ext_art_png.lock() {
                                g.1.clear();
                            }
                            self.push_full_state();
                        }
                    }
                }
            }
            WorkerMsg::ExternalTimeline { track_key, timeline } => {
                let tick_info = if let Some(ext) = self.ext_session.as_mut().filter(|e| e.track_key == track_key) {
                    ext.timeline = timeline;
                    if timeline.playing && !self.playing && !self.loading {
                        self.ext_active = true;
                    }
                    if self.ext_active {
                        let now = crate::clock::mono();
                        Some((ext.timeline.position_at(now), ext.timeline.duration_s, ext.timeline.playing))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((pos, dur, playing)) = tick_info {
                    self.push_event_json(json!({
                        "event": "tick",
                        "position_s": pos,
                        "duration_s": dur,
                        "playing": playing,
                        "loading": false,
                    }));
                }
            }
            WorkerMsg::ExternalArt { track_key, art } => {
                if self.ext_session.as_ref().is_some_and(|e| e.track_key == track_key) {
                    let raw_art = crate::services::media::latest_raw_art(&track_key)
                        .or_else(|| art.as_ref().and_then(encode_pbgra_png).map(|b| ("image/png", b)));
                    if let Some((mime, bytes)) = raw_art {
                        if let Ok(mut g) = self.ext_art_png.lock() {
                            *g = (mime, bytes);
                        }
                        self.ext_art_gen = self.ext_art_gen.wrapping_add(1);
                        self.ext_has_art = true;
                        if self.ext_active {
                            self.push_full_state();
                        }
                    }
                }
            }
            WorkerMsg::LocalFolderPicked(folder) => {
                let trimmed = folder.trim().to_string();
                if !trimmed.is_empty() {
                    let exists = self.lib.local_folders.iter().any(|d| d.eq_ignore_ascii_case(&trimmed));
                    if !exists {
                        self.lib.local_folders.push(trimmed);
                        self.mark_dirty();
                    }
                    self.spawn_local_scan();
                }
            }
            WorkerMsg::LocalScanDone(tracks) => {
                self.local_scanning = false;
                self.lib.local_tracks = tracks;
                self.rebuild_local_art_map();
                self.mark_dirty();
                self.push_full_state();
            }
            WorkerMsg::ZingChartDone(tracks) => {
                if tracks.is_empty() {
                    // Cho phép thử tải lại ở lần mở sau nếu lần đầu gặp lỗi mạng tạm thời.
                    self.zing_chart_fetched = false;
                } else {
                    self.zing_chart = tracks;
                    self.push_full_state();
                }
            }
            WorkerMsg::SpotifyChartsDone(charts) => {
                if charts.is_empty() {
                    // Cho phép thử tải lại ở lần mở sau nếu lần đầu bị lỗi mạng / giới hạn tạm thời.
                    self.spotify_charts_fetched = false;
                } else {
                    // Chỉ tải nhẹ nhàng ảnh riêng cho 10 bài đang hiển thị đầu tiên của mỗi playlist
                    // để tránh gửi quá nhiều request cùng lúc lên open.spotify.com.
                    let mut priority_ids = Vec::new();
                    for ch in &charts {
                        for trk in ch.tracks.iter().take(10) {
                            if trk.source == TrackSource::Spotify && !trk.video_id.is_empty() {
                                priority_ids.push(trk.video_id.clone());
                            }
                        }
                    }
                    self.spotify_charts = charts;
                    self.push_full_state();
                    if !priority_ids.is_empty() {
                        self.spawn_spotify_art_enrichment(priority_ids);
                    }
                }
            }
            WorkerMsg::SpotifyTrackArts(arts) => {
                if !arts.is_empty() {
                    let map: HashMap<String, String> = arts.into_iter().collect();
                    let mut changed = false;
                    let mut apply = |t: &mut HubTrack| {
                        if t.source == TrackSource::Spotify {
                            if let Some(url) = map.get(&t.video_id) {
                                if t.thumbnail_url != *url {
                                    t.thumbnail_url = url.clone();
                                    changed = true;
                                }
                            }
                        }
                    };
                    for ch in &mut self.spotify_charts {
                        for t in &mut ch.tracks {
                            apply(t);
                        }
                    }
                    for pl in &mut self.lib.playlists {
                        for t in &mut pl.tracks {
                            apply(t);
                        }
                    }
                    for t in &mut self.lib.liked {
                        apply(t);
                    }
                    for h in &mut self.lib.history {
                        apply(&mut h.track);
                    }
                    for t in &mut self.queue {
                        apply(t);
                    }
                    let mut cur_updated = None;
                    if let Some(cur) = self.current.as_mut() {
                        let before = cur.thumbnail_url.clone();
                        apply(cur);
                        if cur.thumbnail_url != before {
                            cur_updated = Some(cur.clone());
                        }
                    }
                    if let Some(cur_trk) = cur_updated {
                        self.spawn_notch_art_fetch(&cur_trk);
                    }
                    if changed {
                        self.mark_dirty();
                        self.push_full_state();
                    }
                }
            }
            WorkerMsg::DiscoveryDone { mood_id, tracks } => {
                self.mood_loading = false;
                if mood_id == self.active_mood && !tracks.is_empty() {
                    self.home_discovery = tracks;
                }
                if self.recommendations.is_empty() && self.current.is_none() {
                    let hour = crate::clock::local_now().hour;
                    self.recommendations =
                        annotate_recommendations(self.home_discovery.iter().take(8).cloned().collect(), None, &self.lib, hour);
                }
                self.push_full_state();
            }
            WorkerMsg::SearchDone {
                gen,
                query,
                filter,
                mut songs,
                collections,
            } => {
                if gen != self.search_gen {
                    return;
                }
                for t in &mut songs {
                    self.decorate_track(t);
                }
                self.push_event_json(json!({
                    "event": "search_result",
                    "query": query,
                    "filter": filter,
                    "loading": false,
                    "songs": songs,
                    "collections": collections,
                }));
            }
            WorkerMsg::BrowseDone {
                gen,
                browse_id,
                title,
                subtitle,
                thumbnail_url,
                mut tracks,
            } => {
                if gen != self.browse_gen {
                    return;
                }
                for t in &mut tracks {
                    self.decorate_track(t);
                }
                self.push_event_json(json!({
                    "event": "browse_result",
                    "browse_id": browse_id,
                    "loading": false,
                    "title": title,
                    "subtitle": subtitle,
                    "thumbnail_url": thumbnail_url,
                    "tracks": tracks,
                }));
            }
            WorkerMsg::RecommendationsDone { gen, mut candidates } => {
                if gen != self.reco_gen {
                    return;
                }
                self.recommendations_loading = false;
                let cur_id = self.current.as_ref().map(|c| c.id.as_str()).unwrap_or("");
                let queued_ids: std::collections::HashSet<&str> = self.queue.iter().map(|q| q.id.as_str()).collect();
                candidates.retain(|c| c.id != cur_id && !queued_ids.contains(c.id.as_str()));
                for c in &mut candidates {
                    self.decorate_track(c);
                }
                candidates.truncate(12);
                let hour = crate::clock::local_now().hour;
                self.recommendations = annotate_recommendations(candidates, self.current.as_ref(), &self.lib, hour);
                self.publish_notch_session();
                self.push_full_state();
            }
            WorkerMsg::StreamResolved { gen, mut track, result } => {
                if gen != self.play_gen {
                    return;
                }
                match result {
                    Ok(resolved) => {
                        self.decorate_track(&mut track);
                        if track.duration_s > 0 {
                            self.duration_s = track.duration_s as f64;
                        }
                        self.current = Some(track.clone());
                        if let Some(ref player) = self.player {
                            match resolved {
                                ResolvedAudio::File(audio_path) => {
                                    player.open_file(audio_path, true);
                                }
                                ResolvedAudio::Stream { source, duration_s, ext } => {
                                    if duration_s > 0.5 {
                                        self.duration_s = duration_s;
                                    }
                                    player.open_source(source, ext, self.duration_s, true);
                                }
                            }
                            self.playing = true;
                            self.position_s = 0.0;
                            self.sampled_at = crate::clock::mono();
                            let now_unix = crate::clock::unix_now();
                            let hour = crate::clock::local_now().hour;
                            self.lib.record_play(&track, now_unix, hour);
                            self.mark_dirty();
                            self.publish_notch_session();
                            self.spawn_notch_art_fetch(&track);
                            if self.recommendations.len() < 4 || self.recommendations.iter().any(|r| r.track.id == track.id) {
                                self.recommendations.retain(|r| r.track.id != track.id);
                                self.spawn_recommendations_for(&track, false);
                            }
                        } else {
                            self.loading = false;
                            self.playing = false;
                            self.player_ready = false;
                            self.show_toast(t!("Audio output device unavailable", "Không khởi tạo được thiết bị âm thanh"));
                            self.publish_notch_session();
                        }
                        self.push_full_state();
                    }
                    Err(err) => {
                        crate::pwarn!("musichub: stream resolve failed for {}: {err}", track.id);
                        self.loading = false;
                        self.playing = false;
                        self.player_ready = false;
                        if matches!(
                            track.source,
                            TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui
                        ) && !self.queue.is_empty()
                            && self.consecutive_skip_fails < 5
                        {
                            self.consecutive_skip_fails += 1;
                            self.show_toast(&tf!(
                                "No stream found for \"{}\", skipping to next track…",
                                "Không tìm thấy nguồn phát cho \"{}\", đang chuyển bài tiếp…",
                                track.title
                            ));
                            self.play_next_in_flow(false);
                            return;
                        }
                        self.consecutive_skip_fails = 0;
                        if matches!(
                            track.source,
                            TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui
                        ) {
                            self.show_toast(t!(
                                "No playable source found for this track",
                                "Không tìm thấy nguồn phát thay thế cho bài hát này"
                            ));
                        } else {
                            self.show_toast(t!(
                                "Could not load song stream, please try another track",
                                "Không tải được luồng nhạc, vui lòng thử bài khác"
                            ));
                        }
                        self.publish_notch_session();
                        self.push_full_state();
                    }
                }
            }
            WorkerMsg::ArtDecoded { track_key, art } => {
                self.sink.send(AppEvent::HubMediaArt { track_key, art });
            }
            WorkerMsg::PlayerOpened { duration_s } => {
                self.player_ready = true;
                self.loading = false;
                self.playing = true;
                self.consecutive_skip_fails = 0;
                if duration_s > 0.5 {
                    self.duration_s = duration_s;
                    if let Some(cur) = self.current.as_mut() {
                        if cur.duration_s == 0 {
                            cur.duration_s = duration_s.round() as u32;
                        }
                    }
                }
                self.sample_player_timeline();
                self.publish_notch_session();
                self.publish_notch_timeline();
                self.push_full_state();
            }
            WorkerMsg::PlayerEnded => {
                if self.player_ready {
                    self.play_next_in_flow(true);
                }
            }
            WorkerMsg::PlayerFailed(msg) => {
                crate::pwarn!("musichub: playback error ({msg})");
                self.player_ready = false;
                self.loading = false;
                if let Some(cur) = self.current.clone() {
                    if cur.source == TrackSource::YtMusic && !cur.video_id.is_empty() {
                        let bad_cache = paths::audio_cache_dir().join(format!("{}.m4a", cur.video_id));
                        let _ = fs::remove_file(bad_cache);
                        if !self.retried_ytdlp {
                            crate::pinfo!("musichub: retrying {} via yt-dlp cache fallback", cur.video_id);
                            self.retried_ytdlp = true;
                            self.retry_current_with_ytdlp(cur);
                            return;
                        }
                    } else if matches!(cur.source, TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui)
                        && !self.retried_ytdlp
                    {
                        crate::pinfo!("musichub: retrying bridged track {} via fallback sources", cur.id);
                        self.retried_ytdlp = true;
                        self.retry_spotify_fallback(cur);
                        return;
                    }
                }
                self.playing = false;
                self.publish_notch_session();
                self.publish_notch_timeline();
                self.push_full_state();
            }
        }
    }

    fn handle_ui_cmd(&mut self, cmd: HubUiCmd) {
        match cmd {
            HubUiCmd::Ready => {
                let dark = self.lib.dark_mode.unwrap_or(true);
                self.sink.send(AppEvent::HubThemeChanged(dark));
                if !self.discovery_fetched {
                    self.discovery_fetched = true;
                    self.spawn_home_discovery(self.active_mood.clone(), String::new());
                }
                if !self.zing_chart_fetched {
                    self.zing_chart_fetched = true;
                    self.spawn_zing_chart();
                }
                if !self.spotify_charts_fetched {
                    self.spotify_charts_fetched = true;
                    self.spawn_spotify_charts();
                }
                if self.lib.local_tracks.is_empty() && !self.lib.local_folders.is_empty() && !self.local_scanning {
                    self.spawn_local_scan();
                }
                if self.player_ready {
                    self.sample_player_timeline();
                }
                self.push_full_state();
            }
            HubUiCmd::Search { query, filter } => {
                self.spawn_search(query, filter);
            }
            HubUiCmd::LoadMood { mood_id, query } => {
                self.active_mood = mood_id.clone();
                self.spawn_home_discovery(mood_id, query);
            }
            HubUiCmd::Browse {
                browse_id,
                title,
                thumbnail_url,
            } => {
                self.spawn_browse(browse_id, title, thumbnail_url);
            }
            HubUiCmd::PlayTrack { track, context_queue } => {
                self.consecutive_skip_fails = 0;
                if let Some(mut ctx) = context_queue {
                    if let Some(pos) = ctx.iter().position(|t| t.id == track.id) {
                        let mut next_q = ctx.split_off(pos + 1);
                        let mut prev_q = ctx;
                        prev_q.pop(); // bỏ chính `track` ở cuối `prev_q`
                        for t in &mut prev_q {
                            self.decorate_track(t);
                        }
                        for q in &mut next_q {
                            self.decorate_track(q);
                        }
                        if self.lib.shuffle && next_q.len() > 1 {
                            self.shuffle_vec(&mut next_q);
                        }
                        self.past_stack = prev_q;
                        self.queue = next_q;
                    } else {
                        if let Some(cur) = self.current.take() {
                            if cur.id != track.id {
                                self.past_stack.push(cur);
                                if self.past_stack.len() > 200 {
                                    self.past_stack.remove(0);
                                }
                            }
                        }
                        for q in &mut ctx {
                            self.decorate_track(q);
                        }
                        if self.lib.shuffle && ctx.len() > 1 {
                            self.shuffle_vec(&mut ctx);
                        }
                        self.queue = ctx;
                    }
                } else if let Some(cur) = self.current.take() {
                    if cur.id != track.id {
                        self.past_stack.push(cur);
                        if self.past_stack.len() > 200 {
                            self.past_stack.remove(0);
                        }
                    }
                }
                self.begin_play_track(track, true);
            }
            HubUiCmd::TogglePlay => self.toggle_play(),
            HubUiCmd::Next => self.play_next_in_flow(false),
            HubUiCmd::Prev => self.play_prev(),
            HubUiCmd::Seek { position_s } => self.seek_to(position_s),
            HubUiCmd::SetVolume { volume } => {
                let v = volume.clamp(0.0, 1.0);
                self.sys_volume = v;
                self.sys_muted = false;
                self.lib.volume = v;
                self.sink.send(AppEvent::HubSetVolume(v));
                self.mark_dirty();
                self.push_event_json(json!({
                    "event": "volume",
                    "volume": self.sys_volume,
                    "muted": self.sys_muted,
                }));
            }
            HubUiCmd::ToggleMute => {
                self.sys_muted = !self.sys_muted;
                self.sink.send(AppEvent::HubSetMute(self.sys_muted));
                self.push_event_json(json!({
                    "event": "volume",
                    "volume": self.sys_volume,
                    "muted": self.sys_muted,
                }));
            }
            HubUiCmd::ToggleShuffle => {
                self.lib.shuffle = !self.lib.shuffle;
                if self.lib.shuffle && self.queue.len() > 1 {
                    let mut q = std::mem::take(&mut self.queue);
                    self.shuffle_vec(&mut q);
                    self.queue = q;
                }
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::CycleRepeat => {
                self.lib.repeat = self.lib.repeat.next();
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::ToggleAutoplay => {
                self.lib.autoplay = !self.lib.autoplay;
                if self.lib.autoplay && self.recommendations.is_empty() {
                    if let Some(cur) = self.current.clone() {
                        self.spawn_recommendations_for(&cur, false);
                    }
                }
                self.mark_dirty();
                self.show_toast(if self.lib.autoplay {
                    t!("Auto-mix enabled", "Đã bật Nghe gợi ý")
                } else {
                    t!("Auto-mix disabled", "Đã tắt Nghe gợi ý")
                });
                self.publish_notch_session();
                self.push_full_state();
            }
            HubUiCmd::SetDarkMode { dark } => {
                self.lib.dark_mode = Some(dark);
                self.sink.send(AppEvent::HubThemeChanged(dark));
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::SetTetTheme { enabled } => {
                self.lib.tet_theme = enabled;
                self.mark_dirty();
                self.show_toast(if enabled {
                    t!("Lunar New Year theme enabled", "Đã bật chủ đề Tết")
                } else {
                    t!("Default theme restored", "Đã chuyển về nền mặc định")
                });
                self.push_full_state();
            }
            HubUiCmd::Enqueue { mut track, play_next } => {
                self.decorate_track(&mut track);
                if self.current.is_none() {
                    self.begin_play_track(track, true);
                    return;
                }
                self.queue.retain(|q| q.id != track.id);
                if play_next {
                    self.queue.insert(0, track);
                } else {
                    self.queue.push(track);
                }
                self.show_toast(t!("Added to queue", "Đã thêm vào hàng đợi"));
                self.publish_notch_session();
                self.push_full_state();
            }
            HubUiCmd::PlayQueueIndex { index } => {
                if index < self.queue.len() {
                    if let Some(cur) = self.current.take() {
                        self.past_stack.push(cur);
                    }
                    if index > 0 {
                        let skipped: Vec<HubTrack> = self.queue.drain(0..index).collect();
                        self.past_stack.extend(skipped);
                    }
                    if self.past_stack.len() > 200 {
                        let excess = self.past_stack.len() - 200;
                        self.past_stack.drain(0..excess);
                    }
                    let next_track = self.queue.remove(0);
                    self.begin_play_track(next_track, false);
                }
            }
            HubUiCmd::RemoveQueueIndex { index } => {
                if index < self.queue.len() {
                    self.queue.remove(index);
                    self.publish_notch_session();
                    self.push_full_state();
                }
            }
            HubUiCmd::PlayPastIndex { index } => {
                if index < self.past_stack.len() {
                    let mut tail = self.past_stack.split_off(index);
                    let target = tail.remove(0);
                    if let Some(cur) = self.current.take() {
                        tail.push(cur);
                    }
                    tail.append(&mut self.queue);
                    self.queue = tail;
                    self.begin_play_track(target, false);
                }
            }
            HubUiCmd::RemovePastIndex { index } => {
                if index < self.past_stack.len() {
                    self.past_stack.remove(index);
                    self.publish_notch_session();
                    self.push_full_state();
                }
            }
            HubUiCmd::ReorderQueue { from, to } => {
                if from < self.queue.len() && to < self.queue.len() && from != to {
                    let item = self.queue.remove(from);
                    self.queue.insert(to, item);
                    self.publish_notch_session();
                    self.push_full_state();
                }
            }
            HubUiCmd::ClearQueue => {
                self.past_stack.clear();
                self.queue.clear();
                self.publish_notch_session();
                self.push_full_state();
            }
            HubUiCmd::RefreshRecommendations => {
                if let Some(cur) = self.current.clone() {
                    self.spawn_recommendations_for(&cur, true);
                } else {
                    self.spawn_home_discovery(self.active_mood.clone(), String::new());
                }
            }
            HubUiCmd::ToggleLike { mut track } => {
                self.decorate_track(&mut track);
                let liked = self.lib.toggle_like(track);
                self.mark_dirty();
                self.show_toast(if liked {
                    t!("Saved to Favorites", "Đã lưu vào Yêu thích")
                } else {
                    t!("Removed from Favorites", "Đã bỏ khỏi Yêu thích")
                });
                self.push_full_state();
            }
            HubUiCmd::CreatePlaylist { name } => {
                let now = crate::clock::unix_now();
                if self.lib.create_playlist(&name, now).is_some() {
                    self.mark_dirty();
                    self.show_toast(t!("Playlist created", "Đã tạo playlist mới"));
                    self.push_full_state();
                }
            }
            HubUiCmd::RenamePlaylist { playlist_id, name } => {
                if self.lib.rename_playlist(&playlist_id, &name) {
                    self.mark_dirty();
                    self.push_full_state();
                }
            }
            HubUiCmd::DeletePlaylist { playlist_id } => {
                if self.lib.delete_playlist(&playlist_id) {
                    self.mark_dirty();
                    self.show_toast(t!("Playlist deleted", "Đã xoá playlist"));
                    self.push_full_state();
                }
            }
            HubUiCmd::AddToPlaylist { playlist_id, mut track } => {
                self.decorate_track(&mut track);
                if self.lib.add_to_playlist(&playlist_id, track) {
                    self.mark_dirty();
                    self.show_toast(t!("Added to playlist", "Đã thêm vào playlist"));
                } else {
                    self.show_toast(t!("Already in playlist", "Bài hát đã có sẵn trong playlist"));
                }
                self.push_full_state();
            }
            HubUiCmd::RemoveFromPlaylist { playlist_id, track_id } => {
                if self.lib.remove_from_playlist(&playlist_id, &track_id) {
                    self.mark_dirty();
                    self.push_full_state();
                }
            }
            HubUiCmd::RemoveRecent { track_id } => {
                if self.lib.remove_from_history(&track_id) {
                    self.mark_dirty();
                    self.show_toast(t!("Removed from Recently Played", "Đã xoá khỏi Nghe gần đây"));
                    self.push_full_state();
                }
            }
            HubUiCmd::ImportPlaylistUrl { url } => {
                if !self.dispatch_playlist_import(&url, None) {
                    self.show_toast(t!(
                        "Unsupported playlist link (YouTube, Spotify, Apple Music, Zing MP3, SoundCloud, NCT)",
                        "Link playlist chưa hỗ trợ (hỗ trợ YouTube, Spotify, Apple Music, Zing MP3, SoundCloud, NCT)"
                    ));
                    self.push_full_state();
                }
            }
            HubUiCmd::RefreshPlaylist { playlist_id } => {
                let source_url = self
                    .lib
                    .playlists
                    .iter()
                    .find(|p| p.id == playlist_id)
                    .map(|p| p.source_url.clone())
                    .unwrap_or_default();
                if !self.dispatch_playlist_import(&source_url, Some(playlist_id)) {
                    self.show_toast(t!(
                        "This playlist has no linked source URL",
                        "Playlist này không có đường dẫn nguồn để làm mới"
                    ));
                    self.push_full_state();
                }
            }
            HubUiCmd::EnrichSpotifyArts { track_ids } => {
                if !track_ids.is_empty() {
                    self.spawn_spotify_art_enrichment(track_ids);
                }
            }
            HubUiCmd::RefreshYtLibrary => {
                if self.yt_auth.is_some() {
                    self.spawn_yt_library_fetch();
                }
            }
            HubUiCmd::RefreshSpLibrary => {
                if self.sp_auth.is_some() {
                    self.spawn_sp_library_fetch();
                }
            }
            HubUiCmd::AddLocalFolder => {
                let initial = self
                    .lib
                    .local_folders
                    .last()
                    .map(PathBuf::from)
                    .or_else(|| default_windows_music_dir().map(PathBuf::from))
                    .unwrap_or_else(paths::data_dir);
                let tx = self.tx.clone();
                super::recorder::pick_folder_async(initial, move |picked| {
                    let _ = tx.send(WorkerMsg::LocalFolderPicked(picked));
                });
            }
            HubUiCmd::RemoveLocalFolder { folder } => {
                let before = self.lib.local_folders.len();
                self.lib.local_folders.retain(|f| !f.eq_ignore_ascii_case(&folder));
                if self.lib.local_folders.len() != before {
                    self.mark_dirty();
                    self.spawn_local_scan();
                }
            }
            HubUiCmd::RescanLocal => {
                self.spawn_local_scan();
            }
            HubUiCmd::OpenExternal { track } => match track.source {
                TrackSource::YtMusic if !track.video_id.is_empty() => {
                    crate::shell::open_url(&format!("https://music.youtube.com/watch?v={}", track.video_id));
                }
                TrackSource::ZingMp3 | TrackSource::SoundCloud | TrackSource::NhacCuaTui if track.file_path.starts_with("http") => {
                    crate::shell::open_url(&track.file_path);
                }
                TrackSource::AppleMusic => {
                    if track.file_path.starts_with("https://music.apple.com/") {
                        crate::shell::open_url(&track.file_path);
                    } else {
                        let q = urlenc::encode(&format!("{} {}", track.title, track.artist));
                        crate::shell::open_url(&format!("https://music.apple.com/search?term={q}"));
                    }
                }
                TrackSource::Spotify => {
                    if track.file_path.starts_with("https://open.spotify.com/") {
                        crate::shell::open_url(&track.file_path);
                    } else {
                        let q = urlenc::encode(&format!("{} {}", track.title, track.artist));
                        crate::shell::open_url(&format!("https://open.spotify.com/search/{q}"));
                    }
                }
                TrackSource::Local if !track.file_path.is_empty() => {
                    let p = PathBuf::from(&track.file_path);
                    if let Some(parent) = p.parent().and_then(|d| d.to_str()) {
                        crate::shell::open(parent);
                    }
                }
                _ => {}
            },
        }
    }

    // ------------------------------------------------------------ Điều khiển phát & hàng đợi

    fn begin_play_track(&mut self, mut track: HubTrack, refresh_reco: bool) {
        if !track.is_valid() {
            return;
        }
        // Nếu bấm phát bài Spotify chưa có ảnh bìa riêng trong bộ nhớ đệm, tự động tải lười ngay.
        if track.source == TrackSource::Spotify && !track.video_id.is_empty() && !track.video_id.starts_with("cat:") {
            let cached_thumb = SPOTIFY_ART_CACHE
                .get()
                .and_then(|m| m.lock().ok())
                .and_then(|g| g.get(&track.video_id).cloned());
            if let Some(url) = cached_thumb {
                track.thumbnail_url = url;
            } else {
                self.spawn_spotify_art_enrichment(vec![track.video_id.clone()]);
            }
        }
        self.ext_active = false;
        self.decorate_track(&mut track);
        self.play_gen = self.play_gen.wrapping_add(1);
        let gen = self.play_gen;
        self.player_ready = false;
        self.retried_ytdlp = false;

        if let Some(p) = &self.player {
            p.pause();
        }

        let track_key = MediaSession::make_track_key(&track.title, &track.artist, &track.album);
        if self.lyrics.track_key != track_key {
            self.lyrics = HubLyricsDto {
                track_key: track_key.clone(),
                status: "loading",
                synced: false,
                source: String::new(),
                lines: Vec::new(),
            };
        }

        self.current = Some(track.clone());
        self.loading = true;
        self.playing = false;
        self.position_s = 0.0;
        self.duration_s = track.duration_s as f64;
        self.sampled_at = crate::clock::mono();
        self.publish_notch_session();
        self.spawn_notch_art_fetch(&track);

        if refresh_reco {
            self.spawn_recommendations_for(&track, false);
        }
        self.push_full_state();

        if track.source == TrackSource::Local {
            let p = PathBuf::from(&track.file_path);
            let res = if p.is_file() {
                Ok(ResolvedAudio::File(p))
            } else {
                Err("local file not found".into())
            };
            let _ = self.tx.send(WorkerMsg::StreamResolved { gen, track, result: res });
            return;
        }

        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-stream".into())
            .spawn(move || {
                let _mta = http::MtaGuard::new();
                let res = match track.source {
                    TrackSource::ZingMp3 => resolve_zing_stream(&track.video_id),
                    TrackSource::SoundCloud => resolve_soundcloud_stream(&track.video_id),
                    TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui => resolve_spotify_bridge_stream(&track),
                    _ => resolve_ytmusic_stream(&track.video_id),
                };
                let _ = tx.send(WorkerMsg::StreamResolved { gen, track, result: res });
            })
            .ok();
    }

    fn retry_current_with_ytdlp(&mut self, track: HubTrack) {
        self.play_gen = self.play_gen.wrapping_add(1);
        let gen = self.play_gen;
        self.loading = true;
        self.playing = false;
        self.publish_notch_session();
        self.push_full_state();

        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-ytdlp".into())
            .spawn(move || {
                let _mta = http::MtaGuard::new();
                let res = resolve_via_ytdlp_stream_or_file(&track.video_id);
                let _ = tx.send(WorkerMsg::StreamResolved { gen, track, result: res });
            })
            .ok();
    }

    fn retry_spotify_fallback(&mut self, track: HubTrack) {
        self.play_gen = self.play_gen.wrapping_add(1);
        let gen = self.play_gen;
        self.loading = true;
        self.playing = false;
        self.publish_notch_session();
        self.push_full_state();

        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-sp-fallback".into())
            .spawn(move || {
                let _mta = http::MtaGuard::new();
                let res = resolve_spotify_bridge_fallback(&track);
                let _ = tx.send(WorkerMsg::StreamResolved { gen, track, result: res });
            })
            .ok();
    }

    fn toggle_play(&mut self) {
        if self.ext_active && self.ext_session.is_some() {
            if let Some(ext) = self.ext_session.as_mut() {
                let now = crate::clock::mono();
                let pos = ext.timeline.position_at(now);
                ext.timeline = Timeline {
                    position_s: pos,
                    sampled_at: now,
                    playing: !ext.timeline.playing,
                    ..ext.timeline
                };
            }
            self.sink.send(AppEvent::HubExternalMediaCmd(MediaCmd::PlayPause));
            self.push_full_state();
            return;
        }
        if self.current.is_none() {
            if !self.queue.is_empty() {
                let next = self.queue.remove(0);
                self.begin_play_track(next, true);
            } else if let Some(first_rec) = self.recommendations.first().map(|r| r.track.clone()) {
                self.begin_play_track(first_rec, true);
            } else if let Some(recent) = self.lib.recent_tracks(1).into_iter().next() {
                self.begin_play_track(recent, true);
            } else if let Some(disc) = self.home_discovery.first().cloned() {
                self.begin_play_track(disc, true);
            }
            return;
        }

        if self.loading {
            self.play_gen = self.play_gen.wrapping_add(1);
            self.loading = false;
            self.playing = false;
            self.player_ready = false;
            self.publish_notch_session();
            self.push_full_state();
            return;
        }

        if !self.player_ready {
            if let Some(cur) = self.current.clone() {
                self.begin_play_track(cur, false);
            }
            return;
        }

        self.sample_player_timeline();
        let Some(player) = &self.player else { return };
        if self.playing {
            player.pause();
            self.playing = false;
        } else {
            player.play();
            self.playing = true;
        }
        self.sampled_at = crate::clock::mono();
        self.publish_notch_timeline();
        self.push_full_state();
    }

    fn seek_to(&mut self, secs: f64) {
        if self.ext_active {
            let tick_info = if let Some(ext) = self.ext_session.as_mut() {
                let target = secs.clamp(0.0, ext.timeline.duration_s.max(secs.max(0.0)));
                ext.timeline.position_s = target;
                ext.timeline.sampled_at = crate::clock::mono();
                Some((target, ext.timeline.duration_s, ext.timeline.playing))
            } else {
                None
            };
            if let Some((target, dur, playing)) = tick_info {
                self.sink.send(AppEvent::HubExternalMediaCmd(MediaCmd::Seek(target)));
                self.push_event_json(json!({
                    "event": "tick",
                    "position_s": target,
                    "duration_s": dur,
                    "playing": playing,
                    "loading": false,
                }));
            }
            return;
        }
        if !self.player_ready {
            return;
        }
        let Some(player) = &self.player else { return };
        let max_d = if self.duration_s > 0.0 { self.duration_s } else { secs.max(0.0) };
        let target = secs.clamp(0.0, max_d);
        player.seek(target);
        self.position_s = target;
        self.sampled_at = crate::clock::mono();
        self.publish_notch_timeline();
        self.push_tick();
    }

    fn play_prev(&mut self) {
        if self.ext_active && self.ext_session.is_some() {
            self.sink.send(AppEvent::HubExternalMediaCmd(MediaCmd::Prev));
            return;
        }
        if let Some(prev) = self.past_stack.pop() {
            if let Some(cur) = self.current.take() {
                self.queue.insert(0, cur);
            }
            self.begin_play_track(prev, false);
        } else if self.player_ready {
            self.seek_to(0.0);
        }
    }

    fn play_next_in_flow(&mut self, ended_naturally: bool) {
        if !ended_naturally && self.ext_active && self.ext_session.is_some() {
            self.sink.send(AppEvent::HubExternalMediaCmd(MediaCmd::Next));
            return;
        }
        if ended_naturally && self.lib.repeat == RepeatMode::One && self.player_ready {
            self.seek_to(0.0);
            if let Some(p) = &self.player {
                p.play();
            }
            self.playing = true;
            self.publish_notch_timeline();
            self.push_full_state();
            return;
        }

        let prev_cur = self.current.take();
        let mut pushed_cur = false;
        if let Some(ref c) = prev_cur {
            self.past_stack.push(c.clone());
            pushed_cur = true;
            if self.past_stack.len() > 200 {
                self.past_stack.remove(0);
            }
        }

        if !self.queue.is_empty() {
            let next = self.queue.remove(0);
            self.begin_play_track(next, false);
            return;
        }

        if self.lib.repeat == RepeatMode::All && !self.past_stack.is_empty() {
            let first = self.past_stack.remove(0);
            self.queue = std::mem::take(&mut self.past_stack);
            self.begin_play_track(first, false);
            return;
        }

        if self.lib.autoplay {
            if !self.recommendations.is_empty() {
                let idx = (self.next_rand() as usize) % self.recommendations.len();
                let next = self.recommendations.remove(idx).track;
                self.begin_play_track(next, false);
                return;
            }
            if !self.home_discovery.is_empty() {
                let r = self.next_rand() as usize;
                let prev_id = prev_cur.as_ref().map(|c| c.id.as_str());
                let pool: Vec<&HubTrack> = self.home_discovery.iter().filter(|t| Some(t.id.as_str()) != prev_id).collect();
                let pick = if !pool.is_empty() {
                    Some(pool[r % pool.len()].clone())
                } else {
                    self.home_discovery.first().cloned()
                };
                if let Some(next) = pick {
                    self.begin_play_track(next, false);
                    return;
                }
            }
        }

        if pushed_cur {
            self.past_stack.pop();
        }
        self.current = prev_cur;
        self.playing = false;
        self.loading = false;
        self.position_s = 0.0;
        self.sampled_at = crate::clock::mono();
        if let Some(p) = &self.player {
            p.pause();
        }
        self.publish_notch_session();
        self.publish_notch_timeline();
        self.push_full_state();
    }

    fn sample_player_timeline(&mut self) {
        if !self.player_ready {
            return;
        }
        let Some(player) = &self.player else { return };
        let p = player.position_s();
        if p.is_finite() {
            self.position_s = p;
        }
        let d = player.duration_s();
        if d > 0.5 && d.is_finite() {
            self.duration_s = d;
            if let Some(cur) = self.current.as_mut() {
                if cur.duration_s == 0 {
                    cur.duration_s = d.round() as u32;
                }
            }
        }
        self.playing = player.is_playing();
        self.sampled_at = crate::clock::mono();
    }

    // ------------------------------------------------------------ Đồng bộ lên thanh Notch & WebView2

    fn publish_notch_session(&mut self) {
        self.last_notch_sync = Instant::now();
        let Some(cur) = &self.current else {
            self.sink.send(AppEvent::HubMedia {
                session: None,
                video_id: None,
                loading: false,
            });
            return;
        };
        let track_key = MediaSession::make_track_key(&cur.title, &cur.artist, &cur.album);
        let video_id = (cur.source == TrackSource::YtMusic && !cur.video_id.is_empty()).then(|| cur.video_id.clone());
        let session = MediaSession {
            app_id: HUB_APP_ID.into(),
            app_name: HUB_APP_NAME.into(),
            title: cur.title.clone(),
            artist: cur.artist.clone(),
            album: cur.album.clone(),
            art: None,
            art_color: None,
            timeline: Timeline::new(self.position_s, self.duration_s, self.sampled_at, self.playing),
            can_prev: true,
            can_next: !self.queue.is_empty(),
            can_play_pause: true,
            can_seek: self.player_ready && self.duration_s > 0.0,
            reported_video: false,
            untitled: false,
            video_pending: false,
            track_key,
        };
        self.sink.send(AppEvent::HubMedia {
            session: Some(session),
            video_id,
            loading: self.loading,
        });
    }

    fn publish_notch_timeline(&mut self) {
        self.last_notch_sync = Instant::now();
        let Some(cur) = &self.current else { return };
        let track_key = MediaSession::make_track_key(&cur.title, &cur.artist, &cur.album);
        self.sink.send(AppEvent::HubMediaTimeline {
            track_key,
            timeline: Timeline::new(self.position_s, self.duration_s, self.sampled_at, self.playing),
        });
    }

    fn spawn_notch_art_fetch(&self, track: &HubTrack) {
        let track_key = MediaSession::make_track_key(&track.title, &track.artist, &track.album);
        let source = track.source;
        let file_path = track.file_path.clone();
        let thumb_url = track.thumbnail_url.clone();
        let tx = self.tx.clone();

        std::thread::Builder::new()
            .name("notchneik-musichub-art".into())
            .spawn(move || {
                super::background_thread();
                let bytes = match source {
                    TrackSource::Local => extract_local_cover(&file_path).map(|(_, b)| b),
                    TrackSource::YtMusic
                    | TrackSource::ZingMp3
                    | TrackSource::SoundCloud
                    | TrackSource::Spotify
                    | TrackSource::AppleMusic
                    | TrackSource::NhacCuaTui
                        if thumb_url.starts_with("https://") =>
                    {
                        let _mta = http::MtaGuard::new();
                        Client::new(WEB_REMIX_UA)
                            .ok()
                            .and_then(|c| c.get_bytes(&thumb_url, Duration::from_secs(6), 4 * 1024 * 1024).ok())
                            .filter(|(code, b)| *code == 200 && !b.is_empty())
                            .map(|(_, b)| b)
                    }
                    _ => None,
                };
                let art = bytes.and_then(|b| super::imaging::decode_art(&b, 160).ok());
                let _ = tx.send(WorkerMsg::ArtDecoded { track_key, art });
            })
            .ok();
    }

    fn push_full_state(&self) {
        if !self.window_open.load(Ordering::Relaxed) {
            return;
        }
        let (current, playing, loading, position_s, duration_s) = if self.ext_active {
            if let Some(ext) = &self.ext_session {
                let now = crate::clock::mono();
                let pos = ext.timeline.position_at(now);
                let artist = if ext.artist.trim().is_empty() {
                    ext.app_name.clone()
                } else {
                    ext.artist.clone()
                };
                let thumb = if self.ext_has_art {
                    format!("{}/ext-art?t={}&v={}", self.base_url, self.token, self.ext_art_gen)
                } else {
                    String::new()
                };
                let trk = HubTrack {
                    id: format!("ext:{}", ext.track_key),
                    source: TrackSource::External,
                    video_id: String::new(),
                    file_path: String::new(),
                    title: ext.title.clone(),
                    artist,
                    album: ext.album.clone(),
                    duration_s: ext.timeline.duration_s.max(0.0).round() as u32,
                    thumbnail_url: thumb,
                    has_local_art: false,
                };
                (Some(trk), ext.is_playing(), false, pos, ext.timeline.duration_s)
            } else {
                (None, false, false, 0.0, 0.0)
            }
        } else {
            let mut c = self.current.clone();
            if let Some(ref mut cur) = c {
                self.decorate_track(cur);
            }
            (c, self.playing, self.loading, self.position_s, self.duration_s)
        };
        let mut past_queue = self.past_stack.clone();
        for t in &mut past_queue {
            self.decorate_track(t);
        }
        let mut queue = self.queue.clone();
        for t in &mut queue {
            self.decorate_track(t);
        }
        let mut recommendations = self.recommendations.clone();
        for r in &mut recommendations {
            self.decorate_track(&mut r.track);
        }
        let mut recent = self.lib.recent_tracks(50);
        let has_real_history = !recent.is_empty();
        if recent.is_empty() {
            recent = self.home_discovery.iter().take(12).cloned().collect();
        }
        for t in &mut recent {
            self.decorate_track(t);
        }

        let mut most_played: Vec<MostPlayedDto> = self
            .lib
            .most_played(10)
            .into_iter()
            .map(|(mut track, play_count)| {
                self.decorate_track(&mut track);
                MostPlayedDto { track, play_count }
            })
            .collect();
        if most_played.is_empty() {
            most_played = self
                .home_discovery
                .iter()
                .take(10)
                .cloned()
                .map(|mut track| {
                    self.decorate_track(&mut track);
                    MostPlayedDto { track, play_count: 0 }
                })
                .collect();
        }

        let mut home_discovery = self.home_discovery.clone();
        for t in &mut home_discovery {
            self.decorate_track(t);
        }
        let mut zing_chart = self.zing_chart.clone();
        for t in &mut zing_chart {
            self.decorate_track(t);
        }
        let mut liked = self.lib.liked.clone();
        for t in &mut liked {
            self.decorate_track(t);
        }
        let mut playlists = self.lib.playlists.clone();
        for pl in &mut playlists {
            for t in &mut pl.tracks {
                self.decorate_track(t);
            }
        }
        let mut local_tracks = self.lib.local_tracks.clone();
        for t in &mut local_tracks {
            self.decorate_track(t);
        }

        let snap = HubSnapshot {
            lang: match i18n::lang() {
                i18n::Lang::Vi => "vi",
                i18n::Lang::En => "en",
            },
            dark_mode: self.lib.dark_mode.unwrap_or(true),
            tet_theme: self.lib.tet_theme,
            current,
            playing,
            loading,
            position_s,
            duration_s,
            volume: self.sys_volume,
            muted: self.sys_muted,
            shuffle: self.lib.shuffle,
            repeat: self.lib.repeat,
            autoplay: self.lib.autoplay,
            past_queue,
            queue,
            recommendations,
            recommendations_loading: self.recommendations_loading,
            recent,
            has_real_history,
            most_played,
            active_mood: &self.active_mood,
            mood_loading: self.mood_loading,
            home_discovery,
            zing_chart,
            spotify_charts: &self.spotify_charts,
            liked,
            playlists,
            local_folders: &self.lib.local_folders,
            local_tracks,
            local_scanning: self.local_scanning,
            yt_account: self.yt_account.as_ref(),
            yt_playlists: &self.yt_playlists,
            yt_loading: self.yt_loading,
            sp_account: self.sp_account.as_ref(),
            sp_playlists: &self.sp_playlists,
            sp_loading: self.sp_loading,
            lyrics: &self.lyrics,
            lyrics_offset_s: self.lyrics_offset_s,
            toast: self.toast.as_ref().map(|(m, _)| m.as_str()),
            toast_seq: self.toast_seq,
        };

        if let Ok(val) = serde_json::to_value(&snap) {
            self.push_event_json(json!({
                "event": "state",
                "data": val,
            }));
        }
    }

    // ------------------------------------------------------------ Các tác vụ mạng / đĩa bất đồng bộ

    fn spawn_zing_chart(&self) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-zingchart".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut tracks = fetch_zing_chart(100);
                if tracks.is_empty() {
                    std::thread::sleep(Duration::from_millis(1500));
                    tracks = fetch_zing_chart(100);
                }
                let _ = tx.send(WorkerMsg::ZingChartDone(tracks));
            })
            .ok();
    }

    fn spawn_spotify_charts(&self) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-spcharts".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let featured = [
                    ("37i9dQZF1DX0F4i7Q9pshJ", "Hot Hits Vietnam"),
                    ("37i9dQZF1DXcBWIGoYBM5M", "Today's Top Hits"),
                ];
                let mut charts = Vec::new();
                for (id, fallback_title) in featured {
                    let sp_ref = SpotifyRef {
                        kind: SpotifyEntityKind::Playlist,
                        id: id.to_string(),
                    };
                    if let Some(parsed) = fetch_spotify_embed(&sp_ref) {
                        if !parsed.tracks.is_empty() {
                            let title = if parsed.title.trim().is_empty() {
                                fallback_title.to_string()
                            } else {
                                parsed.title
                            };
                            charts.push(SpotifyChartDto {
                                id: id.to_string(),
                                title,
                                tracks: parsed.tracks,
                            });
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::SpotifyChartsDone(charts));
            })
            .ok();
    }

    fn spawn_spotify_art_enrichment(&self, track_ids: Vec<String>) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-spart".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();

                // Khử trùng lặp giữ nguyên thứ tự ưu tiên (10 bài đầu mỗi playlist lên trước).
                let mut seen = std::collections::HashSet::new();
                let unique_ids: Vec<String> = track_ids.into_iter().filter(|id| seen.insert(id.clone())).collect();
                if unique_ids.is_empty() {
                    return;
                }

                // Tải nhẹ nhàng theo từng đợt 10 bài với tối đa 2 luồng và giãn cách 80ms
                // để không bao giờ chạm giới hạn tần suất (429) của open.spotify.com.
                for chunk in unique_ids.chunks(10) {
                    let batch_ids: Vec<String> = chunk.to_vec();
                    let out: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
                    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                    let ids_arc = Arc::new(batch_ids);
                    let worker_n = 2.min(ids_arc.len());
                    let mut handles = Vec::with_capacity(worker_n);
                    for _ in 0..worker_n {
                        let out_bg = Arc::clone(&out);
                        let idx_bg = Arc::clone(&next_idx);
                        let ids_bg = Arc::clone(&ids_arc);
                        handles.push(std::thread::spawn(move || {
                            let _mta = http::MtaGuard::new();
                            let Ok(client) = Client::new(WEB_REMIX_UA) else { return };
                            loop {
                                let i = idx_bg.fetch_add(1, Ordering::Relaxed);
                                if i >= ids_bg.len() {
                                    break;
                                }
                                let tid = &ids_bg[i];
                                if let Some(url) = fetch_spotify_track_thumb(&client, tid) {
                                    if let Ok(mut g) = out_bg.lock() {
                                        g.push((tid.clone(), url));
                                    }
                                }
                                std::thread::sleep(Duration::from_millis(80));
                            }
                        }));
                    }
                    for h in handles {
                        let _ = h.join();
                    }
                    let ready = out.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
                    if !ready.is_empty() {
                        let _ = tx.send(WorkerMsg::SpotifyTrackArts(ready));
                    }
                }
            })
            .ok();
    }

    fn spawn_search(&mut self, query: String, filter: String) {
        self.search_gen = self.search_gen.wrapping_add(1);
        let gen = self.search_gen;
        let q_trim = query.trim().to_string();
        let f_norm = if filter.trim().is_empty() {
            "songs".to_string()
        } else {
            filter.trim().to_ascii_lowercase()
        };

        if f_norm == "local" {
            let songs = self.lib.search_local(&q_trim);
            let _ = self.tx.send(WorkerMsg::SearchDone {
                gen,
                query: q_trim,
                filter: f_norm,
                songs,
                collections: Vec::new(),
            });
            return;
        }

        if q_trim.is_empty() {
            let _ = self.tx.send(WorkerMsg::SearchDone {
                gen,
                query: q_trim,
                filter: f_norm,
                songs: Vec::new(),
                collections: Vec::new(),
            });
            return;
        }

        let mut local_matches = if f_norm == "songs" {
            let mut m = self.lib.search_local(&q_trim);
            m.truncate(5);
            m
        } else {
            Vec::new()
        };

        let lang = i18n::lang();
        let sp_token = self.sp_auth.as_ref().map(|a| a.access_token.clone());
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-search".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                if f_norm == "zing" {
                    let songs = search_zing_mp3(&q_trim);
                    let _ = tx.send(WorkerMsg::SearchDone {
                        gen,
                        query: q_trim,
                        filter: f_norm,
                        songs,
                        collections: Vec::new(),
                    });
                    return;
                }
                if f_norm == "soundcloud" {
                    let songs = search_soundcloud(&q_trim);
                    let _ = tx.send(WorkerMsg::SearchDone {
                        gen,
                        query: q_trim,
                        filter: f_norm,
                        songs,
                        collections: Vec::new(),
                    });
                    return;
                }
                if f_norm == "spotify" || extract_spotify_ref(&q_trim).is_some() {
                    let songs = search_spotify_tracks(&q_trim, sp_token.as_deref());
                    let _ = tx.send(WorkerMsg::SearchDone {
                        gen,
                        query: q_trim,
                        filter: f_norm,
                        songs,
                        collections: Vec::new(),
                    });
                    return;
                }
                let yt_filter = YtSearchFilter::from_key(&f_norm);
                let mut songs = Vec::new();
                let mut collections = Vec::new();

                if yt_filter == YtSearchFilter::Songs {
                    let body = build_search_body(&q_trim, yt_filter, lang);
                    if let Ok(client) = Client::new(WEB_REMIX_UA) {
                        if let Ok(resp) = client.post_json_with_headers(
                            YTM_SEARCH_URL,
                            &body,
                            &[("Origin", "https://music.youtube.com"), ("Referer", "https://music.youtube.com/")],
                            Duration::from_secs(8),
                        ) {
                            if resp.status == 200 {
                                songs.append(&mut local_matches);
                                songs.extend(parse_search_songs(&resp.body));
                            }
                        }
                    }
                    if songs.is_empty() && !local_matches.is_empty() {
                        songs = local_matches;
                    }
                } else {
                    // Các tab chung (Album, Nghệ sĩ, Playlist): tìm song song trên tất cả nguồn!
                    let kind = match yt_filter {
                        YtSearchFilter::Albums => CollectionKind::Album,
                        YtSearchFilter::Artists => CollectionKind::Artist,
                        _ => CollectionKind::Playlist,
                    };
                    let q_yt = q_trim.clone();
                    let q_sp = q_trim.clone();
                    let q_zg = q_trim.clone();
                    let q_sc = q_trim.clone();
                    let sp_tok = sp_token.clone();

                    let h_yt = std::thread::spawn(move || {
                        let _mta = http::MtaGuard::new();
                        let body = build_search_body(&q_yt, yt_filter, lang);
                        Client::new(WEB_REMIX_UA)
                            .ok()
                            .and_then(|c| {
                                c.post_json_with_headers(
                                    YTM_SEARCH_URL,
                                    &body,
                                    &[("Origin", "https://music.youtube.com"), ("Referer", "https://music.youtube.com/")],
                                    Duration::from_secs(8),
                                )
                                .ok()
                            })
                            .filter(|r| r.status == 200)
                            .map(|r| parse_search_collections(&r.body, kind))
                            .unwrap_or_default()
                    });
                    let h_sp = std::thread::spawn(move || {
                        let _mta = http::MtaGuard::new();
                        search_spotify_collections(&q_sp, kind, sp_tok.as_deref())
                    });
                    let h_zg = std::thread::spawn(move || {
                        let _mta = http::MtaGuard::new();
                        search_zing_collections(&q_zg, kind)
                    });
                    let h_sc = std::thread::spawn(move || {
                        let _mta = http::MtaGuard::new();
                        search_soundcloud_collections(&q_sc, kind)
                    });

                    collections.extend(h_yt.join().unwrap_or_default());
                    collections.extend(h_sp.join().unwrap_or_default());
                    collections.extend(h_zg.join().unwrap_or_default());
                    collections.extend(h_sc.join().unwrap_or_default());
                }
                let _ = tx.send(WorkerMsg::SearchDone {
                    gen,
                    query: q_trim,
                    filter: f_norm,
                    songs,
                    collections,
                });
            })
            .ok();
    }

    fn spawn_browse(&mut self, browse_id: String, fallback_title: String, fallback_thumb: String) {
        self.browse_gen = self.browse_gen.wrapping_add(1);
        let gen = self.browse_gen;
        let lang = i18n::lang();
        let auth = self.yt_auth.clone();
        let sp_auth = self.sp_auth.clone();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-browse".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                if browse_id == "sp:liked"
                    || browse_id.starts_with("sp:pl:")
                    || browse_id.starts_with("sp:alb:")
                    || browse_id.starts_with("sp:art:")
                {
                    let mut tracks = Vec::new();
                    let mut subtitle = "Spotify".to_string();
                    if let (Some(sp), Ok(client)) = (sp_auth.as_ref(), Client::new(WEB_REMIX_UA)) {
                        let auth_hdr = format!("Bearer {}", sp.access_token);
                        if browse_id == "sp:liked" {
                            if let Ok(resp) = client.get_with_headers(
                                "https://api.spotify.com/v1/me/tracks?limit=50",
                                &[("Authorization", &auth_hdr)],
                                Duration::from_secs(10),
                            ) {
                                if resp.status == 200 {
                                    tracks = parse_spotify_api_tracks(&resp.body);
                                }
                            }
                        } else if let Some(pl_id) = browse_id.strip_prefix("sp:pl:") {
                            let url = format!("https://api.spotify.com/v1/playlists/{pl_id}/tracks?limit=100");
                            if let Ok(resp) = client.get_with_headers(&url, &[("Authorization", &auth_hdr)], Duration::from_secs(10)) {
                                if resp.status == 200 {
                                    tracks = parse_spotify_api_tracks(&resp.body);
                                }
                            }
                        } else if let Some(alb_id) = browse_id.strip_prefix("sp:alb:") {
                            let url = format!("https://api.spotify.com/v1/albums/{alb_id}/tracks?limit=50");
                            if let Ok(resp) = client.get_with_headers(&url, &[("Authorization", &auth_hdr)], Duration::from_secs(10)) {
                                if resp.status == 200 {
                                    tracks = parse_spotify_album_tracks(&resp.body, &fallback_title, &fallback_thumb);
                                }
                            }
                        } else if let Some(art_id) = browse_id.strip_prefix("sp:art:") {
                            let url = format!("https://api.spotify.com/v1/artists/{art_id}/top-tracks?market=VN");
                            if let Ok(resp) = client.get_with_headers(&url, &[("Authorization", &auth_hdr)], Duration::from_secs(10)) {
                                if resp.status == 200 {
                                    tracks = parse_spotify_artist_top_tracks(&resp.body);
                                }
                            }
                        }
                    }
                    // Dự phòng bằng trang embed công khai nếu chưa đăng nhập hoặc token tạm hết hạn.
                    if tracks.is_empty() {
                        let fallback_ref = browse_id
                            .strip_prefix("sp:pl:")
                            .map(|id| SpotifyRef {
                                kind: SpotifyEntityKind::Playlist,
                                id: id.to_string(),
                            })
                            .or_else(|| {
                                browse_id.strip_prefix("sp:alb:").map(|id| SpotifyRef {
                                    kind: SpotifyEntityKind::Album,
                                    id: id.to_string(),
                                })
                            })
                            .or_else(|| {
                                browse_id.strip_prefix("sp:art:").map(|id| SpotifyRef {
                                    kind: SpotifyEntityKind::Artist,
                                    id: id.to_string(),
                                })
                            });
                        if let Some(sp_ref) = fallback_ref {
                            if let Some(parsed) = fetch_spotify_embed(&sp_ref) {
                                tracks = parsed.tracks;
                            }
                        }
                    }
                    if !tracks.is_empty() {
                        subtitle = format!("Spotify · {}", tracks.len());
                    }
                    let _ = tx.send(WorkerMsg::BrowseDone {
                        gen,
                        browse_id,
                        title: fallback_title,
                        subtitle,
                        thumbnail_url: fallback_thumb,
                        tracks,
                    });
                    return;
                }
                if browse_id.starts_with("dz:") {
                    let tracks = fetch_deezer_collection(&browse_id, &fallback_title, &fallback_thumb);
                    let subtitle = if tracks.is_empty() {
                        "Spotify".to_string()
                    } else {
                        format!("Spotify · {}", tracks.len())
                    };
                    let _ = tx.send(WorkerMsg::BrowseDone {
                        gen,
                        browse_id,
                        title: fallback_title,
                        subtitle,
                        thumbnail_url: fallback_thumb,
                        tracks,
                    });
                    return;
                }
                if browse_id.starts_with("zing:") {
                    let (t_parsed, cov_parsed, tracks) = fetch_zing_collection(&browse_id, &fallback_title);
                    let title = if t_parsed.is_empty() { fallback_title } else { t_parsed };
                    let thumb = if cov_parsed.is_empty() { fallback_thumb } else { cov_parsed };
                    let subtitle = if tracks.is_empty() {
                        "Zing MP3".to_string()
                    } else {
                        format!("Zing MP3 · {}", tracks.len())
                    };
                    let _ = tx.send(WorkerMsg::BrowseDone {
                        gen,
                        browse_id,
                        title,
                        subtitle,
                        thumbnail_url: thumb,
                        tracks,
                    });
                    return;
                }
                if browse_id.starts_with("sc:") {
                    let tracks = fetch_soundcloud_collection(&browse_id);
                    let subtitle = if tracks.is_empty() {
                        "SoundCloud".to_string()
                    } else {
                        format!("SoundCloud · {}", tracks.len())
                    };
                    let _ = tx.send(WorkerMsg::BrowseDone {
                        gen,
                        browse_id,
                        title: fallback_title,
                        subtitle,
                        thumbnail_url: fallback_thumb,
                        tracks,
                    });
                    return;
                }
                let body = build_browse_body(&browse_id, lang);
                let mut parsed = notchneik_core::ytmusic::BrowseResult::default();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    if let Ok(resp) = ytm_post_json(&client, YTM_BROWSE_URL, &body, auth.as_ref()) {
                        if resp.status == 200 {
                            parsed = parse_browse_result(&resp.body);
                        }
                    }
                }
                let title = if parsed.title.is_empty() { fallback_title } else { parsed.title };
                let thumb = if parsed.thumbnail_url.is_empty() {
                    fallback_thumb
                } else {
                    parsed.thumbnail_url
                };
                let _ = tx.send(WorkerMsg::BrowseDone {
                    gen,
                    browse_id,
                    title,
                    subtitle: parsed.subtitle,
                    thumbnail_url: thumb,
                    tracks: parsed.tracks,
                });
            })
            .ok();
    }

    fn spawn_sp_library_fetch(&mut self) {
        let Some(auth) = self.sp_auth.clone() else {
            return;
        };
        self.sp_gen = self.sp_gen.wrapping_add(1);
        let gen = self.sp_gen;
        self.sp_loading = true;
        self.push_full_state();
        let liked_title = t!("Liked Songs (Spotify)", "Bài hát đã thích (Spotify)").to_string();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-splib".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut account = None;
                let mut playlists = Vec::new();
                let mut expired = false;
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    let auth_hdr = format!("Bearer {}", auth.access_token);
                    let hdrs = [("Authorization", auth_hdr.as_str())];
                    if let Ok(resp) = client.get_with_headers("https://api.spotify.com/v1/me", &hdrs, Duration::from_secs(8)) {
                        if resp.status == 200 {
                            account = parse_spotify_me(&resp.body);
                        } else if resp.status == 401 {
                            expired = true;
                        }
                    }
                    if !expired {
                        playlists.push(HubCollection {
                            browse_id: "sp:liked".to_string(),
                            source: TrackSource::Spotify,
                            kind: CollectionKind::Playlist,
                            title: liked_title,
                            subtitle: "Spotify".to_string(),
                            thumbnail_url: String::new(),
                        });
                        if let Ok(resp) =
                            client.get_with_headers("https://api.spotify.com/v1/me/playlists?limit=50", &hdrs, Duration::from_secs(10))
                        {
                            if resp.status == 200 {
                                playlists.extend(parse_spotify_user_playlists(&resp.body));
                            } else if resp.status == 401 {
                                expired = true;
                            }
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::SpLibraryLoaded {
                    gen,
                    account,
                    playlists,
                    expired,
                });
            })
            .ok();
    }

    fn spawn_yt_library_fetch(&mut self) {
        let Some(auth) = self.yt_auth.clone() else {
            return;
        };
        self.yt_gen = self.yt_gen.wrapping_add(1);
        let gen = self.yt_gen;
        self.yt_loading = true;
        self.push_full_state();
        let lang = i18n::lang();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-ytlib".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut account = None;
                let mut playlists = Vec::new();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    let acct_body = build_account_menu_body(lang);
                    if let Ok(resp) = ytm_post_json(&client, YTM_ACCOUNT_MENU_URL, &acct_body, Some(&auth)) {
                        if resp.status == 200 {
                            account = parse_account_info(&resp.body);
                        }
                    }
                    let pl_body = build_browse_body("FEmusic_liked_playlists", lang);
                    if let Ok(resp) = ytm_post_json(&client, YTM_BROWSE_URL, &pl_body, Some(&auth)) {
                        if resp.status == 200 {
                            playlists = parse_library_playlists(&resp.body);
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::YtLibraryLoaded { gen, account, playlists });
            })
            .ok();
    }

    fn dispatch_playlist_import(&mut self, url: &str, force_target_id: Option<String>) -> bool {
        if let Some(sp_ref) = extract_spotify_ref(url) {
            let canonical = sp_ref.web_url();
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&canonical).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing Spotify playlist...", "Đang cập nhật playlist Spotify...")
            } else {
                t!("Importing from Spotify...", "Đang nhập danh sách từ Spotify...")
            });
            self.push_full_state();
            self.spawn_import_spotify(sp_ref, target, canonical);
            return true;
        }
        if let Some(zing_id) = extract_zing_playlist_id(url) {
            let canonical = format!("https://zingmp3.vn/playlist/{zing_id}.html");
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&canonical).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing Zing MP3 playlist...", "Đang cập nhật playlist Zing MP3...")
            } else {
                t!("Importing from Zing MP3...", "Đang nhập playlist từ Zing MP3...")
            });
            self.push_full_state();
            self.spawn_import_zing(zing_id, target, canonical);
            return true;
        }
        if let Some(sc_url) = normalize_soundcloud_playlist_url(url) {
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&sc_url).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing SoundCloud playlist...", "Đang cập nhật playlist SoundCloud...")
            } else {
                t!("Importing from SoundCloud...", "Đang nhập playlist từ SoundCloud...")
            });
            self.push_full_state();
            self.spawn_import_soundcloud(sc_url.clone(), target, sc_url);
            return true;
        }
        if let Some(am_url) = normalize_apple_music_url(url) {
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&am_url).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing Apple Music playlist...", "Đang cập nhật playlist Apple Music...")
            } else {
                t!("Importing from Apple Music...", "Đang nhập playlist từ Apple Music...")
            });
            self.push_full_state();
            self.spawn_import_apple_music(am_url.clone(), target, am_url);
            return true;
        }
        if let Some(nct_url) = normalize_nct_playlist_url(url) {
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&nct_url).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing NhacCuaTui playlist...", "Đang cập nhật playlist NhacCuaTui...")
            } else {
                t!("Importing from NhacCuaTui...", "Đang nhập playlist từ NhacCuaTui...")
            });
            self.push_full_state();
            self.spawn_import_nct(nct_url.clone(), target, nct_url);
            return true;
        }
        if let Some(browse_id) = extract_playlist_browse_id(url) {
            let list_id = browse_id.strip_prefix("VL").unwrap_or(&browse_id);
            let canonical = format!("https://music.youtube.com/playlist?list={list_id}");
            let target = force_target_id.or_else(|| self.lib.find_playlist_by_source_url(&canonical).map(|p| p.id.clone()));
            self.show_toast(if target.is_some() {
                t!("Refreshing YouTube playlist...", "Đang cập nhật playlist YouTube...")
            } else {
                t!("Importing YouTube playlist...", "Đang nhập playlist từ YouTube...")
            });
            self.push_full_state();
            self.spawn_import_playlist(browse_id, target, canonical);
            return true;
        }
        false
    }

    fn spawn_import_zing(&mut self, encode_id: String, target_playlist_id: Option<String>, source_url: String) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-zing".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let (title, _, tracks) = fetch_zing_collection(&format!("zing:pl:{encode_id}"), "");
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title,
                    tracks,
                });
            })
            .ok();
    }

    fn spawn_import_soundcloud(&mut self, sc_url: String, target_playlist_id: Option<String>, source_url: String) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-sc".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut title = String::new();
                let mut tracks = Vec::new();
                if let (Ok(client), Some(cid)) = (Client::new(WEB_REMIX_UA), fetch_cached_sc_client_id()) {
                    let api_url = format!(
                        "https://api-v2.soundcloud.com/resolve?url={}&client_id={cid}",
                        urlenc::encode(&sc_url)
                    );
                    if let Ok(resp) = client.get(&api_url, Duration::from_secs(10)) {
                        if resp.status == 200 {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                                title = val.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                                tracks = parse_sc_playlist_tracks(&resp.body);
                                if tracks.is_empty() {
                                    if let Some(pid) = val.get("id").and_then(|v| v.as_u64()) {
                                        tracks = fetch_soundcloud_collection(&format!("sc:pl:{pid}"));
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title,
                    tracks,
                });
            })
            .ok();
    }

    fn spawn_import_apple_music(&mut self, am_url: String, target_playlist_id: Option<String>, source_url: String) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-am".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut title = String::new();
                let mut tracks = Vec::new();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    if let Ok(resp) = client.get(&am_url, Duration::from_secs(12)) {
                        if resp.status == 200 {
                            let (t, trks) = parse_apple_music_html(&resp.body);
                            title = t;
                            tracks = trks;
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title,
                    tracks,
                });
            })
            .ok();
    }

    fn spawn_import_nct(&mut self, nct_url: String, target_playlist_id: Option<String>, source_url: String) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-nct".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut title = String::new();
                let mut tracks = Vec::new();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    if let Ok(resp) = client.get(&nct_url, Duration::from_secs(12)) {
                        if resp.status == 200 {
                            let (t, trks) = parse_nct_playlist_html(&resp.body);
                            title = t;
                            tracks = trks;
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title,
                    tracks,
                });
            })
            .ok();
    }

    fn spawn_import_spotify(&mut self, sp_ref: SpotifyRef, target_playlist_id: Option<String>, source_url: String) {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-sp".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let (title, tracks) = match fetch_spotify_embed(&sp_ref) {
                    Some(parsed) => {
                        let name = if parsed.title.trim().is_empty() {
                            "Spotify Playlist".to_string()
                        } else {
                            parsed.title
                        };
                        (name, parsed.tracks)
                    }
                    None => (String::new(), Vec::new()),
                };
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title,
                    tracks,
                });
            })
            .ok();
    }

    fn spawn_import_playlist(&mut self, browse_id: String, target_playlist_id: Option<String>, source_url: String) {
        let lang = i18n::lang();
        let auth = self.yt_auth.clone();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-import-pl".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let body = build_browse_body(&browse_id, lang);
                let mut parsed = notchneik_core::ytmusic::BrowseResult::default();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    if let Ok(resp) = ytm_post_json(&client, YTM_BROWSE_URL, &body, auth.as_ref()) {
                        if resp.status == 200 {
                            parsed = parse_browse_result(&resp.body);
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::PlaylistImported {
                    target_playlist_id,
                    source_url,
                    title: parsed.title,
                    tracks: parsed.tracks,
                });
            })
            .ok();
    }

    fn spawn_recommendations_for(&mut self, seed_track: &HubTrack, shuffle_pick: bool) {
        self.reco_gen = self.reco_gen.wrapping_add(1);
        let gen = self.reco_gen;
        self.recommendations_loading = true;
        self.push_full_state();

        let video_id = if seed_track.source == TrackSource::YtMusic && !seed_track.video_id.is_empty() {
            Some(seed_track.video_id.clone())
        } else {
            self.lib
                .history
                .iter()
                .rev()
                .find(|h| h.track.source == TrackSource::YtMusic && !h.track.video_id.is_empty())
                .map(|h| h.track.video_id.clone())
        };
        let query_fallback = format!("{} {}", seed_track.artist, seed_track.title);
        let local_pool: Vec<HubTrack> = self.lib.local_tracks.iter().take(12).cloned().collect();
        let lang = i18n::lang();
        let rng = self.next_rand() as usize;
        let tx = self.tx.clone();

        std::thread::Builder::new()
            .name("notchneik-musichub-reco".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut candidates = Vec::new();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    if let Some(vid) = video_id {
                        let body = build_next_body(&vid, lang);
                        if let Ok(resp) = client.post_json_with_headers(
                            YTM_NEXT_URL,
                            &body,
                            &[("Origin", "https://music.youtube.com"), ("Referer", "https://music.youtube.com/")],
                            Duration::from_secs(8),
                        ) {
                            if resp.status == 200 {
                                candidates = parse_next_tracks(&resp.body, &vid);
                            }
                        }
                    }
                    if candidates.is_empty() && !query_fallback.trim().is_empty() {
                        let body = build_search_body(&query_fallback, YtSearchFilter::Songs, lang);
                        if let Ok(resp) = client.post_json_with_headers(
                            YTM_SEARCH_URL,
                            &body,
                            &[("Origin", "https://music.youtube.com"), ("Referer", "https://music.youtube.com/")],
                            Duration::from_secs(8),
                        ) {
                            if resp.status == 200 {
                                candidates = parse_search_songs(&resp.body);
                            }
                        }
                    }
                }
                if candidates.is_empty() {
                    candidates = local_pool;
                } else if shuffle_pick && candidates.len() > 6 {
                    let shift = (rng % (candidates.len() - 4)).max(1);
                    candidates.rotate_left(shift);
                }
                let _ = tx.send(WorkerMsg::RecommendationsDone { gen, candidates });
            })
            .ok();
    }

    fn spawn_home_discovery(&mut self, mood_id: String, custom_query: String) {
        self.mood_loading = true;
        self.push_full_state();

        let hour = crate::clock::local_now().hour;
        let query = if !custom_query.trim().is_empty() {
            custom_query
        } else if mood_id == "vpop" {
            t!("top vpop hits", "nhạc trẻ vpop hot hiện nay").to_string()
        } else {
            match hour {
                5..=11 => t!("morning acoustic chill", "nhạc acoustic chill buổi sáng").to_string(),
                12..=17 => t!("afternoon lofi chill", "lofi chill việt nhẹ nhàng").to_string(),
                18..=22 => t!("evening indie chill", "nhạc indie việt chill buổi tối").to_string(),
                _ => t!("late night ambient chill", "nhạc đêm khuya nhẹ nhàng sâu lắng").to_string(),
            }
        };
        let lang = i18n::lang();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-discover".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let mut tracks = Vec::new();
                if let Ok(client) = Client::new(WEB_REMIX_UA) {
                    let body = build_search_body(&query, YtSearchFilter::Songs, lang);
                    if let Ok(resp) = client.post_json_with_headers(
                        YTM_SEARCH_URL,
                        &body,
                        &[("Origin", "https://music.youtube.com"), ("Referer", "https://music.youtube.com/")],
                        Duration::from_secs(8),
                    ) {
                        if resp.status == 200 {
                            tracks = parse_search_songs(&resp.body);
                        }
                    }
                }
                let _ = tx.send(WorkerMsg::DiscoveryDone { mood_id, tracks });
            })
            .ok();
    }

    fn spawn_local_scan(&mut self) {
        if self.local_scanning {
            return;
        }
        self.local_scanning = true;
        self.push_full_state();
        let folders = self.lib.local_folders.clone();
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("notchneik-musichub-scan".into())
            .spawn(move || {
                super::background_thread();
                let tracks = scan_local_folders(&folders);
                let _ = tx.send(WorkerMsg::LocalScanDone(tracks));
            })
            .ok();
    }

    fn rebuild_local_art_map(&self) {
        if let Ok(mut map) = self.local_art_map.lock() {
            map.clear();
            for t in &self.lib.local_tracks {
                if t.has_local_art && !t.file_path.is_empty() {
                    map.insert(t.id.clone(), t.file_path.clone());
                }
            }
            for t in &self.lib.liked {
                if t.source == TrackSource::Local && t.has_local_art && !t.file_path.is_empty() {
                    map.entry(t.id.clone()).or_insert_with(|| t.file_path.clone());
                }
            }
            for h in &self.lib.history {
                if h.track.source == TrackSource::Local && h.track.has_local_art && !h.track.file_path.is_empty() {
                    map.entry(h.track.id.clone()).or_insert_with(|| h.track.file_path.clone());
                }
            }
        }
    }

    fn decorate_track(&self, track: &mut HubTrack) {
        if track.source == TrackSource::Local && track.has_local_art {
            track.thumbnail_url = format!("{}/art/{}?t={}", self.base_url, urlenc::encode(&track.id), self.token);
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.toast = Some((msg.to_string(), Instant::now() + Duration::from_millis(2600)));
    }

    fn mark_dirty(&mut self) {
        self.lib_dirty = true;
    }

    fn flush_library_now(&mut self) {
        if !self.lib_dirty || !self.lib_writable {
            self.lib_dirty = false;
            return;
        }
        self.lib_dirty = false;
        self.last_save = Instant::now();
        if let Err(e) = save_json_atomic(&paths::musichub_path(), &self.lib) {
            crate::pwarn!("musichub: failed saving musichub.json ({e})");
        }
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.rng_seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_seed = x;
        x
    }

    fn shuffle_vec<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next_rand() as usize) % (i + 1);
            items.swap(i, j);
        }
    }
}

// ------------------------------------------------------------ Khởi tạo WasapiPlayer & Giải mã luồng YouTube

fn init_wasapi_player(tx: &Sender<WorkerMsg>) -> Option<WasapiPlayer> {
    let tx_ev = tx.clone();
    match WasapiPlayer::start(move |ev| {
        let msg = match ev {
            PlayerEvent::Opened { duration_s } => WorkerMsg::PlayerOpened { duration_s },
            PlayerEvent::Ended => WorkerMsg::PlayerEnded,
            PlayerEvent::Failed(e) => WorkerMsg::PlayerFailed(e),
        };
        let _ = tx_ev.send(msg);
    }) {
        Ok(p) => Some(p),
        Err(e) => {
            crate::pwarn!("musichub: WasapiPlayer unavailable ({e})");
            None
        }
    }
}

fn fetch_cached_visitor_data() -> Option<String> {
    let lock = VISITOR_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some((ref tok, exp)) = *guard {
            if Instant::now() < exp {
                return Some(tok.clone());
            }
        }
    }
    let client = Client::new(WEB_REMIX_UA).ok()?;
    let resp = client.get(YTM_SW_DATA_URL, Duration::from_secs(5)).ok()?;
    if resp.status != 200 {
        return None;
    }
    let tok = extract_visitor_data(&resp.body)?;
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((tok.clone(), Instant::now() + VISITOR_TTL));
    }
    Some(tok)
}

fn invalidate_visitor_data() {
    if let Some(lock) = VISITOR_CACHE.get() {
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
        }
    }
}

const STREAM_CHUNK_SIZE: u64 = 256 * 1024;
const FULL_CACHE_LIMIT_BYTES: u64 = 16 * 1024 * 1024;
const PREFETCH_AHEAD_CHUNKS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RangeMode {
    /// Gắn `&range=start-end` vào URL (YouTube `googlevideo.com`).
    QueryParam,
    /// Dùng HTTP header chuẩn `Range: bytes=start-end` (Zing MP3, SoundCloud, v.v.).
    HttpHeader,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChunkState {
    Empty,
    Fetching,
    Ready,
    Failed,
}

struct ProgressiveState {
    chunks: Vec<ChunkState>,
    priority: Option<usize>,
    playhead: usize,
    cancelled: bool,
    cache_saved: bool,
    writer: fs::File,
}

/// Đánh dấu tệp tạm là sparse file trên NTFS (best-effort) để `set_len(total_len)` +
/// ghi tại cuối tệp (khi `symphonia` đọc `moov`/tag cuối bài dài > 50 MB) không bị
/// Windows zero-fill đồng bộ cả trăm MB gây khựng lúc mở bài.
fn try_mark_sparse(file: &fs::File) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
    let mut bytes_returned: u32 = 0;
    unsafe {
        let _ = DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            None,
            0,
            None,
            0,
            Some(&mut bytes_returned),
            None,
        );
    }
}

/// Nguồn phát trực tuyến theo đoạn (Progressive HTTP Range `MediaSource`):
/// - Chỉ cần tải xong đoạn đầu tiên (256 KB, ~150ms) là `WasapiPlayer` phát ngay lập tức
///   dù bài hát dài 3 phút hay 3 tiếng!
/// - Các luồng nền tự động tải trước 10 đoạn (~2.5 MB) phía trước con trỏ phát; khi người dùng
///   tua tới bất kỳ vị trí nào, đoạn tại vị trí tua được ưu tiên tải ngay tức thì.
/// - Bài ngắn/vừa (≤ 16 MB) được tự động lưu nguyên vẹn vào bộ nhớ đệm đĩa để lần sau phát 0ms.
struct ProgressiveHttpSource {
    total_len: u64,
    pos: u64,
    reader: fs::File,
    temp_path: PathBuf,
    shared: Arc<(Mutex<ProgressiveState>, Condvar)>,
}

impl ProgressiveHttpSource {
    fn start(
        url: String,
        user_agent: String,
        range_mode: RangeMode,
        total_len: u64,
        chunk0: &[u8],
        cache_path: PathBuf,
        ext: &'static str,
    ) -> Result<Self, String> {
        let num_chunks = total_len.div_ceil(STREAM_CHUNK_SIZE).max(1) as usize;
        if let Some(parent) = cache_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let temp_path = cache_path.with_extension(format!("stream.{nonce}.{ext}"));

        let mut writer = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&temp_path)
            .map_err(|e| format!("create stream temp file: {e}"))?;
        if total_len > FULL_CACHE_LIMIT_BYTES {
            try_mark_sparse(&writer);
        }
        writer.set_len(total_len).map_err(|e| format!("set_len: {e}"))?;
        writer.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        writer.write_all(chunk0).map_err(|e| e.to_string())?;
        let _ = writer.flush();

        let reader = fs::File::open(&temp_path).map_err(|e| format!("open stream reader: {e}"))?;

        let mut chunks = vec![ChunkState::Empty; num_chunks];
        let ready_chunks = (chunk0.len() as u64 / STREAM_CHUNK_SIZE).max(1) as usize;
        for c in chunks.iter_mut().take(ready_chunks.min(num_chunks)) {
            *c = ChunkState::Ready;
        }
        let full_cache = total_len <= FULL_CACHE_LIMIT_BYTES;

        let shared = Arc::new((
            Mutex::new(ProgressiveState {
                chunks,
                priority: None,
                playhead: 0,
                cancelled: false,
                cache_saved: false,
                writer,
            }),
            Condvar::new(),
        ));

        let worker_count = if num_chunks <= 2 {
            1
        } else if num_chunks <= 8 {
            2
        } else {
            3
        };
        for w_idx in 0..worker_count {
            let shared_bg = Arc::clone(&shared);
            let url_bg = url.clone();
            let ua_bg = user_agent.clone();
            let temp_bg = temp_path.clone();
            let cache_bg = cache_path.clone();
            let _ = std::thread::Builder::new()
                .name(format!("notchneik-stream-dl-{w_idx}"))
                .spawn(move || {
                    super::background_thread();
                    let _mta = http::MtaGuard::new();
                    let Ok(client) = Client::new(&ua_bg) else { return };
                    loop {
                        let next_idx = {
                            let (lock, cvar) = &*shared_bg;
                            let mut st = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            loop {
                                if st.cancelled {
                                    return;
                                }
                                if let Some(idx) = pick_next_chunk(&st, full_cache) {
                                    st.chunks[idx] = ChunkState::Fetching;
                                    if st.priority == Some(idx) {
                                        st.priority = None;
                                    }
                                    break Some(idx);
                                }
                                // Nếu là bài ≤ 16 MB và đã tải xong hết, kết thúc luồng nền.
                                if full_cache && st.chunks.iter().all(|c| *c == ChunkState::Ready || *c == ChunkState::Failed) {
                                    break None;
                                }
                                let (g, _) = match cvar.wait_timeout(st, Duration::from_millis(400)) {
                                    Ok(r) => r,
                                    Err(_) => return,
                                };
                                st = g;
                            }
                        };

                        let Some(idx) = next_idx else { return };
                        let start = idx as u64 * STREAM_CHUNK_SIZE;
                        let end = ((idx as u64 + 1) * STREAM_CHUNK_SIZE - 1).min(total_len.saturating_sub(1));
                        let expected = (end - start + 1) as usize;

                        let mut got_bytes: Option<Vec<u8>> = None;
                        for _attempt in 0..2 {
                            let fetched = match range_mode {
                                RangeMode::QueryParam => {
                                    let seg_url = format!("{url_bg}&range={start}-{end}");
                                    client.get_bytes(&seg_url, Duration::from_secs(12), STREAM_CHUNK_SIZE + 65_536)
                                }
                                RangeMode::HttpHeader => client
                                    .get_range_bytes(&url_bg, start, end, Duration::from_secs(12), STREAM_CHUNK_SIZE + 65_536)
                                    .map(|(code, bytes, _)| (code, bytes)),
                            };
                            if let Ok((code, bytes)) = fetched {
                                if matches!(code, 200 | 206) && !bytes.is_empty() {
                                    got_bytes = Some(bytes);
                                    break;
                                }
                            }
                        }

                        let mut should_save_cache = false;
                        {
                            let (lock, cvar) = &*shared_bg;
                            if let Ok(mut st) = lock.lock() {
                                if st.cancelled {
                                    return;
                                }
                                if let Some(bytes) = got_bytes {
                                    let slice = &bytes[..bytes.len().min(expected)];
                                    if st.writer.seek(SeekFrom::Start(start)).is_ok() && st.writer.write_all(slice).is_ok() {
                                        let _ = st.writer.flush();
                                        st.chunks[idx] = ChunkState::Ready;
                                        if full_cache && !st.cache_saved && st.chunks.iter().all(|c| *c == ChunkState::Ready) {
                                            st.cache_saved = true;
                                            should_save_cache = true;
                                        }
                                    } else {
                                        st.chunks[idx] = ChunkState::Failed;
                                    }
                                } else {
                                    st.chunks[idx] = ChunkState::Failed;
                                }
                                cvar.notify_all();
                            }
                        }

                        if should_save_cache {
                            let tmp_done = cache_bg.with_extension(format!("done.tmp.{ext}"));
                            if fs::copy(&temp_bg, &tmp_done).is_ok() {
                                let _ = fs::remove_file(&cache_bg);
                                let _ = fs::rename(&tmp_done, &cache_bg);
                            }
                        }
                    }
                });
        }

        Ok(Self {
            total_len,
            pos: 0,
            reader,
            temp_path,
            shared,
        })
    }

    fn wait_for_chunk(&self, idx: usize) -> std::io::Result<()> {
        let (lock, cvar) = &*self.shared;
        let mut st = lock.lock().map_err(|_| std::io::Error::other("stream lock poisoned"))?;
        if idx >= st.chunks.len() {
            return Ok(());
        }
        st.playhead = idx;
        if st.chunks[idx] == ChunkState::Ready {
            cvar.notify_all();
            return Ok(());
        }
        if st.chunks[idx] == ChunkState::Failed {
            // Thử tải lại đoạn vừa lỗi nếu người dùng đang đọc đúng đoạn đó.
            st.chunks[idx] = ChunkState::Empty;
        }
        st.priority = Some(idx);
        cvar.notify_all();

        let deadline = Instant::now() + Duration::from_secs(18);
        while !st.cancelled && st.chunks[idx] != ChunkState::Ready {
            if st.chunks[idx] == ChunkState::Failed {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    format!("stream chunk {idx} failed"),
                ));
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("stream chunk {idx} timed out"),
                ));
            };
            let (g, _) = cvar
                .wait_timeout(st, rem.min(Duration::from_millis(250)))
                .map_err(|_| std::io::Error::other("stream condvar poisoned"))?;
            st = g;
        }
        if st.cancelled {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stream cancelled"));
        }
        Ok(())
    }
}

fn pick_next_chunk(st: &ProgressiveState, full_cache: bool) -> Option<usize> {
    if let Some(p) = st.priority {
        if p < st.chunks.len() && st.chunks[p] == ChunkState::Empty {
            return Some(p);
        }
    }
    let end = (st.playhead + PREFETCH_AHEAD_CHUNKS).min(st.chunks.len());
    for (i, state) in st.chunks.iter().enumerate().take(end).skip(st.playhead) {
        if *state == ChunkState::Empty {
            return Some(i);
        }
    }
    if full_cache {
        for (i, state) in st.chunks.iter().enumerate() {
            if *state == ChunkState::Empty {
                return Some(i);
            }
        }
    }
    None
}

impl Read for ProgressiveHttpSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.total_len || buf.is_empty() {
            return Ok(0);
        }
        let chunk_idx = (self.pos / STREAM_CHUNK_SIZE) as usize;
        self.wait_for_chunk(chunk_idx)?;

        let chunk_end = ((chunk_idx as u64 + 1) * STREAM_CHUNK_SIZE).min(self.total_len);
        let max_read = (chunk_end - self.pos).min(buf.len() as u64) as usize;
        self.reader.seek(SeekFrom::Start(self.pos))?;
        let n = self.reader.read(&mut buf[..max_read])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for ProgressiveHttpSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(o) => o as i64,
            SeekFrom::End(o) => self.total_len as i64 + o,
            SeekFrom::Current(o) => self.pos as i64 + o,
        };
        if next < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "negative seek position"));
        }
        self.pos = (next as u64).min(self.total_len);
        Ok(self.pos)
    }
}

impl MediaSource for ProgressiveHttpSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.total_len)
    }
}

impl Drop for ProgressiveHttpSource {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.cancelled = true;
            cvar.notify_all();
        }
        let path = self.temp_path.clone();
        // Đợi các luồng tải nền thả handle rồi dọn tệp tạm.
        let _ = std::thread::Builder::new().name("notchneik-stream-cleanup".into()).spawn(move || {
            std::thread::sleep(Duration::from_millis(350));
            let _ = fs::remove_file(path);
        });
    }
}

/// Nguồn phát trực tuyến HLS theo đoạn (dành cho bản nhạc/mix dài trên SoundCloud).
/// Chỉ cần tải xong vài đoạn đầu (~30 giây âm thanh) là phát ngay, các luồng nền tải tiếp theo cửa sổ trượt.
struct HlsStreamState {
    segments: Vec<Option<Vec<u8>>>,
    failed: Vec<bool>,
    fetching: Vec<bool>,
    cursor_seg: usize,
    cancelled: bool,
}

struct ProgressiveHlsSource {
    shared: Arc<(Mutex<HlsStreamState>, Condvar)>,
    total_segs: usize,
    cur_seg: usize,
    cur_buf: Vec<u8>,
    cur_off: usize,
}

impl ProgressiveHlsSource {
    fn start(urls: Vec<String>, initial_ready: Vec<(usize, Vec<u8>)>) -> Self {
        let total_segs = urls.len();
        let mut segments = vec![None; total_segs];
        for (i, bytes) in initial_ready {
            if i < total_segs {
                segments[i] = Some(bytes);
            }
        }
        let shared = Arc::new((
            Mutex::new(HlsStreamState {
                segments,
                failed: vec![false; total_segs],
                fetching: vec![false; total_segs],
                cursor_seg: 0,
                cancelled: false,
            }),
            Condvar::new(),
        ));

        let urls_arc = Arc::new(urls);
        let worker_count = 3.min(total_segs.max(1));
        for w_idx in 0..worker_count {
            let shared_bg = Arc::clone(&shared);
            let u_bg = Arc::clone(&urls_arc);
            let _ = std::thread::Builder::new()
                .name(format!("notchneik-hls-dl-{w_idx}"))
                .spawn(move || {
                    super::background_thread();
                    let _mta = http::MtaGuard::new();
                    let Ok(client) = Client::new(WEB_REMIX_UA) else { return };
                    const HLS_PREFETCH_WINDOW: usize = 8;
                    loop {
                        let next_i = {
                            let (lock, cvar) = &*shared_bg;
                            let mut st = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            loop {
                                if st.cancelled {
                                    return;
                                }
                                let end = (st.cursor_seg + HLS_PREFETCH_WINDOW).min(u_bg.len());
                                let pick = (st.cursor_seg..end).find(|&i| st.segments[i].is_none() && !st.fetching[i] && !st.failed[i]);
                                if let Some(idx) = pick {
                                    st.fetching[idx] = true;
                                    break Some(idx);
                                }
                                if st.cursor_seg >= u_bg.len() {
                                    break None;
                                }
                                let all_done = (st.cursor_seg..u_bg.len()).all(|i| st.segments[i].is_some() || st.failed[i]);
                                if all_done {
                                    break None;
                                }
                                let (g, _) = match cvar.wait_timeout(st, Duration::from_millis(300)) {
                                    Ok(r) => r,
                                    Err(_) => return,
                                };
                                st = g;
                            }
                        };

                        let Some(idx) = next_i else { return };
                        let mut got = None;
                        for _ in 0..2 {
                            if let Ok((sc, b)) = client.get_bytes(&u_bg[idx], Duration::from_secs(12), 4 * 1024 * 1024) {
                                if matches!(sc, 200 | 206) && !b.is_empty() {
                                    got = Some(b);
                                    break;
                                }
                            }
                        }
                        let (lock, cvar) = &*shared_bg;
                        if let Ok(mut st) = lock.lock() {
                            st.fetching[idx] = false;
                            if let Some(b) = got {
                                st.segments[idx] = Some(b);
                            } else {
                                st.failed[idx] = true;
                            }
                            cvar.notify_all();
                        }
                    }
                });
        }

        Self {
            shared,
            total_segs,
            cur_seg: 0,
            cur_buf: Vec::new(),
            cur_off: 0,
        }
    }
}

impl Read for ProgressiveHlsSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.cur_off < self.cur_buf.len() {
                let avail = self.cur_buf.len() - self.cur_off;
                let n = avail.min(buf.len());
                buf[..n].copy_from_slice(&self.cur_buf[self.cur_off..self.cur_off + n]);
                self.cur_off += n;
                return Ok(n);
            }
            if self.cur_seg >= self.total_segs {
                return Ok(0);
            }
            let idx = self.cur_seg;
            let (lock, cvar) = &*self.shared;
            let mut st = lock.lock().map_err(|_| std::io::Error::other("hls lock poisoned"))?;
            st.cursor_seg = idx;
            cvar.notify_all();

            let deadline = Instant::now() + Duration::from_secs(18);
            while !st.cancelled && st.segments[idx].is_none() && !st.failed[idx] {
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!("hls segment {idx} timed out"),
                    ));
                };
                let (g, _) = cvar
                    .wait_timeout(st, rem.min(Duration::from_millis(250)))
                    .map_err(|_| std::io::Error::other("hls condvar poisoned"))?;
                st = g;
            }
            if st.cancelled {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "hls cancelled"));
            }
            if let Some(seg) = st.segments[idx].take() {
                self.cur_buf = seg;
                self.cur_off = 0;
                self.cur_seg += 1;
                st.cursor_seg = self.cur_seg;
                cvar.notify_all();
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    format!("hls segment {idx} failed"),
                ));
            }
        }
    }
}

impl Seek for ProgressiveHlsSource {
    fn seek(&mut self, _pos: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "hls stream is not seekable"))
    }
}

impl MediaSource for ProgressiveHlsSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl Drop for ProgressiveHlsSource {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.cancelled = true;
            cvar.notify_all();
        }
    }
}

static LAST_WORKING_YT_PROFILE: OnceLock<Mutex<Option<PlayerProfile>>> = OnceLock::new();

fn ordered_yt_profiles() -> Vec<PlayerProfile> {
    let preferred = LAST_WORKING_YT_PROFILE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g);
    let mut list = Vec::with_capacity(PlayerProfile::ALL.len());
    if let Some(p) = preferred {
        list.push(p);
    }
    for p in PlayerProfile::ALL {
        if !list.contains(&p) {
            list.push(p);
        }
    }
    list
}

fn remember_working_yt_profile(profile: PlayerProfile) {
    if let Ok(mut g) = LAST_WORKING_YT_PROFILE.get_or_init(|| Mutex::new(None)).lock() {
        *g = Some(profile);
    }
}

fn resolve_ytmusic_stream(video_id: &str) -> Result<ResolvedAudio, String> {
    let vid: String = video_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if vid.is_empty() {
        return Err("empty video_id".into());
    }

    let cache_dir = paths::audio_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    let cached_m4a = cache_dir.join(format!("{vid}.m4a"));
    if cached_m4a.is_file() && cached_m4a.metadata().map(|m| m.len() > 32_768).unwrap_or(false) {
        return Ok(ResolvedAudio::File(cached_m4a));
    }
    prune_audio_cache_dir(&cache_dir, 20);

    let mut visitor_data = fetch_cached_visitor_data();
    let mut last_err = String::new();
    let profiles = ordered_yt_profiles();

    for attempt in 0..2 {
        for &profile in &profiles {
            let Ok(client) = Client::new(profile.user_agent()) else {
                continue;
            };
            let body = profile.build_player_body(&vid, visitor_data.as_deref());
            let mut headers = vec![("X-YouTube-Client-Name", profile.client_name_header())];
            if let Some(ref vd) = visitor_data {
                headers.push(("X-Goog-Visitor-Id", vd.as_str()));
            }
            match client.post_json_with_headers(YT_PLAYER_URL, &body, &headers, Duration::from_secs(8)) {
                Ok(resp) if resp.status == 200 => match parse_player_audio_stream(&resp.body) {
                    Ok(stream) if stream.content_length > 0 => {
                        let t0 = Instant::now();
                        let end0 = (STREAM_CHUNK_SIZE - 1).min(stream.content_length.saturating_sub(1));
                        let seg0_url = format!("{}&range=0-{end0}", stream.url);
                        // YouTube thường cho tải 1 MB đầu hoặc probe 1 KB nhưng chặn HTTP 403 từ mốc ~2 MB trở đi
                        // ở các hồ sơ ANDROID/IOS. Vì vậy luôn probe 64 KB tại mốc >= 2 MB (hoặc cuối bài nếu bài 1–2 MB)
                        // song song với chunk 0 để loại bỏ ngay hồ sơ bị chặn trên cả bài ngắn lẫn bài dài.
                        let need_probe = stream.content_length > 4 * STREAM_CHUNK_SIZE;
                        let probe_len: u64 = 65_536;
                        let p_start = if stream.content_length > 2 * 1024 * 1024 + probe_len {
                            2 * 1024 * 1024
                        } else {
                            stream.content_length.saturating_sub(probe_len)
                        };
                        let p_end = (p_start + probe_len - 1).min(stream.content_length.saturating_sub(1));
                        let probe_url = format!("{}&range={p_start}-{p_end}", stream.url);
                        let ua = profile.user_agent();

                        // Tải song song chunk 0 (256 KB) và kiểm tra 64 KB ở mốc 2 MB để cắt bỏ 1 vòng RTT tuần tự.
                        let (chunk0_res, probe_ok) = std::thread::scope(|s| {
                            let h_probe = if need_probe {
                                Some(s.spawn(move || {
                                    let _mta = http::MtaGuard::new();
                                    let Ok(c) = Client::new(ua) else {
                                        return Err("probe client".to_string());
                                    };
                                    match c.get_bytes(&probe_url, Duration::from_secs(6), probe_len + 16_384) {
                                        Ok((pcode, pbytes)) if matches!(pcode, 200 | 206) && pbytes.len() >= 4096 => Ok(()),
                                        Ok((pcode, _)) => Err(format!("2MB probe HTTP {pcode}")),
                                        Err(e) => Err(format!("2MB probe: {e}")),
                                    }
                                }))
                            } else {
                                None
                            };
                            let c0 = client.get_bytes(&seg0_url, Duration::from_secs(10), STREAM_CHUNK_SIZE + 65_536);
                            let p_res = match h_probe {
                                Some(h) => h.join().unwrap_or(Err("probe panicked".to_string())),
                                None => Ok(()),
                            };
                            (c0, p_res)
                        });

                        match chunk0_res {
                            Ok((code, chunk0)) if matches!(code, 200 | 206) && chunk0.len() >= 16_384 => {
                                if let Err(pe) = probe_ok {
                                    last_err = format!("{profile:?} {pe}");
                                    continue;
                                }
                                let ext = if stream.clean_mime.contains("webm") { "webm" } else { "m4a" };
                                let cache_path = cache_dir.join(format!("{vid}.{ext}"));
                                // Bài cực ngắn gọn trong 1 đoạn: lưu thẳng bộ nhớ đệm.
                                if stream.content_length <= STREAM_CHUNK_SIZE {
                                    let tmp = cache_path.with_extension(format!("part.{ext}"));
                                    if fs::write(&tmp, &chunk0).is_ok() {
                                        let _ = fs::remove_file(&cache_path);
                                        if fs::rename(&tmp, &cache_path).is_ok() {
                                            remember_working_yt_profile(profile);
                                            return Ok(ResolvedAudio::File(cache_path));
                                        }
                                    }
                                }
                                let dur_s = crate::services::wasapi_player::parse_mp4_mvhd_duration(&chunk0)
                                    .filter(|d| *d > 0.5)
                                    .unwrap_or(stream.duration_s as f64);
                                match ProgressiveHttpSource::start(
                                    stream.url,
                                    profile.user_agent().to_string(),
                                    RangeMode::QueryParam,
                                    stream.content_length,
                                    &chunk0,
                                    cache_path,
                                    ext,
                                ) {
                                    Ok(src) => {
                                        remember_working_yt_profile(profile);
                                        crate::pinfo!(
                                            "musichub: streaming {vid} ({profile:?}, itag={}, total={} KB, chunk0 ready in {} ms)",
                                            stream.itag,
                                            stream.content_length / 1024,
                                            t0.elapsed().as_millis()
                                        );
                                        return Ok(ResolvedAudio::Stream {
                                            source: Box::new(src),
                                            duration_s: dur_s,
                                            ext,
                                        });
                                    }
                                    Err(e) => last_err = format!("{profile:?} stream init: {e}"),
                                }
                            }
                            Ok((code, _)) => last_err = format!("{profile:?} chunk0 HTTP {code}"),
                            Err(e) => last_err = format!("{profile:?} chunk0: {e}"),
                        }
                    }
                    Ok(_) => last_err = format!("{profile:?}: missing contentLength"),
                    Err(e) => last_err = format!("{profile:?}: {e}"),
                },
                Ok(resp) => last_err = format!("{profile:?}: HTTP {}", resp.status),
                Err(e) => last_err = format!("{profile:?}: {e}"),
            }
        }
        if attempt == 0 {
            invalidate_visitor_data();
            visitor_data = fetch_cached_visitor_data();
        }
    }

    if let Ok(resolved) = resolve_via_ytdlp_stream_or_file(&vid) {
        return Ok(resolved);
    }

    Err(tf!("Stream unavailable ({})", "Không lấy được luồng phát ({})", last_err))
}

fn run_ytdlp_get_url(exe: &std::path::Path, target: &str) -> Option<String> {
    let out = ProcessCommand::new(exe)
        .args([
            "-g",
            "-f",
            "140/bestaudio[ext=m4a]/bestaudio",
            "--no-playlist",
            "--no-warnings",
            "--",
            target,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("https://") || l.starts_with("http://"))
        .map(ToString::to_string)
}

fn extract_clen_from_url(url: &str) -> Option<u64> {
    let (_, query) = url.split_once('?')?;
    for kv in query.split('&') {
        if let Some(val) = kv.strip_prefix("clen=") {
            if let Ok(n) = val.parse::<u64>() {
                return Some(n);
            }
        }
    }
    None
}

/// Ưu tiên lấy URL trực tiếp bằng `yt-dlp -g` rồi phát streaming theo đoạn (~2 giây cho cả bài dài 2 tiếng),
/// chỉ rơi về tải nguyên tệp về đĩa nếu URL trực tiếp không lấy/phát được.
fn resolve_via_ytdlp_stream_or_file(video_id: &str) -> Result<ResolvedAudio, String> {
    let vid: String = video_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if vid.is_empty() {
        return Err("empty video_id".into());
    }
    let cache_dir = paths::audio_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    for ext in ["m4a", "webm"] {
        let p = cache_dir.join(format!("{vid}.{ext}"));
        if p.is_file() && p.metadata().map(|m| m.len() > 32_768).unwrap_or(false) {
            return Ok(ResolvedAudio::File(p));
        }
    }

    if let Ok(exe) = find_or_download_ytdlp() {
        let target = format!("https://www.youtube.com/watch?v={vid}");
        let mut direct_url = run_ytdlp_get_url(&exe, &target);
        if direct_url.is_none() {
            if let Some(updated_exe) = maybe_update_managed_ytdlp() {
                direct_url = run_ytdlp_get_url(&updated_exe, &target);
            }
        }
        if let Some(url) = direct_url {
            if let Ok(client) = Client::new(WEB_REMIX_UA) {
                let clen_hint = extract_clen_from_url(&url);
                let end0 = match clen_hint {
                    Some(len) if len > 0 => (STREAM_CHUNK_SIZE - 1).min(len.saturating_sub(1)),
                    _ => STREAM_CHUNK_SIZE - 1,
                };
                let range_mode = if url.contains("googlevideo.com") {
                    RangeMode::QueryParam
                } else {
                    RangeMode::HttpHeader
                };
                let first_chunk = match range_mode {
                    RangeMode::QueryParam => {
                        let seg0 = format!("{url}&range=0-{end0}");
                        client
                            .get_bytes(&seg0, Duration::from_secs(10), STREAM_CHUNK_SIZE + 65_536)
                            .map(|(code, bytes)| (code, bytes, clen_hint))
                    }
                    RangeMode::HttpHeader => client.get_range_bytes(&url, 0, end0, Duration::from_secs(10), STREAM_CHUNK_SIZE + 65_536),
                };
                if let Ok((code, chunk0, total_opt)) = first_chunk {
                    if matches!(code, 200 | 206) && chunk0.len() >= 16_384 {
                        let total_len = total_opt.or(clen_hint).unwrap_or(chunk0.len() as u64);
                        let ext = if url.contains("mime=audio%2Fwebm") || url.contains("mime=audio/webm") {
                            "webm"
                        } else {
                            "m4a"
                        };
                        let cache_path = cache_dir.join(format!("{vid}.{ext}"));
                        if total_len > STREAM_CHUNK_SIZE {
                            let dur_s = crate::services::wasapi_player::parse_mp4_mvhd_duration(&chunk0).unwrap_or(0.0);
                            if let Ok(src) =
                                ProgressiveHttpSource::start(url, WEB_REMIX_UA.to_string(), range_mode, total_len, &chunk0, cache_path, ext)
                            {
                                crate::pinfo!("musichub: streaming {vid} via yt-dlp direct URL (total={} KB)", total_len / 1024);
                                return Ok(ResolvedAudio::Stream {
                                    source: Box::new(src),
                                    duration_s: dur_s,
                                    ext,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let path = resolve_via_ytdlp_file(&vid)?;
    crate::pinfo!("musichub: stream resolved via yt-dlp cached file");
    Ok(ResolvedAudio::File(PathBuf::from(path)))
}

fn run_ytdlp_download(exe: &std::path::Path, target: &str, tmp_file: &std::path::Path) -> Result<bool, String> {
    let _ = fs::remove_file(tmp_file);
    let out = ProcessCommand::new(exe)
        .args([
            "-f",
            "140/bestaudio[ext=m4a]/bestaudio",
            "--no-playlist",
            "--no-part",
            "--no-warnings",
            "-o",
        ])
        .arg(tmp_file)
        .args(["--", target])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("yt-dlp exec: {e}"))?;
    Ok(out.status.success() && tmp_file.is_file())
}

fn resolve_via_ytdlp_file(video_id: &str) -> Result<String, String> {
    let vid: String = video_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if vid.is_empty() {
        return Err("empty video_id".into());
    }
    let cache_dir = paths::audio_cache_dir();
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let out_file = cache_dir.join(format!("{vid}.m4a"));
    if out_file.is_file() && out_file.metadata().map(|m| m.len() > 32_768).unwrap_or(false) {
        return Ok(out_file.to_string_lossy().into_owned());
    }

    prune_audio_cache_dir(&cache_dir, 12);
    let exe = find_or_download_ytdlp()?;
    let tmp_file = cache_dir.join(format!("{vid}.tmp.m4a"));
    let target = format!("https://www.youtube.com/watch?v={vid}");

    let mut ok = run_ytdlp_download(&exe, &target, &tmp_file)?;
    if !ok {
        let _ = fs::remove_file(&tmp_file);
        // Nếu yt-dlp lỗi (thường do YouTube đổi thuật toán giải mã), tự tải bản mới nhất
        // (tối đa 1 lần mỗi 6 giờ) rồi thử lại ngay mà không cần người dùng cập nhật app.
        if let Some(updated_exe) = maybe_update_managed_ytdlp() {
            ok = run_ytdlp_download(&updated_exe, &target, &tmp_file).unwrap_or(false);
        }
    }

    if !ok {
        let _ = fs::remove_file(&tmp_file);
        return Err("yt-dlp download failed".into());
    }
    let _ = fs::rename(&tmp_file, &out_file);
    if out_file.is_file() {
        Ok(out_file.to_string_lossy().into_owned())
    } else {
        Err("yt-dlp output missing".into())
    }
}

fn prune_audio_cache_dir(dir: &PathBuf, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let m = e.metadata().ok()?.modified().unwrap_or(UNIX_EPOCH);
            Some((m, p))
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, old) in files.into_iter().skip(keep) {
        let _ = fs::remove_file(old);
    }
}

fn download_ytdlp_to(managed: &std::path::Path) -> Result<PathBuf, String> {
    let client = Client::new(WEB_REMIX_UA).map_err(|e| e.to_string())?;
    let (status, bytes) = client
        .get_bytes(YTDLP_RELEASE_URL, Duration::from_secs(60), 30 * 1024 * 1024)
        .map_err(|e| e.to_string())?;
    if status != 200 || bytes.len() < 1024 * 1024 {
        return Err(format!("yt-dlp download failed (HTTP {status})"));
    }
    if let Some(parent) = managed.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = managed.with_extension("exe.tmp");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, managed).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(managed.to_path_buf())
}

fn maybe_update_managed_ytdlp() -> Option<PathBuf> {
    const UPDATE_COOLDOWN: Duration = Duration::from_secs(6 * 3600);
    static LAST_TRY: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    let mut guard = LAST_TRY.get_or_init(|| Mutex::new(None)).lock().ok()?;
    if let Some(at) = *guard {
        if at.elapsed() < UPDATE_COOLDOWN {
            return None;
        }
    }
    let managed = paths::bin_dir().join("yt-dlp.exe");
    if let Ok(meta) = managed.metadata() {
        if let Ok(modified) = meta.modified() {
            if modified.elapsed().is_ok_and(|age| age < UPDATE_COOLDOWN) {
                *guard = Some(Instant::now());
                return None;
            }
        }
    }
    *guard = Some(Instant::now());
    crate::pinfo!("musichub: yt-dlp failed, attempting auto-update from GitHub Releases");
    match download_ytdlp_to(&managed) {
        Ok(path) => {
            crate::pinfo!("musichub: updated yt-dlp.exe successfully");
            Some(path)
        }
        Err(e) => {
            crate::pwarn!("musichub: yt-dlp auto-update failed ({e})");
            None
        }
    }
}

fn find_or_download_ytdlp() -> Result<PathBuf, String> {
    let managed = paths::bin_dir().join("yt-dlp.exe");
    if managed.is_file() {
        return Ok(managed);
    }
    if ProcessCommand::new("yt-dlp.exe")
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(PathBuf::from("yt-dlp.exe"));
    }

    download_ytdlp_to(&managed)
}

fn default_windows_music_dir() -> Option<String> {
    let home = std::env::var_os("USERPROFILE")?;
    let dir = PathBuf::from(home).join("Music");
    dir.is_dir().then(|| dir.to_string_lossy().into_owned())
}

fn lyrics_result_to_dto(track_key: &str, result: &LyricsResult) -> HubLyricsDto {
    match result {
        LyricsResult::Found { lyrics, source } => lyrics_to_dto(track_key, lyrics, source),
        LyricsResult::Instrumental => HubLyricsDto {
            track_key: track_key.to_string(),
            status: "instrumental",
            synced: false,
            source: String::new(),
            lines: Vec::new(),
        },
        LyricsResult::NotFound | LyricsResult::Error(_) => HubLyricsDto {
            track_key: track_key.to_string(),
            status: "not_found",
            synced: false,
            source: String::new(),
            lines: Vec::new(),
        },
    }
}

fn lyrics_to_dto(track_key: &str, lyrics: &Lyrics, source: &str) -> HubLyricsDto {
    let lines = lyrics
        .lines
        .iter()
        .map(|l| LyricLineDto {
            time_s: l.time_s.max(0.0),
            text: l.text.clone(),
            translation: l.translation.clone(),
            words: l
                .words
                .iter()
                .map(|w| LyricWordDto {
                    time_s: w.time_s.max(0.0),
                    duration_s: w.duration_s.max(0.0),
                    text: w.text.clone(),
                })
                .collect(),
        })
        .collect();
    HubLyricsDto {
        track_key: track_key.to_string(),
        status: "found",
        synced: lyrics.synced,
        source: source.to_string(),
        lines,
    }
}

/// Gửi POST JSON tới InnerTube `WEB_REMIX`, tự động đính kèm `Cookie` + `SAPISIDHASH` khi đã đăng nhập.
fn ytm_post_json(client: &Client, url: &str, body: &str, auth: Option<&YtAuthSession>) -> Result<http::Response, http::FetchError> {
    if let Some(a) = auth.filter(|s| s.is_valid()) {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let auth_hdr = build_sapisidhash(&a.sapisid, YTM_ORIGIN, now_secs);
        client.post_json_with_headers(
            url,
            body,
            &[
                ("Origin", YTM_ORIGIN),
                ("X-Origin", YTM_ORIGIN),
                ("Referer", "https://music.youtube.com/"),
                ("X-Goog-AuthUser", "0"),
                ("Authorization", &auth_hdr),
                ("Cookie", &a.cookie),
            ],
            Duration::from_secs(10),
        )
    } else {
        client.post_json_with_headers(
            url,
            body,
            &[("Origin", YTM_ORIGIN), ("Referer", "https://music.youtube.com/")],
            Duration::from_secs(10),
        )
    }
}

// ------------------------------------------------------------ Nguồn Zing MP3 (cấu hình động 100%, không hardcode khóa)

#[derive(Clone)]
struct ZingRuntimeSession {
    cookie: String,
    cfg: ZingClientConfig,
}

fn fetch_cached_zing_session() -> Option<ZingRuntimeSession> {
    static CACHE: OnceLock<Mutex<Option<(ZingRuntimeSession, Instant)>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = cell.lock() {
        if let Some((ref s, at)) = *g {
            if at.elapsed() < Duration::from_secs(25 * 60) {
                return Some(s.clone());
            }
        }
    }

    // 1. Lấy cookie phiên + HTML trang chủ zingmp3.vn trong 1 lượt tải duy nhất
    let out = ProcessCommand::new("curl.exe")
        .args(["-s", "-i", "-m", "12", "-A", WEB_REMIX_UA, "https://zingmp3.vn"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let (hdrs, html_from_curl) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .unwrap_or((raw.as_ref(), ""));
    let mut cookies = Vec::new();
    for line in hdrs.lines() {
        let low = line.to_ascii_lowercase();
        if low.starts_with("set-cookie:") {
            let val = line["set-cookie:".len()..].trim();
            if let Some(pair) = val.split(';').next() {
                let p = pair.trim();
                if !p.is_empty() {
                    cookies.push(p.to_string());
                }
            }
        }
    }
    if cookies.is_empty() {
        crate::pwarn!("musichub: zing session failed (no Set-Cookie from zingmp3.vn)");
        return None;
    }
    let cookie = cookies.join("; ");

    // 2. Lấy cấu hình phiên bản & khóa ký động từ gói JS của trang chủ
    let client = Client::new(WEB_REMIX_UA).ok()?;
    let (bundle_url, version) = extract_zing_bundle_url(html_from_curl).or_else(|| {
        let html = client.get("https://zingmp3.vn", Duration::from_secs(10)).ok()?.body;
        extract_zing_bundle_url(&html)
    })?;

    // Tải trước 512 KB đầu tiên bằng Range (anchor nằm quanh ~100 KB, chỉ mất ~1.5s thay vì tải cả 3 MB)
    let cfg = client
        .get_with_headers(&bundle_url, &[("Range", "bytes=0-524287")], Duration::from_secs(10))
        .ok()
        .filter(|r| r.status == 206 || r.status == 200)
        .and_then(|r| extract_zing_client_config(&r.body, &version))
        .or_else(|| {
            let js = client.get(&bundle_url, Duration::from_secs(30)).ok()?.body;
            extract_zing_client_config(&js, &version)
        })?;

    let session = ZingRuntimeSession { cookie, cfg };
    if let Ok(mut g) = cell.lock() {
        *g = Some((session.clone(), Instant::now()));
    }
    Some(session)
}

fn hmac_sha512_hex(key: &[u8], msg: &[u8]) -> String {
    use sha2::{Digest, Sha512};
    const BLOCK: usize = 128;
    let mut k_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha512::digest(key);
        k_block[..digest.len()].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut i_pad = [0x36u8; BLOCK];
    let mut o_pad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        i_pad[i] ^= k_block[i];
        o_pad[i] ^= k_block[i];
    }
    let mut inner = Sha512::new();
    inner.update(i_pad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha512::new();
    outer.update(o_pad);
    outer.update(inner_hash);
    let res = outer.finalize();
    let mut hex = String::with_capacity(res.len() * 2);
    for b in res {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn zing_sign(secret_key: &str, path: &str, signed_param_str: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(signed_param_str.as_bytes());
    let mut sha_hex = String::with_capacity(64);
    for b in h {
        use std::fmt::Write as _;
        let _ = write!(&mut sha_hex, "{b:02x}");
    }
    let msg = format!("{path}{sha_hex}");
    hmac_sha512_hex(secret_key.as_bytes(), msg.as_bytes())
}

fn fetch_zing_chart(limit: usize) -> Vec<HubTrack> {
    let Some(zs) = fetch_cached_zing_session() else {
        crate::pwarn!("musichub: fetch_zing_chart skipped (no zing session)");
        return Vec::new();
    };
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let ctime = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let param_str = format!("ctime={ctime}version={}", zs.cfg.version);
    let sig = zing_sign(&zs.cfg.secret_key, "/api/v2/page/get/chart-home", &param_str);
    let url = format!(
        "https://zingmp3.vn/api/v2/page/get/chart-home?ctime={ctime}&version={}&sig={sig}&apiKey={}",
        zs.cfg.version, zs.cfg.api_key
    );
    match client.get_with_headers(
        &url,
        &[("Cookie", &zs.cookie), ("Referer", "https://zingmp3.vn/")],
        Duration::from_secs(12),
    ) {
        Ok(resp) if resp.status == 200 => {
            let songs = parse_zing_chart_songs(&resp.body, limit);
            if songs.is_empty() {
                crate::pwarn!("musichub: fetch_zing_chart parsed 0 songs (body_len={})", resp.body.len());
            }
            songs
        }
        Ok(resp) => {
            crate::pwarn!("musichub: fetch_zing_chart HTTP {}", resp.status);
            Vec::new()
        }
        Err(e) => {
            crate::pwarn!("musichub: fetch_zing_chart failed ({e})");
            Vec::new()
        }
    }
}

fn search_zing_mp3(query: &str) -> Vec<HubTrack> {
    let Some(zs) = fetch_cached_zing_session() else {
        return Vec::new();
    };
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let ctime = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let param_str = format!("ctime={ctime}version={}", zs.cfg.version);
    let sig = zing_sign(&zs.cfg.secret_key, "/api/v2/search/multi", &param_str);
    let q_enc = urlenc::encode(query);
    let url = format!(
        "https://zingmp3.vn/api/v2/search/multi?q={q_enc}&ctime={ctime}&version={}&sig={sig}&apiKey={}",
        zs.cfg.version, zs.cfg.api_key
    );
    match client.get_with_headers(
        &url,
        &[("Cookie", &zs.cookie), ("Referer", "https://zingmp3.vn/")],
        Duration::from_secs(8),
    ) {
        Ok(resp) if resp.status == 200 => parse_zing_search_songs(&resp.body),
        _ => Vec::new(),
    }
}

fn search_zing_collections(query: &str, kind: CollectionKind) -> Vec<HubCollection> {
    let Some(zs) = fetch_cached_zing_session() else {
        return Vec::new();
    };
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let ctime = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let param_str = format!("ctime={ctime}version={}", zs.cfg.version);
    let sig = zing_sign(&zs.cfg.secret_key, "/api/v2/search/multi", &param_str);
    let q_enc = urlenc::encode(query);
    let url = format!(
        "https://zingmp3.vn/api/v2/search/multi?q={q_enc}&ctime={ctime}&version={}&sig={sig}&apiKey={}",
        zs.cfg.version, zs.cfg.api_key
    );
    match client.get_with_headers(
        &url,
        &[("Cookie", &zs.cookie), ("Referer", "https://zingmp3.vn/")],
        Duration::from_secs(8),
    ) {
        Ok(resp) if resp.status == 200 => parse_zing_search_collections(&resp.body, kind),
        _ => Vec::new(),
    }
}

fn fetch_zing_collection(browse_id: &str, fallback_title: &str) -> (String, String, Vec<HubTrack>) {
    if let Some(pl_id) = browse_id.strip_prefix("zing:pl:") {
        let Some(zs) = fetch_cached_zing_session() else {
            return (String::new(), String::new(), Vec::new());
        };
        let Ok(client) = Client::new(WEB_REMIX_UA) else {
            return (String::new(), String::new(), Vec::new());
        };
        let ctime = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let param_str = format!("ctime={ctime}id={pl_id}version={}", zs.cfg.version);
        let sig = zing_sign(&zs.cfg.secret_key, "/api/v2/page/get/playlist", &param_str);
        let url = format!(
            "https://zingmp3.vn/api/v2/page/get/playlist?id={pl_id}&ctime={ctime}&version={}&sig={sig}&apiKey={}",
            zs.cfg.version, zs.cfg.api_key
        );
        if let Ok(resp) = client.get_with_headers(
            &url,
            &[("Cookie", &zs.cookie), ("Referer", "https://zingmp3.vn/")],
            Duration::from_secs(8),
        ) {
            if resp.status == 200 {
                return parse_zing_playlist_songs(&resp.body);
            }
        }
    }
    // Với nghệ sĩ chưa có playlistId riêng trên Zing, tìm bài hát theo tên nghệ sĩ.
    let songs = search_zing_mp3(fallback_title);
    (fallback_title.to_string(), String::new(), songs)
}

fn resolve_zing_stream(encode_id: &str) -> Result<ResolvedAudio, String> {
    let sid: String = encode_id.trim().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if sid.is_empty() {
        return Err("empty Zing MP3 id".into());
    }
    let cache_dir = paths::audio_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    let cached_mp3 = cache_dir.join(format!("zing_{sid}.mp3"));
    if cached_mp3.is_file() && cached_mp3.metadata().map(|m| m.len() > 16_384).unwrap_or(false) {
        return Ok(ResolvedAudio::File(cached_mp3));
    }

    let zs = fetch_cached_zing_session().ok_or_else(|| "Zing MP3 session unavailable".to_string())?;
    let client = Client::new(WEB_REMIX_UA).map_err(|e| e.to_string())?;
    let ctime = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let param_str = format!("ctime={ctime}id={sid}version={}", zs.cfg.version);
    let sig = zing_sign(&zs.cfg.secret_key, "/api/v2/song/get/streaming", &param_str);
    let url = format!(
        "https://zingmp3.vn/api/v2/song/get/streaming?id={sid}&ctime={ctime}&version={}&sig={sig}&apiKey={}",
        zs.cfg.version, zs.cfg.api_key
    );
    let resp = client
        .get_with_headers(
            &url,
            &[("Cookie", &zs.cookie), ("Referer", "https://zingmp3.vn/")],
            Duration::from_secs(8),
        )
        .map_err(|e| format!("Zing MP3 API: {e}"))?;
    if resp.status != 200 {
        return Err(format!("Zing MP3 HTTP {}", resp.status));
    }
    let stream_url = parse_zing_stream_url(&resp.body).ok_or_else(|| "Zing MP3 track is VIP-only or unavailable".to_string())?;

    // Ưu tiên phát streaming theo đoạn HTTP Range (chỉ cần 256 KB đầu tiên để phát ngay,
    // đặc biệt nhanh với liên khúc / bản thu dài hàng chục phút).
    if let Ok((code, chunk0, Some(total_len))) =
        client.get_range_bytes(&stream_url, 0, STREAM_CHUNK_SIZE - 1, Duration::from_secs(10), 64 * 1024 * 1024)
    {
        if code == 206 && total_len > STREAM_CHUNK_SIZE && chunk0.len() >= 16_384 {
            if let Ok(src) = ProgressiveHttpSource::start(
                stream_url.clone(),
                WEB_REMIX_UA.to_string(),
                RangeMode::HttpHeader,
                total_len,
                &chunk0,
                cached_mp3.clone(),
                "mp3",
            ) {
                crate::pinfo!("musichub: streaming Zing MP3 {sid} (total={} KB)", total_len / 1024);
                return Ok(ResolvedAudio::Stream {
                    source: Box::new(src),
                    duration_s: 0.0,
                    ext: "mp3",
                });
            }
        } else if code == 200 && chunk0.len() >= 16_384 {
            let tmp = cached_mp3.with_extension("part.mp3");
            fs::write(&tmp, &chunk0).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&cached_mp3);
            fs::rename(&tmp, &cached_mp3).map_err(|e| e.to_string())?;
            return Ok(ResolvedAudio::File(cached_mp3));
        }
    }

    let (code, bytes) = client
        .get_bytes(&stream_url, Duration::from_secs(30), 64 * 1024 * 1024)
        .map_err(|e| format!("Zing MP3 download: {e}"))?;
    if !matches!(code, 200 | 206) || bytes.len() < 16_384 {
        return Err(format!("Zing MP3 stream HTTP {code}"));
    }
    let tmp = cached_mp3.with_extension("part.mp3");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&cached_mp3);
    fs::rename(&tmp, &cached_mp3).map_err(|e| e.to_string())?;
    Ok(ResolvedAudio::File(cached_mp3))
}

// ------------------------------------------------------------ Nguồn SoundCloud (lấy client_id động 100%)

fn fetch_cached_sc_client_id() -> Option<String> {
    static CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = cell.lock() {
        if let Some((ref cid, at)) = *g {
            if at.elapsed() < Duration::from_secs(60 * 60) {
                return Some(cid.clone());
            }
        }
    }
    let found = (|| -> Option<String> {
        let client = Client::new(WEB_REMIX_UA).ok()?;
        let html = client.get("https://soundcloud.com", Duration::from_secs(8)).ok()?.body;
        let mut js_urls = Vec::new();
        let mut rest = html.as_str();
        while let Some(idx) = rest.find("https://a-v2.sndcdn.com/assets/") {
            rest = &rest[idx..];
            if let Some(end) = rest.find('"') {
                let u = &rest[..end];
                if u.ends_with(".js") {
                    js_urls.push(u.to_string());
                }
                rest = &rest[end..];
            } else {
                break;
            }
        }
        for u in js_urls.into_iter().rev().take(4) {
            if let Ok(resp) = client.get(&u, Duration::from_secs(8)) {
                if let Some(cid) = extract_sc_client_id(&resp.body) {
                    return Some(cid);
                }
            }
        }
        None
    })()?;

    if let Ok(mut g) = cell.lock() {
        *g = Some((found.clone(), Instant::now()));
    }
    Some(found)
}

fn search_soundcloud(query: &str) -> Vec<HubTrack> {
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let Some(cid) = fetch_cached_sc_client_id() else {
        return Vec::new();
    };
    let q_enc = urlenc::encode(query);
    let url = format!("https://api-v2.soundcloud.com/search/tracks?q={q_enc}&client_id={cid}&limit=18");
    match client.get(&url, Duration::from_secs(8)) {
        Ok(resp) if resp.status == 200 => parse_sc_search_tracks(&resp.body),
        _ => Vec::new(),
    }
}

fn search_soundcloud_collections(query: &str, kind: CollectionKind) -> Vec<HubCollection> {
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let Some(cid) = fetch_cached_sc_client_id() else {
        return Vec::new();
    };
    let q_enc = urlenc::encode(query);
    let ep = match kind {
        CollectionKind::Album => "albums",
        CollectionKind::Artist => "users",
        CollectionKind::Playlist => "playlists_without_albums",
    };
    let url = format!("https://api-v2.soundcloud.com/search/{ep}?q={q_enc}&client_id={cid}&limit=24");
    match client.get(&url, Duration::from_secs(8)) {
        Ok(resp) if resp.status == 200 => parse_sc_search_collections(&resp.body, kind),
        _ => Vec::new(),
    }
}

fn fetch_soundcloud_collection(browse_id: &str) -> Vec<HubTrack> {
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let Some(cid) = fetch_cached_sc_client_id() else {
        return Vec::new();
    };
    if let Some(pl_id) = browse_id.strip_prefix("sc:pl:") {
        let url = format!("https://api-v2.soundcloud.com/playlists/{pl_id}?client_id={cid}&representation=full");
        if let Ok(resp) = client.get(&url, Duration::from_secs(10)) {
            if resp.status == 200 {
                return parse_sc_playlist_tracks(&resp.body);
            }
        }
    } else if let Some(usr_id) = browse_id.strip_prefix("sc:usr:") {
        let url = format!("https://api-v2.soundcloud.com/users/{usr_id}/tracks?client_id={cid}&limit=30");
        if let Ok(resp) = client.get(&url, Duration::from_secs(10)) {
            if resp.status == 200 {
                return parse_sc_search_tracks(&resp.body);
            }
        }
    }
    Vec::new()
}

fn resolve_soundcloud_stream(track_id: &str) -> Result<ResolvedAudio, String> {
    let sc_id: String = track_id.trim().chars().filter(|c| c.is_ascii_digit()).collect();
    if sc_id.is_empty() {
        return Err("empty SoundCloud track id".into());
    }
    let cache_dir = paths::audio_cache_dir();
    let _ = fs::create_dir_all(&cache_dir);
    for ext in ["m4a", "mp3"] {
        let p = cache_dir.join(format!("sc_{sc_id}.{ext}"));
        if p.is_file() && p.metadata().map(|m| m.len() > 16_384).unwrap_or(false) {
            return Ok(ResolvedAudio::File(p));
        }
    }

    let client = Client::new(WEB_REMIX_UA).map_err(|e| e.to_string())?;
    let cid = fetch_cached_sc_client_id().ok_or_else(|| "SoundCloud client_id unavailable".to_string())?;
    let info_url = format!("https://api-v2.soundcloud.com/tracks/{sc_id}?client_id={cid}");
    let info_resp = client.get(&info_url, Duration::from_secs(8)).map_err(|e| e.to_string())?;
    if info_resp.status != 200 {
        return Err(format!("SoundCloud track HTTP {}", info_resp.status));
    }
    let root: serde_json::Value = serde_json::from_str(&info_resp.body).map_err(|e| e.to_string())?;
    let track_duration_s = root.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) as f64 / 1000.0;
    let auth_tok = root.get("track_authorization").and_then(|v| v.as_str()).unwrap_or("");
    let transcodings = root
        .pointer("/media/transcodings")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "SoundCloud track has no transcodings".to_string())?;

    // Ưu tiên: 1. progressive (MP3 trực tiếp), 2. hls audio/mp4 (fMP4 AAC), 3. hls audio/mpeg (MP3)
    let mut ranked: Vec<(&str, &str, &str)> = Vec::new();
    for tc in transcodings {
        let Some(u) = tc.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let proto = tc.pointer("/format/protocol").and_then(|v| v.as_str()).unwrap_or("");
        let mime = tc.pointer("/format/mime_type").and_then(|v| v.as_str()).unwrap_or("");
        if mime.contains("mpegurl") {
            continue;
        }
        ranked.push((u, proto, mime));
    }
    ranked.sort_by_key(|(_, proto, mime)| {
        if *proto == "progressive" {
            0
        } else if mime.contains("mp4") {
            1
        } else if mime.contains("mpeg") {
            2
        } else {
            3
        }
    });

    for (tc_url, proto, mime) in ranked {
        let req_url = if auth_tok.is_empty() {
            format!("{tc_url}?client_id={cid}")
        } else {
            format!("{tc_url}?client_id={cid}&track_authorization={}", urlenc::encode(auth_tok))
        };
        let Ok(r) = client.get(&req_url, Duration::from_secs(8)) else {
            continue;
        };
        if r.status != 200 {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&r.body) else {
            continue;
        };
        let Some(media_url) = val.get("url").and_then(|v| v.as_str()) else {
            continue;
        };

        if proto == "progressive" {
            let cached = cache_dir.join(format!("sc_{sc_id}.mp3"));
            // Ưu tiên phát streaming theo đoạn HTTP Range để mix/bài dài phát ngay sau 256 KB đầu tiên.
            if let Ok((code, chunk0, Some(total_len))) =
                client.get_range_bytes(media_url, 0, STREAM_CHUNK_SIZE - 1, Duration::from_secs(10), 64 * 1024 * 1024)
            {
                if code == 206 && total_len > STREAM_CHUNK_SIZE && chunk0.len() >= 16_384 {
                    if let Ok(src) = ProgressiveHttpSource::start(
                        media_url.to_string(),
                        WEB_REMIX_UA.to_string(),
                        RangeMode::HttpHeader,
                        total_len,
                        &chunk0,
                        cached.clone(),
                        "mp3",
                    ) {
                        crate::pinfo!("musichub: streaming SoundCloud progressive {sc_id} (total={} KB)", total_len / 1024);
                        return Ok(ResolvedAudio::Stream {
                            source: Box::new(src),
                            duration_s: track_duration_s,
                            ext: "mp3",
                        });
                    }
                } else if code == 200 && chunk0.len() >= 16_384 {
                    let tmp = cached.with_extension("part.mp3");
                    fs::write(&tmp, &chunk0).map_err(|e| e.to_string())?;
                    let _ = fs::remove_file(&cached);
                    fs::rename(&tmp, &cached).map_err(|e| e.to_string())?;
                    return Ok(ResolvedAudio::File(cached));
                }
            }

            let (code, bytes) = client
                .get_bytes(media_url, Duration::from_secs(30), 64 * 1024 * 1024)
                .map_err(|e| e.to_string())?;
            if matches!(code, 200 | 206) && bytes.len() >= 16_384 {
                let tmp = cached.with_extension("part.mp3");
                fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(&cached);
                fs::rename(&tmp, &cached).map_err(|e| e.to_string())?;
                return Ok(ResolvedAudio::File(cached));
            }
        } else {
            let Ok((code, m3u8_bytes)) = client.get_bytes(media_url, Duration::from_secs(8), 2 * 1024 * 1024) else {
                continue;
            };
            if code != 200 {
                continue;
            }
            let m3u8_txt = String::from_utf8_lossy(&m3u8_bytes);
            let (init_url, seg_urls) = parse_sc_m3u8_segments(&m3u8_txt);
            if seg_urls.is_empty() {
                continue;
            }
            let mut all_urls = Vec::with_capacity(seg_urls.len() + 1);
            let has_init = init_url.is_some();
            if let Some(init) = init_url {
                all_urls.push(init);
            }
            all_urls.extend(seg_urls);
            let ext = if mime.contains("mp4") { "m4a" } else { "mp3" };

            // Bài dài (> 24 đoạn ≈ 4 phút): chỉ tải trước init + 3 đoạn đầu (~30 giây) rồi phát ngay!
            if all_urls.len() > 24 {
                let preload_count = if has_init { 4 } else { 3 }.min(all_urls.len());
                let preloaded: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; preload_count]));
                let urls_slice = &all_urls[..preload_count];
                std::thread::scope(|s| {
                    for (i, u) in urls_slice.iter().enumerate() {
                        let pre_bg = Arc::clone(&preloaded);
                        s.spawn(move || {
                            let _mta = http::MtaGuard::new();
                            let Ok(c) = Client::new(WEB_REMIX_UA) else { return };
                            if let Ok((sc, b)) = c.get_bytes(u, Duration::from_secs(10), 4 * 1024 * 1024) {
                                if matches!(sc, 200 | 206) && !b.is_empty() {
                                    if let Ok(mut g) = pre_bg.lock() {
                                        g[i] = Some(b);
                                    }
                                }
                            }
                        });
                    }
                });
                let mut init_ready = Vec::with_capacity(preload_count);
                let mut ok_head = true;
                if let Ok(mut g) = preloaded.lock() {
                    for (i, slot) in g.iter_mut().enumerate() {
                        if let Some(b) = slot.take() {
                            init_ready.push((i, b));
                        } else {
                            ok_head = false;
                            break;
                        }
                    }
                }
                if ok_head && !init_ready.is_empty() {
                    crate::pinfo!(
                        "musichub: streaming SoundCloud HLS {sc_id} ({} segments, preloaded {})",
                        all_urls.len(),
                        init_ready.len()
                    );
                    let src = ProgressiveHlsSource::start(all_urls, init_ready);
                    return Ok(ResolvedAudio::Stream {
                        source: Box::new(src),
                        duration_s: track_duration_s,
                        ext,
                    });
                }
            }

            // Bài ngắn/vừa (≤ 24 đoạn): tải song song tối đa 6 luồng để ghép toàn bộ bài cực nhanh và lưu cache.
            let total = all_urls.len();
            let results: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; total]));
            let next_i = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let urls_arc = Arc::new(all_urls);
            let mut workers = Vec::new();
            for _ in 0..6.min(total) {
                let res_bg = Arc::clone(&results);
                let idx_bg = Arc::clone(&next_i);
                let u_bg = Arc::clone(&urls_arc);
                workers.push(std::thread::spawn(move || {
                    let _mta = http::MtaGuard::new();
                    let Ok(c) = Client::new(WEB_REMIX_UA) else { return };
                    loop {
                        let i = idx_bg.fetch_add(1, Ordering::Relaxed);
                        if i >= u_bg.len() {
                            break;
                        }
                        if let Ok((sc, b)) = c.get_bytes(&u_bg[i], Duration::from_secs(12), 4 * 1024 * 1024) {
                            if matches!(sc, 200 | 206) && !b.is_empty() {
                                if let Ok(mut g) = res_bg.lock() {
                                    g[i] = Some(b);
                                }
                            }
                        }
                    }
                }));
            }
            for w in workers {
                let _ = w.join();
            }

            let mut combined = Vec::new();
            let mut ok_all = true;
            if let Ok(mut g) = results.lock() {
                for slot in g.iter_mut() {
                    if let Some(b) = slot.take() {
                        combined.extend_from_slice(&b);
                    } else {
                        ok_all = false;
                        break;
                    }
                }
            }
            if ok_all && combined.len() >= 16_384 {
                let cached = cache_dir.join(format!("sc_{sc_id}.{ext}"));
                let tmp = cached.with_extension(format!("part.{ext}"));
                fs::write(&tmp, &combined).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(&cached);
                fs::rename(&tmp, &cached).map_err(|e| e.to_string())?;
                return Ok(ResolvedAudio::File(cached));
            }
        }
    }

    Err("SoundCloud stream unavailable".into())
}

// ============================================================================
// Spotify Metadata (Public Embed) + Audio Bridge (YouTube Music / Zing / SoundCloud)
// ============================================================================

static SPOTIFY_BRIDGE_CACHE: OnceLock<Mutex<HashMap<String, (TrackSource, String)>>> = OnceLock::new();
static SPOTIFY_ART_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn fetch_spotify_track_thumb(client: &Client, track_id: &str) -> Option<String> {
    let cache = SPOTIFY_ART_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock() {
        if let Some(url) = g.get(track_id) {
            return Some(url.clone());
        }
    }
    let url = format!("https://open.spotify.com/oembed?url=https://open.spotify.com/track/{track_id}");
    let resp = client.get(&url, Duration::from_secs(6)).ok()?;
    if resp.status != 200 {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(&resp.body).ok()?;
    let thumb = val.get("thumbnail_url").and_then(|v| v.as_str())?.trim();
    if thumb.is_empty() {
        return None;
    }
    let thumb_owned = thumb.to_string();
    if let Ok(mut g) = cache.lock() {
        g.insert(track_id.to_string(), thumb_owned.clone());
    }
    Some(thumb_owned)
}

fn fetch_spotify_embed(sp_ref: &SpotifyRef) -> Option<SpotifyEmbedResult> {
    let client = Client::new(WEB_REMIX_UA).ok()?;
    for attempt in 0..2 {
        match client.get(&sp_ref.embed_url(), Duration::from_secs(10)) {
            Ok(resp) if resp.status == 200 => {
                if let Some(parsed) = parse_spotify_embed_html(&resp.body, sp_ref) {
                    return Some(parsed);
                }
                crate::pwarn!("musichub: spotify embed parse failed for {}", sp_ref.id);
                return None;
            }
            Ok(resp) => {
                crate::pwarn!("musichub: spotify embed {} HTTP {}", sp_ref.id, resp.status);
            }
            Err(e) => {
                crate::pwarn!("musichub: spotify embed {} error: {e}", sp_ref.id);
            }
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(1200));
        }
    }
    None
}

fn search_spotify_tracks(query: &str, access_token: Option<&str>) -> Vec<HubTrack> {
    if let Some(sp_ref) = extract_spotify_ref(query) {
        return fetch_spotify_embed(&sp_ref).map(|r| r.tracks).unwrap_or_default();
    }
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let q_enc = urlenc::encode(query);
    if let Some(tok) = access_token.filter(|s| !s.is_empty()) {
        let auth_hdr = format!("Bearer {tok}");
        let sp_url = format!("https://api.spotify.com/v1/search?q={q_enc}&type=track&limit=24");
        if let Ok(resp) = client.get_with_headers(&sp_url, &[("Authorization", &auth_hdr)], Duration::from_secs(8)) {
            if resp.status == 200 {
                let songs = parse_spotify_v1_search(&resp.body);
                if !songs.is_empty() {
                    return songs;
                }
            }
        }
    }
    let url = format!("https://api.deezer.com/search?q={q_enc}&limit=24");
    match client.get(&url, Duration::from_secs(8)) {
        Ok(resp) if resp.status == 200 => parse_deezer_catalog_as_spotify_bridge(&resp.body),
        _ => Vec::new(),
    }
}

fn search_spotify_collections(query: &str, kind: CollectionKind, access_token: Option<&str>) -> Vec<HubCollection> {
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let q_enc = urlenc::encode(query);
    if let Some(tok) = access_token.filter(|s| !s.is_empty()) {
        let sp_type = match kind {
            CollectionKind::Album => "album",
            CollectionKind::Artist => "artist",
            CollectionKind::Playlist => "playlist",
        };
        let auth_hdr = format!("Bearer {tok}");
        let url = format!("https://api.spotify.com/v1/search?q={q_enc}&type={sp_type}&limit=24");
        if let Ok(resp) = client.get_with_headers(&url, &[("Authorization", &auth_hdr)], Duration::from_secs(8)) {
            if resp.status == 200 {
                let cols = parse_spotify_v1_collections(&resp.body, kind);
                if !cols.is_empty() {
                    return cols;
                }
            }
        }
    }
    let dz_ep = match kind {
        CollectionKind::Album => "album",
        CollectionKind::Artist => "artist",
        CollectionKind::Playlist => "playlist",
    };
    let url = format!("https://api.deezer.com/search/{dz_ep}?q={q_enc}&limit=24");
    match client.get(&url, Duration::from_secs(8)) {
        Ok(resp) if resp.status == 200 => parse_deezer_collections(&resp.body, kind),
        _ => Vec::new(),
    }
}

fn fetch_deezer_collection(browse_id: &str, fallback_title: &str, fallback_cover: &str) -> Vec<HubTrack> {
    let Ok(client) = Client::new(WEB_REMIX_UA) else {
        return Vec::new();
    };
    let url = if let Some(id) = browse_id.strip_prefix("dz:alb:") {
        format!("https://api.deezer.com/album/{id}/tracks?limit=50")
    } else if let Some(id) = browse_id.strip_prefix("dz:art:") {
        format!("https://api.deezer.com/artist/{id}/top?limit=30")
    } else if let Some(id) = browse_id.strip_prefix("dz:pl:") {
        format!("https://api.deezer.com/playlist/{id}/tracks?limit=50")
    } else {
        return Vec::new();
    };
    match client.get(&url, Duration::from_secs(8)) {
        Ok(resp) if resp.status == 200 => parse_deezer_collection_tracks(&resp.body, fallback_title, fallback_cover),
        _ => Vec::new(),
    }
}

fn resolve_spotify_bridge_stream(track: &HubTrack) -> Result<ResolvedAudio, String> {
    let cache = SPOTIFY_BRIDGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock() {
        if let Some((src, vid)) = g.get(&track.id).cloned() {
            let cached_res = match src {
                TrackSource::YtMusic => resolve_ytmusic_stream(&vid),
                TrackSource::ZingMp3 => resolve_zing_stream(&vid),
                TrackSource::SoundCloud => resolve_soundcloud_stream(&vid),
                _ => Err("unsupported cached source".into()),
            };
            if cached_res.is_ok() {
                return cached_res;
            }
        }
    }

    let query = format!("{} {}", track.title.trim(), track.artist.trim()).trim().to_string();
    if query.is_empty() {
        return Err("Spotify track has empty title".into());
    }

    let mut ranked: Vec<(i32, HubTrack)> = Vec::new();
    let push_scored = |ranked: &mut Vec<(i32, HubTrack)>, cands: Vec<HubTrack>| {
        for cand in cands {
            if let Some(sc) = score_bridge_candidate(track, &cand) {
                ranked.push((sc, cand));
            }
        }
    };

    // 1. Ưu tiên khớp cầu nối sang YouTube Music (Songs). Nếu đạt độ tin cậy cao -> phát ngay.
    let ytm_client = Client::new(WEB_REMIX_UA).ok();
    if let Some(ref client) = ytm_client {
        let body = build_search_body(&query, YtSearchFilter::Songs, i18n::lang());
        if let Ok(resp) = client.post_json_with_headers(
            YTM_SEARCH_URL,
            &body,
            &[("Origin", YTM_ORIGIN), ("Referer", "https://music.youtube.com/")],
            Duration::from_secs(8),
        ) {
            if resp.status == 200 {
                let yt_cands = parse_search_songs(&resp.body);
                push_scored(&mut ranked, yt_cands);
                ranked.sort_by_key(|(sc, _)| std::cmp::Reverse(*sc));
                if let Some((best_sc, best)) = ranked.first() {
                    if *best_sc >= BRIDGE_HIGH_CONFIDENCE_SCORE {
                        if let Ok(audio) = resolve_ytmusic_stream(&best.video_id) {
                            crate::pinfo!(
                                "musichub: bridge fast-match '{}' -> YT '{}' (score={})",
                                track.title,
                                best.title,
                                best_sc
                            );
                            if let Ok(mut g) = cache.lock() {
                                g.insert(track.id.clone(), (TrackSource::YtMusic, best.video_id.clone()));
                            }
                            return Ok(audio);
                        }
                    }
                }
            }
        }
    }

    // 2. Nếu YT Music Songs chưa khớp chắc chắn (nhiều bài V-Pop / album mới chỉ có trên Zing MP3,
    // YouTube Videos hoặc SoundCloud), tìm thêm trên cả 3 nguồn và chọn bản khớp chính xác nhất.
    let zing_cands = search_zing_mp3(&query);
    push_scored(&mut ranked, zing_cands);

    if let Some(ref client) = ytm_client {
        let gen_body = build_general_search_body(&query, i18n::lang());
        if let Ok(resp) = client.post_json_with_headers(
            YTM_SEARCH_URL,
            &gen_body,
            &[("Origin", YTM_ORIGIN), ("Referer", "https://music.youtube.com/")],
            Duration::from_secs(8),
        ) {
            if resp.status == 200 {
                push_scored(&mut ranked, parse_search_songs(&resp.body));
            }
        }
    }

    let sc_cands = search_soundcloud(&query);
    push_scored(&mut ranked, sc_cands);

    // Sắp xếp mọi ứng viên hợp lệ theo điểm giảm dần và bỏ trùng (source, video_id).
    ranked.sort_by_key(|(sc, _)| std::cmp::Reverse(*sc));
    let mut tried = std::collections::HashSet::new();
    for (sc, best) in ranked {
        let key = (best.source, best.video_id.clone());
        if !tried.insert(key) {
            continue;
        }
        let res = match best.source {
            TrackSource::YtMusic => resolve_ytmusic_stream(&best.video_id),
            TrackSource::ZingMp3 => resolve_zing_stream(&best.video_id),
            TrackSource::SoundCloud => resolve_soundcloud_stream(&best.video_id),
            _ => continue,
        };
        if let Ok(audio) = res {
            crate::pinfo!(
                "musichub: bridge matched '{}' -> {:?} '{}' (score={})",
                track.title,
                best.source,
                best.title,
                sc
            );
            if let Ok(mut g) = cache.lock() {
                g.insert(track.id.clone(), (best.source, best.video_id));
            }
            return Ok(audio);
        }
    }

    Err("Could not find a matching audio stream for this Spotify track".into())
}

/// Dự phòng cho bài Spotify khi luồng YouTube đã chọn bị lỗi giữa chừng (ví dụ 403 chunk):
/// xóa ánh xạ lỗi, ưu tiên thử Zing MP3 / SoundCloud, sau cùng dùng `yt-dlp`.
fn resolve_spotify_bridge_fallback(track: &HubTrack) -> Result<ResolvedAudio, String> {
    let cache = SPOTIFY_BRIDGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let prev_yt_id = cache.lock().ok().and_then(|mut g| {
        g.remove(&track.id)
            .and_then(|(src, vid)| (src == TrackSource::YtMusic).then_some(vid))
    });

    let query = format!("{} {}", track.title.trim(), track.artist.trim()).trim().to_string();
    if !query.is_empty() {
        let zing_cands = search_zing_mp3(&query);
        if let Some(best) = pick_best_bridge_match(track, &zing_cands) {
            if let Ok(audio) = resolve_zing_stream(&best.video_id) {
                if let Ok(mut g) = cache.lock() {
                    g.insert(track.id.clone(), (TrackSource::ZingMp3, best.video_id));
                }
                return Ok(audio);
            }
        }

        let sc_cands = search_soundcloud(&query);
        if let Some(best) = pick_best_bridge_match(track, &sc_cands) {
            if let Ok(audio) = resolve_soundcloud_stream(&best.video_id) {
                if let Ok(mut g) = cache.lock() {
                    g.insert(track.id.clone(), (TrackSource::SoundCloud, best.video_id));
                }
                return Ok(audio);
            }
        }
    }

    if let Some(vid) = prev_yt_id {
        return resolve_via_ytdlp_stream_or_file(&vid);
    }
    Err("Spotify fallback stream unavailable".into())
}

/// Mã hóa ảnh bìa `gfx::Image` (PBGRA) từ GSMTC sang PNG để phục vụ qua `/ext-art`.
fn encode_pbgra_png(img: &crate::gfx::Image) -> Option<Vec<u8>> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};
    if img.width == 0 || img.height == 0 || img.pixels.len() < (img.width * img.height * 4) as usize {
        return None;
    }
    let mut rgba = Vec::with_capacity(img.pixels.len());
    for px in img.pixels.as_chunks::<4>().0 {
        let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
        if a > 0 && a < 255 {
            let af = a as u16;
            rgba.push(((r as u16 * 255) / af).min(255) as u8);
            rgba.push(((g as u16 * 255) / af).min(255) as u8);
            rgba.push(((b as u16 * 255) / af).min(255) as u8);
            rgba.push(a);
        } else {
            rgba.push(r);
            rgba.push(g);
            rgba.push(b);
            rgba.push(a);
        }
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgba, img.width, img.height, ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding_restores_local_track_ids() {
        assert_eq!(percent_decode("local%3A0123abcdef"), "local:0123abcdef");
    }

    #[test]
    #[ignore]
    fn live_youtube_wasapi_plays_and_seeks_smoothly() {
        let _mta = http::MtaGuard::new();
        let resolved = resolve_ytmusic_stream("KxQR4AfmLhk").expect("YouTube M4A must resolve");
        let (tx, rx) = mpsc::channel();
        let player = init_wasapi_player(&tx).expect("WasapiPlayer must start");
        // Đặt gain = 0.0 trong bài test tự động để không phát tiếng ra loa người dùng khi đang chạy test!
        player.set_gain(0.0);
        match resolved {
            ResolvedAudio::File(path) => player.open_file(path, true),
            ResolvedAudio::Stream { source, duration_s, ext } => player.open_source(source, ext, duration_s, true),
        }

        let deadline = Instant::now() + Duration::from_secs(6);
        let mut opened_dur = 0.0;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(WorkerMsg::PlayerOpened { duration_s }) => {
                    opened_dur = duration_s;
                    break;
                }
                Ok(WorkerMsg::PlayerFailed(e)) => panic!("WasapiPlayer failed: {e}"),
                _ => {}
            }
        }
        assert!(opened_dur > 100.0, "expected full track duration > 100s, got {opened_dur}");

        std::thread::sleep(Duration::from_millis(750));
        let pos1 = player.position_s();
        println!(
            "WASAPI VERIFIED PLAYBACK: duration={opened_dur:.1}s, pos_after_750ms={pos1:.3}s, playing={}",
            player.is_playing()
        );
        assert!(player.is_playing(), "WasapiPlayer must be actively playing");
        assert!(pos1 > 0.35 && pos1 < 5.0, "expected position ~0.75s, got {pos1}");

        // Kiểm tra tua chính xác tới 120.0s (vượt xa mốc 2 MB) và tiếp tục chạy mượt!
        player.seek(120.0);
        std::thread::sleep(Duration::from_millis(750));
        while let Ok(msg) = rx.try_recv() {
            if let WorkerMsg::PlayerFailed(e) = msg {
                panic!("WasapiPlayer failed after seek: {e}");
            }
        }
        let pos2 = player.position_s();
        println!("WASAPI VERIFIED SEEK: pos_after_seek_120s={pos2:.3}s");
        assert!(
            (120.3..125.0).contains(&pos2),
            "expected position advancing past 120.3s, got {pos2}"
        );

        player.pause();
    }

    #[test]
    #[ignore]
    fn live_youtube_long_track_opens_instantly() {
        let _mta = http::MtaGuard::new();
        let t0 = Instant::now();
        let resolved = resolve_ytmusic_stream("ME-E6IAji94").expect("Long YouTube M4A must resolve");
        let resolve_ms = t0.elapsed().as_millis();
        let (tx, rx) = mpsc::channel();
        let player = init_wasapi_player(&tx).expect("WasapiPlayer must start");
        player.set_gain(0.0);
        match resolved {
            ResolvedAudio::File(path) => player.open_file(path, true),
            ResolvedAudio::Stream { source, duration_s, ext } => player.open_source(source, ext, duration_s, true),
        }

        let deadline = Instant::now() + Duration::from_secs(6);
        let mut opened_dur = 0.0;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(WorkerMsg::PlayerOpened { duration_s }) => {
                    opened_dur = duration_s;
                    break;
                }
                Ok(WorkerMsg::PlayerFailed(e)) => panic!("WasapiPlayer failed: {e}"),
                _ => {}
            }
        }
        let open_ms = t0.elapsed().as_millis();
        println!("LONG TRACK ME-E6IAji94: resolve={resolve_ms}ms, total_until_audio_ready={open_ms}ms, duration={opened_dur:.1}s");
        assert!(opened_dur > 1800.0, "expected >30min duration, got {opened_dur}");
        assert!(open_ms < 5000, "expected fast startup <5s, got {open_ms}ms");

        std::thread::sleep(Duration::from_millis(600));
        let pos1 = player.position_s();
        assert!(pos1 > 0.25, "expected playback advancing, got {pos1}");

        // Kiểm tra tua tới 120s, rồi tua xa tới 1200s (20 phút, ~20 MB), rồi tua ngược về 30s
        for target_s in [120.0_f64, 1200.0_f64, 30.0_f64] {
            let t_seek = Instant::now();
            player.seek(target_s);
            let mut pos = player.position_s();
            let seek_deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < seek_deadline {
                std::thread::sleep(Duration::from_millis(80));
                pos = player.position_s();
                if pos > target_s + 0.25 && pos < target_s + 4.0 {
                    break;
                }
            }
            println!(
                "LONG TRACK SEEK {target_s:.0}s -> advancing at pos={pos:.3}s in {}ms (playing={})",
                t_seek.elapsed().as_millis(),
                player.is_playing()
            );
            assert!(
                pos > target_s + 0.25 && pos < target_s + 4.0,
                "expected playback advancing past {target_s}s, got {pos}s"
            );
        }

        player.pause();
    }
}
