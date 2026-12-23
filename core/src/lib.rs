//! Lógica pura del notch, sin llamadas al sistema.
//!
//! Organizada por dominio:
//! - [`ui`]: geometría, tema, apariencia, animación y layouts.
//! - [`media`]: reproducción, línea de tiempo y letras.
//! - [`productivity`]: tareas, calendario, Pomodoro, agua, estante y portapapeles.
//! - [`system`]: ajustes, almacenamiento, i18n, alertas y complemento.
//! - [`devices`]: batería de dispositivos inalámbricos.

pub mod devices;
pub mod media;
pub mod productivity;
pub mod system;
pub mod ui;

// Re-exportaciones en la raíz del crate para mantener compatibilidad y
// rutas cortas en todo el workspace.
pub use media::{lrc, lrclib, lyrics_cache, lyrics_lookup, nowplaying, timeline, urlenc};
pub use productivity::{cliphist, datetime, pomodoro, recur, shelf, todo, water};
pub use system::{activity, addon, alerts, i18n, memo, settings, shell_app, store, sysnews};
pub use ui::{
    equalizer, frametime, geom, glass, glass_prefs, hdr, hover, look, lyrics_layout, mascot, music_layout, planner_layout, rusty_skin,
    settings_layout, settings_theme, shelf_layout, spring, svgpath, textedit,
};
