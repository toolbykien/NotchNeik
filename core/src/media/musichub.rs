//! Mô hình dữ liệu, thư viện cá nhân, quét nhạc trên máy và gợi ý ngữ cảnh cho Music Hub.

use crate::{t, tf};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

pub const LIBRARY_VERSION: u32 = 1;
const MAX_HISTORY_ITEMS: usize = 250;
const MAX_LOCAL_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 6;

/// Nguồn gốc của một bản nhạc trong Music Hub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    #[default]
    YtMusic,
    Local,
    ZingMp3,
    SoundCloud,
    Spotify,
    AppleMusic,
    NhacCuaTui,
    External,
}

/// Một bản nhạc thống nhất giữa YouTube Music và tệp nhạc trên máy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubTrack {
    /// Mã định danh duy nhất (`yt:<video_id>` hoặc `local:<hex>`).
    pub id: String,
    pub source: TrackSource,
    /// Video ID trên YouTube Music (rỗng với nhạc trên máy).
    pub video_id: String,
    /// Đường dẫn tuyệt đối tới tệp âm thanh (rỗng với YouTube Music).
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Thời lượng tính bằng giây (0 nếu chưa rõ).
    pub duration_s: u32,
    /// URL ảnh bìa (HTTPS với YouTube Music, hoặc endpoint loopback với nhạc máy).
    pub thumbnail_url: String,
    /// Tệp trên máy có nhúng sẵn ảnh bìa bên trong metadata hay không.
    pub has_local_art: bool,
}

impl HubTrack {
    pub fn is_valid(&self) -> bool {
        !self.id.trim().is_empty()
            && !self.title.trim().is_empty()
            && match self.source {
                TrackSource::YtMusic
                | TrackSource::ZingMp3
                | TrackSource::SoundCloud
                | TrackSource::Spotify
                | TrackSource::AppleMusic
                | TrackSource::NhacCuaTui => !self.video_id.trim().is_empty(),
                TrackSource::Local => !self.file_path.trim().is_empty(),
                TrackSource::External => true,
            }
    }
}

/// Phân loại bộ sưu tập khi tìm kiếm (Album, Nghệ sĩ, Playlist).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionKind {
    #[default]
    Album,
    Artist,
    Playlist,
}

/// Một kết quả tìm kiếm dạng Album / Nghệ sĩ / Playlist (hỗ trợ đa nguồn).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubCollection {
    pub browse_id: String,
    pub source: TrackSource,
    pub kind: CollectionKind,
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: String,
}

/// Chế độ lặp lại danh sách phát.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }
}

/// Một bài hát trong danh sách "Gợi ý tiếp theo" kèm nhãn lý do theo ngữ cảnh.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecommendedTrack {
    pub track: HubTrack,
    pub reason: String,
}

/// Playlist cá nhân do người dùng tự tạo hoặc nhập từ đường dẫn ngoài.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPlaylist {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    /// Đường dẫn gốc (Spotify / YouTube Music) dùng để làm mới danh sách mà không tạo bản trùng.
    pub source_url: String,
    pub tracks: Vec<HubTrack>,
}

/// Bản ghi thống kê lượt nghe phục vụ "Nghe gần đây", "Nghe nhiều nhất" và gợi ý theo buổi.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayHistoryEntry {
    pub track: HubTrack,
    pub play_count: u32,
    pub last_played_at: i64,
    /// Lượt nghe theo 4 khung giờ: [sáng 5-11, chiều 12-17, tối 18-22, khuya 23-4].
    pub slot_counts: [u32; 4],
}

/// Toàn bộ dữ liệu bền vững của Music Hub (`musichub.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicHubLibrary {
    pub version: u32,
    pub liked: Vec<HubTrack>,
    pub history: Vec<PlayHistoryEntry>,
    pub playlists: Vec<UserPlaylist>,
    pub local_folders: Vec<String>,
    pub local_tracks: Vec<HubTrack>,
    /// `None`: theo giao diện sáng/tối của Windows; `Some(true)`: tối; `Some(false)`: sáng.
    pub dark_mode: Option<bool>,
    /// Bật chủ đề Tết (hoa đào, hoa mai, pháo hoa cho cả chế độ Sáng và Tối).
    pub tet_theme: bool,
    pub autoplay: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub volume: f32,
    /// Độ bù trễ lời bài hát lưu riêng cho từng bài (`track_key` -> giây, `-10.0..=10.0`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub track_lyric_offsets: HashMap<String, f64>,
    /// Nguồn lời bài hát ưu tiên người dùng chọn cho từng bài (`track_key` -> `"Unison"` / `"LRCLIB"`...).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub track_lyric_sources: HashMap<String, String>,
    /// Chuẩn hóa âm lượng về `-14 LUFS` kèm Limiter chống vỡ tiếng.
    #[serde(default = "default_true")]
    pub loudness_norm: bool,
    /// Mờ dần mượt (Soft Fade) khi bấm Tạm dừng / Phát tiếp và chuyển bài.
    #[serde(default = "default_true")]
    pub soft_fade: bool,
    /// Nối bài liền mạch không khoảng lặng (Gapless Playback).
    #[serde(default = "default_true")]
    pub gapless: bool,
    /// Tự cắt khoảng lặng rỗng đầu và cuối bài hát (Leading / Trailing Silence Trim).
    #[serde(default = "default_true")]
    pub trim_silence: bool,
    /// Thời lượng hòa âm chuyển bài mượt Crossfade (`0` = tắt / dùng Gapless, `2..=12` giây).
    #[serde(default)]
    pub crossfade_secs: u8,
    /// Bật bộ cân bằng âm thanh 10 băng tần (10-Band Equalizer).
    #[serde(default = "default_true")]
    pub eq_enabled: bool,
    /// Tên preset EQ đang chọn (`"flat"`, `"bass"`, `"vocal"`, `"pop"`, `"rock"`, `"acoustic"`, `"night"`, `"custom"`).
    #[serde(default = "default_eq_preset")]
    pub eq_preset: String,
    /// Mức khuếch đại (dB, `-12.0..=12.0`) cho 10 băng tần `[31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k]`.
    #[serde(default)]
    pub eq_bands: [f32; 10],
    /// Mức vang phòng thu Dattorro Plate Reverb (`0.0..=1.0`, `0.0` = tắt).
    #[serde(default)]
    pub reverb_amount: f32,
    /// Kích thước phòng vang (`"room"`, `"hall"`, `"arena"`).
    #[serde(default = "default_reverb_room")]
    pub reverb_room: String,
    /// Độ rộng âm trường Stereo (`0.0` = Mono, `1.0` = mặc định 100%, tới `1.8` = mở rộng 180%).
    #[serde(default = "default_one_f32")]
    pub stereo_width: f32,
    /// Tốc độ phát (`0.5..=1.75`, mặc định `1.0`).
    #[serde(default = "default_one_f32")]
    pub playback_speed: f32,
    /// Dịch tông nhạc theo nửa cung (`-12..=12` semitones, mặc định `0` — rất tiện nâng/hạ tone khi hát Karaoke).
    #[serde(default)]
    pub pitch_semitones: i8,
    /// Giữ nguyên tông giọng gốc khi đổi tốc độ (`true` = WSOLA time-stretch, `false` = đổi cả cao độ kiểu Nightcore / Slowed vinyl).
    #[serde(default = "default_true")]
    pub keep_pitch: bool,
    /// Bật / tắt chế độ tách lời Karaoke Sing.
    #[serde(default)]
    pub sing_enabled: bool,
    /// Mức âm lượng giọng hát chế độ Karaoke Sing (`0.0` = tách bỏ hoàn toàn 100% giọng hát, `1.0` = giữ nguyên giọng gốc).
    #[serde(default)]
    pub vocal_level: f32,
    /// Chế độ tách giọng (`"lead"`: giảm giọng chính giữ bè, `"all"`: tách toàn bộ giọng).
    #[serde(default = "default_vocal_mode")]
    pub vocal_mode: String,
    /// Tự động dịch lời bài hát sang ngôn ngữ đích (`lyrics_translate_lang`).
    #[serde(default)]
    pub lyrics_translate_enabled: bool,
    /// Mã ngôn ngữ đích để dịch lời bài hát (`"vi"`, `"en"`, `"ja"`, `"ko"`, `"zh-CN"`, …).
    #[serde(default = "default_lyrics_translate_lang")]
    pub lyrics_translate_lang: String,
    /// Tự động hiển thị phiên âm Latin (Romaji / Pinyin / Romanization) cho lời chữ không phải Latin.
    #[serde(default)]
    pub lyrics_romanize: bool,
}

