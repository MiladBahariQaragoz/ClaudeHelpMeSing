//! Visual language: warm monochrome, flat surfaces, hairline borders, color only for meaning.
//! Sizes favor reading from about a meter away while singing.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

pub const CANVAS: Color32 = Color32::from_rgb(0xF7, 0xF6, 0xF3);
pub const SURFACE: Color32 = Color32::from_rgb(0xFB, 0xFB, 0xFA);
pub const BORDER: Color32 = Color32::from_rgb(0xEA, 0xEA, 0xEA);
pub const TEXT: Color32 = Color32::from_rgb(0x2F, 0x34, 0x37);
pub const MUTED: Color32 = Color32::from_rgb(0x78, 0x77, 0x74);
pub const GRID_NATURAL: Color32 = Color32::from_rgb(0xE6, 0xE4, 0xDF);
pub const GRID_SHARP: Color32 = Color32::from_rgb(0xF0, 0xEE, 0xEA);
pub const GRID_C: Color32 = Color32::from_rgb(0xD2, 0xCF, 0xC8);

/// Semantic accents: (text/line color, pale background).
pub const GOOD: (Color32, Color32) =
    (Color32::from_rgb(0x34, 0x65, 0x38), Color32::from_rgb(0xED, 0xF3, 0xEC));
pub const NEAR: (Color32, Color32) =
    (Color32::from_rgb(0x95, 0x64, 0x00), Color32::from_rgb(0xFB, 0xF3, 0xDB));
pub const OFF: (Color32, Color32) =
    (Color32::from_rgb(0x9F, 0x2F, 0x2D), Color32::from_rgb(0xFD, 0xEB, 0xEC));
pub const INFO: (Color32, Color32) =
    (Color32::from_rgb(0x1F, 0x6C, 0x9F), Color32::from_rgb(0xE1, 0xF3, 0xFE));

pub const RADIUS: CornerRadius = CornerRadius::same(8);

/// Cents thresholds for the color of the pitch line and the cents readout.
pub const IN_TUNE_CENTS: f32 = 15.0;
pub const CLOSE_CENTS: f32 = 30.0;

/// Color for a deviation from the nearest note.
pub fn cents_color(cents: f32) -> Color32 {
    let c = cents.abs();
    if c <= IN_TUNE_CENTS {
        GOOD.0
    } else if c <= CLOSE_CENTS {
        NEAR.0
    } else {
        OFF.0
    }
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn card() -> egui::Frame {
    egui::Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(20)
}

/// Installs fonts (Noto Sans if the system has it, egui defaults otherwise) and the light theme.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let load = |path: &str| std::fs::read(path).ok().map(|b| Arc::new(FontData::from_owned(b)));
    let regular = load("/usr/share/fonts/noto/NotoSans-Regular.ttf");
    let heavy = load("/usr/share/fonts/noto/NotoSans-Bold.ttf");
    if let Some(r) = regular {
        fonts.font_data.insert("noto".into(), r);
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "noto".into());
    }
    let bold_fonts = match heavy {
        Some(b) => {
            fonts.font_data.insert("noto-bold".into(), b);
            vec!["noto-bold".to_string()]
        }
        None => fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default(),
    };
    let mut bold_list = bold_fonts;
    bold_list.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(bold_family(), bold_list);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::light();
    v.panel_fill = CANVAS;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.extreme_bg_color = SURFACE;
    v.faint_bg_color = CANVAS;
    v.override_text_color = Some(TEXT);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = CornerRadius::same(6);
    }
    // Neutral, outlined widgets (pickers, toggles, plain buttons), as in the GNOME HIG; only the
    // one main action of a view is dark (`primary_button`).
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.inactive.bg_fill = SURFACE;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.weak_bg_fill = GRID_NATURAL;
    v.widgets.hovered.bg_fill = GRID_NATURAL;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, GRID_C);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.weak_bg_fill = GRID_C;
    v.widgets.active.bg_fill = GRID_C;
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    // Selected toggles and list items: the pale blue of info, not egui's bright default.
    v.selection.bg_fill = INFO.1;
    v.selection.stroke = Stroke::new(1.0, INFO.0);
    ctx.set_theme(egui::Theme::Light);
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, font(16.0));
        s.text_styles.insert(egui::TextStyle::Button, font(15.0));
        s.text_styles.insert(egui::TextStyle::Small, font(13.0));
        s.text_styles.insert(egui::TextStyle::Monospace, mono(13.0));
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
    });
}

pub fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(SURFACE)).fill(TEXT)
}

pub fn secondary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(TEXT)).fill(SURFACE).stroke(Stroke::new(1.0, BORDER))
}

pub fn pill(ui: &mut egui::Ui, text: &str, (fg, bg): (Color32, Color32)) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| ui.label(egui::RichText::new(text).font(bold(11.0)).color(fg)));
}

/// A keyboard key drawn as a keycap.
pub fn kbd(ui: &mut egui::Ui, key: &str) {
    egui::Frame::new()
        .fill(CANVAS)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| ui.label(egui::RichText::new(key).font(mono(12.0)).color(MUTED)));
}

/// Light hover for selectable items (lists, toggles) inside `ui`. The default dark button hover
/// would put dark text on a dark background there.
pub fn light_hover(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    for state in [&mut w.hovered, &mut w.active] {
        state.weak_bg_fill = GRID_NATURAL;
        state.bg_fill = GRID_NATURAL;
        state.fg_stroke = Stroke::new(1.0, TEXT);
    }
}
