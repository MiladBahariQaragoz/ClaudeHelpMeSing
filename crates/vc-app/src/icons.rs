//! Phosphor icons (regular weight), drawn from the vendored icon font. The font is a fallback of
//! the text fonts, so an icon can sit inside any label: `format!("{} Today", icons::TODAY)`.

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

const FONT: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");

pub const TODAY: &str = "\u{E712}"; // calendar-check
pub const EXERCISES: &str = "\u{E2F2}"; // list-bullets
pub const FREE_SINGING: &str = "\u{E802}"; // waveform
pub const SETTINGS: &str = "\u{E272}"; // gear-six
pub const MICROPHONE: &str = "\u{E326}";
pub const PLAY: &str = "\u{E3D0}";
pub const PATHS: &str = "\u{E39C}"; // path
pub const CHECK: &str = "\u{E184}"; // check-circle

/// Adds the icon font as the last fallback of `families`.
pub fn add_to_fonts(fonts: &mut FontDefinitions, families: &[FontFamily]) {
    fonts.font_data.insert("phosphor".into(), Arc::new(FontData::from_static(FONT)));
    for f in families {
        fonts.families.entry(f.clone()).or_default().push("phosphor".into());
    }
}
