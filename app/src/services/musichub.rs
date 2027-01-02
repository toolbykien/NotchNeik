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
use crate::services::lyrics_translate::{self, TranslationExtras};
use crate::services::sing::{self, SingProcessor, SingStreamOpener, SingUiStatus};
use crate::services::wasapi_player::{AudioQualityInfo, PcmDecodeReader, PlayerEvent, WasapiPlayer};
use crate::state::MediaSession;
use notchneik_core::audio_dsp::{eq_preset_bands, DspConfig};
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
use notchneik_core::ytcipher::{
    apply_deciphered_signature, extract_adts_from_hls_segment, extract_cipher_plan, extract_player_id, parse_hls_media_segments,
    pick_best_hls_audio_playlist, player_base_js_url, CipherPlan,
};
use notchneik_core::ytmusic::{
    build_account_menu_body, build_android_vr_album_body, build_browse_body, build_general_search_body, build_next_body, build_sapisidhash,
    build_search_body, build_signed_web_player_body, extract_playlist_browse_id, extract_visitor_data, parse_account_info,
    parse_browse_result, parse_library_playlists, parse_next_tracks, parse_player_response, parse_search_collections, parse_search_songs,
    AudioStream, PlayerProfile, YtAccountInfo, YtSearchFilter, ANDROID_VR_CLIENT_NAME, ANDROID_VR_NEXT_URL, ANDROID_VR_UA, WEB_REMIX_UA,
    YTM_ACCOUNT_MENU_URL, YTM_BROWSE_URL, YTM_NEXT_URL, YTM_ORIGIN, YTM_PLAYER_URL, YTM_SEARCH_URL, YTM_SW_DATA_URL, YT_IFRAME_API_URL,
    YT_PLAYER_URL,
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
static YT_CIPHER_CACHE: OnceLock<Mutex<Option<(CipherPlan, Instant)>>> = OnceLock::new();
static YT_AUTH_FOR_STREAM: OnceLock<Mutex<Option<YtAuthSession>>> = OnceLock::new();
static TRACK_LOUDNESS_CACHE: OnceLock<Mutex<HashMap<String, f32>>> = OnceLock::new();

pub(crate) fn remember_track_loudness(key: &str, loudness_db: Option<f32>) {
    let Some(db) = loudness_db.filter(|v| v.is_finite()) else {
        return;
    };
    let map = TRACK_LOUDNESS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = map.lock() {
        if g.len() > 512 {
            g.clear();
        }
        g.insert(key.to_string(), db);
    }
}

pub(crate) fn lookup_track_loudness(key: &str) -> Option<f32> {
    TRACK_LOUDNESS_CACHE
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.get(key).copied())
}

