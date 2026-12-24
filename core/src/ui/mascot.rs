//! Linh vật của notch khi nghỉ và điều kiện chuyển sang trạng thái nghỉ
//! (spec thông báo và HUD, mục 5.3 và 6.5; D100).
//!
//! Linh vật không giữ trạng thái tự tiến triển: các lần chớp mắt và liếc nhìn
//! được tạo từ một hạt giống (seed), nên `pose(now)` và `next_change(now)` là
//! hàm thuần túy và app chỉ thức dậy tại đúng thời điểm có thay đổi.

use crate::i18n::Text;
use serde::{Deserialize, Serialize};

/// Loại linh vật xuất hiện trên notch khi nghỉ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MascotKind {
    #[default]
    Bolitas,
    Neko,
    Pixel,
    Kitsune,
    Mochi,
}

impl MascotKind {
    pub const ALL: [MascotKind; 5] = [
        MascotKind::Bolitas,
        MascotKind::Neko,
        MascotKind::Pixel,
        MascotKind::Kitsune,
        MascotKind::Mochi,
    ];

    pub fn name(self) -> Text {
        match self {
            MascotKind::Bolitas => Text::new("Bolitas", "Bolitas", "Bolitas"),
            MascotKind::Neko => Text::new("Neko", "Neko", "Mèo Neko"),
            MascotKind::Pixel => Text::new("Pixel", "Pixel", "Robot Pixel"),
            MascotKind::Kitsune => Text::new("Kitsune", "Kitsune", "Cáo Kitsune"),
            MascotKind::Mochi => Text::new("Mochi", "Mochi", "Bé Mochi"),
        }
    }
}

/// Vào trạng thái nghỉ sau khoảng thời gian này không chạm chuột hay bàn phím.
pub const REST_AFTER_S: f64 = 90.0;
/// Linh vật ngủ sau khoảng thời gian nghỉ này.
pub const SLEEP_AFTER_S: f64 = 60.0;
/// Ở chế độ "luôn hiển thị", linh vật ngủ sau 3 phút không có hoạt động.
pub const ALWAYS_SLEEP_AFTER_S: f64 = 180.0;
/// Một lần chớp mắt, từ lúc mở đến khi mở lại.
pub const BLINK_S: f64 = 0.15;
/// Một lần liếc sang một bên, trọn vẹn.
pub const GLANCE_S: f64 = 1.2;
/// Thời gian để đồng tử di chuyển đi và quay về.
pub const GLANCE_RAMP_S: f64 = 0.12;
/// Lời chào khi người dùng quay lại.
pub const GREET_S: f64 = 0.9;
/// Thời lượng phản ứng vui vẻ khi người dùng vuốt/bấm vào linh vật.
pub const PET_S: f64 = 1.15;
/// Thời gian mắt khép lại khi đi vào giấc ngủ.
pub const DOZE_S: f64 = 0.4;

/// Những điều kiện ngăn không cho vào trạng thái nghỉ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestBlockers {
    pub mascot_on: bool,
    pub minimal: bool,
    /// Đang mở, đang có thông báo hay HUD, hoặc đang kéo tệp qua.
    pub busy: bool,
    pub music_playing: bool,
    pub fullscreen: bool,
}

/// Có thể vào trạng thái nghỉ hay không (spec 6.5): đã bật linh vật, không ở
/// chế độ tối giản (không đủ chỗ trong 6 dp), đang rảnh, không phát nhạc và
/// không ở chế độ toàn màn hình.
pub fn can_rest(b: &RestBlockers) -> bool {
    b.mascot_on && !b.minimal && !b.busy && !b.music_playing && !b.fullscreen
}

/// Thời gian còn lại trước khi nghỉ sau `idle_s` giây không có thao tác (tối thiểu 0).
pub fn rest_wait(idle_s: f64, after_s: f64) -> f64 {
    (after_s - idle_s).max(0.0)
}

