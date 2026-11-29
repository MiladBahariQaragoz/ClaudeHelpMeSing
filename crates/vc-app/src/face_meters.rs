//! Face meters beside the pitch lane (P1-21): four vertical bars, readable from a metre away, for
//! mouth opening, brow raise, chin lift and squint, as changes from the neutral face.

use crate::record::FaceFrame;
use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Vec2};
use std::collections::VecDeque;
use vc_vision::FaceMetrics;

/// Frames the meters are smoothed over (median; about 0.15 s at 30 fps).
const SMOOTH_FRAMES: usize = 5;
/// Panel width.
pub const WIDTH: f32 = 256.0;

struct Meter {
    label: &'static str,
    /// Value range shown (bottom, top); 0 is the neutral face.
    range: (f32, f32),
    /// Above this the bar turns amber: likely tension (`None`: never, e.g. mouth opening).
    warn: Option<f32>,
    value: fn(&FaceMetrics) -> f32,
    unit: &'static str,
}

const METERS: [Meter; 4] = [
    Meter { label: "MOUTH", range: (0.0, 0.6), warn: None, value: |m| m.mouth_open, unit: "" },
    Meter { label: "BROWS", range: (-0.2, 0.6), warn: Some(0.25), value: |m| m.brow_raise, unit: "" },
    Meter { label: "CHIN", range: (-20.0, 20.0), warn: Some(8.0), value: |m| m.head_pitch_deg, unit: "°" },
    Meter { label: "SQUINT", range: (0.0, 0.6), warn: Some(0.3), value: |m| m.squint, unit: "" },
];

/// The newest face, smoothed, relative to `neutral` when there is one. `None`: no face just now.
pub fn current(history: &VecDeque<FaceFrame>, neutral: Option<&FaceMetrics>) -> Option<FaceMetrics> {
    let recent: Vec<FaceMetrics> =
        history.iter().rev().take(SMOOTH_FRAMES).filter_map(|f| f.metrics).collect();
    // The newest frames must mostly show a face, or the face is gone.
    if recent.len() * 2 <= SMOOTH_FRAMES.min(history.len()) || recent.is_empty() {
        return None;
    }
    let median = FaceMetrics::from_array(std::array::from_fn(|i| {
        let mut c: Vec<f32> = recent.iter().map(|m| m.to_array()[i]).collect();
        c.sort_by(f32::total_cmp);
        c[c.len() / 2]
    }));
    Some(neutral.map_or(median, |n| median.minus(n)))
}