fn default_true() -> bool {
    true
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_reverb_room() -> String {
    "hall".to_string()
}

fn default_eq_preset() -> String {
    "flat".to_string()
}

fn default_vocal_mode() -> String {
    "all".to_string()
}

fn default_lyrics_translate_lang() -> String {
    "vi".to_string()
}

impl Default for MusicHubLibrary {
    fn default() -> Self {
        Self {
            version: LIBRARY_VERSION,
            liked: Vec::new(),
            history: Vec::new(),
            playlists: Vec::new(),
            local_folders: Vec::new(),
            local_tracks: Vec::new(),
            dark_mode: Some(true),
            tet_theme: false,
            autoplay: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            volume: 0.85,
            track_lyric_offsets: HashMap::new(),
            track_lyric_sources: HashMap::new(),
            loudness_norm: true,
            soft_fade: true,
            gapless: true,
            trim_silence: true,
            crossfade_secs: 0,
            eq_enabled: true,
            eq_preset: default_eq_preset(),
            eq_bands: [0.0; 10],
            reverb_amount: 0.0,
            reverb_room: default_reverb_room(),
            stereo_width: 1.0,
            playback_speed: 1.0,
            pitch_semitones: 0,
            keep_pitch: true,
            sing_enabled: false,
            vocal_level: 0.0,
            vocal_mode: default_vocal_mode(),
            lyrics_translate_enabled: false,
            lyrics_translate_lang: default_lyrics_translate_lang(),
            lyrics_romanize: false,
        }
    }
}

pub fn time_slot_for_hour(hour: u8) -> usize {
    match hour {
        5..=11 => 0,
        12..=17 => 1,
        18..=22 => 2,
        _ => 3,
    }
}

impl MusicHubLibrary {
    pub fn sanitize(&mut self) {
        if self.version < LIBRARY_VERSION {
            self.version = LIBRARY_VERSION;
        }
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            0.85
        };
        self.liked.retain(|t| t.is_valid());
        dedup_tracks(&mut self.liked);

        self.history.retain(|h| h.track.is_valid() && h.play_count > 0);
        let mut seen = HashSet::new();
        self.history.retain(|h| seen.insert(h.track.id.clone()));
        if self.history.len() > MAX_HISTORY_ITEMS {
            self.history.sort_by_key(|a| std::cmp::Reverse(a.last_played_at));
            self.history.truncate(MAX_HISTORY_ITEMS);
        }

        self.playlists.retain(|p| !p.id.trim().is_empty() && !p.name.trim().is_empty());
        for pl in &mut self.playlists {
            pl.name = clean_title(&pl.name, 80);
            pl.tracks.retain(|t| t.is_valid());
            dedup_tracks(&mut pl.tracks);
        }

        let mut seen_dirs = HashSet::new();
        self.local_folders.retain(|d| {
            let trimmed = d.trim();
            !trimmed.is_empty() && seen_dirs.insert(trimmed.to_lowercase())
        });
        self.local_tracks.retain(|t| t.is_valid());
        dedup_tracks(&mut self.local_tracks);

        self.track_lyric_offsets
            .retain(|k, v| !k.trim().is_empty() && v.is_finite() && v.abs() >= 0.01);
        for v in self.track_lyric_offsets.values_mut() {
            *v = v.clamp(-10.0, 10.0);
        }
        if self.track_lyric_offsets.len() > 1_000 {
            self.track_lyric_offsets.clear();
        }
        self.track_lyric_sources.retain(|k, v| !k.trim().is_empty() && !v.trim().is_empty());
        if self.track_lyric_sources.len() > 1_000 {
            self.track_lyric_sources.clear();
        }
        for b in &mut self.eq_bands {
            *b = if b.is_finite() { b.clamp(-12.0, 12.0) } else { 0.0 };
        }
        if self.eq_preset.trim().is_empty() {
            self.eq_preset = default_eq_preset();
        }
        self.vocal_level = if self.vocal_level.is_finite() {
            self.vocal_level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !matches!(self.vocal_mode.as_str(), "lead" | "all") {
            self.vocal_mode = default_vocal_mode();
        }
        if self.lyrics_translate_lang.trim().is_empty() {
            self.lyrics_translate_lang = default_lyrics_translate_lang();
        }
        self.crossfade_secs = self.crossfade_secs.min(12);
        self.reverb_amount = if self.reverb_amount.is_finite() {
            self.reverb_amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !matches!(self.reverb_room.as_str(), "room" | "hall" | "arena") {
            self.reverb_room = default_reverb_room();
        }
        self.stereo_width = if self.stereo_width.is_finite() {
            self.stereo_width.clamp(0.0, 1.8)
        } else {
            1.0
        };
        self.playback_speed = if self.playback_speed.is_finite() && self.playback_speed > 0.1 {
            self.playback_speed.clamp(0.5, 1.75)
        } else {
            1.0
        };
        self.pitch_semitones = self.pitch_semitones.clamp(-12, 12);
    }

    /// Ghi nhận một lượt phát bài hát.
    pub fn record_play(&mut self, track: &HubTrack, unix_now: i64, hour: u8) {
        if !track.is_valid() {
            return;
        }
        let slot = time_slot_for_hour(hour);
        if let Some(entry) = self.history.iter_mut().find(|e| e.track.id == track.id) {
            entry.track = track.clone();
            entry.play_count = entry.play_count.saturating_add(1);
            entry.last_played_at = unix_now;
            entry.slot_counts[slot] = entry.slot_counts[slot].saturating_add(1);
        } else {
            let mut slot_counts = [0u32; 4];
            slot_counts[slot] = 1;
            self.history.push(PlayHistoryEntry {
                track: track.clone(),
                play_count: 1,
                last_played_at: unix_now,
                slot_counts,
            });
        }
        if self.history.len() > MAX_HISTORY_ITEMS {
            self.history.sort_by_key(|a| std::cmp::Reverse(a.last_played_at));
            self.history.truncate(MAX_HISTORY_ITEMS);
        }
    }

    /// Danh sách "Nghe gần đây" sắp xếp mới nhất trước.
    pub fn recent_tracks(&self, limit: usize) -> Vec<HubTrack> {
        let mut items: Vec<&PlayHistoryEntry> = self.history.iter().collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.last_played_at));
        items.into_iter().take(limit).map(|e| e.track.clone()).collect()
    }

    /// Xóa một bài hát khỏi lịch sử "Nghe gần đây".
    pub fn remove_from_history(&mut self, track_id: &str) -> bool {
        let before = self.history.len();
        self.history.retain(|e| e.track.id != track_id);
        self.history.len() != before
    }

    /// Danh sách "Nghe nhiều nhất" sắp xếp theo tổng lượt phát giảm dần.
    pub fn most_played(&self, limit: usize) -> Vec<(HubTrack, u32)> {
        let mut items: Vec<&PlayHistoryEntry> = self.history.iter().collect();
        items.sort_by(|a, b| {
            b.play_count
                .cmp(&a.play_count)
                .then_with(|| b.last_played_at.cmp(&a.last_played_at))
        });
        items.into_iter().take(limit).map(|e| (e.track.clone(), e.play_count)).collect()
    }

    pub fn is_liked(&self, track_id: &str) -> bool {
        self.liked.iter().any(|t| t.id == track_id)
    }

    /// Thả tim / bỏ tim một bài hát. Trả về `true` nếu sau thao tác bài hát đang được thích.
    pub fn toggle_like(&mut self, track: HubTrack) -> bool {
        if let Some(pos) = self.liked.iter().position(|t| t.id == track.id) {
            self.liked.remove(pos);
            false
        } else if track.is_valid() {
            self.liked.insert(0, track);
            true
        } else {
            false
        }
    }

    pub fn create_playlist(&mut self, name: &str, unix_now: i64) -> Option<UserPlaylist> {
        let clean = clean_title(name, 80);
        if clean.is_empty() {
            return None;
        }
        let seq = self.playlists.len() as u64 + 1;
        let id = format!("pl_{unix_now}_{seq}");
        let pl = UserPlaylist {
            id,
            name: clean,
            created_at: unix_now,
            source_url: String::new(),
            tracks: Vec::new(),
        };
        self.playlists.push(pl.clone());
        Some(pl)
    }

    pub fn find_playlist_by_source_url(&self, source_url: &str) -> Option<&UserPlaylist> {
        let needle = source_url.trim();
        if needle.is_empty() {
            return None;
        }
        self.playlists
            .iter()
            .find(|p| !p.source_url.is_empty() && p.source_url.eq_ignore_ascii_case(needle))
    }

    pub fn set_playlist_source_url(&mut self, playlist_id: &str, source_url: &str) -> bool {
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            pl.source_url = source_url.trim().to_string();
            true
        } else {
            false
        }
    }

    /// Cập nhật lại toàn bộ danh sách bài hát của một playlist tại chỗ (không tạo bản trùng),
    /// đồng thời giữ lại ảnh bìa riêng đã tải trước đó của từng bài Spotify nếu có.
    pub fn replace_playlist_tracks(&mut self, playlist_id: &str, new_name: Option<&str>, tracks: Vec<HubTrack>) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) else {
            return false;
        };
        if let Some(name) = new_name {
            let clean = clean_title(name, 80);
            if !clean.is_empty() {
                pl.name = clean;
            }
        }
        let prev_thumbs: std::collections::HashMap<String, String> = pl
            .tracks
            .iter()
            .filter(|t| !t.thumbnail_url.is_empty())
            .map(|t| (t.id.clone(), t.thumbnail_url.clone()))
            .collect();

        let mut seen = HashSet::new();
        let mut next = Vec::with_capacity(tracks.len());
        for mut t in tracks {
            if !t.is_valid() || !seen.insert(t.id.clone()) {
                continue;
            }
            if matches!(t.source, TrackSource::Spotify | TrackSource::AppleMusic | TrackSource::NhacCuaTui) {
                if let Some(old_thumb) = prev_thumbs.get(&t.id) {
                    if old_thumb != &t.thumbnail_url {
                        t.thumbnail_url = old_thumb.clone();
                    }
                }
            }
            next.push(t);
        }
        pl.tracks = next;
        true
    }

    pub fn rename_playlist(&mut self, playlist_id: &str, new_name: &str) -> bool {
        let clean = clean_title(new_name, 80);
        if clean.is_empty() {
            return false;
        }
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            pl.name = clean;
            true
        } else {
            false
        }
    }

    pub fn delete_playlist(&mut self, playlist_id: &str) -> bool {
        let before = self.playlists.len();
        self.playlists.retain(|p| p.id != playlist_id);
        self.playlists.len() != before
    }

    pub fn add_to_playlist(&mut self, playlist_id: &str, track: HubTrack) -> bool {
        if !track.is_valid() {
            return false;
        }
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) else {
            return false;
        };
        if pl.tracks.iter().any(|t| t.id == track.id) {
            return false;
        }
        pl.tracks.push(track);
        true
    }

    pub fn remove_from_playlist(&mut self, playlist_id: &str, track_id: &str) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) else {
            return false;
        };
        let before = pl.tracks.len();
        pl.tracks.retain(|t| t.id != track_id);
        pl.tracks.len() != before
    }

    /// Tìm kiếm trong kho nhạc trên máy (hỗ trợ cả tiếng Việt không dấu).
    pub fn search_local(&self, query: &str) -> Vec<HubTrack> {
        let q = fold_vi(query);
        if q.is_empty() {
            return self.local_tracks.clone();
        }
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let mut scored: Vec<(u8, &HubTrack)> = self
            .local_tracks
            .iter()
            .filter_map(|t| {
                let title_f = fold_vi(&t.title);
                let artist_f = fold_vi(&t.artist);
                let album_f = fold_vi(&t.album);
                let combined = format!("{title_f} {artist_f} {album_f}");
                if !tokens.iter().all(|tok| combined.contains(tok)) {
                    return None;
                }
                let score = if title_f.starts_with(&q) {
                    3
                } else if title_f.contains(&q) {
                    2
                } else {
                    1
                };
                Some((score, t))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        scored.into_iter().map(|(_, t)| t.clone()).collect()
    }
}

fn dedup_tracks(list: &mut Vec<HubTrack>) {
    let mut seen = HashSet::new();
    list.retain(|t| seen.insert(t.id.clone()));
}

fn clean_title(s: &str, max_chars: usize) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Bỏ dấu tiếng Việt và đưa về chữ thường để tìm kiếm khoan dung ("dem" khớp "Đêm").
pub fn fold_vi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().chars() {
        let mapped = match c {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã'
            | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â' | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ'
            | 'Ệ' => 'e',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở' | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ'
            | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ' | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ' | 'Ũ' | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ'
            | 'Ự' => 'u',
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            other => other.to_lowercase().next().unwrap_or(other),
        };
        out.push(mapped);
    }
    out
}