/// Tư thế của linh vật tại một thời điểm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// 1 là mở mắt, 0 là nhắm mắt.
    pub open: f32,
    /// Hướng nhìn của đồng tử: -1 bên trái, 1 bên phải.
    pub look: f32,
    /// Hướng nhìn dọc: -1 lên trên, 1 xuống dưới (ngó xuống màn hình).
    pub look_y: f32,
    /// Độ nghiêng đầu tò mò: -1 sang trái, 1 sang phải.
    pub tilt: f32,
    /// Độ tò mò / chú ý (0..1): mắt mở to hơn một chút và tai vểnh lên.
    pub curious: f32,
    /// Nháy một mắt: -1 mắt trái, 1 mắt phải.
    pub wink: f32,
    /// Nhún nhẹ: dương nhảy lên, âm hơi cúi xuống.
    pub bounce: f32,
    /// 0 thức, 1 ngủ (mắt nhắm hình vòng cung).
    pub asleep: f32,
    /// 1 khi đang chào (mắt cười).
    pub smile: f32,
    /// Độ rõ của hai má hồng.
    pub cheeks: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            open: 1.0,
            look: 0.0,
            look_y: 0.0,
            tilt: 0.0,
            curious: 0.0,
            wink: 0.0,
            bounce: 0.0,
            asleep: 0.0,
            smile: 0.0,
            cheeks: 0.75,
        }
    }
}

/// Kết quả đánh giá một cử chỉ tại thời điểm cục bộ `g`.
#[derive(Clone, Copy, Debug)]
struct GestureEval {
    open: f32,
    look: f32,
    look_y: f32,
    tilt: f32,
    curious: f32,
    smile: f32,
    wink: f32,
    bounce: f32,
    cheeks_boost: f32,
}

impl Default for GestureEval {
    fn default() -> Self {
        Self {
            open: 1.0,
            look: 0.0,
            look_y: 0.0,
            tilt: 0.0,
            curious: 0.0,
            smile: 0.0,
            wink: 0.0,
            bounce: 0.0,
            cheeks_boost: 0.0,
        }
    }
}

/// Thời gian chuyển tiếp mượt mà cho các cử chỉ tò mò.
const GESTURE_RAMP_S: f64 = 0.16;

#[derive(Clone, Copy, Debug)]
enum GestureKind {
    /// Ngó nghiêng trái-phải.
    LookAround(f32),
    /// Liếc xuống nhìn màn hình.
    PeekDown(f32),
    /// Nghiêng đầu tò mò ngước nhìn.
    CuriousTilt(f32),
    /// Liếc chéo tò mò.
    CuriousScan(f32),
    /// Nháy mắt tinh nghịch.
    Wink(f32),
    /// Nhảy vui vẻ hai nhịp kèm mắt cười.
    HappyHop,
    /// Lắc đầu nghịch ngợm.
    Wiggle(f32),
    /// Chớp mắt đúp nhanh rồi mở to tò mò.
    DoubleBlink,
    /// Ngước nhìn mơ màng.
    LookUpDreamy(f32),
    /// Ngượng ngùng cúi nhìn và đỏ má.
    ShyBlush(f32),
}

impl GestureKind {
    fn duration(self) -> f64 {
        match self {
            GestureKind::LookAround(_) => 1.85,
            GestureKind::PeekDown(_) => 1.50,
            GestureKind::CuriousTilt(_) => 1.60,
            GestureKind::CuriousScan(_) => 1.45,
            GestureKind::Wink(_) => 1.05,
            GestureKind::HappyHop => 1.15,
            GestureKind::Wiggle(_) => 1.35,
            GestureKind::DoubleBlink => 0.62,
            GestureKind::LookUpDreamy(_) => 1.85,
            GestureKind::ShyBlush(_) => 1.60,
        }
    }