fn sync_global_yt_auth(auth: Option<&YtAuthSession>) {
    let slot = YT_AUTH_FOR_STREAM.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = slot.lock() {
        *g = auth.cloned();
    }
}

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
    SelectLyricsSource {
        source: String,
    },
    AdjustTrackLyricsOffset {
        #[serde(default)]
        delta_s: f64,
        #[serde(default)]
        reset: bool,
    },
    SetLyricsExtras {
        #[serde(default)]
        translate_enabled: Option<bool>,
        #[serde(default)]
        translate_lang: Option<String>,
        #[serde(default)]
        romanize: Option<bool>,
    },
    SetDspOptions {
        #[serde(default)]
        loudness_norm: Option<bool>,
        #[serde(default)]
        soft_fade: Option<bool>,
        #[serde(default)]
        gapless: Option<bool>,
        #[serde(default)]
        trim_silence: Option<bool>,
        #[serde(default)]
        crossfade_secs: Option<u8>,
        #[serde(default)]
        reverb_amount: Option<f32>,
        #[serde(default)]
        reverb_room: Option<String>,
        #[serde(default)]
        stereo_width: Option<f32>,
        #[serde(default)]
        playback_speed: Option<f32>,
        #[serde(default)]
        pitch_semitones: Option<i8>,
        #[serde(default)]
        keep_pitch: Option<bool>,
        #[serde(default)]
        eq_enabled: Option<bool>,
        #[serde(default)]
        eq_preset: Option<String>,
        #[serde(default)]
        eq_bands: Option<Vec<f32>>,
    },
    SetAbLoop {
        #[serde(default)]
        point: String,
    },
    SetSingVocal {
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        vocal_level: Option<f32>,
        #[serde(default)]
        mode: Option<String>,
    },
    DownloadSingModel {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        auto_enable: bool,
        #[serde(default)]
        vocal_level: Option<f32>,
    },
    CancelSingDownload,
    UninstallSing,
    SetSleepTimer {
        /// `0` = hủy hẹn giờ, `-1` = dừng khi hết bài hiện tại, `> 0` = số phút đếm ngược.
        minutes: i32,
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
    pub romanization: Option<String>,
    pub words: Vec<LyricWordDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HubLyricsDto {
    pub track_key: String,
    /// `"idle"` | `"loading"` | `"found"` | `"instrumental"` | `"not_found"`
    pub status: &'static str,
    pub synced: bool,
    pub source: String,
    pub sources: Vec<String>,
    pub lines: Vec<LyricLineDto>,
}

impl Default for HubLyricsDto {
    fn default() -> Self {
        Self {
            track_key: String::new(),
            status: "idle",
            synced: false,
            source: String::new(),
            sources: Vec::new(),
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
    track_lyrics_offset_s: f64,
    lyrics_translate_enabled: bool,
    lyrics_translate_lang: &'a str,
    lyrics_romanize: bool,
    lyrics_translating: bool,
    audio_quality: &'a str,
    loudness_norm: bool,
    soft_fade: bool,
    gapless: bool,
    trim_silence: bool,
    crossfade_secs: u8,
    reverb_amount: f32,
    reverb_room: &'a str,
    stereo_width: f32,
    playback_speed: f32,
    pitch_semitones: i8,
    keep_pitch: bool,
    eq_enabled: bool,
    eq_preset: &'a str,
    eq_bands: [f32; 10],
    ab_loop_a: Option<f64>,
    ab_loop_b: Option<f64>,
    sing: SingUiStatus,
    sleep_remaining_s: Option<u32>,
    sleep_end_of_track: bool,
    toast: Option<&'a str>,
    toast_seq: u64,
}

enum ResolvedAudio {
    File(PathBuf),
    Stream {
        source: Box<dyn MediaSource>,
        duration_s: f64,
        ext: &'static str,
        sing_handle: Option<SingTrackHandle>,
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
    LyricsExtrasReady {
        gen: u64,
        track_key: String,
        source: String,
        extras: Option<TranslationExtras>,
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
    PrefetchReady {
        gen: u64,
        track_id: String,
        resolved: ResolvedAudio,
        activator: Option<PrefetchActivator>,
    },
    ArtDecoded {
        track_key: String,
        art: Option<crate::gfx::Image>,
    },
    PlayerOpened {
        duration_s: f64,
        quality: AudioQualityInfo,
    },
    PlayerGaplessTransition {
        track_id: String,
        duration_s: f64,
        quality: AudioQualityInfo,
    },
    SingModelDownloadDone(Result<(), String>),
    SingUninstalled(Result<(), String>),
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
    audio_quality: String,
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
    lyrics_alternatives: Vec<(String, Lyrics)>,
    lyrics_source_trans: Vec<Option<String>>,
    lyrics_translate_gen: u64,
    lyrics_translating: bool,
    toast: Option<(String, Instant)>,
    toast_seq: u64,
    consecutive_skip_fails: u8,
    prefetched_next: Option<PrefetchedTrack>,
    prefetch_in_flight: Option<String>,
    prefetch_gen: u64,
    gapless_armed_id: Option<String>,

    sing_auto_enable_after_dl: Option<f32>,
    ab_point_a: Option<f64>,
    ab_point_b: Option<f64>,
    sleep_deadline: Option<Instant>,
    sleep_end_of_track: bool,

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
        sing::set_mode(&lib.vocal_mode);
        sing::set_level(lib.vocal_level);
        if lib.sing_enabled && !sing::is_installed() {
            lib.sing_enabled = false;
        }
        sing::set_on(lib.sing_enabled);

        let player = init_wasapi_player(&tx);
        if let Some(ref p) = player {
            p.set_dsp_config(dsp_config_from_lib(&lib));
            // Gắn cố định `SingProcessor` chuẩn mẫu lên luồng WASAPI (chi phí 0% khi `sing_enabled == false`).
            p.set_vocal_filter(Some(Box::new(SingProcessor::new())));
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);

        let initial_yt_auth = yt_auth::load_session();
        sync_global_yt_auth(initial_yt_auth.as_ref());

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
            audio_quality: String::new(),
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
            yt_auth: initial_yt_auth,
            yt_account: None,
            yt_playlists: Vec::new(),
            yt_loading: false,
            yt_gen: 0,
            sp_auth: sp_auth::load_session(),
            sp_account: None,
            sp_playlists: Vec::new(),
            sp_loading: bool::default(),
            sp_gen: 0,
            lyrics: HubLyricsDto::default(),
            lyrics_alternatives: Vec::new(),
            lyrics_source_trans: Vec::new(),
            lyrics_translate_gen: 0,
            lyrics_translating: false,
            toast: None,
            toast_seq: 0,
            consecutive_skip_fails: 0,
            prefetched_next: None,
            prefetch_in_flight: None,
            prefetch_gen: 0,
            gapless_armed_id: None,
            sing_auto_enable_after_dl: None,
            ab_point_a: None,
            ab_point_b: None,
            sleep_deadline: None,
            sleep_end_of_track: false,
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
            let timeout = if self.playing || self.loading || ext_playing || sing::is_downloading() {
                Duration::from_millis(250)
            } else if self.lib_dirty || self.toast.is_some() || self.sleep_deadline.is_some() {
                Duration::from_millis(450)
            } else {
                Duration::from_secs(30)
            };

            match rx.recv_timeout(timeout) {
                Ok(WorkerMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                    self.flush_library_now();
                    sing::shutdown_worker();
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
        if let Some(deadline) = self.sleep_deadline {
            if Instant::now() >= deadline {
                self.sleep_deadline = None;
                self.sleep_end_of_track = false;
                if self.playing {
                    if let Some(ref p) = self.player {
                        p.pause();
                    }
                    self.playing = false;
                    self.publish_notch_timeline();
                } else if self.ext_active && self.ext_session.as_ref().is_some_and(|s| s.is_playing()) {
                    self.sink.send(AppEvent::HubExternalMediaCmd(MediaCmd::PlayPause));
                }
                self.show_toast(t!("Sleep timer: playback paused", "Hẹn giờ ngủ: đã tạm dừng phát nhạc"));
                self.push_full_state();
            }
        }
        if self.lib_dirty && self.last_save.elapsed() >= Duration::from_millis(1200) {
            self.flush_library_now();
        }
        let now_mono = crate::clock::mono();
        if self.playing && self.player_ready {
            self.sample_player_timeline();
            let arm_lead_s = (12.0_f64).max(self.lib.crossfade_secs as f64 + 5.0);
            if self.duration_s > 10.0 && self.duration_s - self.position_s <= arm_lead_s {
                self.maybe_arm_gapless_next();
            }
            if self.last_notch_sync.elapsed() >= Duration::from_secs(2) {
                self.publish_notch_timeline();
            }
            self.push_tick();
        } else {
            if self.ext_active {
                if let Some(ext) = &self.ext_session {
                    if ext.is_playing() {
                        let pos = ext.timeline.position_at(now_mono);
                        let sing_st = sing::ui_status();
                        self.push_event_json(json!({
                            "event": "tick",
                            "position_s": pos,
                            "duration_s": ext.timeline.duration_s,
                            "playing": true,
                            "loading": false,
                            "sleep_remaining_s": self.sleep_remaining_secs(),
                            "sing_dl_pct": sing_st.download_pct,
                            "sing_dl_done": sing_st.download_done_bytes,
                            "sing_dl_total": sing_st.download_total_bytes,
                            "sing_ai": sing_st.ai_active,
                            "sing_prep": sing_st.preparing,
                            "sing_backend": sing_st.backend,
                        }));
                    }
                }
            } else if sing::is_downloading() {
                self.push_tick();
            }
        }
    }

    fn push_tick(&self) {
        if self.window_open.load(Ordering::Relaxed) {
            let sing_st = sing::ui_status();
            self.push_event_json(json!({
                "event": "tick",
                "position_s": self.position_s,
                "duration_s": self.duration_s,
                "playing": self.playing,
                "loading": self.loading,
                "sleep_remaining_s": self.sleep_remaining_secs(),
                "sing_dl_pct": sing_st.download_pct,
                "sing_dl_done": sing_st.download_done_bytes,
                "sing_dl_total": sing_st.download_total_bytes,
                "sing_ai": sing_st.ai_active,
                "sing_prep": sing_st.preparing,
                "sing_backend": sing_st.backend,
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
                sync_global_yt_auth(session.as_ref());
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
                        sync_global_yt_auth(None);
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
                let track_off = self.current_track_lyrics_offset();
                self.push_event_json(json!({
                    "event": "lyrics_offset",
                    "lyrics_offset_s": self.lyrics_offset_s,
                    "track_lyrics_offset_s": track_off,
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
                let matches_cur = self.active_track_key().as_deref() == Some(track_key.as_str());
                if matches_cur {
                    match &result {
                        LyricsResult::Found { alternatives, .. } => {
                            self.lyrics_alternatives = alternatives.clone();
                        }
                        _ => self.lyrics_alternatives.clear(),
                    }
                    self.lyrics = lyrics_result_to_dto(&track_key, &result);
                    if let Some(pref_src) = self.lib.track_lyric_sources.get(&track_key).cloned() {
                        if !pref_src.eq_ignore_ascii_case(&self.lyrics.source) {
                            if let Some((src, lyr)) = self
                                .lyrics_alternatives
                                .iter()
                                .find(|(s, _)| s.eq_ignore_ascii_case(&pref_src))
                                .cloned()
                            {
                                let all_names = self.lyrics_alternatives.iter().map(|(s, _)| s.clone()).collect();
                                self.lyrics = lyrics_to_dto(&track_key, &lyr, &src, all_names);
                                self.sink.send(AppEvent::HubSelectLyricsSource {
                                    track_key: track_key.clone(),
                                    source: src,
                                });
                            }
                        }
                    }
                    let track_off = self.lib.track_lyric_offsets.get(&track_key).copied().unwrap_or(0.0);
                    self.sink.send(AppEvent::HubTrackLyricsOffset {
                        track_key: track_key.clone(),
                        offset_s: track_off,
                    });
                    self.lyrics_source_trans = self.lyrics.lines.iter().map(|l| l.translation.clone()).collect();
                    self.maybe_spawn_lyrics_translate();
                    self.push_event_json(json!({
                        "event": "lyrics",
                        "lyrics": self.lyrics,
                        "lyrics_offset_s": self.lyrics_offset_s,
                        "track_lyrics_offset_s": track_off,
                        "lyrics_translating": self.lyrics_translating,
                    }));
                }
            }
            WorkerMsg::LyricsExtrasReady {
                gen,
                track_key,
                source,
                extras,
            } => {
                if gen != self.lyrics_translate_gen
                    || self.lyrics.track_key != track_key
                    || !self.lyrics.source.eq_ignore_ascii_case(&source)
                {
                    return;
                }
                self.lyrics_translating = false;
                if let Some(ext) = extras {
                    let want_trans = self.lib.lyrics_translate_enabled;
                    let want_roman = self.lib.lyrics_romanize;
                    for (i, line) in self.lyrics.lines.iter_mut().enumerate() {
                        if want_trans {
                            line.translation = ext.trans.get(i).and_then(|v| v.clone());
                        } else {
                            line.translation = self.lyrics_source_trans.get(i).and_then(|v| v.clone());
                        }
                        if want_roman {
                            line.romanization = ext.roman.get(i).and_then(|v| v.clone());
                        } else {
                            line.romanization = None;
                        }
                    }
                }
                let track_off = self.current_track_lyrics_offset();
                self.push_event_json(json!({
                    "event": "lyrics",
                    "lyrics": self.lyrics,
                    "lyrics_offset_s": self.lyrics_offset_s,
                    "track_lyrics_offset_s": track_off,
                    "lyrics_translating": false,
                }));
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
                            self.lyrics_alternatives.clear();
                            self.lyrics = HubLyricsDto {
                                track_key: s.track_key.clone(),
                                status: "loading",
                                synced: false,
                                source: String::new(),
                                sources: Vec::new(),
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
                        self.ab_point_a = None;
                        self.ab_point_b = None;
                        self.gapless_armed_id = None;
                        self.current = Some(track.clone());
                        let loudness_db = lookup_track_loudness(&track.video_id);
                        if let Some(ref player) = self.player {
                            match resolved {
                                ResolvedAudio::File(audio_path) => {
                                    player.open_file_with_loudness(audio_path, true, loudness_db);
                                }
                                ResolvedAudio::Stream {
                                    source,
                                    duration_s,
                                    ext,
                                    sing_handle,
                                } => {
                                    if duration_s > 0.5 {
                                        self.duration_s = duration_s;
                                    }
                                    let opener = sing_handle.map(|h| Arc::new(h) as Arc<dyn SingStreamOpener>);
                                    player.open_source_with_loudness(source, ext, self.duration_s, true, loudness_db, opener);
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
                            self.maybe_prefetch_next();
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
            WorkerMsg::PrefetchReady {
                gen,
                track_id,
                resolved,
                activator,
            } => {
                if gen == self.prefetch_gen {
                    self.prefetch_in_flight = None;
                    if self.queue.first().is_some_and(|q| q.id == track_id) {
                        self.prefetched_next = Some(PrefetchedTrack {
                            track_id,
                            resolved,
                            activator,
                        });
                    }
                }
            }
            WorkerMsg::ArtDecoded { track_key, art } => {
                self.sink.send(AppEvent::HubMediaArt { track_key, art });
            }
            WorkerMsg::PlayerOpened { duration_s, quality } => {
                self.player_ready = true;
                self.loading = false;
                self.playing = true;
                self.consecutive_skip_fails = 0;
                self.audio_quality = quality.label;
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
                self.maybe_prefetch_next();
            }
            WorkerMsg::PlayerGaplessTransition {
                track_id,
                duration_s,
                quality,
            } => {
                self.gapless_armed_id = None;
                self.ab_point_a = None;
                self.ab_point_b = None;
                self.audio_quality = quality.label;
                if self.queue.first().is_some_and(|q| q.id == track_id) {
                    if let Some(prev_cur) = self.current.take() {
                        self.past_stack.push(prev_cur);
                        if self.past_stack.len() > 200 {
                            self.past_stack.remove(0);
                        }
                    }
                    let mut next_trk = self.queue.remove(0);
                    self.decorate_track(&mut next_trk);
                    if duration_s > 0.5 {
                        self.duration_s = duration_s;
                        if next_trk.duration_s == 0 {
                            next_trk.duration_s = duration_s.round() as u32;
                        }
                    } else if next_trk.duration_s > 0 {
                        self.duration_s = next_trk.duration_s as f64;
                    }
                    self.position_s = 0.0;
                    self.playing = true;
                    self.loading = false;
                    self.player_ready = true;
                    self.sampled_at = crate::clock::mono();

                    let track_key = MediaSession::make_track_key(&next_trk.title, &next_trk.artist, &next_trk.album);
                    self.lyrics_alternatives.clear();
                    self.lyrics = HubLyricsDto {
                        track_key: track_key.clone(),
                        status: "loading",
                        synced: false,
                        source: String::new(),
                        sources: Vec::new(),
                        lines: Vec::new(),
                    };
                    let track_off = self.lib.track_lyric_offsets.get(&track_key).copied().unwrap_or(0.0);
                    self.sink.send(AppEvent::HubTrackLyricsOffset {
                        track_key,
                        offset_s: track_off,
                    });

                    let now_unix = crate::clock::unix_now();
                    let hour = crate::clock::local_now().hour;
                    self.lib.record_play(&next_trk, now_unix, hour);
                    self.current = Some(next_trk.clone());
                    self.mark_dirty();
                    self.publish_notch_session();
                    self.publish_notch_timeline();
                    self.spawn_notch_art_fetch(&next_trk);
                    self.push_full_state();
                    self.maybe_prefetch_next();
                }
            }
            WorkerMsg::SingModelDownloadDone(res) => {
                match res {
                    Ok(()) => {
                        if let Some(target_lvl) = self.sing_auto_enable_after_dl.take() {
                            self.lib.sing_enabled = true;
                            self.lib.vocal_level = target_lvl.clamp(0.0, 0.95);
                            sing::set_level(self.lib.vocal_level);
                            sing::set_on(true);
                            self.mark_dirty();
                            self.show_toast(t!(
                                "Sing installed — Vocal separation enabled!",
                                "Đã cài đặt xong Sing và bật tách lời Karaoke!"
                            ));
                        } else {
                            self.show_toast(t!("Sing vocal engine ready!", "Đã tải xong bộ tách lời Sing!"));
                        }
                    }
                    Err(e) if e == "cancelled" => {
                        self.sing_auto_enable_after_dl = None;
                        self.show_toast(t!("Sing download cancelled", "Đã huỷ tải bộ tách lời Sing"));
                    }
                    Err(e) => {
                        self.sing_auto_enable_after_dl = None;
                        crate::pwarn!("musichub: Sing install failed ({e})");
                        self.show_toast(t!(
                            "Could not install Sing vocal engine, please check your connection",
                            "Không tải được bộ tách lời Sing, vui lòng kiểm tra kết nối mạng"
                        ));
                    }
                }
                self.push_full_state();
            }
            WorkerMsg::SingUninstalled(res) => {
                self.lib.sing_enabled = false;
                self.mark_dirty();
                match res {
                    Ok(()) => self.show_toast(t!(
                        "Removed Sing models and ONNX Runtime files",
                        "Đã gỡ bộ mô hình tách lời Sing và giải phóng dung lượng"
                    )),
                    Err(e) => {
                        crate::pwarn!("musichub: Sing uninstall failed ({e})");
                        self.show_toast(t!("Could not remove all Sing files right now", "Chưa thể xoá hết tệp Sing lúc này"));
                    }
                }
                self.push_full_state();
            }
            WorkerMsg::PlayerEnded => {
                if self.player_ready {
                    if self.sleep_end_of_track {
                        self.sleep_end_of_track = false;
                        self.sleep_deadline = None;
                        self.playing = false;
                        self.position_s = 0.0;
                        self.sampled_at = crate::clock::mono();
                        self.publish_notch_timeline();
                        self.show_toast(t!(
                            "Sleep timer: stopped at end of song",
                            "Hẹn giờ ngủ: đã dừng sau khi hết bài hát"
                        ));
                        self.push_full_state();
                    } else {
                        self.play_next_in_flow(true);
                    }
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
                self.maybe_prefetch_next();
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
                    self.maybe_prefetch_next();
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
                    self.maybe_prefetch_next();
                }
            }
            HubUiCmd::ClearQueue => {
                self.past_stack.clear();
                self.queue.clear();
                self.prefetched_next = None;
                self.prefetch_in_flight = None;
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
            HubUiCmd::SelectLyricsSource { source } => {
                let Some(track_key) = self.active_track_key() else {
                    return;
                };
                if let Some((src, lyr)) = self
                    .lyrics_alternatives
                    .iter()
                    .find(|(s, _)| s.eq_ignore_ascii_case(source.trim()))
                    .cloned()
                {
                    let all_names = self.lyrics_alternatives.iter().map(|(s, _)| s.clone()).collect();
                    self.lyrics = lyrics_to_dto(&track_key, &lyr, &src, all_names);
                    self.lib.track_lyric_sources.insert(track_key.clone(), src.clone());
                    self.mark_dirty();
                    self.sink.send(AppEvent::HubSelectLyricsSource {
                        track_key: track_key.clone(),
                        source: src,
                    });
                    let track_off = self.current_track_lyrics_offset();
                    self.lyrics_source_trans = self.lyrics.lines.iter().map(|l| l.translation.clone()).collect();
                    self.maybe_spawn_lyrics_translate();
                    self.push_event_json(json!({
                        "event": "lyrics",
                        "lyrics": self.lyrics,
                        "lyrics_offset_s": self.lyrics_offset_s,
                        "track_lyrics_offset_s": track_off,
                        "lyrics_translating": self.lyrics_translating,
                    }));
                }
            }
            HubUiCmd::SetLyricsExtras {
                translate_enabled,
                translate_lang,
                romanize,
            } => {
                if let Some(v) = translate_enabled {
                    self.lib.lyrics_translate_enabled = v;
                }
                if let Some(lang) = translate_lang {
                    let clean = lang.trim();
                    if !clean.is_empty() {
                        self.lib.lyrics_translate_lang = clean.to_string();
                    }
                }
                if let Some(v) = romanize {
                    self.lib.lyrics_romanize = v;
                }
                self.mark_dirty();
                // Đặt lại trạng thái gốc trước khi chạy bản dịch / phiên âm mới.
                for (i, line) in self.lyrics.lines.iter_mut().enumerate() {
                    if !self.lib.lyrics_translate_enabled {
                        line.translation = self.lyrics_source_trans.get(i).and_then(|v| v.clone());
                    }
                    if !self.lib.lyrics_romanize {
                        line.romanization = None;
                    }
                }
                self.maybe_spawn_lyrics_translate();
                let track_off = self.current_track_lyrics_offset();
                self.push_event_json(json!({
                    "event": "lyrics",
                    "lyrics": self.lyrics,
                    "lyrics_offset_s": self.lyrics_offset_s,
                    "track_lyrics_offset_s": track_off,
                    "lyrics_translating": self.lyrics_translating,
                }));
                self.push_full_state();
            }
            HubUiCmd::AdjustTrackLyricsOffset { delta_s, reset } => {
                let Some(track_key) = self.active_track_key() else {
                    return;
                };
                let next_off = if reset {
                    0.0
                } else {
                    let cur = self.lib.track_lyric_offsets.get(&track_key).copied().unwrap_or(0.0);
                    let d = if delta_s.is_finite() { delta_s } else { 0.0 };
                    ((cur + d) * 10.0).round() / 10.0
                }
                .clamp(-10.0, 10.0);
                if next_off.abs() < 0.01 {
                    self.lib.track_lyric_offsets.remove(&track_key);
                } else {
                    self.lib.track_lyric_offsets.insert(track_key.clone(), next_off);
                }
                self.mark_dirty();
                self.sink.send(AppEvent::HubTrackLyricsOffset {
                    track_key,
                    offset_s: next_off,
                });
                self.push_event_json(json!({
                    "event": "lyrics_offset",
                    "lyrics_offset_s": self.lyrics_offset_s,
                    "track_lyrics_offset_s": next_off,
                }));
            }
            HubUiCmd::SetDspOptions {
                loudness_norm,
                soft_fade,
                gapless,
                trim_silence,
                crossfade_secs,
                reverb_amount,
                reverb_room,
                stereo_width,
                playback_speed,
                pitch_semitones,
                keep_pitch,
                eq_enabled,
                eq_preset,
                eq_bands,
            } => {
                if let Some(v) = loudness_norm {
                    self.lib.loudness_norm = v;
                }
                if let Some(v) = soft_fade {
                    self.lib.soft_fade = v;
                }
                if let Some(v) = gapless {
                    self.lib.gapless = v;
                    if !v && self.lib.crossfade_secs == 0 {
                        self.gapless_armed_id = None;
                        if let Some(ref p) = self.player {
                            p.clear_gapless();
                        }
                    }
                }
                if let Some(v) = trim_silence {
                    self.lib.trim_silence = v;
                }
                if let Some(v) = crossfade_secs {
                    self.lib.crossfade_secs = if v == 1 { 2 } else { v.min(12) };
                    if self.lib.crossfade_secs == 0 && !self.lib.gapless {
                        self.gapless_armed_id = None;
                        if let Some(ref p) = self.player {
                            p.clear_gapless();
                        }
                    }
                }
                if let Some(v) = reverb_amount {
                    if v.is_finite() {
                        self.lib.reverb_amount = v.clamp(0.0, 1.0);
                    }
                }
                if let Some(room) = reverb_room {
                    let clean = room.trim().to_ascii_lowercase();
                    if matches!(clean.as_str(), "room" | "hall" | "arena") {
                        self.lib.reverb_room = clean;
                    }
                }
                if let Some(v) = stereo_width {
                    if v.is_finite() {
                        self.lib.stereo_width = v.clamp(0.0, 1.8);
                    }
                }
                if let Some(v) = playback_speed {
                    if v.is_finite() {
                        self.lib.playback_speed = ((v * 100.0).round() / 100.0).clamp(0.5, 1.5);
                    }
                }
                if let Some(v) = pitch_semitones {
                    self.lib.pitch_semitones = v.clamp(-12, 12);
                }
                if let Some(v) = keep_pitch {
                    self.lib.keep_pitch = v;
                }
                if let Some(v) = eq_enabled {
                    self.lib.eq_enabled = v;
                }
                if let Some(preset) = eq_preset {
                    let clean = preset.trim().to_ascii_lowercase();
                    if let Some(bands) = eq_preset_bands(&clean) {
                        self.lib.eq_bands = bands;
                        self.lib.eq_preset = clean;
                    } else {
                        self.lib.eq_preset = "custom".to_string();
                    }
                }
                if let Some(bands_vec) = eq_bands {
                    if bands_vec.len() == 10 {
                        for (dst, &src) in self.lib.eq_bands.iter_mut().zip(bands_vec.iter()) {
                            *dst = if src.is_finite() { src.clamp(-12.0, 12.0) } else { 0.0 };
                        }
                        self.lib.eq_preset = "custom".to_string();
                    }
                }
                self.mark_dirty();
                if let Some(ref p) = self.player {
                    p.set_dsp_config(dsp_config_from_lib(&self.lib));
                }
                self.push_full_state();
            }
            HubUiCmd::SetAbLoop { point } => {
                if self.player_ready {
                    self.sample_player_timeline();
                }
                let pos = self.position_s.max(0.0);
                match point.trim().to_ascii_lowercase().as_str() {
                    "a" => {
                        self.ab_point_a = Some(pos);
                        if self.ab_point_b.is_some_and(|b| b <= pos + 0.3) {
                            self.ab_point_b = None;
                        }
                    }
                    "b" => {
                        let a = self.ab_point_a.unwrap_or(0.0);
                        if pos > a + 0.3 {
                            self.ab_point_a = Some(a);
                            self.ab_point_b = Some(pos);
                        }
                    }
                    _ => {
                        self.ab_point_a = None;
                        self.ab_point_b = None;
                    }
                }
                if let Some(ref p) = self.player {
                    let pair = match (self.ab_point_a, self.ab_point_b) {
                        (Some(a), Some(b)) if b > a + 0.3 => Some((a, b)),
                        _ => None,
                    };
                    p.set_ab_loop(pair);
                }
                self.push_full_state();
            }
            HubUiCmd::SetSingVocal {
                enabled,
                vocal_level,
                mode,
            } => {
                let next_mode = match mode.as_deref() {
                    Some(m) if m.trim().eq_ignore_ascii_case("lead") => "lead".to_string(),
                    Some(_) => "all".to_string(),
                    None => self.lib.vocal_mode.clone(),
                };
                let clean_lvl = vocal_level.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
                let want_enabled = match enabled {
                    Some(b) => b,
                    None => match clean_lvl {
                        Some(v) => v < 0.995,
                        None => self.lib.sing_enabled,
                    },
                };

                self.lib.vocal_mode = next_mode.clone();
                sing::set_mode(&next_mode);

                if want_enabled && !sing::is_installed() {
                    self.lib.sing_enabled = false;
                    sing::set_on(false);
                    let desired =
                        clean_lvl
                            .filter(|v| *v < 0.995)
                            .unwrap_or(if self.lib.vocal_level < 0.995 { self.lib.vocal_level } else { 0.0 });
                    if sing::is_downloading() {
                        self.sing_auto_enable_after_dl = Some(desired);
                        self.show_toast(&tf!(
                            "Downloading Sing engine ({}%)… Will enable automatically!",
                            "Đang tải bộ tách lời Sing ({}%)… Sẽ tự động bật ngay khi hoàn tất!",
                            sing::progress_pct()
                        ));
                    } else {
                        let need_bytes = sing::remaining_download_bytes(sing::model_for_mode(&next_mode));
                        let need_mb = ((need_bytes as f64) / (1024.0 * 1024.0)).ceil().max(1.0) as u32;
                        self.push_event_json(json!({
                            "event": "prompt_sing_download",
                            "mode": self.lib.vocal_mode,
                            "size_mb": need_mb,
                            "desired_level": desired,
                        }));
                    }
                    self.mark_dirty();
                    self.push_full_state();
                    return;
                }

                self.lib.sing_enabled = want_enabled;
                if let Some(v) = clean_lvl {
                    self.lib.vocal_level = v;
                } else if want_enabled && self.lib.vocal_level >= 0.995 {
                    self.lib.vocal_level = 0.0;
                }
                sing::set_level(self.lib.vocal_level);
                sing::set_on(self.lib.sing_enabled);
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::DownloadSingModel {
                mode,
                auto_enable,
                vocal_level,
            } => {
                if let Some(m) = mode {
                    let clean = if m.trim().eq_ignore_ascii_case("lead") { "lead" } else { "all" };
                    self.lib.vocal_mode = clean.to_string();
                }
                if auto_enable {
                    let desired = vocal_level.filter(|v| v.is_finite() && *v < 0.995).unwrap_or(0.0).clamp(0.0, 0.95);
                    self.sing_auto_enable_after_dl = Some(desired);
                }
                let tx = self.tx.clone();
                let dl_mode = self.lib.vocal_mode.clone();
                if sing::spawn_model_install(Some(&dl_mode), move |res| {
                    let _ = tx.send(WorkerMsg::SingModelDownloadDone(res));
                }) {
                    self.show_toast(t!(
                        "Downloading ONNX Runtime (DirectML GPU) + MDX-Net model…",
                        "Đang tải ONNX Runtime (DirectML GPU) + mô hình tách lời MDX-Net…"
                    ));
                }
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::CancelSingDownload => {
                self.sing_auto_enable_after_dl = None;
                sing::cancel_download();
                self.push_full_state();
            }
            HubUiCmd::UninstallSing => {
                self.lib.sing_enabled = false;
                let tx = self.tx.clone();
                std::thread::Builder::new()
                    .name("notchneik-sing-uninstall".into())
                    .spawn(move || {
                        let res = sing::uninstall_all().map_err(|e| e.to_string());
                        let _ = tx.send(WorkerMsg::SingUninstalled(res));
                    })
                    .ok();
                self.mark_dirty();
                self.push_full_state();
            }
            HubUiCmd::SetSleepTimer { minutes } => {
                if minutes < 0 {
                    self.sleep_deadline = None;
                    self.sleep_end_of_track = true;
                    if let Some(ref p) = self.player {
                        p.clear_gapless();
                    }
                    self.gapless_armed_id = None;
                    self.show_toast(t!(
                        "Sleep timer: will stop at end of current track",
                        "Hẹn giờ ngủ: sẽ dừng khi hết bài hiện tại"
                    ));
                } else if minutes == 0 {
                    self.sleep_deadline = None;
                    self.sleep_end_of_track = false;
                    self.show_toast(t!("Sleep timer cancelled", "Đã tắt hẹn giờ ngủ"));
                } else {
                    let mins = (minutes as u64).min(24 * 60);
                    self.sleep_end_of_track = false;
                    self.sleep_deadline = Some(Instant::now() + Duration::from_secs(mins * 60));
                    self.show_toast(&tf!("Sleep timer set for {} min", "Đã đặt hẹn giờ ngủ sau {} phút", mins));
                }
                self.push_full_state();
            }
        }
    }

    fn sleep_remaining_secs(&self) -> Option<u32> {
        self.sleep_deadline
            .and_then(|dl| dl.checked_duration_since(Instant::now()))
            .map(|d| d.as_secs().min(u32::MAX as u64) as u32)
    }

    fn cached_file_for_track(&self, track: &HubTrack) -> Option<PathBuf> {
        match track.source {
            TrackSource::Local => {
                let p = PathBuf::from(&track.file_path);
                p.is_file().then_some(p)
            }
            TrackSource::YtMusic if !track.video_id.is_empty() => {
                let p = paths::audio_cache_dir().join(format!("{}.m4a", track.video_id));
                p.is_file().then_some(p)
            }
            TrackSource::ZingMp3 if !track.video_id.is_empty() => {
                let p = paths::audio_cache_dir().join(format!("zing_{}.mp3", track.video_id));
                p.is_file().then_some(p)
            }
            TrackSource::SoundCloud if !track.video_id.is_empty() => {
                let mp3 = paths::audio_cache_dir().join(format!("sc_{}.mp3", track.video_id));
                if mp3.is_file() {
                    Some(mp3)
                } else {
                    let m4a = paths::audio_cache_dir().join(format!("sc_{}.m4a", track.video_id));
                    m4a.is_file().then_some(m4a)
                }
            }
            _ => None,
        }
    }

    fn maybe_arm_gapless_next(&mut self) {
        let want_seamless = self.lib.gapless || self.lib.crossfade_secs > 0;
        if !want_seamless || self.sleep_end_of_track || self.lib.repeat == RepeatMode::One {
            return;
        }
        let Some(next_track) = self.queue.first() else {
            return;
        };
        if self.gapless_armed_id.as_deref() == Some(next_track.id.as_str()) {
            return;
        }
        let Some(ref player) = self.player else {
            return;
        };
        if next_track.source == TrackSource::Local {
            let p = PathBuf::from(&next_track.file_path);
            if p.is_file() {
                player.queue_gapless_file(next_track.id.clone(), p, None);
                self.gapless_armed_id = Some(next_track.id.clone());
            }
            return;
        }
        if self.prefetched_next.as_ref().is_some_and(|p| p.track_id == next_track.id) {
            if let Some(pref) = self.prefetched_next.take() {
                if let Some(act) = pref.activator {
                    act.activate();
                }
                let loudness_db = lookup_track_loudness(&next_track.video_id);
                match pref.resolved {
                    ResolvedAudio::File(path) => {
                        player.queue_gapless_file(pref.track_id.clone(), path, loudness_db);
                    }
                    ResolvedAudio::Stream {
                        source,
                        duration_s,
                        ext,
                        sing_handle,
                    } => {
                        let opener = sing_handle.map(|h| Arc::new(h) as Arc<dyn SingStreamOpener>);
                        player.queue_gapless_source(pref.track_id.clone(), source, ext, duration_s, loudness_db, opener);
                    }
                }
                self.gapless_armed_id = Some(pref.track_id);
            }
        }
    }

    fn active_track_key(&self) -> Option<String> {
        if self.ext_active {
            self.ext_session.as_ref().map(|e| e.track_key.clone())
        } else {
            self.current
                .as_ref()
                .map(|c| MediaSession::make_track_key(&c.title, &c.artist, &c.album))
        }
    }

    fn current_track_lyrics_offset(&self) -> f64 {
        self.active_track_key()
            .and_then(|k| self.lib.track_lyric_offsets.get(&k).copied())
            .unwrap_or(0.0)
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

        let has_instant_ready = track.source == TrackSource::Local
            || self.prefetched_next.as_ref().is_some_and(|p| p.track_id == track.id)
            || self.cached_file_for_track(&track).is_some();
        if !has_instant_ready {
            if let Some(p) = &self.player {
                p.pause();
            }
        }

        let track_key = MediaSession::make_track_key(&track.title, &track.artist, &track.album);
        if self.lyrics.track_key != track_key {
            self.lyrics_alternatives.clear();
            self.lyrics = HubLyricsDto {
                track_key: track_key.clone(),
                status: "loading",
                synced: false,
                source: String::new(),
                sources: Vec::new(),
                lines: Vec::new(),
            };
        }
        let track_off = self.lib.track_lyric_offsets.get(&track_key).copied().unwrap_or(0.0);
        self.sink.send(AppEvent::HubTrackLyricsOffset {
            track_key: track_key.clone(),
            offset_s: track_off,
        });

        self.current = Some(track.clone());
        self.audio_quality.clear();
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

        // Nếu bài hát này đã được tải trước 2 block đầu (~20 giây âm thanh) trong `prefetched_next`,
        // kích hoạt luồng tải nền ngay và phát tức thì với độ trễ mạng 0 ms!
        if let Some(pref) = self.prefetched_next.take() {
            if pref.track_id == track.id {
                if let Some(act) = pref.activator {
                    act.activate();
                }
                crate::pinfo!("musichub: instant start from prefetched buffer for {}", track.id);
                let _ = self.tx.send(WorkerMsg::StreamResolved {
                    gen,
                    track,
                    result: Ok(pref.resolved),
                });
                return;
            }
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

    /// Tải sẵn 2 block đầu (`64 KB + 256 KB` ≈ 20 giây âm thanh) của bài hát đứng đầu hàng đợi
    /// để chuyển bài kế tiếp tức thì mà không ngốn RAM tải cả bài khi chưa phát tới.
    fn maybe_prefetch_next(&mut self) {
        let Some(next_track) = self.queue.first().cloned() else {
            self.prefetched_next = None;
            self.prefetch_in_flight = None;
            return;
        };
        if next_track.source == TrackSource::Local || !next_track.is_valid() {
            return;
        }
        if self.prefetched_next.as_ref().is_some_and(|p| p.track_id == next_track.id) {
            return;
        }
        if self.prefetch_in_flight.as_deref() == Some(next_track.id.as_str()) {
            return;
        }
        self.prefetched_next = None;
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        let gen = self.prefetch_gen;
        let track_id = next_track.id.clone();
        self.prefetch_in_flight = Some(track_id.clone());
        let tx = self.tx.clone();

        std::thread::Builder::new()
            .name("notchneik-musichub-prefetch".into())
            .spawn(move || {
                super::background_thread();
                let _mta = http::MtaGuard::new();
                let res = match next_track.source {
                    TrackSource::YtMusic => resolve_ytmusic_stream_with_mode(&next_track.video_id, true),
                    TrackSource::ZingMp3 => resolve_zing_stream(&next_track.video_id).map(|r| (r, None)),
                    TrackSource::SoundCloud => resolve_soundcloud_stream(&next_track.video_id).map(|r| (r, None)),
                    TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui => {
                        resolve_spotify_bridge_stream(&next_track).map(|r| (r, None))
                    }
                    _ => return,
                };
                if let Ok((resolved, activator)) = res {
                    let _ = tx.send(WorkerMsg::PrefetchReady {
                        gen,
                        track_id,
                        resolved,
                        activator,
                    });
                }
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
            track_lyrics_offset_s: self.current_track_lyrics_offset(),
            lyrics_translate_enabled: self.lib.lyrics_translate_enabled,
            lyrics_translate_lang: &self.lib.lyrics_translate_lang,
            lyrics_romanize: self.lib.lyrics_romanize,
            lyrics_translating: self.lyrics_translating,
            audio_quality: if self.ext_active { "" } else { &self.audio_quality },
            loudness_norm: self.lib.loudness_norm,
            soft_fade: self.lib.soft_fade,
            gapless: self.lib.gapless,
            trim_silence: self.lib.trim_silence,
            crossfade_secs: self.lib.crossfade_secs,
            reverb_amount: self.lib.reverb_amount,
            reverb_room: &self.lib.reverb_room,
            stereo_width: self.lib.stereo_width,
            playback_speed: self.lib.playback_speed,
            pitch_semitones: self.lib.pitch_semitones,
            keep_pitch: self.lib.keep_pitch,
            eq_enabled: self.lib.eq_enabled,
            eq_preset: &self.lib.eq_preset,
            eq_bands: self.lib.eq_bands,
            ab_loop_a: self.ab_point_a,
            ab_loop_b: self.ab_point_b,
            sing: sing::ui_status(),
            sleep_remaining_s: self.sleep_remaining_secs(),
            sleep_end_of_track: self.sleep_end_of_track,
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

    fn maybe_spawn_lyrics_translate(&mut self) {
        self.lyrics_translate_gen = self.lyrics_translate_gen.wrapping_add(1);
        self.lyrics_translating = false;
        if self.lyrics.status != "found" || self.lyrics.lines.is_empty() {
            return;
        }
        let target = self.lib.lyrics_translate_lang.trim().to_string();
        let target = if target.is_empty() { "vi".to_string() } else { target };
        let want_roman = self.lib.lyrics_romanize && self.lyrics.lines.iter().any(|l| lyrics_translate::non_latin(&l.text));

        // `tlyric` đi kèm của NetEase luôn là tiếng Trung giản thể: chỉ giữ nguyên khi đích là `zh*`,
        // còn mọi ngôn ngữ đích khác (`vi`, `en`, `ja`, `ko`…) đều dịch sang đúng ngôn ngữ người dùng chọn.
        let has_source_trans = self
            .lyrics_source_trans
            .iter()
            .any(|t| t.as_deref().is_some_and(|s| !s.trim().is_empty()));
        let source_trans_matches_target =
            has_source_trans && self.lyrics.source.eq_ignore_ascii_case("NetEase") && target.to_ascii_lowercase().starts_with("zh");
        if source_trans_matches_target {
            for (i, line) in self.lyrics.lines.iter_mut().enumerate() {
                line.translation = self.lyrics_source_trans.get(i).and_then(|v| v.clone());
            }
        }
        let want_trans = self.lib.lyrics_translate_enabled && !source_trans_matches_target;

        if !want_trans && !want_roman {
            return;
        }

        let gen = self.lyrics_translate_gen;
        let track_key = self.lyrics.track_key.clone();
        let source = self.lyrics.source.clone();
        let cache_key = format!("{track_key}_{source}");
        let lines: Vec<String> = self.lyrics.lines.iter().map(|l| l.text.clone()).collect();
        let tx = self.tx.clone();
        self.lyrics_translating = true;

        let _ = std::thread::Builder::new()
            .name("notchneik-lyrics-translate".into())
            .spawn(move || {
                super::background_thread();
                let extras = lyrics_translate::fetch_lyrics_extras(&cache_key, &lines, &target, want_roman, want_trans);
                let _ = tx.send(WorkerMsg::LyricsExtrasReady {
                    gen,
                    track_key,
                    source,
                    extras,
                });
            });
    }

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
                // Với playlist dạng Album (`OLAK5uy_...`), ưu tiên lấy danh sách bản thu âm studio sạch
                // từ `ANDROID_VR` `/next` thay vì MV có intro/hội thoại mà `WEB_REMIX` hay trả về.
                let raw_album_pl = browse_id.strip_prefix("VL").unwrap_or(&browse_id);
                if raw_album_pl.starts_with("OLAK5uy_") {
                    if let Ok(vr_client) = Client::new(ANDROID_VR_UA) {
                        let vr_body = build_android_vr_album_body(raw_album_pl);
                        if let Ok(vr_resp) = vr_client.post_json_with_headers(
                            ANDROID_VR_NEXT_URL,
                            &vr_body,
                            &[("X-YouTube-Client-Name", ANDROID_VR_CLIENT_NAME)],
                            Duration::from_secs(8),
                        ) {
                            if vr_resp.status == 200 {
                                let studio_tracks = parse_next_tracks(&vr_resp.body, "");
                                if !studio_tracks.is_empty() && studio_tracks.len() >= parsed.tracks.len() {
                                    parsed.tracks = studio_tracks;
                                } else if studio_tracks.len() == parsed.tracks.len() {
                                    for (dst, src) in parsed.tracks.iter_mut().zip(studio_tracks) {
                                        dst.video_id = src.video_id;
                                        dst.id = format!("yt:{}", dst.video_id);
                                        if src.duration_s > 0 {
                                            dst.duration_s = src.duration_s;
                                        }
                                    }
                                }
                            }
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

fn dsp_config_from_lib(lib: &MusicHubLibrary) -> DspConfig {
    DspConfig {
        loudness_norm: lib.loudness_norm,
        soft_fade: lib.soft_fade,
        eq_enabled: lib.eq_enabled,
        eq_bands_db: lib.eq_bands,
        trim_silence: lib.trim_silence,
        crossfade_secs: lib.crossfade_secs,
        reverb_amount: lib.reverb_amount,
        reverb_room: lib.reverb_room.clone(),
        stereo_width: lib.stereo_width,
        playback_speed: lib.playback_speed,
        pitch_semitones: lib.pitch_semitones,
        keep_pitch: lib.keep_pitch,
    }
}

fn init_wasapi_player(tx: &Sender<WorkerMsg>) -> Option<WasapiPlayer> {
    let tx_ev = tx.clone();
    match WasapiPlayer::start(move |ev| {
        let msg = match ev {
            PlayerEvent::Opened { duration_s, quality } => WorkerMsg::PlayerOpened { duration_s, quality },
            PlayerEvent::GaplessTransition {
                track_id,
                duration_s,
                quality,
            } => WorkerMsg::PlayerGaplessTransition {
                track_id,
                duration_s,
                quality,
            },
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

/// Đoạn đầu tiên nhỏ gọn (64 KB): chứa trọn `ftyp + moov + sidx` và ~4 giây âm thanh AAC đầu tiên
/// giúp decoder khởi động phát gần như tức thì (~40–80 ms).
const FIRST_CHUNK_SIZE: u64 = 64 * 1024;
/// Các đoạn tiếp theo tải theo khối 256 KB bằng tối đa 4 luồng song song.
const STREAM_CHUNK_SIZE: u64 = 256 * 1024;
const FULL_CACHE_LIMIT_BYTES: u64 = 16 * 1024 * 1024;
/// Với các bản mix / album dài trên 40 MB, dùng cửa sổ trượt trên sparse file (chỉ giữ vùng quanh con trỏ phát).
const WINDOWED_STREAM_BYTES: u64 = 40 * 1024 * 1024;
const PREFETCH_AHEAD_CHUNKS: usize = 12;
const WINDOW_BEHIND_CHUNKS: usize = 10;
/// Số đoạn tải sẵn cho bài hát kế tiếp trong hàng đợi (`64 KB + 256 KB` ≈ 20 giây nhạc).
const PREFETCH_HEAD_CHUNKS: usize = 2;
/// Số lần xoay `visitorData` mới tối đa cho `VISIONOS` khi YouTube cắt HTTP 403 sau 1–2 MB.
const VISIONOS_VISITOR_ROTATIONS: usize = 3;

fn chunk_byte_start(idx: usize) -> u64 {
    if idx == 0 {
        0
    } else {
        FIRST_CHUNK_SIZE + (idx as u64 - 1) * STREAM_CHUNK_SIZE
    }
}

fn chunk_byte_end_inclusive(idx: usize, total_len: u64) -> u64 {
    let raw_end = if idx == 0 {
        FIRST_CHUNK_SIZE - 1
    } else {
        FIRST_CHUNK_SIZE + (idx as u64) * STREAM_CHUNK_SIZE - 1
    };
    raw_end.min(total_len.saturating_sub(1))
}

fn chunk_index_of(byte_pos: u64) -> usize {
    if byte_pos < FIRST_CHUNK_SIZE {
        0
    } else {
        1 + ((byte_pos - FIRST_CHUNK_SIZE) / STREAM_CHUNK_SIZE) as usize
    }
}

fn chunk_count_for(total_len: u64) -> usize {
    if total_len == 0 {
        1
    } else {
        chunk_index_of(total_len - 1) + 1
    }
}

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

type StreamUrlRefresher = Arc<dyn Fn() -> Option<(String, RangeMode)> + Send + Sync>;

/// Số lần tối đa tự xin lại URL luồng nhạc khi máy chủ trả về HTTP 401/403/410 giữa chừng
/// (tương đương `MAX_REFRESHES = 2` trong `Aeri/src/stream.rs`).
const MAX_STREAM_URL_REFRESHES: u8 = 2;

struct ProgressiveState {
    url: String,
    range_mode: RangeMode,
    url_gen: u32,
    refreshes: u8,
    refreshing: bool,
    blocks: Vec<Option<Arc<[u8]>>>,
    chunks: Vec<ChunkState>,
    priority: Option<usize>,
    playhead: usize,
    head_only: bool,
    cancelled: bool,
    cache_saved: bool,
}

/// Tay cầm kích hoạt bộ đệm tải trước (chuyển từ chỉ giữ 2 đoạn đầu sang tải toàn bài khi bài bắt đầu phát).
#[derive(Clone)]
struct PrefetchActivator {
    shared: Arc<(Mutex<ProgressiveState>, Condvar)>,
}

impl PrefetchActivator {
    fn activate(&self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.head_only = false;
            cvar.notify_all();
        }
    }
}

struct PrefetchedTrack {
    track_id: String,
    resolved: ResolvedAudio,
    activator: Option<PrefetchActivator>,
}

#[derive(Clone)]
struct ProgressiveSingHandle {
    total_len: u64,
    cache_path: PathBuf,
    ext: &'static str,
    duration_s: f64,
    shared: Arc<(Mutex<ProgressiveState>, Condvar)>,
}

#[derive(Clone)]
struct HlsSingHandle {
    shared: Arc<(Mutex<HlsStreamState>, Condvar)>,
    total_segs: usize,
    ext: &'static str,
    duration_s: f64,
}

#[derive(Clone)]
enum SingTrackHandle {
    Progressive(ProgressiveSingHandle),
    Hls(HlsSingHandle),
}

impl SingStreamOpener for SingTrackHandle {
    fn open_reader(&self) -> Result<PcmDecodeReader, String> {
        match self {
            SingTrackHandle::Progressive(h) => {
                // Luôn đọc trực tiếp từ bộ đệm khối RAM `h.shared` bằng `open_source`
                // để có 0 ms I/O đĩa và khớp 100% cơ chế nhảy `sidx` với `WasapiPlayer` khi tua.
                let src = Box::new(ProgressiveHttpSource {
                    total_len: h.total_len,
                    pos: 0,
                    cache_path: h.cache_path.clone(),
                    ext: h.ext,
                    shared: Arc::clone(&h.shared),
                    is_primary: false,
                });
                PcmDecodeReader::open_source(src, h.ext, h.duration_s)
            }
            SingTrackHandle::Hls(h) => {
                let src = Box::new(ProgressiveHlsSource {
                    shared: Arc::clone(&h.shared),
                    total_segs: h.total_segs,
                    cur_seg: 0,
                    cur_buf: Arc::new(Vec::new()),
                    cur_off: 0,
                    is_primary: false,
                });
                PcmDecodeReader::open_source(src, h.ext, h.duration_s)
            }
        }
    }
}

/// Nguồn phát trực tuyến bộ đệm khối trong RAM (tương đương `Aeri/src/stream.rs`):
/// - Đoạn đầu chỉ **64 KB** giúp `WasapiPlayer` khởi động phát ngay lập tức (~40–80ms).
/// - Lưu trực tiếp các khối 256 KB trong RAM (`Vec<Option<Arc<[u8]>>>`): **0 ms I/O đĩa** khi
///   `WasapiPlayer` và luồng tách lời `sing-feed` cùng giải mã song song trên 1 nguồn chia sẻ!
/// - Hỗ trợ chế độ `head_only` (chỉ giữ 2 khối đầu cho bài kế tiếp), cửa sổ trượt RAM cho bài > 40 MB,
///   và ghi cache đĩa một lần duy nhất ở nền sau khi tải trọn bài `<= 16 MB`.
struct ProgressiveHttpSource {
    total_len: u64,
    pos: u64,
    cache_path: PathBuf,
    ext: &'static str,
    shared: Arc<(Mutex<ProgressiveState>, Condvar)>,
    is_primary: bool,
}

impl ProgressiveHttpSource {
    #[allow(clippy::too_many_arguments)]
    fn start(
        url: String,
        user_agent: String,
        range_mode: RangeMode,
        total_len: u64,
        chunk0: &[u8],
        cache_path: PathBuf,
        ext: &'static str,
        refresher: Option<StreamUrlRefresher>,
    ) -> Result<Self, String> {
        Self::start_with_mode(url, user_agent, range_mode, total_len, chunk0, cache_path, ext, false, refresher).map(|(s, _)| s)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_with_mode(
        url: String,
        user_agent: String,
        range_mode: RangeMode,
        total_len: u64,
        chunk0: &[u8],
        cache_path: PathBuf,
        ext: &'static str,
        head_only: bool,
        refresher: Option<StreamUrlRefresher>,
    ) -> Result<(Self, PrefetchActivator), String> {
        let num_chunks = chunk_count_for(total_len);
        let init_len = chunk0.len().min(total_len as usize);
        let mut blocks: Vec<Option<Arc<[u8]>>> = vec![None; num_chunks];
        let mut chunks = vec![ChunkState::Empty; num_chunks];

        for i in 0..num_chunks {
            let s = chunk_byte_start(i) as usize;
            let e_excl = (chunk_byte_end_inclusive(i, total_len) + 1) as usize;
            if e_excl <= init_len && s < e_excl {
                blocks[i] = Some(Arc::from(&chunk0[s..e_excl]));
                chunks[i] = ChunkState::Ready;
            } else {
                break;
            }
        }
        if init_len > 0 && chunks[0] != ChunkState::Ready && init_len as u64 >= total_len {
            blocks[0] = Some(Arc::from(&chunk0[..init_len]));
            chunks[0] = ChunkState::Ready;
        }
        let full_cache = total_len <= FULL_CACHE_LIMIT_BYTES;
        let windowed = total_len > WINDOWED_STREAM_BYTES;

        let shared = Arc::new((
            Mutex::new(ProgressiveState {
                url,
                range_mode,
                url_gen: 0,
                refreshes: 0,
                refreshing: false,
                blocks,
                chunks,
                priority: None,
                playhead: 0,
                head_only,
                cancelled: false,
                cache_saved: false,
            }),
            Condvar::new(),
        ));
        let activator = PrefetchActivator {
            shared: Arc::clone(&shared),
        };

        let worker_count = if num_chunks <= 2 {
            1
        } else if num_chunks <= 6 {
            2
        } else {
            4
        };
        for w_idx in 0..worker_count {
            let shared_bg = Arc::clone(&shared);
            let ua_bg = user_agent.clone();
            let cache_bg = cache_path.clone();
            let refresher_bg = refresher.clone();
            let _ = std::thread::Builder::new()
                .name(format!("notchneik-stream-dl-{w_idx}"))
                .spawn(move || {
                    let _mta = http::MtaGuard::new();
                    let Ok(client) = Client::new(&ua_bg) else { return };
                    loop {
                        let next_task = {
                            let (lock, cvar) = &*shared_bg;
                            let mut st = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            loop {
                                if st.cancelled {
                                    return;
                                }
                                if !st.refreshing {
                                    if let Some(idx) = pick_next_chunk(&st, full_cache) {
                                        st.chunks[idx] = ChunkState::Fetching;
                                        if st.priority == Some(idx) {
                                            st.priority = None;
                                        }
                                        break Some((idx, st.url.clone(), st.range_mode, st.url_gen));
                                    }
                                    if !st.head_only && full_cache && st.chunks.iter().all(|c| *c == ChunkState::Ready) {
                                        break None;
                                    }
                                }
                                let (g, _) = match cvar.wait_timeout(st, Duration::from_millis(400)) {
                                    Ok(r) => r,
                                    Err(_) => return,
                                };
                                st = g;
                            }
                        };

                        let Some((idx, cur_url, cur_mode, used_gen)) = next_task else {
                            return;
                        };
                        let start = chunk_byte_start(idx);
                        let end = chunk_byte_end_inclusive(idx, total_len);
                        let expected = (end - start + 1) as usize;

                        let mut got_bytes: Option<Vec<u8>> = None;
                        let mut saw_auth_denied = false;
                        for _attempt in 0..3 {
                            let fetched = match cur_mode {
                                RangeMode::QueryParam => {
                                    let seg_url = format!("{cur_url}&range={start}-{end}");
                                    client.get_bytes(&seg_url, Duration::from_secs(12), STREAM_CHUNK_SIZE + 65_536)
                                }
                                RangeMode::HttpHeader => client
                                    .get_range_bytes(&cur_url, start, end, Duration::from_secs(12), STREAM_CHUNK_SIZE + 65_536)
                                    .map(|(code, bytes, _)| (code, bytes)),
                            };
                            if let Ok((code, bytes)) = fetched {
                                if matches!(code, 200 | 206) && !bytes.is_empty() {
                                    got_bytes = Some(bytes);
                                    break;
                                }
                                if matches!(code, 401 | 403 | 410) {
                                    saw_auth_denied = true;
                                    break;
                                }
                            }
                        }

                        // Tự gia hạn URL giữa chừng khi bị cắt HTTP 401/403/410 (do tạm dừng lâu hết hạn token
                        // hoặc YouTube cắt giữa bài) mà không ngắt quãng quá trình phát nhạc!
                        if got_bytes.is_none() && saw_auth_denied {
                            if let Some(ref refresh_fn) = refresher_bg {
                                let should_run_refresh = {
                                    let (lock, cvar) = &*shared_bg;
                                    let mut st = match lock.lock() {
                                        Ok(g) => g,
                                        Err(_) => return,
                                    };
                                    while st.refreshing && !st.cancelled {
                                        let (g, _) = match cvar.wait_timeout(st, Duration::from_millis(250)) {
                                            Ok(r) => r,
                                            Err(_) => return,
                                        };
                                        st = g;
                                    }
                                    if st.cancelled {
                                        return;
                                    }
                                    if st.url_gen != used_gen {
                                        // Một luồng tải khác vừa gia hạn URL thành công — trả chunk về Empty để tải lại ngay bằng URL mới!
                                        st.chunks[idx] = ChunkState::Empty;
                                        if st.priority.is_none() {
                                            st.priority = Some(idx);
                                        }
                                        cvar.notify_all();
                                        continue;
                                    }
                                    if st.refreshes < MAX_STREAM_URL_REFRESHES {
                                        st.refreshing = true;
                                        st.refreshes += 1;
                                        true
                                    } else {
                                        false
                                    }
                                };

                                if should_run_refresh {
                                    let fresh = refresh_fn();
                                    let (lock, cvar) = &*shared_bg;
                                    if let Ok(mut st) = lock.lock() {
                                        st.refreshing = false;
                                        if st.cancelled {
                                            return;
                                        }
                                        if let Some((new_url, new_mode)) = fresh {
                                            crate::pinfo!(
                                                "musichub: refreshed expired stream URL mid-track (attempt {}/{}) at chunk {}",
                                                st.refreshes,
                                                MAX_STREAM_URL_REFRESHES,
                                                idx
                                            );
                                            st.url = new_url;
                                            st.range_mode = new_mode;
                                            st.url_gen = st.url_gen.wrapping_add(1);
                                            st.chunks[idx] = ChunkState::Empty;
                                            for c in &mut st.chunks {
                                                if *c == ChunkState::Failed {
                                                    *c = ChunkState::Empty;
                                                }
                                            }
                                            st.priority = Some(idx);
                                            cvar.notify_all();
                                            continue;
                                        }
                                    }
                                }
                            }
                        }

                        let mut cache_snapshot: Option<Vec<Arc<[u8]>>> = None;
                        {
                            let (lock, cvar) = &*shared_bg;
                            if let Ok(mut st) = lock.lock() {
                                if st.cancelled {
                                    return;
                                }
                                if let Some(bytes) = got_bytes {
                                    let slice = &bytes[..bytes.len().min(expected)];
                                    st.blocks[idx] = Some(Arc::from(slice));
                                    st.chunks[idx] = ChunkState::Ready;
                                    // Cửa sổ trượt RAM cho bản thu > 40 MB: luôn giữ chunk 0 (`ftyp+moov+sidx`)
                                    // và giải phóng các khối quá xa phía sau con trỏ phát.
                                    if windowed && st.playhead > WINDOW_BEHIND_CHUNKS + 2 {
                                        let evict_end = st.playhead - WINDOW_BEHIND_CHUNKS;
                                        for old_i in 1..evict_end.min(st.chunks.len()) {
                                            if st.chunks[old_i] == ChunkState::Ready {
                                                st.blocks[old_i] = None;
                                                st.chunks[old_i] = ChunkState::Empty;
                                            }
                                        }
                                    }
                                    if full_cache && !st.cache_saved && st.chunks.iter().all(|c| *c == ChunkState::Ready) {
                                        st.cache_saved = true;
                                        let all: Option<Vec<Arc<[u8]>>> = st.blocks.iter().map(|b| b.as_ref().map(Arc::clone)).collect();
                                        cache_snapshot = all;
                                    }
                                } else {
                                    st.chunks[idx] = ChunkState::Failed;
                                }
                                cvar.notify_all();
                            }
                        }

                        if let Some(parts) = cache_snapshot {
                            if let Some(parent) = cache_bg.parent() {
                                let _ = fs::create_dir_all(parent);
                            }
                            let tmp_done = cache_bg.with_extension(format!("done.tmp.{ext}"));
                            if let Ok(mut f) = fs::File::create(&tmp_done) {
                                let mut ok = true;
                                for part in &parts {
                                    if f.write_all(part).is_err() {
                                        ok = false;
                                        break;
                                    }
                                }
                                if ok && f.flush().is_ok() {
                                    drop(f);
                                    let _ = fs::remove_file(&cache_bg);
                                    let _ = fs::rename(&tmp_done, &cache_bg);
                                } else {
                                    let _ = fs::remove_file(&tmp_done);
                                }
                            }
                        }
                    }
                });
        }

        Ok((
            Self {
                total_len,
                pos: 0,
                cache_path,
                ext,
                shared,
                is_primary: true,
            },
            activator,
        ))
    }

    fn sing_handle(&self, duration_s: f64) -> SingTrackHandle {
        SingTrackHandle::Progressive(ProgressiveSingHandle {
            total_len: self.total_len,
            cache_path: self.cache_path.clone(),
            ext: self.ext,
            duration_s,
            shared: Arc::clone(&self.shared),
        })
    }

    fn wait_and_get_block(&self, idx: usize) -> std::io::Result<Arc<[u8]>> {
        let (lock, cvar) = &*self.shared;
        let mut st = lock.lock().map_err(|_| std::io::Error::other("stream lock poisoned"))?;
        if idx >= st.chunks.len() {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "chunk out of bounds"));
        }
        st.head_only = false;
        if self.is_primary {
            st.playhead = idx;
        }
        if let Some(ref b) = st.blocks[idx] {
            let out = Arc::clone(b);
            cvar.notify_all();
            return Ok(out);
        }
        if st.chunks[idx] == ChunkState::Failed {
            st.chunks[idx] = ChunkState::Empty;
        }
        if self.is_primary || st.priority.is_none() {
            st.priority = Some(idx);
        }
        cvar.notify_all();

        let deadline = Instant::now() + Duration::from_secs(18);
        while !st.cancelled && st.blocks[idx].is_none() {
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
        st.blocks[idx]
            .as_ref()
            .map(Arc::clone)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "missing stream block"))
    }
}

fn pick_next_chunk(st: &ProgressiveState, full_cache: bool) -> Option<usize> {
    if st.head_only {
        let limit = PREFETCH_HEAD_CHUNKS.min(st.chunks.len());
        return (0..limit).find(|&i| st.chunks[i] == ChunkState::Empty);
    }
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
        let chunk_idx = chunk_index_of(self.pos);
        let block = self.wait_and_get_block(chunk_idx)?;
        let chunk_start = chunk_byte_start(chunk_idx);
        let off = (self.pos - chunk_start) as usize;
        if off >= block.len() {
            return Ok(0);
        }
        let n = (block.len() - off).min(buf.len());
        buf[..n].copy_from_slice(&block[off..off + n]);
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
        if !self.is_primary {
            return;
        }
        let (lock, cvar) = &*self.shared;
        if let Ok(mut st) = lock.lock() {
            st.cancelled = true;
            cvar.notify_all();
        }
    }
}

/// Nguồn phát trực tuyến HLS theo đoạn (dành cho SoundCloud HLS và dự phòng YouTube HLS ADTS AAC).
/// Chỉ cần tải xong vài đoạn đầu (~15–30 giây âm thanh) là phát ngay, các luồng nền tải tiếp theo cửa sổ trượt.
struct HlsStreamState {
    segments: Vec<Option<Arc<Vec<u8>>>>,
    failed: Vec<bool>,
    fetching: Vec<bool>,
    cursor_seg: usize,
    cancelled: bool,
}

struct ProgressiveHlsSource {
    shared: Arc<(Mutex<HlsStreamState>, Condvar)>,
    total_segs: usize,
    cur_seg: usize,
    cur_buf: Arc<Vec<u8>>,
    cur_off: usize,
    is_primary: bool,
}

impl ProgressiveHlsSource {
    fn start(urls: Vec<String>, initial_ready: Vec<(usize, Vec<u8>)>) -> Self {
        Self::start_with_options(urls, initial_ready, WEB_REMIX_UA, false)
    }

    fn sing_handle(&self, ext: &'static str, duration_s: f64) -> SingTrackHandle {
        SingTrackHandle::Hls(HlsSingHandle {
            shared: Arc::clone(&self.shared),
            total_segs: self.total_segs,
            ext,
            duration_s,
        })
    }

    fn start_with_options(urls: Vec<String>, initial_ready: Vec<(usize, Vec<u8>)>, user_agent: &'static str, unpack_yt_adts: bool) -> Self {
        let total_segs = urls.len();
        let mut segments = vec![None; total_segs];
        for (i, bytes) in initial_ready {
            if i < total_segs {
                segments[i] = Some(Arc::new(bytes));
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
                    let Ok(client) = Client::new(user_agent) else { return };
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
                                    let payload = if unpack_yt_adts { extract_adts_from_hls_segment(&b) } else { b };
                                    if !payload.is_empty() {
                                        got = Some(payload);
                                        break;
                                    }
                                }
                            }
                        }
                        let (lock, cvar) = &*shared_bg;
                        if let Ok(mut st) = lock.lock() {
                            st.fetching[idx] = false;
                            if let Some(b) = got {
                                st.segments[idx] = Some(Arc::new(b));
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
            cur_buf: Arc::new(Vec::new()),
            cur_off: 0,
            is_primary: true,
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
            if self.is_primary || idx > st.cursor_seg {
                st.cursor_seg = idx;
                cvar.notify_all();
            }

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
            if let Some(ref seg) = st.segments[idx] {
                self.cur_buf = Arc::clone(seg);
                self.cur_off = 0;
                self.cur_seg += 1;
                if self.is_primary {
                    st.cursor_seg = self.cur_seg;
                    // Với bản thu HLS rất dài (> 36 đoạn), giải phóng các đoạn cũ đã phát qua > 8 đoạn.
                    if self.total_segs > 36 && idx >= 8 {
                        st.segments[idx - 8] = None;
                    }
                    cvar.notify_all();
                }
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
        if !self.is_primary {
            return;
        }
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

/// Lấy và lưu đệm `CipherPlan` (`sts` + quy tắc giải mã chữ ký) từ `base.js` (TTL 1 giờ).
fn fetch_cached_yt_cipher_plan() -> Option<CipherPlan> {
    const CIPHER_TTL: Duration = Duration::from_secs(3600);
    let lock = YT_CIPHER_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = lock.lock() {
        if let Some((ref plan, exp)) = *g {
            if Instant::now() < exp {
                return Some(plan.clone());
            }
        }
    }
    let client = Client::new(WEB_REMIX_UA).ok()?;
    let iframe = client.get(YT_IFRAME_API_URL, Duration::from_secs(6)).ok()?;
    if iframe.status != 200 {
        return None;
    }
    let player_id = extract_player_id(&iframe.body)?;
    let js_url = player_base_js_url(&player_id);
    let js_resp = client.get(&js_url, Duration::from_secs(10)).ok()?;
    if js_resp.status != 200 {
        return None;
    }
    let plan = extract_cipher_plan(&player_id, &js_resp.body)?;
    if let Ok(mut g) = lock.lock() {
        *g = Some((plan.clone(), Instant::now() + CIPHER_TTL));
    }
    Some(plan)
}

/// Xin lại URL trực tiếp khớp đúng `expected_len` / `itag` của bản thu YouTube đang phát khi URL cũ bị cắt HTTP 403 giữa chừng.
fn refresh_yt_progressive_url(vid: &str, expected_len: u64, expected_itag: u32) -> Option<(String, RangeMode)> {
    invalidate_visitor_data();
    let visitor_data = fetch_cached_visitor_data();
    let check_match = |s: &AudioStream| -> bool { s.content_length == expected_len || (s.content_length == 0 && s.itag == expected_itag) };

    for profile in [PlayerProfile::VisionOs, PlayerProfile::Ios] {
        let Ok(client) = Client::new(profile.user_agent()) else {
            continue;
        };
        let body = profile.build_player_body(vid, visitor_data.as_deref());
        let mut headers = vec![("X-YouTube-Client-Name", profile.client_name_header())];
        if let Some(ref vd) = visitor_data {
            headers.push(("X-Goog-Visitor-Id", vd.as_str()));
        }
        if let Ok(resp) = client.post_json_with_headers(YT_PLAYER_URL, &body, &headers, Duration::from_secs(5)) {
            if resp.status == 200 {
                if let Ok(parsed) = parse_player_response(&resp.body) {
                    if let Some(stream) = parsed.direct {
                        if check_match(&stream) {
                            return Some((stream.url, RangeMode::QueryParam));
                        }
                    }
                }
            }
        }
    }

    if let Some(auth) = YT_AUTH_FOR_STREAM.get().and_then(|m| m.lock().ok()).and_then(|g| g.clone()) {
        if let Ok(client) = Client::new(WEB_REMIX_UA) {
            let plan = fetch_cached_yt_cipher_plan();
            let sts = plan.as_ref().and_then(|p| p.sts);
            let body = build_signed_web_player_body(vid, sts, visitor_data.as_deref());
            if let Ok(resp) = ytm_post_json(&client, YTM_PLAYER_URL, &body, Some(&auth)) {
                if resp.status == 200 {
                    if let Ok(parsed) = parse_player_response(&resp.body) {
                        if let Some((mut c_stream, sc)) = parsed.ciphered {
                            if let Some(ref cipher_plan) = plan {
                                c_stream.url = apply_deciphered_signature(&sc, cipher_plan);
                                if check_match(&c_stream) {
                                    return Some((c_stream.url, RangeMode::QueryParam));
                                }
                            }
                        }
                        if let Some(d_stream) = parsed.direct {
                            if check_match(&d_stream) {
                                return Some((d_stream.url, RangeMode::QueryParam));
                            }
                        }
                    }
                }
            }
        }
    }

    if let Ok(exe) = find_or_download_ytdlp() {
        let target = format!("https://www.youtube.com/watch?v={vid}");
        if let Some(url) = run_ytdlp_get_url(&exe, &target) {
            if extract_clen_from_url(&url).is_none_or(|clen| clen == expected_len) {
                let mode = if url.contains("googlevideo.com") {
                    RangeMode::QueryParam
                } else {
                    RangeMode::HttpHeader
                };
                return Some((url, mode));
            }
        }
    }
    None
}

/// Thử mở một `AudioStream` bằng cách tải đoạn đầu 64 KB song song với kiểm tra mốc 2 MB.
#[allow(clippy::too_many_arguments)]
fn try_open_verified_yt_stream(
    vid: &str,
    stream: AudioStream,
    ua: &'static str,
    cache_dir: &std::path::Path,
    head_only: bool,
    tag: &str,
) -> Result<(ResolvedAudio, Option<PrefetchActivator>), String> {
    if stream.content_length == 0 {
        return Err(format!("{tag}: missing contentLength"));
    }
    let t0 = Instant::now();
    let end0 = (FIRST_CHUNK_SIZE - 1).min(stream.content_length.saturating_sub(1));
    let seg0_url = format!("{}&range=0-{end0}", stream.url);
    let need_probe = stream.content_length > 4 * STREAM_CHUNK_SIZE;
    let probe_len: u64 = 32_768;
    let p_start = if stream.content_length > 2 * 1024 * 1024 + probe_len {
        2 * 1024 * 1024
    } else {
        stream.content_length.saturating_sub(probe_len)
    };
    let p_end = (p_start + probe_len - 1).min(stream.content_length.saturating_sub(1));
    let probe_url = format!("{}&range={p_start}-{p_end}", stream.url);

    let client = Client::new(ua).map_err(|e| format!("{tag} client: {e}"))?;
    let (chunk0_res, probe_ok) = std::thread::scope(|s| {
        let h_probe = if need_probe {
            Some(s.spawn(move || {
                let _mta = http::MtaGuard::new();
                let Ok(c) = Client::new(ua) else {
                    return Err("probe client".to_string());
                };
                match c.get_bytes(&probe_url, Duration::from_secs(4), probe_len + 16_384) {
                    Ok((pcode, pbytes)) if matches!(pcode, 200 | 206) && pbytes.len() >= 4096 => Ok(()),
                    Ok((pcode, _)) => Err(format!("2MB probe HTTP {pcode}")),
                    Err(e) => Err(format!("2MB probe: {e}")),
                }
            }))
        } else {
            None
        };
        let c0 = client.get_bytes(&seg0_url, Duration::from_secs(5), FIRST_CHUNK_SIZE + 32_768);
        let p_res = match h_probe {
            Some(h) => h.join().unwrap_or(Err("probe panicked".to_string())),
            None => Ok(()),
        };
        (c0, p_res)
    });

    match chunk0_res {
        Ok((code, chunk0)) if matches!(code, 200 | 206) && chunk0.len() >= 8_192 => {
            if let Err(pe) = probe_ok {
                return Err(format!("{tag} {pe}"));
            }
            remember_track_loudness(vid, stream.loudness_db);
            let ext = if stream.clean_mime.contains("webm") { "webm" } else { "m4a" };
            let cache_path = cache_dir.join(format!("{vid}.{ext}"));
            if stream.content_length <= FIRST_CHUNK_SIZE {
                let tmp = cache_path.with_extension(format!("part.{ext}"));
                if fs::write(&tmp, &chunk0).is_ok() {
                    let _ = fs::remove_file(&cache_path);
                    if fs::rename(&tmp, &cache_path).is_ok() {
                        return Ok((ResolvedAudio::File(cache_path), None));
                    }
                }
            }
            let dur_s = crate::services::wasapi_player::parse_mp4_mvhd_duration(&chunk0)
                .filter(|d| *d > 0.5)
                .unwrap_or(stream.duration_s as f64);
            let refresh_vid = vid.to_string();
            let expected_len = stream.content_length;
            let expected_itag = stream.itag;
            let refresher: StreamUrlRefresher = Arc::new(move || refresh_yt_progressive_url(&refresh_vid, expected_len, expected_itag));
            let (src, activator) = ProgressiveHttpSource::start_with_mode(
                stream.url,
                ua.to_string(),
                RangeMode::QueryParam,
                stream.content_length,
                &chunk0,
                cache_path,
                ext,
                head_only,
                Some(refresher),
            )
            .map_err(|e| format!("{tag} stream init: {e}"))?;
            let sing_handle = Some(src.sing_handle(dur_s));
            crate::pinfo!(
                "musichub: streaming {vid} ({tag}, itag={}, {} kbps, total={} KB, 64KB ready in {} ms)",
                stream.itag,
                stream.bitrate / 1000,
                stream.content_length / 1024,
                t0.elapsed().as_millis()
            );
            Ok((
                ResolvedAudio::Stream {
                    source: Box::new(src),
                    duration_s: dur_s,
                    ext,
                    sing_handle,
                },
                Some(activator),
            ))
        }
        Ok((code, _)) => Err(format!("{tag} chunk0 HTTP {code}")),
        Err(e) => Err(format!("{tag} chunk0: {e}")),
    }
}

/// Dự phòng luồng phân đoạn HLS của YouTube (`hlsManifestUrl` từ `VISIONOS` / `IOS`):
/// các phân đoạn HLS không bị YouTube cắt 403 sau 1–2 MB theo `visitorData`.
fn try_resolve_yt_hls_stream(vid: &str, hls_manifest_url: &str, fallback_dur_s: u32) -> Result<ResolvedAudio, String> {
    let ua = PlayerProfile::VisionOs.user_agent();
    let client = Client::new(ua).map_err(|e| e.to_string())?;
    let master_resp = client.get(hls_manifest_url, Duration::from_secs(7)).map_err(|e| e.to_string())?;
    if master_resp.status != 200 {
        return Err(format!("HLS master HTTP {}", master_resp.status));
    }
    let media_url =
        pick_best_hls_audio_playlist(&master_resp.body, hls_manifest_url).ok_or_else(|| "no audio playlist in HLS master".to_string())?;
    let media_resp = client.get(&media_url, Duration::from_secs(7)).map_err(|e| e.to_string())?;
    if media_resp.status != 200 {
        return Err(format!("HLS media HTTP {}", media_resp.status));
    }
    let (seg_urls, m3u8_dur_s) =
        parse_hls_media_segments(&media_resp.body, &media_url).ok_or_else(|| "empty HLS media segments".to_string())?;

    let preload_count = 3.min(seg_urls.len());
    let preloaded: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; preload_count]));
    let head_slice = &seg_urls[..preload_count];
    std::thread::scope(|s| {
        for (i, u) in head_slice.iter().enumerate() {
            let pre_bg = Arc::clone(&preloaded);
            s.spawn(move || {
                let _mta = http::MtaGuard::new();
                let Ok(c) = Client::new(ua) else { return };
                if let Ok((sc, b)) = c.get_bytes(u, Duration::from_secs(8), 4 * 1024 * 1024) {
                    if matches!(sc, 200 | 206) && !b.is_empty() {
                        let adts = extract_adts_from_hls_segment(&b);
                        if !adts.is_empty() {
                            if let Ok(mut g) = pre_bg.lock() {
                                g[i] = Some(adts);
                            }
                        }
                    }
                }
            });
        }
    });

    let mut init_ready = Vec::with_capacity(preload_count);
    if let Ok(mut g) = preloaded.lock() {
        for (i, slot) in g.iter_mut().enumerate() {
            let Some(b) = slot.take() else {
                return Err(format!("HLS preload segment {i} failed"));
            };
            init_ready.push((i, b));
        }
    }
    let dur_s = if m3u8_dur_s > 0.5 { m3u8_dur_s } else { fallback_dur_s as f64 };
    crate::pinfo!(
        "musichub: streaming {vid} via YouTube HLS ADTS fallback ({} segments, {:.1}s)",
        seg_urls.len(),
        dur_s
    );
    let src = ProgressiveHlsSource::start_with_options(seg_urls, init_ready, ua, true);
    let sing_handle = Some(src.sing_handle("aac", dur_s));
    Ok(ResolvedAudio::Stream {
        source: Box::new(src),
        duration_s: dur_s,
        ext: "aac",
        sing_handle,
    })
}

/// Thử lấy luồng 256 kbps AAC (`itag=141`) hoặc bài giới hạn tuổi qua phiên đăng nhập `WEB_REMIX` + `ytcipher`.
fn try_resolve_signed_web_remix_stream(
    vid: &str,
    auth: &YtAuthSession,
    visitor_data: Option<&str>,
    cache_dir: &std::path::Path,
    head_only: bool,
) -> Result<(ResolvedAudio, Option<PrefetchActivator>), String> {
    let client = Client::new(WEB_REMIX_UA).map_err(|e| e.to_string())?;
    let plan = fetch_cached_yt_cipher_plan();
    let sts = plan.as_ref().and_then(|p| p.sts);
    let body = build_signed_web_player_body(vid, sts, visitor_data);
    let resp = ytm_post_json(&client, YTM_PLAYER_URL, &body, Some(auth)).map_err(|e| e.to_string())?;
    if resp.status != 200 {
        return Err(format!("WEB_REMIX HTTP {}", resp.status));
    }
    let parsed = parse_player_response(&resp.body)?;
    remember_track_loudness(vid, parsed.loudness_db);

    if let Some((mut c_stream, sc)) = parsed.ciphered {
        if let Some(ref cipher_plan) = plan {
            c_stream.url = apply_deciphered_signature(&sc, cipher_plan);
            if let Ok(ok) = try_open_verified_yt_stream(vid, c_stream, WEB_REMIX_UA, cache_dir, head_only, "SignedWebCipher") {
                return Ok(ok);
            }
        }
    }
    if let Some(d_stream) = parsed.direct {
        return try_open_verified_yt_stream(vid, d_stream, WEB_REMIX_UA, cache_dir, head_only, "SignedWebDirect");
    }
    Err("WEB_REMIX had no usable MP4 stream".into())
}

fn resolve_ytmusic_stream(video_id: &str) -> Result<ResolvedAudio, String> {
    resolve_ytmusic_stream_with_mode(video_id, false).map(|(r, _)| r)
}

fn resolve_ytmusic_stream_with_mode(video_id: &str, head_only: bool) -> Result<(ResolvedAudio, Option<PrefetchActivator>), String> {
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
        return Ok((ResolvedAudio::File(cached_m4a), None));
    }
    static PRUNE_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if PRUNE_TICK.fetch_add(1, Ordering::Relaxed).is_multiple_of(16) {
        prune_audio_cache_dir(&cache_dir, 24);
    }

    let mut visitor_data = fetch_cached_visitor_data();
    let mut last_err = String::new();
    let mut fallback_hls: Option<(String, u32)> = None;
    let signed_auth = YT_AUTH_FOR_STREAM.get().and_then(|m| m.lock().ok()).and_then(|g| g.clone());

    // 1. Ưu tiên tuyệt đối `VisionOs` trước tiên (~120–200 ms, URL trực tiếp không cipher, không bị bóp băng thông `n`-throttle):
    // Nếu gặp HTTP 403 ở mốc 2 MB do `visitorData`, xoay ngay `visitorData` mới mà không tốn thời gian thử tuần tự các hồ sơ chậm.
    for attempt in 0..VISIONOS_VISITOR_ROTATIONS {
        let profile = PlayerProfile::VisionOs;
        let Ok(client) = Client::new(profile.user_agent()) else {
            break;
        };
        let body = profile.build_player_body(&vid, visitor_data.as_deref());
        let mut headers = vec![("X-YouTube-Client-Name", profile.client_name_header())];
        if let Some(ref vd) = visitor_data {
            headers.push(("X-Goog-Visitor-Id", vd.as_str()));
        }
        let mut saw_403 = false;
        let mut unplayable = false;
        match client.post_json_with_headers(YT_PLAYER_URL, &body, &headers, Duration::from_secs(5)) {
            Ok(resp) if resp.status == 200 => match parse_player_response(&resp.body) {
                Ok(parsed) => {
                    remember_track_loudness(&vid, parsed.loudness_db);
                    if fallback_hls.is_none() {
                        if let Some(hls_url) = parsed.hls_manifest_url {
                            fallback_hls = Some((hls_url, parsed.duration_s));
                        }
                    }
                    if let Some(stream) = parsed.direct {
                        let tag = format!("VisionOs#{attempt}");
                        match try_open_verified_yt_stream(&vid, stream, profile.user_agent(), &cache_dir, head_only, &tag) {
                            Ok(ok) => {
                                remember_working_yt_profile(profile);
                                return Ok(ok);
                            }
                            Err(e) => {
                                if e.contains("403") {
                                    saw_403 = true;
                                }
                                last_err = e;
                            }
                        }
                    } else {
                        last_err = "VisionOs: no direct URL".to_string();
                        unplayable = true;
                    }
                }
                Err(e) => {
                    last_err = format!("VisionOs: {e}");
                    unplayable = true;
                }
            },
            Ok(resp) => last_err = format!("VisionOs: HTTP {}", resp.status),
            Err(e) => last_err = format!("VisionOs: {e}"),
        }
        if unplayable || (!saw_403 && attempt >= 1) {
            break;
        }
        if attempt + 1 < VISIONOS_VISITOR_ROTATIONS {
            invalidate_visitor_data();
            visitor_data = fetch_cached_visitor_data();
        }
    }

    // 2. Nếu bài hát giới hạn tuổi / yêu cầu đăng nhập (hoặc `VisionOs` bị chặn), thử phiên đăng nhập `WEB_REMIX` + `ytcipher`.
    if let Some(ref auth) = signed_auth {
        match try_resolve_signed_web_remix_stream(&vid, auth, visitor_data.as_deref(), &cache_dir, head_only) {
            Ok(res) => return Ok(res),
            Err(e) => last_err = e,
        }
    }

    // 3. Thử nhanh hồ sơ dự phòng `Ios` (1 lượt) trước khi chuyển sang HLS.
    for &profile in &ordered_yt_profiles() {
        if profile == PlayerProfile::VisionOs || profile == PlayerProfile::Android {
            continue;
        }
        if let Ok(client) = Client::new(profile.user_agent()) {
            let body = profile.build_player_body(&vid, visitor_data.as_deref());
            let mut headers = vec![("X-YouTube-Client-Name", profile.client_name_header())];
            if let Some(ref vd) = visitor_data {
                headers.push(("X-Goog-Visitor-Id", vd.as_str()));
            }
            if let Ok(resp) = client.post_json_with_headers(YT_PLAYER_URL, &body, &headers, Duration::from_secs(5)) {
                if resp.status == 200 {
                    if let Ok(parsed) = parse_player_response(&resp.body) {
                        remember_track_loudness(&vid, parsed.loudness_db);
                        if fallback_hls.is_none() {
                            if let Some(hls_url) = parsed.hls_manifest_url {
                                fallback_hls = Some((hls_url, parsed.duration_s));
                            }
                        }
                        if let Some(stream) = parsed.direct {
                            if let Ok(ok) = try_open_verified_yt_stream(&vid, stream, profile.user_agent(), &cache_dir, head_only, "Ios#0")
                            {
                                remember_working_yt_profile(profile);
                                return Ok(ok);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Dự phòng HLS ADTS AAC thuần Rust (`hlsManifestUrl`) khi URL progressive bị cắt 403 trên mọi visitor ID.
    if let Some((hls_url, dur_s)) = fallback_hls {
        match try_resolve_yt_hls_stream(&vid, &hls_url, dur_s) {
            Ok(hls_resolved) => return Ok((hls_resolved, None)),
            Err(e) => last_err = format!("{last_err}; HLS: {e}"),
        }
    }

    // 4. Phương án dự phòng cuối cùng bằng `yt-dlp`.
    if !head_only {
        if let Ok(resolved) = resolve_via_ytdlp_stream_or_file(&vid) {
            return Ok((resolved, None));
        }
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
                            let refresh_vid = vid.clone();
                            let refresher: StreamUrlRefresher = Arc::new(move || {
                                let exe = find_or_download_ytdlp().ok()?;
                                let target = format!("https://www.youtube.com/watch?v={refresh_vid}");
                                let new_url = run_ytdlp_get_url(&exe, &target)?;
                                if extract_clen_from_url(&new_url).is_some_and(|clen| clen != total_len) {
                                    return None;
                                }
                                let mode = if new_url.contains("googlevideo.com") {
                                    RangeMode::QueryParam
                                } else {
                                    RangeMode::HttpHeader
                                };
                                Some((new_url, mode))
                            });
                            if let Ok(src) = ProgressiveHttpSource::start(
                                url,
                                WEB_REMIX_UA.to_string(),
                                range_mode,
                                total_len,
                                &chunk0,
                                cache_path,
                                ext,
                                Some(refresher),
                            ) {
                                let sing_handle = Some(src.sing_handle(dur_s));
                                crate::pinfo!("musichub: streaming {vid} via yt-dlp direct URL (total={} KB)", total_len / 1024);
                                return Ok(ResolvedAudio::Stream {
                                    source: Box::new(src),
                                    duration_s: dur_s,
                                    ext,
                                    sing_handle,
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
        LyricsResult::Found {
            lyrics,
            source,
            alternatives,
        } => {
            let sources = if alternatives.is_empty() {
                vec![source.clone()]
            } else {
                alternatives.iter().map(|(s, _)| s.clone()).collect()
            };
            lyrics_to_dto(track_key, lyrics, source, sources)
        }
        LyricsResult::Instrumental => HubLyricsDto {
            track_key: track_key.to_string(),
            status: "instrumental",
            synced: false,
            source: String::new(),
            sources: Vec::new(),
            lines: Vec::new(),
        },
        LyricsResult::NotFound | LyricsResult::Error(_) => HubLyricsDto {
            track_key: track_key.to_string(),
            status: "not_found",
            synced: false,
            source: String::new(),
            sources: Vec::new(),
            lines: Vec::new(),
        },
    }
}

fn lyrics_to_dto(track_key: &str, lyrics: &Lyrics, source: &str, sources: Vec<String>) -> HubLyricsDto {
    let lines = lyrics
        .lines
        .iter()
        .map(|l| LyricLineDto {
            time_s: l.time_s.max(0.0),
            text: l.text.clone(),
            translation: l.translation.clone(),
            romanization: None,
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
        sources,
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

fn fetch_zing_stream_url(sid: &str) -> Result<String, String> {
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
    parse_zing_stream_url(&resp.body).ok_or_else(|| "Zing MP3 track is VIP-only or unavailable".to_string())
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

    let client = Client::new(WEB_REMIX_UA).map_err(|e| e.to_string())?;
    let stream_url = fetch_zing_stream_url(&sid)?;

    // Ưu tiên phát streaming theo đoạn HTTP Range (chỉ cần 64 KB đầu tiên để phát ngay).
    if let Ok((code, chunk0, Some(total_len))) =
        client.get_range_bytes(&stream_url, 0, FIRST_CHUNK_SIZE - 1, Duration::from_secs(8), 64 * 1024 * 1024)
    {
        if code == 206 && total_len > FIRST_CHUNK_SIZE && chunk0.len() >= 16_384 {
            let refresh_sid = sid.clone();
            let refresher: StreamUrlRefresher =
                Arc::new(move || fetch_zing_stream_url(&refresh_sid).ok().map(|u| (u, RangeMode::HttpHeader)));
            if let Ok(src) = ProgressiveHttpSource::start(
                stream_url.clone(),
                WEB_REMIX_UA.to_string(),
                RangeMode::HttpHeader,
                total_len,
                &chunk0,
                cached_mp3.clone(),
                "mp3",
                Some(refresher),
            ) {
                let sing_handle = Some(src.sing_handle(0.0));
                crate::pinfo!("musichub: streaming Zing MP3 {sid} (total={} KB)", total_len / 1024);
                return Ok(ResolvedAudio::Stream {
                    source: Box::new(src),
                    duration_s: 0.0,
                    ext: "mp3",
                    sing_handle,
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
            // Ưu tiên phát streaming theo đoạn HTTP Range để phát ngay sau 64 KB đầu tiên.
            if let Ok((code, chunk0, Some(total_len))) =
                client.get_range_bytes(media_url, 0, FIRST_CHUNK_SIZE - 1, Duration::from_secs(8), 64 * 1024 * 1024)
            {
                if code == 206 && total_len > FIRST_CHUNK_SIZE && chunk0.len() >= 16_384 {
                    let refresh_req_url = req_url.clone();
                    let refresher: StreamUrlRefresher = Arc::new(move || {
                        let c = Client::new(WEB_REMIX_UA).ok()?;
                        let resp = c.get(&refresh_req_url, Duration::from_secs(8)).ok()?;
                        if resp.status != 200 {
                            return None;
                        }
                        let v: serde_json::Value = serde_json::from_str(&resp.body).ok()?;
                        let fresh_url = v.get("url").and_then(|u| u.as_str())?.to_string();
                        Some((fresh_url, RangeMode::HttpHeader))
                    });
                    if let Ok(src) = ProgressiveHttpSource::start(
                        media_url.to_string(),
                        WEB_REMIX_UA.to_string(),
                        RangeMode::HttpHeader,
                        total_len,
                        &chunk0,
                        cached.clone(),
                        "mp3",
                        Some(refresher),
                    ) {
                        let sing_handle = Some(src.sing_handle(track_duration_s));
                        crate::pinfo!("musichub: streaming SoundCloud progressive {sc_id} (total={} KB)", total_len / 1024);
                        return Ok(ResolvedAudio::Stream {
                            source: Box::new(src),
                            duration_s: track_duration_s,
                            ext: "mp3",
                            sing_handle,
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

            // Phát ngay qua `ProgressiveHlsSource` chỉ sau 2–3 đoạn đầu (~20 giây âm thanh) thay vì đợi tải hết cả bài.
            if all_urls.len() > 3 {
                let preload_count = if has_init { 3 } else { 2 }.min(all_urls.len());
                let preloaded: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; preload_count]));
                let urls_slice = &all_urls[..preload_count];
                std::thread::scope(|s| {
                    for (i, u) in urls_slice.iter().enumerate() {
                        let pre_bg = Arc::clone(&preloaded);
                        s.spawn(move || {
                            let _mta = http::MtaGuard::new();
                            let Ok(c) = Client::new(WEB_REMIX_UA) else { return };
                            if let Ok((sc, b)) = c.get_bytes(u, Duration::from_secs(8), 4 * 1024 * 1024) {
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
                    let sing_handle = Some(src.sing_handle(ext, track_duration_s));
                    return Ok(ResolvedAudio::Stream {
                        source: Box::new(src),
                        duration_s: track_duration_s,
                        ext,
                        sing_handle,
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

    // 2. Nếu YT Music Songs chưa khớp chắc chắn, chạy song song cả 3 nguồn (Zing MP3 + YouTube Videos + SoundCloud)
    // để rút ngắn thời gian chuyển bài cầu nối từ vài giây xuống ~400 ms.
    let lang_now = i18n::lang();
    let (zing_cands, yt_gen_cands, sc_cands) = std::thread::scope(|s| {
        let q_ref = &query;
        let h_zing = s.spawn(move || {
            let _mta = http::MtaGuard::new();
            search_zing_mp3(q_ref)
        });
        let h_yt = s.spawn(move || {
            let _mta = http::MtaGuard::new();
            let Ok(c) = Client::new(WEB_REMIX_UA) else {
                return Vec::new();
            };
            let gen_body = build_general_search_body(q_ref, lang_now);
            match c.post_json_with_headers(
                YTM_SEARCH_URL,
                &gen_body,
                &[("Origin", YTM_ORIGIN), ("Referer", "https://music.youtube.com/")],
                Duration::from_secs(5),
            ) {
                Ok(resp) if resp.status == 200 => parse_search_songs(&resp.body),
                _ => Vec::new(),
            }
        });
        let h_sc = s.spawn(move || {
            let _mta = http::MtaGuard::new();
            search_soundcloud(q_ref)
        });
        (
            h_zing.join().unwrap_or_default(),
            h_yt.join().unwrap_or_default(),
            h_sc.join().unwrap_or_default(),
        )
    });
    push_scored(&mut ranked, zing_cands);
    push_scored(&mut ranked, yt_gen_cands);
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
    fn progressive_http_source_auto_refreshes_expired_403_url_mid_stream() {
        use std::sync::atomic::AtomicUsize;

        let total_len = (FIRST_CHUNK_SIZE + STREAM_CHUNK_SIZE + 32_768) as usize;
        let payload: Arc<Vec<u8>> = Arc::new((0..total_len).map(|i| ((i * 31 + 7) & 0xFF) as u8).collect());
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let payload_srv = Arc::clone(&payload);
        let denied_hits = Arc::new(AtomicUsize::new(0));
        let denied_srv = Arc::clone(&denied_hits);

        let srv = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !stop_srv.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        let _ = sock.set_nonblocking(false);
                        let mut rdr = BufReader::new(sock.try_clone().unwrap());
                        let mut req_line = String::new();
                        if rdr.read_line(&mut req_line).unwrap_or(0) == 0 {
                            continue;
                        }
                        loop {
                            let mut hdr = String::new();
                            if rdr.read_line(&mut hdr).unwrap_or(0) == 0 || hdr == "\r\n" || hdr == "\n" {
                                break;
                            }
                        }
                        let target = req_line.split_whitespace().nth(1).unwrap_or("/");
                        if target.contains("token=expired") {
                            denied_srv.fetch_add(1, Ordering::Relaxed);
                            let _ = write_http(&mut sock, "403 Forbidden", "text/plain", b"Expired", false, false);
                            continue;
                        }
                        let mut range_pair = (0usize, payload_srv.len().saturating_sub(1));
                        if let Some((_, q)) = target.split_once('?') {
                            for kv in q.split('&') {
                                if let Some(r) = kv.strip_prefix("range=") {
                                    if let Some((a, b)) = r.split_once('-') {
                                        if let (Ok(s), Ok(e)) = (a.parse::<usize>(), b.parse::<usize>()) {
                                            range_pair = (s, e.min(payload_srv.len().saturating_sub(1)));
                                        }
                                    }
                                }
                            }
                        }
                        let slice = &payload_srv[range_pair.0..=range_pair.1];
                        let _ = write_http(&mut sock, "206 Partial Content", "audio/mp4", slice, false, false);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let expired_url = format!("http://127.0.0.1:{port}/audio?token=expired");
        let fresh_url = format!("http://127.0.0.1:{port}/audio?token=fresh");
        let refresh_calls = Arc::new(AtomicUsize::new(0));
        let rc_bg = Arc::clone(&refresh_calls);
        let refresher: StreamUrlRefresher = Arc::new(move || {
            rc_bg.fetch_add(1, Ordering::Relaxed);
            Some((fresh_url.clone(), RangeMode::QueryParam))
        });

        let tmp_cache = std::env::temp_dir().join(format!("notchneik_test_403_refresh_{port}.m4a"));
        let _ = fs::remove_file(&tmp_cache);

        let mut src = ProgressiveHttpSource::start(
            expired_url,
            WEB_REMIX_UA.to_string(),
            RangeMode::QueryParam,
            total_len as u64,
            &payload[..FIRST_CHUNK_SIZE as usize],
            tmp_cache.clone(),
            "m4a",
            Some(refresher),
        )
        .expect("start progressive source");

        let mut read_back = Vec::with_capacity(total_len);
        src.read_to_end(&mut read_back)
            .expect("read full stream seamlessly across 403 refresh");

        stop.store(true, Ordering::Relaxed);
        drop(src);
        let _ = srv.join();
        let _ = fs::remove_file(&tmp_cache);

        assert_eq!(read_back.len(), total_len);
        assert_eq!(read_back, *payload);
        assert!(denied_hits.load(Ordering::Relaxed) >= 1, "expired URL must have hit 403 first");
        assert_eq!(refresh_calls.load(Ordering::Relaxed), 1, "refresher must be called once");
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
            ResolvedAudio::Stream {
                source, duration_s, ext, ..
            } => player.open_source(source, ext, duration_s, true),
        }

        let deadline = Instant::now() + Duration::from_secs(6);
        let mut opened_dur = 0.0;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(WorkerMsg::PlayerOpened { duration_s, .. }) => {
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
            ResolvedAudio::Stream {
                source, duration_s, ext, ..
            } => player.open_source(source, ext, duration_s, true),
        }

        let deadline = Instant::now() + Duration::from_secs(6);
        let mut opened_dur = 0.0;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(WorkerMsg::PlayerOpened { duration_s, .. }) => {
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