/// Gắn nhãn lý do gợi ý tự nhiên theo lịch sử nghe, bài đã thích, bài đang phát và buổi trong ngày.
pub fn annotate_recommendations(
    candidates: Vec<HubTrack>,
    current: Option<&HubTrack>,
    lib: &MusicHubLibrary,
    hour: u8,
) -> Vec<RecommendedTrack> {
    let time_reason = match time_slot_for_hour(hour) {
        0 => t!("Great for the morning", "Hợp với buổi sáng"),
        1 => t!("Great for the afternoon", "Hợp với buổi chiều"),
        2 => t!("Great for the evening", "Hợp với buổi tối"),
        _ => t!("Late night vibe", "Hợp với đêm khuya"),
    };

    let mut out = Vec::with_capacity(candidates.len());
    for (idx, track) in candidates.into_iter().enumerate() {
        let artist_fold = fold_vi(&track.artist);
        let frequent_artist = !artist_fold.is_empty()
            && lib
                .history
                .iter()
                .filter(|h| !h.track.artist.is_empty() && fold_vi(&h.track.artist) == artist_fold)
                .map(|h| h.play_count)
                .sum::<u32>()
                >= 2;

        let liked_same_artist = (!artist_fold.is_empty())
            .then(|| {
                lib.liked
                    .iter()
                    .find(|l| l.id != track.id && !l.artist.is_empty() && fold_vi(&l.artist) == artist_fold)
                    .map(|l| l.title.clone())
            })
            .flatten();

        let same_as_current_artist = current
            .filter(|c| !c.artist.trim().is_empty())
            .is_some_and(|c| fold_vi(&c.artist) == artist_fold);

        let reason = if frequent_artist && !track.artist.trim().is_empty() {
            tf!("Because you listen to {}", "Vì bạn hay nghe {}", track.artist)
        } else if let Some(liked_title) = liked_same_artist {
            tf!("Because you liked {}", "Vì bạn thích {}", shorten(&liked_title, 26))
        } else if same_as_current_artist {
            let a = current.map(|c| c.artist.as_str()).unwrap_or(&track.artist);
            tf!("Because you listen to {}", "Vì bạn hay nghe {}", a)
        } else if idx % 4 == 1 {
            time_reason.to_string()
        } else if idx % 4 == 2 {
            if let Some(cur) = current.filter(|c| !c.title.trim().is_empty()) {
                tf!("Matches the vibe of {}", "Cùng chất với {}", shorten(&cur.title, 26))
            } else {
                t!("New discovery", "Khám phá mới").to_string()
            }
        } else {
            t!("New discovery", "Khám phá mới").to_string()
        };

        out.push(RecommendedTrack { track, reason });
    }
    out
}