/// Draws the meters in the space given. `calibrated`: the values are relative to a neutral face.
pub fn show(ui: &mut egui::Ui, face: Option<&FaceMetrics>, calibrated: bool) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_height(ui.available_height());
        ui.label(egui::RichText::new("FACE").font(theme::font(12.0)).color(theme::MUTED));
        ui.add_space(4.0);
        let note = match (face, calibrated) {
            (None, _) => "No face in view",
            (Some(_), false) => "Record a neutral face for steady zeros",
            (Some(_), true) => "0 = relaxed",
        };
        ui.label(egui::RichText::new(note).font(theme::font(12.0)).color(theme::MUTED));
        ui.add_space(8.0);
        let size = Vec2::new(ui.available_width(), (ui.available_height() - 4.0).max(80.0));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        let col_w = rect.width() / METERS.len() as f32;
        let label_h = 42.0;
        for (i, m) in METERS.iter().enumerate() {
            let x0 = rect.left() + col_w * i as f32;
            let bar = Rect::from_min_max(
                Pos2::new(x0 + col_w * 0.28, rect.top() + 4.0),
                Pos2::new(x0 + col_w * 0.72, rect.bottom() - label_h),
            );
            painter.rect_filled(bar, CornerRadius::same(4), theme::GRID_SHARP);
            let (lo, hi) = m.range;
            let y_of = |v: f32| bar.bottom() - (v.clamp(lo, hi) - lo) / (hi - lo) * bar.height();
            let zero_y = y_of(0.0);
            if lo < 0.0 {
                painter.hline(bar.x_range(), zero_y, egui::Stroke::new(1.0, theme::GRID_C));
            }
            let text = match face {
                Some(f) => {
                    let v = (m.value)(f);
                    let color: Color32 = match m.warn {
                        Some(w) if calibrated && v > w => theme::NEAR.0,
                        _ => theme::INFO.0,
                    };
                    let y = y_of(v);
                    let fill = Rect::from_min_max(
                        Pos2::new(bar.left(), y.min(zero_y)),
                        Pos2::new(bar.right(), y.max(zero_y).max(y.min(zero_y) + 2.0)),
                    );
                    painter.rect_filled(fill, CornerRadius::same(4), color);
                    if m.unit == "°" { format!("{v:+.0}°") } else { format!("{v:+.2}") }
                }
                None => "–".into(),
            };
            let cx = x0 + col_w / 2.0;
            painter.text(
                Pos2::new(cx, rect.bottom() - label_h + 6.0),
                egui::Align2::CENTER_TOP,
                m.label,
                theme::font(11.0),
                theme::MUTED,
            );
            painter.text(
                Pos2::new(cx, rect.bottom() - label_h + 24.0),
                egui::Align2::CENTER_TOP,
                text,
                theme::mono(12.0),
                theme::TEXT,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(mouth: Option<f32>) -> FaceFrame {
        FaceFrame { t: 0.0, metrics: mouth.map(|m| FaceMetrics { mouth_open: m, ..FaceMetrics::default() }) }
    }

    #[test]
    fn meters_show_the_smoothed_change_from_neutral() {
        let neutral = FaceMetrics { mouth_open: 0.05, ..FaceMetrics::default() };
        // One wild frame among steady ones is smoothed away.
        let h: VecDeque<FaceFrame> = [0.3, 0.3, 0.9, 0.3, 0.3].map(|m| frame(Some(m))).into();
        let c = current(&h, Some(&neutral)).unwrap();
        assert!((c.mouth_open - 0.25).abs() < 1e-6);
        // Face gone in most of the newest frames: no reading.
        let h: VecDeque<FaceFrame> = [Some(0.3), Some(0.3), None, None, None].map(frame).into();
        assert!(current(&h, None).is_none());
        assert!(current(&VecDeque::new(), None).is_none());
    }

    /// Texts drawn in one headless frame.
    fn texts(output: &egui::FullOutput) -> Vec<String> {
        output
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    /// Screen rectangles of the texts drawn in one headless frame.
    fn text_rects(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2())))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn meter_labels_and_values_do_not_overlap() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // The panel keeps a 12 px right margin, so the card gets WIDTH - 12.
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH - 12.0, 700.0))),
            ..Default::default()
        };
        // Widest values: negative, two decimals or degrees.
        let face = FaceMetrics {
            mouth_open: -0.55,
            brow_raise: -0.18,
            head_pitch_deg: -19.0,
            squint: 0.55,
            ..FaceMetrics::default()
        };
        let mut rects = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(input(), |ui| show(ui, Some(&face), true));
            rects = text_rects(&out);
            out.drop_without_applying_deltas();
        }
        let row: Vec<&(String, Rect)> = rects
            .iter()
            .filter(|(t, _)| METERS.iter().any(|m| m.label == t) || t.starts_with(['+', '-']))
            .collect();
        assert_eq!(row.len(), 2 * METERS.len(), "{rects:?}");
        for (i, (a, ra)) in row.iter().enumerate() {
            for (b, rb) in &row[i + 1..] {
                assert!(!ra.intersects(*rb), "{a:?} {ra:?} overlaps {b:?} {rb:?}");
            }
        }
    }

    #[test]
    fn meters_and_camera_card_draw_headless() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, 700.0))),
            ..Default::default()
        };
        let tense =
            FaceMetrics { mouth_open: 0.4, brow_raise: 0.35, head_pitch_deg: 12.0, ..FaceMetrics::default() };
        let mut setup = crate::face_setup::FaceSetup::default();
        let mut t = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(input(), |ui| show(ui, Some(&tense), true));
            t = texts(&out);
            out.drop_without_applying_deltas();
            // The camera card is drawn in the right panel; here on its own.
            let out = ctx.run_ui(input(), |ui| setup.card(ui, &vc_vision::FaceStatus::Ready));
            t.extend(texts(&out));
            out.drop_without_applying_deltas();
        }
        for want in
            ["FACE", "MOUTH", "BROWS", "CHIN", "SQUINT", "+0.40", "+12°", "CAMERA", "Record neutral face"]
        {
            assert!(t.iter().any(|s| s == want), "{want} missing from {t:?}");
        }
        let out = ctx.run_ui(input(), |ui| show(ui, None, false));
        assert!(texts(&out).iter().any(|s| s == "No face in view"));
        out.drop_without_applying_deltas();
    }
}