    fn eval(self, g: f64) -> GestureEval {
        let mut e = GestureEval::default();
        match self {
            GestureKind::LookAround(dir) => {
                if g < GESTURE_RAMP_S {
                    let k = smoothstep((g / GESTURE_RAMP_S) as f32);
                    e.look = dir * k;
                    e.tilt = dir * 0.45 * k;
                    e.curious = 0.35 * k;
                } else if g < 0.65 {
                    e.look = dir;
                    e.tilt = dir * 0.45;
                    e.curious = 0.35;
                } else if g < 0.95 {
                    let k = smoothstep(((g - 0.65) / 0.30) as f32);
                    e.look = dir + (-dir - dir) * k;
                    e.tilt = dir * 0.45 + (-dir * 0.55 - dir * 0.45) * k;
                    e.curious = 0.35 + (0.45 - 0.35) * k;
                } else if g < 1.65 {
                    e.look = -dir;
                    e.tilt = -dir * 0.55;
                    e.curious = 0.45;
                } else {
                    let k = smoothstep(((1.85 - g) / 0.20) as f32);
                    e.look = -dir * k;
                    e.tilt = -dir * 0.55 * k;
                    e.curious = 0.45 * k;
                }
            }
            GestureKind::PeekDown(dir) => {
                let ramp = (g / GESTURE_RAMP_S).min((1.50 - g) / GESTURE_RAMP_S).min(1.0);
                let k = smoothstep(ramp as f32);
                e.look = dir * 0.35 * k;
                e.look_y = k;
                e.tilt = dir * 0.25 * k;
                e.curious = 0.85 * k;
            }
            GestureKind::CuriousTilt(dir) => {
                let ramp = (g / 0.18).min((1.60 - g) / 0.18).min(1.0);
                let k = smoothstep(ramp as f32);
                e.look = dir * 0.75 * k;
                e.look_y = -0.55 * k;
                e.tilt = dir * k;
                e.curious = k;
            }
            GestureKind::CuriousScan(dir) => {
                let ramp = (g / GESTURE_RAMP_S).min((1.45 - g) / GESTURE_RAMP_S).min(1.0);
                let k = smoothstep(ramp as f32);
                e.look = dir * 0.9 * k;
                e.look_y = 0.55 * k;
                e.tilt = dir * 0.65 * k;
                e.curious = 0.75 * k;
            }
            GestureKind::Wink(dir) => {
                let ramp = (g / GESTURE_RAMP_S).min((1.05 - g) / GESTURE_RAMP_S).min(1.0);
                let k = smoothstep(ramp as f32);
                e.wink = dir * k;
                e.tilt = dir * 0.45 * k;
                e.curious = 0.4 * k;
                e.cheeks_boost = 0.15 * k;
            }
            GestureKind::HappyHop => {
                let phase = (g / 1.15).clamp(0.0, 1.0) as f32;
                e.bounce = (phase * std::f32::consts::TAU).sin().abs();
                e.smile = if (0.08..1.05).contains(&g) { 1.0 } else { 0.0 };
                e.cheeks_boost = 0.22;
            }
            GestureKind::Wiggle(dir) => {
                let env = smoothstep(((g / 0.2).min((1.35 - g) / 0.2).min(1.0)) as f32);
                let t = g as f32;
                e.tilt = dir * (t * 3.0 * std::f32::consts::PI).sin() * env;
                e.curious = 0.65 * env;
                e.bounce = 0.35 * (t * 6.0 * std::f32::consts::PI).sin().abs() * env;
            }
            GestureKind::DoubleBlink => {
                if g < 0.14 {
                    e.open = (((g / 0.14) - 0.5).abs() * 2.0) as f32;
                } else if (0.24..0.38).contains(&g) {
                    e.open = ((((g - 0.24) / 0.14) - 0.5).abs() * 2.0) as f32;
                } else if g >= 0.38 {
                    let k = smoothstep(((0.62 - g) / 0.24).clamp(0.0, 1.0) as f32);
                    e.curious = 0.55 * k;
                }
            }
            GestureKind::LookUpDreamy(dir) => {
                let env = smoothstep(((g / 0.24).min((1.85 - g) / 0.24).min(1.0)) as f32);
                let drift = ((g / 1.85).clamp(0.0, 1.0) as f32 * 2.0 - 1.0) * 0.35 * dir;
                e.look = drift * env;
                e.look_y = -0.95 * env;
                e.tilt = 0.3 * dir * env;
                e.open = 1.0 - 0.14 * env;
            }
            GestureKind::ShyBlush(dir) => {
                let ramp = (g / 0.18).min((1.60 - g) / 0.18).min(1.0);
                let k = smoothstep(ramp as f32);
                e.look = dir * 0.65 * k;
                e.look_y = 0.65 * k;
                e.bounce = -0.55 * k;
                e.tilt = -dir * 0.4 * k;
                e.cheeks_boost = 0.25 * k;
            }
        }
        e
    }