fn shorten(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.trim().chars().collect();
    if chars.len() <= max_chars {
        s.trim().to_string()
    } else {
        let head: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        format!("{}…", head.trim_end())
    }
}

// ------------------------------------------------------------ Quét nhạc trên máy

fn is_supported_audio_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "m4a" | "aac" | "wav" | "ogg" | "opus" | "wma"
    )
}

pub fn local_track_id(path: &Path) -> String {
    let norm = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    norm.hash(&mut hasher);
    format!("local:{:016x}", hasher.finish())
}

/// Đọc metadata (tiêu đề, nghệ sĩ, album, thời lượng, cờ ảnh bìa) của một tệp âm thanh trên máy.
pub fn probe_local_file(path: &Path) -> Option<HubTrack> {
    if !is_supported_audio_ext(path) || !path.is_file() {
        return None;
    }
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown Track".to_string());

    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    let mut duration_s = 0u32;
    let mut has_local_art = false;

    if let Ok(tagged) = lofty::read_from_path(path) {
        duration_s = tagged.properties().duration().as_secs().min(u32::MAX as u64) as u32;
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title() {
                title = t.trim().to_string();
            }
            if let Some(a) = tag.artist() {
                artist = a.trim().to_string();
            }
            if let Some(al) = tag.album() {
                album = al.trim().to_string();
            }
            has_local_art = !tag.pictures().is_empty();
        }
    }

    if title.is_empty() {
        // Nếu tên tệp có dạng "Nghệ sĩ - Tên bài", tự tách thông minh.
        if artist.is_empty() {
            if let Some((a, t)) = fallback_title.split_once(" - ") {
                let (a, t) = (a.trim(), t.trim());
                if !a.is_empty() && !t.is_empty() {
                    artist = a.to_string();
                    title = t.to_string();
                }
            }
        }
        if title.is_empty() {
            title = fallback_title;
        }
    }
    if artist.is_empty() {
        artist = t!("Local file", "Nhạc trên máy").to_string();
    }

    Some(HubTrack {
        id: local_track_id(path),
        source: TrackSource::Local,
        video_id: String::new(),
        file_path: path.to_string_lossy().into_owned(),
        title,
        artist,
        album,
        duration_s,
        thumbnail_url: String::new(),
        has_local_art,
    })
}

/// Trích xuất ảnh bìa nhúng bên trong tệp nhạc `(mime_type, bytes)`.
pub fn extract_local_cover(file_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let tagged = lofty::read_from_path(Path::new(file_path)).ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag.pictures().first()?;
    let data = pic.data();
    if data.is_empty() {
        return None;
    }
    let mime = match pic.mime_type().map(|m| m.as_str()) {
        Some("image/png") => "image/png",
        Some("image/webp") => "image/webp",
        _ if data.starts_with(b"\x89PNG") => "image/png",
        _ => "image/jpeg",
    };
    Some((mime, data.to_vec()))
}

/// Quét đệ quy danh sách thư mục để lấy toàn bộ các tệp nhạc hợp lệ.
pub fn scan_local_folders(folders: &[String]) -> Vec<HubTrack> {
    let mut files = Vec::new();
    let mut visited = HashSet::new();
    for folder in folders {
        let p = PathBuf::from(folder.trim());
        if p.is_dir() {
            collect_audio_files(&p, 0, &mut visited, &mut files);
        }
    }
    files.sort();
    let mut tracks: Vec<HubTrack> = files.iter().filter_map(|p| probe_local_file(p)).collect();
    tracks.sort_by_key(|a| a.title.to_lowercase());
    dedup_tracks(&mut tracks);
    tracks
}

fn collect_audio_files(dir: &Path, depth: usize, visited: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_LOCAL_FILES {
        return;
    }
    let canon = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(canon) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_LOCAL_FILES {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_audio_files(&path, depth + 1, visited, out);
        } else if is_supported_audio_ext(&path) {
            out.push(path);
        }
    }
}

// ------------------------------------------------------------ Phân tích nguồn Zing MP3 & SoundCloud

/// Cấu hình phiên động của Zing MP3 trích xuất trực tiếp từ trang web khi chạy (không lưu cứng trong mã nguồn).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZingClientConfig {
    pub version: String,
    pub api_key: String,
    pub secret_key: String,
}

/// Tìm URL gói `main.min.js` và chuỗi phiên bản (vd `1.22.9`) từ HTML trang chủ `zingmp3.vn`.
pub fn extract_zing_bundle_url(html: &str) -> Option<(String, String)> {
    let mut rest = html;
    while let Some(idx) = rest.find("/zmp3-desktop/v") {
        let prefix = &rest[..idx];
        let start = prefix.rfind("https://").or_else(|| prefix.rfind("http://"));
        let after = &rest[idx..];
        let end = after.find(['"', '\'', ' ', '>', '<']);
        if let (Some(s), Some(e)) = (start, end) {
            let url = &rest[s..idx + e];
            if url.ends_with(".js") && url.contains("main") {
                let ver_part = &after["/zmp3-desktop/v".len()..];
                if let Some(slash) = ver_part.find('/') {
                    let version = ver_part[..slash].trim();
                    if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                        return Some((url.to_string(), version.to_string()));
                    }
                }
            }
        }
        rest = &rest[idx + 15..];
    }
    None
}

/// Trích xuất cặp `api_key` và `secret_key` động từ gói JS của Zing MP3.
pub fn extract_zing_client_config(js: &str, version: &str) -> Option<ZingClientConfig> {
    let anchor = r#"["ctime","id","type","page","count","version"]"#;
    let idx = js.find(anchor)?;
    let before = &js[idx.saturating_sub(320)..idx];
    let after = &js[idx..(idx + 420).min(js.len())];

    let api_key = find_32_alnum_quoted(before, true)?;
    let secret_key = find_32_alnum_quoted(after, false)?;
    Some(ZingClientConfig {
        version: version.to_string(),
        api_key,
        secret_key,
    })
}

fn find_32_alnum_quoted(slice: &str, from_end: bool) -> Option<String> {
    let bytes = slice.as_bytes();
    let mut found = None;
    let mut i = 0;
    while i + 34 <= bytes.len() {
        let q = bytes[i];
        if (q == b'"' || q == b'\'') && bytes[i + 33] == q {
            let cand = &slice[i + 1..i + 33];
            if cand.bytes().all(|b| b.is_ascii_alphanumeric()) {
                if !from_end {
                    return Some(cand.to_string());
                }
                found = Some(cand.to_string());
            }
        }
        i += 1;
    }
    found
}

/// Phân tích danh sách bài hát từ phản hồi `/api/v2/search/multi` của Zing MP3.
/// Bỏ qua các bài chỉ dành cho VIP (`streamingStatus == 2`) để đảm bảo mọi kết quả đều phát được ngay.
pub fn parse_zing_search_songs(json_text: &str) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    if root.get("err").and_then(|v| v.as_i64()).unwrap_or(-1) != 0 {
        return Vec::new();
    }
    let Some(songs) = root.pointer("/data/songs").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    parse_zing_song_array(songs, 25)
}

/// Phân tích danh sách Playlist / Album / Nghệ sĩ từ phản hồi `/api/v2/search` của Zing MP3.
pub fn parse_zing_search_collections(json_text: &str, kind: CollectionKind) -> Vec<HubCollection> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    if root.get("err").and_then(|v| v.as_i64()).unwrap_or(-1) != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match kind {
        CollectionKind::Artist => {
            let Some(items) = root.pointer("/data/artists").and_then(|v| v.as_array()) else {
                return Vec::new();
            };
            for item in items {
                let alias = item.get("alias").and_then(|v| v.as_str()).unwrap_or("").trim();
                let playlist_id = item.get("playlistId").and_then(|v| v.as_str()).unwrap_or("").trim();
                let key = if !playlist_id.is_empty() { playlist_id } else { alias };
                if key.is_empty() || !seen.insert(key.to_string()) {
                    continue;
                }
                let title = item.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                if title.is_empty() {
                    continue;
                }
                let thumb = item
                    .get("thumbnailM")
                    .or_else(|| item.get("thumbnail"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let browse_id = if !playlist_id.is_empty() {
                    format!("zing:pl:{playlist_id}")
                } else {
                    format!("zing:art:{alias}")
                };
                out.push(HubCollection {
                    browse_id,
                    source: TrackSource::ZingMp3,
                    kind: CollectionKind::Artist,
                    title: title.to_string(),
                    subtitle: "Zing MP3".to_string(),
                    thumbnail_url: thumb.to_string(),
                });
            }
        }
        CollectionKind::Album | CollectionKind::Playlist => {
            let Some(items) = root.pointer("/data/playlists").and_then(|v| v.as_array()) else {
                return Vec::new();
            };
            for item in items {
                let is_album = item.get("isAlbum").and_then(|v| v.as_bool()).unwrap_or(false);
                if kind == CollectionKind::Album && !is_album {
                    continue;
                }
                let Some(encode_id) = item.get("encodeId").and_then(|v| v.as_str()).map(str::trim) else {
                    continue;
                };
                if encode_id.is_empty() || !seen.insert(encode_id.to_string()) {
                    continue;
                }
                let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
                if title.is_empty() {
                    continue;
                }
                let subtitle = item
                    .get("artistsNames")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Zing MP3");
                let thumb = item
                    .get("thumbnailM")
                    .or_else(|| item.get("thumbnail"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                out.push(HubCollection {
                    browse_id: format!("zing:pl:{encode_id}"),
                    source: TrackSource::ZingMp3,
                    kind,
                    title: title.to_string(),
                    subtitle: subtitle.to_string(),
                    thumbnail_url: thumb.to_string(),
                });
            }
        }
    }
    out
}

/// Phân tích danh sách bài hát trong một playlist/album Zing MP3 (`/api/v2/page/get/playlist`).
pub fn parse_zing_playlist_songs(json_text: &str) -> (String, String, Vec<HubTrack>) {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return (String::new(), String::new(), Vec::new());
    };
    if root.get("err").and_then(|v| v.as_i64()).unwrap_or(-1) != 0 {
        return (String::new(), String::new(), Vec::new());
    }
    let title = root
        .pointer("/data/title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let thumb = root
        .pointer("/data/thumbnailM")
        .or_else(|| root.pointer("/data/thumbnail"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let tracks = root
        .pointer("/data/song/items")
        .and_then(|v| v.as_array())
        .map(|arr| parse_zing_song_array(arr, 100))
        .unwrap_or_default();
    (title, thumb, tracks)
}

/// Trích xuất mã `encodeId` từ link playlist/album Zing MP3 (vd `https://zingmp3.vn/album/.../ZWZB969E.html`).
pub fn extract_zing_playlist_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let no_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let path = no_scheme
        .strip_prefix("zingmp3.vn/")
        .or_else(|| no_scheme.strip_prefix("www.zingmp3.vn/"))
        .or_else(|| no_scheme.strip_prefix("m.zingmp3.vn/"))?;
    let clean = path.split(['?', '#']).next().unwrap_or("");
    if !(clean.starts_with("album/") || clean.starts_with("playlist/")) {
        return None;
    }
    let last = clean.rsplit('/').next()?;
    let id = last.strip_suffix(".html").unwrap_or(last).trim();
    if (6..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(id.to_string())
    } else {
        None
    }
}

/// Kiểm tra có phải đường dẫn playlist/set SoundCloud hợp lệ hay không.
pub fn normalize_soundcloud_playlist_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let no_scheme = trimmed.strip_prefix("https://").or_else(|| trimmed.strip_prefix("http://"))?;
    let clean = no_scheme.split(['?', '#']).next().unwrap_or("");
    if let Some(rest) = clean
        .strip_prefix("soundcloud.com/")
        .or_else(|| clean.strip_prefix("www.soundcloud.com/"))
        .or_else(|| clean.strip_prefix("m.soundcloud.com/"))
    {
        if rest.contains("/sets/") {
            return Some(format!("https://soundcloud.com/{rest}"));
        }
    }
    if let Some(rest) = clean.strip_prefix("on.soundcloud.com/") {
        if !rest.is_empty() {
            return Some(format!("https://on.soundcloud.com/{rest}"));
        }
    }
    None
}

/// Kiểm tra và chuẩn hóa đường dẫn playlist/album Apple Music (`https://music.apple.com/...`).
pub fn normalize_apple_music_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let no_scheme = trimmed.strip_prefix("https://").or_else(|| trimmed.strip_prefix("http://"))?;
    let clean = no_scheme.split(['?', '#']).next().unwrap_or("");
    let rest = clean
        .strip_prefix("music.apple.com/")
        .or_else(|| clean.strip_prefix("embed.music.apple.com/"))?;
    if rest.contains("/playlist/") || rest.contains("/album/") {
        Some(format!("https://music.apple.com/{rest}"))
    } else {
        None
    }
}

/// Kiểm tra và chuẩn hóa đường dẫn playlist NhacCuaTui (`https://www.nhaccuatui.com/playlist/...`).
pub fn normalize_nct_playlist_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let no_scheme = trimmed.strip_prefix("https://").or_else(|| trimmed.strip_prefix("http://"))?;
    let clean = no_scheme.split(['?', '#']).next().unwrap_or("");
    let rest = clean
        .strip_prefix("www.nhaccuatui.com/")
        .or_else(|| clean.strip_prefix("nhaccuatui.com/"))
        .or_else(|| clean.strip_prefix("m.nhaccuatui.com/"))?;
    if rest.starts_with("playlist/") && rest.len() > "playlist/".len() + 3 {
        Some(format!("https://www.nhaccuatui.com/{rest}"))
    } else {
        None
    }
}

/// Phân tích HTML trang playlist/album công khai của Apple Music (`<script id="serialized-server-data">`).
pub fn parse_apple_music_html(html: &str) -> (String, Vec<HubTrack>) {
    let mut title = extract_og_title(html)
        .map(|t| {
            t.split(" - ")
                .next()
                .unwrap_or(&t)
                .trim_end_matches(" on Apple Music")
                .trim_end_matches(" trên Apple Music")
                .trim()
                .to_string()
        })
        .unwrap_or_default();

    let marker = "id=\"serialized-server-data\"";
    let Some(pos) = html.find(marker) else {
        return (title, Vec::new());
    };
    let after = &html[pos..];
    let Some(gt) = after.find('>') else {
        return (title, Vec::new());
    };
    let rest = &after[gt + 1..];
    let Some(end) = rest.find("</script>") else {
        return (title, Vec::new());
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(rest[..end].trim()) else {
        return (title, Vec::new());
    };

    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    collect_apple_music_tracks(&root, &mut title, &mut seen, &mut tracks);
    (title, tracks)
}

fn collect_apple_music_tracks(node: &serde_json::Value, title_out: &mut String, seen: &mut HashSet<String>, out: &mut Vec<HubTrack>) {
    match node {
        serde_json::Value::Object(map) => {
            if let Some(sections) = map.get("sections").and_then(|v| v.as_array()) {
                for sec in sections {
                    let Some(items) = sec.get("items").and_then(|v| v.as_array()) else {
                        continue;
                    };
                    for item in items {
                        if title_out.is_empty() {
                            if let Some(t) = item.get("title").and_then(|v| v.as_str()) {
                                if item.get("artistName").is_none() && item.get("duration").is_none() && !t.trim().is_empty() {
                                    *title_out = t.trim().to_string();
                                }
                            }
                        }
                        let Some(artist) = item.get("artistName").and_then(|v| v.as_str()).map(str::trim) else {
                            continue;
                        };
                        let Some(trk_title) = item.get("title").and_then(|v| v.as_str()).map(str::trim) else {
                            continue;
                        };
                        if trk_title.is_empty() {
                            continue;
                        }
                        let raw_id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .and_then(|s| s.rsplit(" - ").next())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(trk_title);
                        let key = format!("am:{raw_id}");
                        if !seen.insert(key.clone()) {
                            continue;
                        }
                        let dur_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
                        let duration_s = if dur_ms > 1000 {
                            ((dur_ms + 500) / 1000) as u32
                        } else {
                            dur_ms as u32
                        };
                        let thumb = item
                            .pointer("/artwork/dictionary/url")
                            .and_then(|v| v.as_str())
                            .map(|u| u.replace("{w}", "500").replace("{h}", "500").replace("{f}", "jpg"))
                            .unwrap_or_default();
                        let album = item
                            .get("tertiaryLinks")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.first())
                            .and_then(|x| x.get("title"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        out.push(HubTrack {
                            id: key,
                            source: TrackSource::AppleMusic,
                            video_id: raw_id.to_string(),
                            file_path: String::new(),
                            title: trk_title.to_string(),
                            artist: artist.to_string(),
                            album,
                            duration_s,
                            thumbnail_url: thumb,
                            has_local_art: false,
                        });
                    }
                }
            }
            for v in map.values() {
                collect_apple_music_tracks(v, title_out, seen, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                collect_apple_music_tracks(v, title_out, seen, out);
            }
        }
        _ => {}
    }
}

/// Phân tích HTML trang playlist công khai của NhacCuaTui (JSON-LD `MusicPlaylist` + dữ liệu bài hát nội tuyến).
pub fn parse_nct_playlist_html(html: &str) -> (String, Vec<HubTrack>) {
    let mut pl_title = String::new();
    let mut pl_image = String::new();
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();

    let mut cursor = html;
    while let Some(pos) = cursor.find("application/ld+json") {
        let after = &cursor[pos..];
        let Some(gt) = after.find('>') else { break };
        let body = &after[gt + 1..];
        let Some(end) = body.find("</script>") else { break };
        let json_str = body[..end].trim();
        cursor = &body[end + 9..];

        let Ok(root) = serde_json::from_str::<serde_json::Value>(json_str) else {
            continue;
        };
        if root.get("@type").and_then(|v| v.as_str()) != Some("MusicPlaylist") {
            continue;
        }
        if let Some(name) = root.get("name").and_then(|v| v.as_str()) {
            pl_title = name.trim().to_string();
        }
        if let Some(img) = root.get("image").and_then(|v| v.as_str()) {
            pl_image = img.trim().to_string();
        }
        if let Some(arr) = root.get("track").and_then(|v| v.as_array()) {
            for item in arr {
                let title = item.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                let key = url.rsplit('/').next().unwrap_or("").split(['?', '#']).next().unwrap_or("").trim();
                if title.is_empty() || key.is_empty() || !seen.insert(key.to_string()) {
                    continue;
                }
                let (thumb, artist, duration_s) = extract_nct_inline_track_meta(html, key);
                tracks.push(HubTrack {
                    id: format!("nct:{key}"),
                    source: TrackSource::NhacCuaTui,
                    video_id: key.to_string(),
                    file_path: url.to_string(),
                    title: title.to_string(),
                    artist,
                    album: String::new(),
                    duration_s,
                    thumbnail_url: if thumb.is_empty() { pl_image.clone() } else { thumb },
                    has_local_art: false,
                });
            }
        }
        if !tracks.is_empty() {
            break;
        }
    }
    (pl_title, tracks)
}

/// Trích xuất ảnh bìa, tên ca sĩ và thời lượng cho một mã bài hát NhacCuaTui từ payload Nuxt nội tuyến:
/// `"<key>","<title>","<thumb_url>","<artist>","<...>","<song_url>",<ts>,<duration_s>`
fn extract_nct_inline_track_meta(html: &str, song_key: &str) -> (String, String, u32) {
    let needle = format!("\"{song_key}\",\"");
    let mut search_from = 0usize;
    while let Some(rel) = html[search_from..].find(&needle) {
        let start = search_from + rel + needle.len();
        search_from = start;
        let slice = &html[start..html.len().min(start + 700)];
        // Bỏ qua tiêu đề, đọc lần lượt các chuỗi JSON kế tiếp: [title], [thumb], [artist]
        let mut fields = Vec::new();
        let mut i = 0usize;
        let bytes = slice.as_bytes();
        // Trường đầu tiên (title) đang nằm sẵn bên trong dấu ngoặc kép mở
        let mut cur = String::new();
        let mut esc = false;
        while i < bytes.len() {
            let b = bytes[i];
            i += 1;
            if esc {
                cur.push(b as char);
                esc = false;
                continue;
            }
            if b == b'\\' {
                esc = true;
                continue;
            }
            if b == b'"' {
                fields.push(cur);
                break;
            }
            cur.push(b as char);
        }
        // Đọc thêm tối đa 3 trường chuỗi tiếp theo (`thumb`, `artist`, ...)
        while fields.len() < 4 && i < bytes.len() {
            while i < bytes.len() && (bytes[i] == b',' || bytes[i] == b' ') {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'"' {
                break;
            }
            i += 1;
            let mut s = String::new();
            let mut e = false;
            let start_str = i;
            while i < bytes.len() {
                let b = bytes[i];
                i += 1;
                if e {
                    e = false;
                    continue;
                }
                if b == b'\\' {
                    e = true;
                    continue;
                }
                if b == b'"' {
                    if let Ok(decoded) = serde_json::from_str::<String>(&format!("\"{}\"", &slice[start_str..i - 1])) {
                        s = decoded;
                    }
                    break;
                }
            }
            fields.push(s);
        }
        if fields.len() >= 3 && fields[1].starts_with("http") {
            let thumb = fields[1].clone();
            let artist = fields[2].trim().to_string();
            // Tìm thời lượng (số nguyên 30..3600) đứng sau timestamp trong phần còn lại của đoạn
            let mut dur_s = 0u32;
            let tail = &slice[i..];
            for tok in tail.split(',').take(6) {
                if let Ok(n) = tok.trim().parse::<u64>() {
                    if (20..=3600).contains(&n) {
                        dur_s = n as u32;
                        break;
                    }
                }
            }
            return (thumb, artist, dur_s);
        }
    }
    (String::new(), String::new(), 0)
}

fn extract_og_title(html: &str) -> Option<String> {
    for pat in ["property=\"og:title\" content=\"", "name=\"apple:title\" content=\""] {
        if let Some(pos) = html.find(pat) {
            let rest = &html[pos + pat.len()..];
            if let Some(end) = rest.find('"') {
                let val = rest[..end].trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

/// Phân tích bảng xếp hạng `#zingchart` từ phản hồi `/api/v2/page/get/chart-home` của Zing MP3.
pub fn parse_zing_chart_songs(json_text: &str, limit: usize) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    if root.get("err").and_then(|v| v.as_i64()).unwrap_or(-1) != 0 {
        return Vec::new();
    }
    let Some(songs) = root.pointer("/data/RTChart/items").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    parse_zing_song_array(songs, limit)
}

fn parse_zing_song_array(songs: &[serde_json::Value], limit: usize) -> Vec<HubTrack> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for s in songs {
        if out.len() >= limit {
            break;
        }
        if s.get("streamingStatus").and_then(|v| v.as_i64()).unwrap_or(1) == 2 {
            continue;
        }
        let Some(encode_id) = s.get("encodeId").and_then(|v| v.as_str()).map(str::trim) else {
            continue;
        };
        if encode_id.is_empty() || !seen.insert(encode_id.to_string()) {
            continue;
        }
        let title = s.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let artist = s.get("artistsNames").and_then(|v| v.as_str()).unwrap_or("").trim();
        let album = s.pointer("/album/title").and_then(|v| v.as_str()).unwrap_or("").trim();
        let duration_s = s.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let thumb = s
            .get("thumbnailM")
            .or_else(|| s.get("thumbnail"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let link = s.get("link").and_then(|v| v.as_str()).unwrap_or("").trim();
        let file_path = if link.starts_with('/') {
            format!("https://zingmp3.vn{link}")
        } else {
            format!("https://zingmp3.vn/bai-hat/{encode_id}.html")
        };
        out.push(HubTrack {
            id: format!("zing:{encode_id}"),
            source: TrackSource::ZingMp3,
            video_id: encode_id.to_string(),
            file_path,
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            duration_s,
            thumbnail_url: thumb.to_string(),
            has_local_art: false,
        });
    }
    out
}

/// Trích xuất URL luồng MP3 (`128` hoặc `320`) từ phản hồi `/api/v2/song/get/streaming` của Zing MP3.
pub fn parse_zing_stream_url(json_text: &str) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(json_text).ok()?;
    if root.get("err").and_then(|v| v.as_i64()).unwrap_or(-1) != 0 {
        return None;
    }
    let data = root.get("data")?;
    for key in ["320", "128"] {
        if let Some(u) = data.get(key).and_then(|v| v.as_str()) {
            let trimmed = u.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Trích xuất `client_id` từ gói JS công khai của SoundCloud.
pub fn extract_sc_client_id(js: &str) -> Option<String> {
    for pat in ["client_id:\"", "client_id=\"", "client_id:'"] {
        if let Some(idx) = js.find(pat) {
            let rest = &js[idx + pat.len()..];
            let quote = pat.chars().last().unwrap_or('"');
            if let Some(end) = rest.find(quote) {
                let tok = rest[..end].trim();
                if tok.len() >= 20 && tok.len() <= 48 && tok.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Some(tok.to_string());
                }
            }
        }
    }
    None
}

/// Phân tích danh sách bài hát từ mảng track JSON của SoundCloud API v2.
pub fn parse_sc_track_array(items: &[serde_json::Value]) -> Vec<HubTrack> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let Some(sc_id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let id_str = sc_id.to_string();
        if !seen.insert(id_str.clone()) {
            continue;
        }
        let has_trans = item
            .pointer("/media/transcodings")
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        if !has_trans {
            continue;
        }
        let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let artist = item.pointer("/user/username").and_then(|v| v.as_str()).unwrap_or("").trim();
        let dur_ms = item
            .get("full_duration")
            .or_else(|| item.get("duration"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let raw_art = item
            .get("artwork_url")
            .and_then(|v| v.as_str())
            .or_else(|| item.pointer("/user/avatar_url").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim();
        let thumb = if raw_art.contains("-large.") {
            raw_art.replace("-large.", "-t500x500.")
        } else {
            raw_art.to_string()
        };
        let permalink = item.get("permalink_url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();

        out.push(HubTrack {
            id: format!("sc:{id_str}"),
            source: TrackSource::SoundCloud,
            video_id: id_str,
            file_path: permalink,
            title: title.to_string(),
            artist: artist.to_string(),
            album: String::new(),
            duration_s: (dur_ms / 1000) as u32,
            thumbnail_url: thumb,
            has_local_art: false,
        });
    }
    out
}

/// Phân tích danh sách bài hát từ phản hồi `/search/tracks` hoặc `/users/{id}/tracks` của SoundCloud API v2.
pub fn parse_sc_search_tracks(json_text: &str) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    let Some(items) = root.get("collection").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    parse_sc_track_array(items)
}

/// Phân tích danh sách bài hát từ phản hồi `/playlists/{id}` của SoundCloud API v2.
pub fn parse_sc_playlist_tracks(json_text: &str) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    let Some(items) = root.get("tracks").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    parse_sc_track_array(items)
}

/// Phân tích danh sách Album / Playlist / Nghệ sĩ từ SoundCloud API v2 (`/search/albums`, `/search/playlists_without_albums`, `/search/users`).
pub fn parse_sc_search_collections(json_text: &str, kind: CollectionKind) -> Vec<HubCollection> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return Vec::new();
    };
    let Some(items) = root.get("collection").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let Some(sc_id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        if !seen.insert(sc_id) {
            continue;
        }
        let (browse_id, title, subtitle, raw_art) = match kind {
            CollectionKind::Artist => {
                let name = item.get("username").and_then(|v| v.as_str()).unwrap_or("").trim();
                let tc = item.get("track_count").and_then(|v| v.as_u64()).unwrap_or(0);
                let sub = if tc > 0 {
                    format!("SoundCloud · {tc}")
                } else {
                    "SoundCloud".to_string()
                };
                let av = item.get("avatar_url").and_then(|v| v.as_str()).unwrap_or("").trim();
                (format!("sc:usr:{sc_id}"), name, sub, av)
            }
            CollectionKind::Album | CollectionKind::Playlist => {
                let name = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
                let user = item.pointer("/user/username").and_then(|v| v.as_str()).unwrap_or("").trim();
                let tc = item.get("track_count").and_then(|v| v.as_u64()).unwrap_or(0);
                let sub = if !user.is_empty() && tc > 0 {
                    format!("{user} · {tc}")
                } else if !user.is_empty() {
                    user.to_string()
                } else {
                    "SoundCloud".to_string()
                };
                let art = item
                    .get("artwork_url")
                    .and_then(|v| v.as_str())
                    .or_else(|| item.pointer("/user/avatar_url").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .trim();
                (format!("sc:pl:{sc_id}"), name, sub, art)
            }
        };
        if title.is_empty() {
            continue;
        }
        let thumb = if raw_art.contains("-large.") {
            raw_art.replace("-large.", "-t500x500.")
        } else {
            raw_art.to_string()
        };
        out.push(HubCollection {
            browse_id,
            source: TrackSource::SoundCloud,
            kind,
            title: title.to_string(),
            subtitle,
            thumbnail_url: thumb,
        });
    }
    out
}

/// Phân tích danh sách đoạn âm thanh (kèm `#EXT-X-MAP:URI="..."` nếu là fMP4) từ tệp M3U8 của SoundCloud.
pub fn parse_sc_m3u8_segments(m3u8: &str) -> (Option<String>, Vec<String>) {
    let mut init_url = None;
    let mut segs = Vec::new();
    for line in m3u8.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("#EXT-X-MAP:") {
            if let Some(idx) = rest.find("URI=\"") {
                let after = &rest[idx + 5..];
                if let Some(end) = after.find('"') {
                    let u = after[..end].trim();
                    if u.starts_with("http://") || u.starts_with("https://") {
                        init_url = Some(u.to_string());
                    }
                }
            }
        } else if !trimmed.starts_with('#') && (trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
            segs.push(trimmed.to_string());
        }
    }
    (init_url, segs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(id: &str, title: &str, artist: &str) -> HubTrack {
        HubTrack {
            id: format!("yt:{id}"),
            source: TrackSource::YtMusic,
            video_id: id.to_string(),
            file_path: String::new(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: String::new(),
            duration_s: 200,
            thumbnail_url: String::new(),
            has_local_art: false,
        }
    }

    #[test]
    fn vietnamese_accent_folding_matches_cleanly() {
        assert_eq!(fold_vi("Thành phố ngủ muộn"), "thanh pho ngu muon");
        assert_eq!(fold_vi("Đêm ở toa số bảy"), "dem o toa so bay");
    }

    #[test]
    fn history_tracks_recent_and_most_played() {
        let mut lib = MusicHubLibrary::default();
        let t1 = sample_track("v1", "Vườn đêm", "Tím Tím");
        let t2 = sample_track("v2", "Năm ngọn núi", "Đỉnh Gió");
        lib.record_play(&t1, 100, 20);
        lib.record_play(&t2, 200, 21);
        lib.record_play(&t1, 300, 22);

        let top = lib.most_played(5);
        assert_eq!(top[0].0.id, "yt:v1");
        assert_eq!(top[0].1, 2);
        assert_eq!(top[1].0.id, "yt:v2");

        let recent = lib.recent_tracks(5);
        assert_eq!(recent[0].id, "yt:v1");
        assert_eq!(recent[1].id, "yt:v2");

        assert!(lib.remove_from_history("yt:v1"));
        assert!(!lib.remove_from_history("yt:v1"));
        let recent_after = lib.recent_tracks(5);
        assert_eq!(recent_after.len(), 1);
        assert_eq!(recent_after[0].id, "yt:v2");
    }

    #[test]
    fn parses_zing_mp3_and_soundcloud_responses() {
        let zing_json = r#"{
            "err": 0,
            "data": {
                "songs": [
                    { "encodeId": "abc123", "title": "Nơi Này Có Anh", "artistsNames": "Sơn Tùng M-TP", "duration": 260, "streamingStatus": 1, "thumbnailM": "https://photo.zmdcdn.me/a.jpg", "link": "/bai-hat/abc123.html" },
                    { "encodeId": "vip999", "title": "VIP Only", "artistsNames": "A", "duration": 200, "streamingStatus": 2 }
                ]
            }
        }"#;
        let z_tracks = parse_zing_search_songs(zing_json);
        assert_eq!(z_tracks.len(), 1);
        assert_eq!(z_tracks[0].id, "zing:abc123");
        assert_eq!(z_tracks[0].source, TrackSource::ZingMp3);

        let z_chart_json = r#"{
            "err": 0,
            "data": { "RTChart": { "items": [
                { "encodeId": "c1", "title": "Chart 1", "artistsNames": "Ca sĩ 1", "duration": 210, "streamingStatus": 1 },
                { "encodeId": "c2", "title": "Chart VIP", "artistsNames": "Ca sĩ 2", "duration": 210, "streamingStatus": 2 }
            ] } }
        }"#;
        let zc = parse_zing_chart_songs(z_chart_json, 10);
        assert_eq!(zc.len(), 1);
        assert_eq!(zc[0].id, "zing:c1");

        let z_html = r#"<script src="https://zmdjs.zmdcdn.me/zmp3-desktop/v1.22.9/static/js/main.min.js"></script>"#;
        let (b_url, ver) = extract_zing_bundle_url(z_html).unwrap();
        assert_eq!(ver, "1.22.9");
        assert!(b_url.ends_with("main.min.js"));

        let fake_js = r#"var o="AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",m=["ctime","id","type","page","count","version"];function v(e,t){return p()(e+r,"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB")}"#;
        let cfg = extract_zing_client_config(fake_js, &ver).unwrap();
        assert_eq!(cfg.api_key, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(cfg.secret_key, "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");

        let sc_json = r#"{
            "collection": [{
                "id": 1825320069,
                "title": "Lofi Night",
                "duration": 185000,
                "artwork_url": "https://i1.sndcdn.com/artworks-1-large.jpg",
                "permalink_url": "https://soundcloud.com/a/b",
                "user": { "username": "DJ Chill" },
                "media": { "transcodings": [{ "url": "https://api-v2.soundcloud.com/x" }] }
            }]
        }"#;
        let sc_tracks = parse_sc_search_tracks(sc_json);
        assert_eq!(sc_tracks.len(), 1);
        assert_eq!(sc_tracks[0].id, "sc:1825320069");
        assert_eq!(sc_tracks[0].source, TrackSource::SoundCloud);
        assert!(sc_tracks[0].thumbnail_url.contains("-t500x500."));

        let m3u8 = "#EXTM3U\n#EXT-X-MAP:URI=\"https://cdn/init.mp4\"\n#EXTINF:10.0,\nhttps://cdn/0.m4s\nhttps://cdn/1.m4s\n";
        let (init, segs) = parse_sc_m3u8_segments(m3u8);
        assert_eq!(init.as_deref(), Some("https://cdn/init.mp4"));
        assert_eq!(segs.len(), 2);
    }

    #[test]
    fn like_and_playlist_crud_work() {
        let mut lib = MusicHubLibrary::default();
        let t1 = sample_track("v1", "Vườn đêm", "Tím Tím");
        assert!(lib.toggle_like(t1.clone()));
        assert!(lib.is_liked(&t1.id));
        assert!(!lib.toggle_like(t1.clone()));
        assert!(!lib.is_liked(&t1.id));

        let pl = lib.create_playlist("Nhạc đêm", 1000).unwrap();
        assert!(lib.add_to_playlist(&pl.id, t1.clone()));
        assert!(!lib.add_to_playlist(&pl.id, t1.clone()), "không thêm trùng bài");
        assert_eq!(lib.playlists[0].tracks.len(), 1);
        assert!(lib.remove_from_playlist(&pl.id, &t1.id));
        assert!(lib.delete_playlist(&pl.id));
        assert!(lib.playlists.is_empty());
    }
}