    fn change_points(self, start: f64, out: &mut Vec<f64>) {
        match self {
            GestureKind::LookAround(_) => {
                out.extend([
                    start,
                    start + GESTURE_RAMP_S,
                    start + 0.65,
                    start + 0.95,
                    start + 1.65,
                    start + 1.85,
                ]);
            }
            GestureKind::PeekDown(_) => {
                out.extend([start, start + GESTURE_RAMP_S, start + 1.34, start + 1.50]);
            }
            GestureKind::CuriousTilt(_) | GestureKind::ShyBlush(_) => {
                out.extend([start, start + 0.18, start + 1.42, start + 1.60]);
            }
            GestureKind::CuriousScan(_) => {
                out.extend([start, start + GESTURE_RAMP_S, start + 1.29, start + 1.45]);
            }
            GestureKind::Wink(_) => {
                out.extend([start, start + GESTURE_RAMP_S, start + 0.89, start + 1.05]);
            }
            GestureKind::HappyHop => out.extend([start, start + 1.15]),
            GestureKind::Wiggle(_) => out.extend([start, start + 1.35]),
            GestureKind::DoubleBlink => out.extend([start, start + 0.62]),
            GestureKind::LookUpDreamy(_) => out.extend([start, start + 1.85]),
        }
    }

    fn is_animating(self, g: f64) -> bool {
        match self {
            GestureKind::LookAround(_) => (0.0..GESTURE_RAMP_S).contains(&g) || (0.65..0.95).contains(&g) || (1.65..1.85).contains(&g),
            GestureKind::PeekDown(_) => (0.0..GESTURE_RAMP_S).contains(&g) || (1.34..1.50).contains(&g),
            GestureKind::CuriousTilt(_) | GestureKind::ShyBlush(_) => (0.0..0.18).contains(&g) || (1.42..1.60).contains(&g),
            GestureKind::CuriousScan(_) => (0.0..GESTURE_RAMP_S).contains(&g) || (1.29..1.45).contains(&g),
            GestureKind::Wink(_) => (0.0..GESTURE_RAMP_S).contains(&g) || (0.89..1.05).contains(&g),
            GestureKind::HappyHop => (0.0..1.15).contains(&g),
            GestureKind::Wiggle(_) => (0.0..1.35).contains(&g),
            GestureKind::DoubleBlink => (0.0..0.62).contains(&g),
            GestureKind::LookUpDreamy(_) => (0.0..1.85).contains(&g),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Gesture {
    start: f64,
    kind: GestureKind,
}

/// Linh vật kể từ khi bắt đầu nghỉ.
#[derive(Clone, Debug)]
pub struct Mascot {
    entered: f64,
    seed: u32,
    sleep_after: f64,
    greet_at: Option<f64>,
    pet_at: Option<f64>,
}

impl Mascot {
    pub fn new(now: f64, seed: u32, sleep_after: f64) -> Self {
        Self {
            entered: now,
            seed,
            sleep_after,
            greet_at: None,
            pet_at: None,
        }
    }

    /// Thời điểm bắt đầu vào trạng thái nghỉ.
    pub fn entered(&self) -> f64 {
        self.entered
    }

    pub fn sleep_at(&self) -> f64 {
        self.entered + self.sleep_after
    }

    /// Lùi thời điểm đi ngủ để giữ linh vật thức trong khi người dùng vẫn
    /// đang thao tác.
    pub fn keep_awake(&mut self, now: f64, sleep_after: f64) {
        if now - self.entered > ALWAYS_SLEEP_AFTER_S && !self.animating(now) {
            let mut rng = self.seed | 1;
            self.seed = xorshift(&mut rng);
            self.entered = now;
            self.sleep_after = sleep_after;
        } else {
            self.sleep_after = (now - self.entered).max(0.0) + sleep_after;
        }
    }

    /// Các lần chớp mắt cho đến lúc ngủ: thời điểm bắt đầu và, nếu sau đó có
    /// liếc sang một bên thì hướng nào (khoảng một phần ba số lần).
    pub(crate) fn blinks(&self) -> impl Iterator<Item = (f64, Option<f32>)> + '_ {
        let mut rng = self.seed | 1;
        let mut t = self.entered;
        let end = self.sleep_at();
        std::iter::from_fn(move || {
            t += 4.0 + (xorshift(&mut rng) % 2001) as f64 / 1000.0;
            let r = xorshift(&mut rng);
            let glance = r.is_multiple_of(3).then_some(if r & 8 == 0 { -1.0 } else { 1.0 });
            (t + BLINK_S <= end).then_some((t, glance))
        })
    }

    /// Các cử chỉ tự phát (ngó nghiêng, liếc xuống, nghiêng đầu tò mò)
    /// không chồng chéo với các lần chớp mắt hay liếc nhìn.
    fn gestures(&self) -> Vec<Gesture> {
        let mut rng = (self.seed ^ 0x9E37_79B9) | 1;
        let end = self.sleep_at() - 2.0;
        let blink_windows: Vec<(f64, f64)> = self
            .blinks()
            .map(|(b, glance)| {
                let tail = if glance.is_some() { GLANCE_S } else { 0.0 };
                (b - 0.15, b + BLINK_S + tail + 0.15)
            })
            .collect();
        let mut out = Vec::new();
        let mut last_idx = u32::MAX;
        let mut t = self.entered + 0.85 + (xorshift(&mut rng) % 600) as f64 / 1000.0;
        while t < end {
            let r = xorshift(&mut rng);
            let mut idx = r % 10;
            if idx == last_idx {
                idx = (idx + 1) % 10;
            }
            last_idx = idx;
            let dir = if r & 16 == 0 { -1.0 } else { 1.0 };
            let kind = match idx {
                0 => GestureKind::LookAround(dir),
                1 => GestureKind::PeekDown(dir),
                2 => GestureKind::CuriousTilt(dir),
                3 => GestureKind::CuriousScan(dir),
                4 => GestureKind::Wink(dir),
                5 => GestureKind::HappyHop,
                6 => GestureKind::Wiggle(dir),
                7 => GestureKind::DoubleBlink,
                8 => GestureKind::LookUpDreamy(dir),
                _ => GestureKind::ShyBlush(dir),
            };
            let dur = kind.duration();
            let overlaps = blink_windows.iter().any(|(bs, be)| t < *be && t + dur > *bs);
            if !overlaps && t + dur <= end {
                out.push(Gesture { start: t, kind });
            }
            t += 2.4 + (xorshift(&mut rng) % 2101) as f64 / 1000.0;
        }
        out
    }

    /// Tư thế tại `now`.
    pub fn pose(&self, now: f64) -> Pose {
        if self.greet_at.is_some_and(|g| now >= g) {
            return Pose {
                smile: 1.0,
                cheeks: 0.9,
                ..Default::default()
            };
        }
        if let Some(p) = self.pet_at {
            let elapsed = now - p;
            if (0.0..PET_S).contains(&elapsed) {
                let phase = (elapsed / PET_S) as f32;
                return Pose {
                    open: 1.0,
                    smile: 1.0,
                    bounce: (phase * std::f32::consts::TAU).sin().abs(),
                    tilt: 0.45 * (phase * 2.0 * std::f32::consts::TAU).sin(),
                    cheeks: 1.0,
                    asleep: 0.0,
                    ..Default::default()
                };
            }
        }
        let asleep = smoothstep(((now - self.sleep_at()) / DOZE_S) as f32);
        let mut open = 1.0;
        let mut blink_look = 0.0;
        let mut blink_glance_active = false;
        for (b, glance) in self.blinks() {
            if b > now {
                break;
            }
            let t = (now - b) / BLINK_S;
            if t < 1.0 {
                // Nhắm lại đến giữa rồi mở ra lại.
                open = ((t - 0.5).abs() * 2.0) as f32;
            }
            if let Some(dir) = glance {
                let g = now - (b + BLINK_S);
                if (0.0..GLANCE_S).contains(&g) {
                    let ramp = (g / GLANCE_RAMP_S).min((GLANCE_S - g) / GLANCE_RAMP_S).min(1.0);
                    blink_look = dir * smoothstep(ramp as f32);
                    blink_glance_active = true;
                }
            }
        }
        let mut ge = GestureEval::default();
        for ges in self.gestures() {
            let g = now - ges.start;
            if g < 0.0 {
                break;
            }
            if g < ges.kind.duration() {
                ge = ges.kind.eval(g);
                break;
            }
        }
        let awake = 1.0 - asleep;
        let look = if blink_glance_active { blink_look } else { ge.look };
        Pose {
            open: open.min(ge.open).min(awake),
            look: look * awake,
            look_y: ge.look_y * awake,
            tilt: ge.tilt * awake,
            curious: ge.curious * awake,
            wink: ge.wink * awake,
            bounce: ge.bounce * awake,
            asleep,
            smile: ge.smile * awake,
            cheeks: (0.75 + (0.12 * ge.curious + ge.cheeks_boost).min(0.25) * awake) + (0.5 - 0.75) * asleep,
        }
    }

    /// Các thời điểm mà tư thế bắt đầu hoặc ngừng thay đổi.
    fn changes(&self) -> Vec<f64> {
        if let Some(g) = self.greet_at {
            return vec![g, g + GREET_S];
        }
        let mut v = Vec::new();
        if let Some(p) = self.pet_at {
            v.extend([p, p + PET_S]);
        }
        for (b, glance) in self.blinks() {
            v.extend([b, b + BLINK_S]);
            if glance.is_some() {
                let g = b + BLINK_S;
                v.extend([g + GLANCE_RAMP_S, g + GLANCE_S - GLANCE_RAMP_S, g + GLANCE_S]);
            }
        }
        for ges in self.gestures() {
            ges.kind.change_points(ges.start, &mut v);
        }
        v.extend([self.sleep_at(), self.sleep_at() + DOZE_S]);
        v
    }

    /// Thời điểm kế tiếp sau `now` mà tư thế thay đổi, hoặc `None` nếu sẽ
    /// không đổi nữa (đang ngủ yên).
    pub fn next_change(&self, now: f64) -> Option<f64> {
        self.changes().into_iter().filter(|t| *t > now).reduce(f64::min)
    }

    /// Tư thế tại `now` có đang chuyển động không (cần yêu cầu vẽ khung hình):
    /// một lần chớp mắt, đồng tử đang đi hoặc về, một cử chỉ, hay mắt đang khép lại.
    pub fn animating(&self, now: f64) -> bool {
        if self.greet_at.is_some() {
            return false;
        }
        if self.pet_at.is_some_and(|p| (p..p + PET_S).contains(&now)) {
            return true;
        }
        let dozing = (self.sleep_at()..self.sleep_at() + DOZE_S).contains(&now);
        dozing
            || self.blinks().take_while(|(b, _)| *b <= now).any(|(b, glance)| {
                let g = b + BLINK_S;
                now < g
                    || glance.is_some()
                        && ((g..g + GLANCE_RAMP_S).contains(&now) || (g + GLANCE_S - GLANCE_RAMP_S..g + GLANCE_S).contains(&now))
            })
            || self.gestures().into_iter().any(|ges| {
                let g = now - ges.start;
                g >= 0.0 && g < ges.kind.duration() && ges.kind.is_animating(g)
            })
    }

    /// Người dùng đã quay lại: chào.
    pub fn greet(&mut self, now: f64) {
        self.greet_at = Some(now);
    }

    /// Người dùng vuốt ve / nhấp vào linh vật: nhảy vui vẻ và đánh thức nếu đang ngủ.
    pub fn pet(&mut self, now: f64) {
        self.pet_at = Some(now);
        self.keep_awake(now, ALWAYS_SLEEP_AFTER_S);
    }

    /// Lời chào đã kết thúc.
    pub fn greeting_done(&self, now: f64) -> bool {
        self.greet_at.is_some_and(|g| now >= g + GREET_S)
    }
}

/// Xorshift32: tạo khoảng cách giữa các lần chớp mắt, không cần thư viện ngoài.
fn xorshift(s: &mut u32) -> u32 {
    let mut x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    x
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinks_every_four_to_six_seconds() {
        for seed in [1, 42, 9_000_001] {
            let m = Mascot::new(100.0, seed, SLEEP_AFTER_S);
            let starts: Vec<f64> = m.blinks().map(|b| b.0).filter(|t| *t < 150.0).collect();
            assert!(starts.len() >= 8, "{seed}: {starts:?}");
            let mut prev = 100.0;
            for t in &starts {
                let gap = t - prev;
                assert!((4.0..=6.0).contains(&gap), "{seed}: {gap}");
                prev = *t;
            }
            let mid = starts[0] + BLINK_S / 2.0;
            assert!(m.pose(mid).open < 0.2);
            assert!(m.pose(starts[0] - 0.5).open > 0.99);
        }
    }

    #[test]
    fn about_one_blink_in_three_is_a_glance() {
        let m = Mascot::new(0.0, 7, 400.0);
        let all: Vec<(f64, Option<f32>)> = m.blinks().filter(|b| b.0 < 300.0).collect();
        let glances = all.iter().filter(|b| b.1.is_some()).count() as f64 / all.len() as f64;
        assert!((0.2..=0.5).contains(&glances), "{glances}");
        let (t, dir) = all.iter().find_map(|(t, d)| d.map(|d| (*t, d))).unwrap();
        let held = m.pose(t + BLINK_S + GLANCE_S / 2.0);
        assert!(held.look.abs() > 0.9 && held.look.signum() == dir.signum());
    }

    #[test]
    fn keep_awake_postpones_sleep() {
        let mut m = Mascot::new(0.0, 9, SLEEP_AFTER_S);
        let first_sleep = m.sleep_at();
        m.keep_awake(40.0, ALWAYS_SLEEP_AFTER_S);
        assert!(m.sleep_at() > first_sleep);
        assert_eq!(m.pose(65.0).asleep, 0.0);
        assert!((m.sleep_at() - (40.0 + ALWAYS_SLEEP_AFTER_S)).abs() < 1e-6);
    }

    #[test]
    fn random_gestures_cover_variety_and_stop_when_asleep() {
        let m = Mascot::new(0.0, 42, 240.0);
        let gestures = m.gestures();
        assert!(gestures.len() >= 15, "should schedule many gestures: {}", gestures.len());
        let (mut saw_look_y, mut saw_tilt, mut saw_curious, mut saw_wink, mut saw_bounce) = (false, false, false, false, false);
        for ges in &gestures {
            let mid = ges.start + 0.35;
            let p = m.pose(mid);
            saw_look_y |= p.look_y.abs() > 0.2;
            saw_tilt |= p.tilt.abs() > 0.2;
            saw_curious |= p.curious > 0.2;
            saw_wink |= p.wink.abs() > 0.5;
            saw_bounce |= p.bounce.abs() > 0.2;
            assert!(m.animating(ges.start + 0.05), "ramp-in should animate");
        }
        assert!(saw_look_y && saw_tilt && saw_curious && saw_wink && saw_bounce);
        let asleep = m.pose(240.0 + DOZE_S);
        assert_eq!((asleep.wink, asleep.bounce, asleep.asleep), (0.0, 0.0, 1.0));
        assert_eq!(m.next_change(240.0 + DOZE_S), None);
    }

    #[test]
    fn falls_asleep_after_a_minute() {
        let m = Mascot::new(0.0, 3, SLEEP_AFTER_S);
        let p = m.pose(SLEEP_AFTER_S + DOZE_S);
        assert_eq!((p.asleep, p.open), (1.0, 0.0));
        assert!((p.cheeks - 0.5).abs() < 1e-6);
        assert_eq!(m.next_change(SLEEP_AFTER_S + DOZE_S), None);
        assert!(!m.animating(SLEEP_AFTER_S + 30.0));
        assert!(m.next_change(1.0).is_some_and(|t| t > 1.0));
    }

    #[test]
    fn greeting_smiles_then_ends() {
        let mut m = Mascot::new(0.0, 5, SLEEP_AFTER_S);
        m.greet(70.0);
        let p = m.pose(70.1);
        assert_eq!((p.smile, p.asleep, p.open), (1.0, 0.0, 1.0));
        assert!((p.cheeks - 0.9).abs() < 1e-6);
        assert!(!m.greeting_done(70.0 + GREET_S - 0.01));
        assert!(m.greeting_done(70.0 + GREET_S));
        assert_eq!(m.next_change(70.1), Some(70.0 + GREET_S));
    }

    #[test]
    fn minimal_never_rests() {
        let free = RestBlockers {
            mascot_on: true,
            ..Default::default()
        };
        assert!(can_rest(&free));
        assert!(!can_rest(&RestBlockers { minimal: true, ..free }));
        assert!(!can_rest(&RestBlockers { mascot_on: false, ..free }));
        assert!(!can_rest(&RestBlockers { busy: true, ..free }));
        assert!(!can_rest(&RestBlockers {
            music_playing: true,
            ..free
        }));
        assert!(!can_rest(&RestBlockers { fullscreen: true, ..free }));
    }

    #[test]
    fn rest_wait_counts_down() {
        assert_eq!(rest_wait(30.0, 90.0), 60.0);
        assert_eq!(rest_wait(120.0, 90.0), 0.0);
    }

    #[test]
    fn pet_triggers_happy_pose_and_finishes() {
        let mut m = Mascot::new(0.0, 11, SLEEP_AFTER_S);
        m.pet(70.0);
        let mid = m.pose(70.0 + PET_S * 0.25);
        assert_eq!((mid.smile, mid.open, mid.asleep), (1.0, 1.0, 0.0));
        assert!((mid.cheeks - 1.0).abs() < 1e-6);
        assert!(mid.bounce > 0.5);
        assert!(m.animating(70.0 + 0.2));
        assert!(!m.animating(70.0 + PET_S + 0.01));
    }
}
