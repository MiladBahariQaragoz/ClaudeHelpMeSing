//! The camera card and the camera check (P1-20).
//!
//! The card under PRACTICE shows framing and lighting advice and opens the camera check. The check
//! replaces the pitch lane while it runs: a live, mirrored picture with a box around the face, then
//! three seconds of a relaxed face (the neutral face that face measures are relative to), then ten
//! seconds of holding that face to show whether the measures are steady in this room and light,
//! then the result. The picture is only shown, never stored.

use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};
use vc_vision::{
    Calibrator, CameraFrame, Face, FaceMetrics, FaceSample, FaceStatus, FramingIssue, HOLD_LIMITS, HOLD_S,
    HoldCheck, HoldResult, NEUTRAL_S, check_framing, face_box,
};

/// How often the framing is checked; the advice should not flicker.
const FRAMING_EVERY: Duration = Duration::from_millis(500);
/// An issue is shown once it was seen in this many checks in a row (and hidden the same way).
const STEADY_CHECKS: u8 = 3;
/// The count before the neutral recording, seconds.
const COUNTDOWN_S: f32 = 3.0;
/// A tracked face older than this (by capture time) no longer counts as "in view".
const FACE_FRESH_NS: u128 = 200_000_000;

/// Where the camera check is.
#[derive(Debug)]
enum Stage {
    /// Live picture and framing advice; waiting for "Record neutral face".
    Framing,
    Countdown {
        until: Instant,
    },
    Recording(Calibrator),
    Hold(HoldCheck),
    Done(HoldResult),
}

impl Stage {
    /// Step number shown in the header (1 framing, 2 record, 3 hold, 4 result).
    fn step(&self) -> usize {
        match self {
            Stage::Framing => 1,
            Stage::Countdown { .. } | Stage::Recording(_) => 2,
            Stage::Hold(_) => 3,
            Stage::Done(_) => 4,
        }
    }
}

#[derive(Default)]
pub struct FaceSetup {
    /// Newest tracked face and its capture time.
    face: Option<(u128, Face)>,
    newest_ns: u128,
    /// Newest camera frame, for the preview while the check is open.
    frame: Option<CameraFrame>,
    checked_at: Option<Instant>,
    /// Issues found in the last check, with how many checks in a row they were seen.
    candidate: Vec<FramingIssue>,
    candidate_runs: u8,
    shown: Vec<FramingIssue>,
    /// The singer said the light behind them stays: the backlight advice is not shown.
    backlight_ok: bool,
    /// "Got it" was clicked on the backlight advice and the app has not saved it yet.
    backlight_dismissed: bool,
    neutral: Option<FaceMetrics>,
    /// Outcome of the last neutral recording, for the card.
    message: Option<(String, bool)>,
    /// `Some` while the camera check is open.
    check: Option<Stage>,
    preview: Option<egui::TextureHandle>,
    preview_seq: Option<u32>,
}

impl FaceSetup {
    pub fn new(backlight_ok: bool) -> Self {
        Self { backlight_ok, ..Self::default() }
    }

    /// Takes the newest face results and frame; returns a neutral face once one is recorded.
    pub fn feed(&mut self, samples: &[FaceSample], frame: Option<&CameraFrame>) -> Option<FaceMetrics> {
        let mut recorded = None;
        if let Some(Stage::Countdown { until }) = self.check
            && Instant::now() >= until
        {
            self.check = Some(Stage::Recording(Calibrator::new()));
        }
        for s in samples {
            self.newest_ns = s.ns;
            self.face = s.face.clone().map(|f| (s.ns, f));
            match self.check.as_mut() {
                Some(Stage::Recording(c)) => match c.push(s) {
                    None => {}
                    Some(Ok(n)) => {
                        self.neutral = Some(n);
                        self.message = Some(("Neutral face recorded.".into(), true));
                        self.check = Some(Stage::Hold(HoldCheck::new(n)));
                        recorded = Some(n);
                    }
                    Some(Err(e)) => {
                        self.message = Some((e.to_string(), false));
                        self.check = Some(Stage::Framing);
                    }
                },
                Some(Stage::Hold(h)) => {
                    if let Some(r) = h.push(s) {
                        self.check = Some(Stage::Done(r));
                    }
                }
                _ => {}
            }
        }
        if let Some(frame) = frame {
            self.frame = Some(frame.clone());
            if self.checked_at.is_none_or(|t| t.elapsed() >= FRAMING_EVERY) {
                self.checked_at = Some(Instant::now());
                let issues = check_framing(frame, self.fresh_face(frame.ns));
                if issues == self.candidate {
                    self.candidate_runs = self.candidate_runs.saturating_add(1);
                } else {
                    self.candidate = issues;
                    self.candidate_runs = 1;
                }
                if self.candidate_runs >= STEADY_CHECKS {
                    self.shown = self.candidate.clone();
                }
            }
        }
        recorded
    }

    /// The face, if it was tracked in the frame at `ns` or just before.
    fn fresh_face(&self, ns: u128) -> Option<&Face> {
        self.face.as_ref().filter(|(t, _)| ns.abs_diff(*t) < FACE_FRESH_NS).map(|(_, f)| f)
    }

    /// Uses a neutral face saved in an earlier session (`recorded_at`: RFC 3339) until a new one is
    /// recorded.
    pub fn use_saved(&mut self, n: FaceMetrics, recorded_at: &str) {
        if self.neutral.is_some() {
            return;
        }
        self.neutral = Some(n);
        let day = recorded_at.get(..10).unwrap_or(recorded_at);
        self.message = Some((
            format!("Using your neutral face from {day}. Check the camera to record a new one."),
            true,
        ));
    }

    /// The neutral face recorded this session, if any.
    pub fn neutral(&self) -> Option<&FaceMetrics> {
        self.neutral.as_ref()
    }

    /// The camera check is open (it takes the place of the pitch lane).
    pub fn check_open(&self) -> bool {
        self.check.is_some()
    }

    pub fn close_check(&mut self) {
        self.check = None;
        self.preview = None;
        self.preview_seq = None;
    }

    /// True once after "Got it" on the backlight advice, so the app can save it.
    pub fn take_backlight_dismissed(&mut self) -> bool {
        std::mem::take(&mut self.backlight_dismissed)
    }

    /// Framing issues to show now (the backlight advice left out once the singer dismissed it).
    fn issues(&self) -> Vec<FramingIssue> {
        self.shown.iter().copied().filter(|i| !(self.backlight_ok && *i == FramingIssue::Backlit)).collect()
    }

    /// The card under the practice card.
    pub fn card(&mut self, ui: &mut egui::Ui, status: &FaceStatus) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Camera").font(theme::bold(13.0)).color(theme::MUTED));
            ui.add_space(8.0);
            match status {
                FaceStatus::Loading => {
                    muted(ui, "Loading face tracking…");
                    return;
                }
                FaceStatus::Unavailable(_) => {
                    muted(ui, "No face tracking. Get the models with `vcoach models fetch`.");
                    return;
                }
                FaceStatus::Ready => {}
            }
            if self.check.is_some() {
                muted(ui, "Camera check running on the left.");
                return;
            }
            self.framing_ui(ui);
            ui.add_space(8.0);
            let (text, ok) = match (&self.message, self.neutral) {
                (Some((t, ok)), _) => (t.as_str(), *ok),
                (None, Some(_)) => ("Neutral face recorded.", true),
                (None, None) => ("No neutral face yet: face meters show raw values.", false),
            };
            let color = if ok { theme::GOOD.0 } else { theme::MUTED };
            ui.label(egui::RichText::new(text).font(theme::font(13.0)).color(color));
            ui.add_space(8.0);
            let label = if self.neutral.is_some() { "Check camera again" } else { "Check camera" };
            if ui
                .add(theme::primary_button(label))
                .on_hover_text("A live picture, then three seconds of a relaxed face that face measures are relative to.")
                .clicked()
            {
                self.check = Some(Stage::Framing);
                self.message = None;
            }
        });
    }

    fn framing_ui(&mut self, ui: &mut egui::Ui) {
        let issues = self.issues();
        if issues.is_empty() {
            if self.candidate_runs >= STEADY_CHECKS && self.shown.len() == issues.len() {
                theme::pill(ui, "FRAMING GOOD", theme::GOOD);
            }
            return;
        }
        for issue in issues {
            ui.horizontal_wrapped(|ui| {
                theme::pill(ui, label(issue), theme::NEAR);
                ui.label(egui::RichText::new(issue.advice()).font(theme::font(13.0)).color(theme::TEXT));
                if issue == FramingIssue::Backlit
                    && ui
                        .add(egui::Button::new(egui::RichText::new("Got it").font(theme::font(13.0))).frame(false))
                        .on_hover_text("The light behind me stays. Stop showing this; a face too dark to measure is still reported.")
                        .clicked()
                {
                    self.backlight_ok = true;
                    self.backlight_dismissed = true;
                }
            });
            ui.add_space(4.0);
        }
    }
}

fn muted(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::font(14.0)).color(theme::MUTED));
}

fn label(issue: FramingIssue) -> &'static str {
    match issue {
        FramingIssue::NoFace => "NO FACE",
        FramingIssue::Dark => "DARK",
        FramingIssue::Backlit => "BACKLIT",
        FramingIssue::OffCenter => "OFF CENTER",
        FramingIssue::TooFar => "TOO FAR",
        FramingIssue::TooClose => "TOO CLOSE",
        FramingIssue::TurnedAway => "TURNED AWAY",
    }
}

/// A neutral face read back from its logged form; `None` when a metric is missing.
pub fn neutral_from_log(map: &std::collections::BTreeMap<String, f64>) -> Option<FaceMetrics> {
    let names = FaceMetrics::default().named().map(|(k, _)| k);
    let mut values = [0.0f32; 11];
    for (v, k) in values.iter_mut().zip(names) {
        *v = *map.get(k)? as f32;
    }
    Some(FaceMetrics::from_array(values))
}

/// The neutral face as logged in `setup.neutral_face`.
pub fn neutral_log(n: &FaceMetrics) -> std::collections::BTreeMap<String, f64> {
    n.named().iter().map(|(k, v)| ((*k).to_string(), vc_log::round(f64::from(*v), 4))).collect()
}

impl FaceSetup {
    /// The camera check, drawn in place of the pitch lane.
    pub fn check_view(&mut self, ui: &mut egui::Ui) {
        let Some(stage) = &self.check else { return };
        let step = stage.step();
        self.update_preview(ui.ctx());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Camera check").font(theme::bold(24.0)).color(theme::TEXT));
            ui.add_space(16.0);
            for (i, name) in ["Framing", "Record", "Hold still", "Result"].iter().enumerate() {
                let (font, color) = if i + 1 == step {
                    (theme::bold(14.0), theme::TEXT)
                } else {
                    (theme::font(14.0), theme::MUTED)
                };
                ui.label(egui::RichText::new(format!("{} {name}", i + 1)).font(font).color(color));
                ui.add_space(8.0);
            }
        });
        ui.add_space(12.0);
        let avail = ui.available_size();
        let side_w = 300.0_f32.min(avail.x * 0.42);
        let mut pic_w = (avail.x - side_w - 24.0).max(200.0);
        let mut pic_h = pic_w * 0.75;
        if pic_h > avail.y - 24.0 {
            pic_h = (avail.y - 24.0).max(150.0);
            pic_w = pic_h / 0.75;
        }
        ui.horizontal_top(|ui| {
            self.picture(ui, Vec2::new(pic_w, pic_h));
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_width(side_w);
                self.side(ui);
            });
        });
    }

    /// Uploads the newest frame as the preview texture (only while the check is open).
    fn update_preview(&mut self, ctx: &egui::Context) {
        let Some(f) = &self.frame else { return };
        if self.preview_seq == Some(f.sequence) && self.preview.is_some() {
            return;
        }
        self.preview_seq = Some(f.sequence);
        let img = egui::ColorImage::from_rgb([f.width as usize, f.height as usize], &f.rgb);
        match &mut self.preview {
            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
            None => {
                self.preview = Some(ctx.load_texture("camera-preview", img, egui::TextureOptions::LINEAR))
            }
        }
    }

    /// The mirrored live picture with the face box, and the countdown or progress on top.
    fn picture(&self, ui: &mut egui::Ui, size: Vec2) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect);
        let radius = CornerRadius::same(8);
        painter.rect_filled(rect, radius, theme::GRID_SHARP);
        match &self.preview {
            Some(t) => {
                // Mirrored, like a mirror: moving left moves left on screen.
                let uv = Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0));
                painter.image(t.id(), rect, uv, Color32::WHITE);
            }
            None => {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Waiting for the camera…",
                    theme::font(15.0),
                    theme::MUTED,
                );
            }
        }
        if let (Some(f), Some(face)) = (&self.frame, self.frame.as_ref().and_then(|f| self.fresh_face(f.ns)))
        {
            let [x0, y0, x1, y1] = face_box(face);
            let (w, h) = (f.width as f32, f.height as f32);
            // Mirror x to match the picture.
            let to = |x: f32, y: f32| {
                Pos2::new(rect.left() + (1.0 - x / w) * rect.width(), rect.top() + y / h * rect.height())
            };
            let face_rect = Rect::from_two_pos(to(x0, y0), to(x1, y1)).expand(8.0);
            let color = if self.issues().is_empty() { theme::GOOD.0 } else { theme::NEAR.0 };
            painter.rect_stroke(
                face_rect,
                CornerRadius::same(10),
                Stroke::new(3.0, color),
                egui::StrokeKind::Outside,
            );
        }
        let progress = |painter: &egui::Painter, frac: f32| {
            let track = Rect::from_min_max(
                Pos2::new(rect.left() + 16.0, rect.bottom() - 22.0),
                Pos2::new(rect.right() - 16.0, rect.bottom() - 14.0),
            );
            painter.rect_filled(track, CornerRadius::same(4), Color32::from_black_alpha(90));
            let mut done = track;
            done.set_width(track.width() * frac.clamp(0.0, 1.0));
            painter.rect_filled(done, CornerRadius::same(4), Color32::WHITE);
        };
        match &self.check {
            Some(Stage::Countdown { until }) => {
                let left = until.saturating_duration_since(Instant::now()).as_secs_f32();
                painter.circle_filled(rect.center(), 64.0, Color32::from_black_alpha(120));
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", left.ceil().max(1.0) as u32),
                    theme::bold(72.0),
                    Color32::WHITE,
                );
            }
            Some(Stage::Recording(c)) => progress(&painter, (c.elapsed_s(self.newest_ns) / NEUTRAL_S) as f32),
            Some(Stage::Hold(h)) => progress(&painter, (h.elapsed_s(self.newest_ns) / HOLD_S) as f32),
            _ => {}
        }
    }

    /// Instructions, live values and buttons beside the picture.
    fn side(&mut self, ui: &mut egui::Ui) {
        let heading = |ui: &mut egui::Ui, text: &str| {
            ui.label(egui::RichText::new(text).font(theme::bold(18.0)).color(theme::TEXT));
            ui.add_space(6.0);
        };
        let body = |ui: &mut egui::Ui, text: &str| {
            ui.label(egui::RichText::new(text).font(theme::font(15.0)).color(theme::MUTED));
            ui.add_space(12.0);
        };
        let size = Vec2::new(140.0, 34.0);
        let mut next: Option<Option<Stage>> = None;
        match &self.check {
            None => return,
            Some(Stage::Framing) => {
                heading(ui, "Find your spot");
                body(
                    ui,
                    "Sit about an arm's length from the camera with your face in the middle. The box \
                     turns green when the camera sees you well.",
                );
                self.framing_ui(ui);
                if let Some((text, false)) = &self.message {
                    ui.label(egui::RichText::new(text).font(theme::font(14.0)).color(theme::NEAR.0));
                }
                ui.add_space(12.0);
                let can = self.frame.as_ref().is_some_and(|f| self.fresh_face(f.ns).is_some());
                if ui.add_enabled(can, theme::primary_button("Record neutral face").min_size(size)).clicked()
                {
                    next = Some(Some(Stage::Countdown {
                        until: Instant::now() + Duration::from_secs_f32(COUNTDOWN_S),
                    }));
                }
                ui.add_space(8.0);
                if ui.add(theme::secondary_button("Close").min_size(size)).clicked() {
                    next = Some(None);
                }
            }
            Some(Stage::Countdown { .. }) | Some(Stage::Recording(_)) => {
                heading(ui, "Relax your face");
                body(ui, "Mouth closed, face soft, eyes on the camera lens (not the screen). Stay still.");
                if ui.add(theme::secondary_button("Cancel").min_size(size)).clicked() {
                    next = Some(Some(Stage::Framing));
                }
            }
            Some(Stage::Hold(h)) => {
                heading(ui, "Keep that face");
                body(
                    ui,
                    &format!(
                        "Hold the same relaxed face for {HOLD_S:.0} seconds, eyes on the lens. This shows \
                         whether the face meters are steady in this room and light."
                    ),
                );
                let v = h.latest;
                let l = HOLD_LIMITS;
                hold_bar(ui, "Mouth", v.map(|v| v.mouth), l.mouth, "");
                hold_bar(ui, "Brows", v.map(|v| v.brows), l.brows, "");
                hold_bar(ui, "Head", v.map(|v| v.head_deg), l.head_deg, "°");
                ui.add_space(12.0);
                if ui.add(theme::secondary_button("Cancel").min_size(size)).clicked() {
                    next = Some(Some(Stage::Framing));
                }
            }
            Some(Stage::Done(r)) => {
                let r = *r;
                if r.passed() {
                    heading(ui, "Steady");
                    body(ui, "Your neutral face is recorded and the face meters are steady here.");
                } else {
                    heading(ui, "Recorded, but not steady");
                    body(
                        ui,
                        "Your neutral face is recorded, but some measures moved while you held still. Look \
                         at the lens, keep still, and record again.",
                    );
                }
                let passes = r.passes();
                let l = HOLD_LIMITS;
                let within = r.within;
                result_line(
                    ui,
                    "Mouth",
                    passes[0],
                    within.map(|w| format!("±{:.3} (limit ±{})", w.mouth, l.mouth)),
                );
                result_line(
                    ui,
                    "Brows",
                    passes[1],
                    within.map(|w| format!("±{:.3} (limit ±{})", w.brows, l.brows)),
                );
                result_line(
                    ui,
                    "Head",
                    passes[2],
                    within.map(|w| format!("±{:.1}° (limit ±{}°)", w.head_deg, l.head_deg)),
                );
                if r.face_lost > 0.1 {
                    ui.label(
                        egui::RichText::new(format!("Face lost in {:.0}% of frames.", r.face_lost * 100.0))
                            .font(theme::font(14.0))
                            .color(theme::NEAR.0),
                    );
                }
                ui.add_space(14.0);
                if ui.add(theme::primary_button("Done").min_size(size)).clicked() {
                    next = Some(None);
                }
                ui.add_space(8.0);
                if ui.add(theme::secondary_button("Record again").min_size(size)).clicked() {
                    next = Some(Some(Stage::Countdown {
                        until: Instant::now() + Duration::from_secs_f32(COUNTDOWN_S),
                    }));
                }
            }
        }
        match next {
            Some(None) => self.close_check(),
            Some(Some(s)) => self.check = Some(s),
            None => {}
        }
    }
}

/// A horizontal bar for one hold measure: the change from neutral, against its limit.
fn hold_bar(ui: &mut egui::Ui, name: &str, value: Option<f32>, limit: f32, unit: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(56.0, 18.0),
            egui::Label::new(egui::RichText::new(name).font(theme::font(14.0)).color(theme::TEXT)),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(150.0, 12.0), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(4), theme::GRID_SHARP);
        // The bar spans 0 to twice the limit; the limit is a tick in the middle.
        let x_limit = rect.left() + rect.width() / 2.0;
        if let Some(v) = value {
            let frac = (v.abs() / (2.0 * limit)).min(1.0);
            let color = if v.abs() <= limit { theme::GOOD.0 } else { theme::NEAR.0 };
            let mut fill = rect;
            fill.set_width((rect.width() * frac).max(2.0));
            p.rect_filled(fill, CornerRadius::same(4), color);
        }
        p.vline(x_limit, rect.y_range().expand(3.0), Stroke::new(1.5, theme::MUTED));
        let text = value
            .map_or("–".to_string(), |v| if unit == "°" { format!("{v:+.1}°") } else { format!("{v:+.3}") });
        ui.label(egui::RichText::new(text).font(theme::mono(13.0)).color(theme::TEXT));
    });
    ui.add_space(4.0);
}

fn result_line(ui: &mut egui::Ui, name: &str, pass: bool, detail: Option<String>) {
    ui.horizontal(|ui| {
        if pass {
            theme::pill(ui, "PASS", theme::GOOD);
        } else {
            theme::pill(ui, "CHECK", theme::NEAR);
        }
        let text = format!("{name}: {}", detail.unwrap_or_else(|| "no face seen".into()));
        ui.label(egui::RichText::new(text).font(theme::font(14.0)).color(theme::TEXT));
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vc_vision::TrackTiming;

    #[test]
    fn the_logged_neutral_face_has_every_metric_rounded() {
        let n = FaceMetrics { mouth_open: 0.012_345_6, head_pitch_deg: -4.257_19, ..FaceMetrics::default() };
        let logged = neutral_log(&n);
        assert_eq!(logged.len(), 11);
        assert_eq!(logged["mouth_open"], 0.0123);
        assert_eq!(logged["head_pitch_deg"], -4.2572);
    }

    /// A face in the middle of a 640×480 frame, with eye corners, forehead, chin and lips placed.
    fn face() -> Face {
        let mut p = vec![[320.0, 240.0, 0.0]; vc_vision::face::LANDMARKS];
        p[234] = [220.0, 120.0, 0.0];
        p[454] = [420.0, 380.0, 0.0];
        p[33] = [260.0, 200.0, 0.0];
        p[263] = [380.0, 200.0, 0.0];
        p[10] = [320.0, 120.0, 0.0];
        p[152] = [320.0, 380.0, 0.0];
        p[13] = [320.0, 310.0, 0.0];
        p[14] = [320.0, 312.0, 0.0];
        Face { landmarks: p, blendshapes: [0.0; 52], score: 1.0, presence: 1.0, roll_deg: 0.0 }
    }

    fn frame(ns: u128, sequence: u32) -> CameraFrame {
        CameraFrame { ns, sequence, width: 640, height: 480, rgb: Arc::from(vec![128u8; 640 * 480 * 3]) }
    }

    fn sample(ns: u128) -> FaceSample {
        FaceSample { ns, sequence: 0, face: Some(face()), timing: TrackTiming::default() }
    }

    /// Texts drawn in one headless frame of the check view.
    fn view_texts(ctx: &egui::Context, setup: &mut FaceSetup) -> Vec<String> {
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))),
            ..Default::default()
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(input(), |ui| setup.check_view(ui));
            texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            out.drop_without_applying_deltas();
        }
        texts
    }

    #[test]
    fn the_check_records_holds_and_reports() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut s = FaceSetup::new(false);
        s.check = Some(Stage::Framing);
        let mut ns = 1_000_000_000u128;
        s.feed(&[sample(ns)], Some(&frame(ns, 0)));
        let t = view_texts(&ctx, &mut s);
        for want in ["Camera check", "Find your spot", "Record neutral face", "Close"] {
            assert!(t.iter().any(|x| x == want), "{want} missing from {t:?}");
        }
        // Skip the wall-clock countdown: start recording, then feed 3 s + 10 s of a still face.
        s.check = Some(Stage::Recording(Calibrator::new()));
        let mut recorded = None;
        for i in 0..450u32 {
            ns += 33_333_333;
            if let Some(n) = s.feed(&[sample(ns)], Some(&frame(ns, i + 1))) {
                recorded = Some(n);
            }
            if i == 150 {
                assert!(matches!(s.check, Some(Stage::Hold(_))), "{:?}", s.check);
                let t = view_texts(&ctx, &mut s);
                assert!(t.iter().any(|x| x == "Keep that face"), "{t:?}");
                assert!(t.iter().any(|x| x == "Brows"), "{t:?}");
            }
        }
        assert!(recorded.is_some());
        assert!(matches!(s.check, Some(Stage::Done(r)) if r.passed()), "{:?}", s.check);
        let t = view_texts(&ctx, &mut s);
        for want in ["Steady", "PASS", "Done", "Record again"] {
            assert!(t.iter().any(|x| x == want), "{want} missing from {t:?}");
        }
        assert!(!t.iter().any(|x| x == "CHECK"), "{t:?}");
        s.close_check();
        assert!(!s.check_open());
        assert!(s.neutral().is_some());
    }

    #[test]
    fn a_saved_neutral_face_is_used_until_one_is_recorded() {
        let n = FaceMetrics { mouth_open: 0.0123, head_pitch_deg: -4.2572, ..FaceMetrics::default() };
        let back = neutral_from_log(&neutral_log(&n)).unwrap();
        assert!((back.mouth_open - 0.0123).abs() < 1e-6 && (back.head_pitch_deg + 4.2572).abs() < 1e-4);
        let mut partial = neutral_log(&n);
        partial.remove("squint");
        assert!(neutral_from_log(&partial).is_none());

        let mut s = FaceSetup::new(false);
        s.use_saved(back, "2026-11-29T13:12:00+01:00");
        assert!(s.neutral().is_some());
        assert!(s.message.as_ref().is_some_and(|(m, _)| m.contains("2026-11-29")), "{:?}", s.message);
        // A face recorded this session is never replaced by the saved one.
        let mut s = FaceSetup::new(false);
        s.neutral = Some(n);
        s.use_saved(FaceMetrics::default(), "2026-11-28T10:00:00+01:00");
        assert_eq!(s.neutral(), Some(&n));
    }

    #[test]
    fn dismissed_backlight_advice_stays_hidden() {
        let mut s = FaceSetup::new(false);
        s.shown = vec![FramingIssue::Backlit, FramingIssue::OffCenter];
        assert_eq!(s.issues(), vec![FramingIssue::Backlit, FramingIssue::OffCenter]);
        s.backlight_ok = true;
        assert_eq!(s.issues(), vec![FramingIssue::OffCenter]);
        // Saved setting from an earlier run.
        let mut s = FaceSetup::new(true);
        s.shown = vec![FramingIssue::Backlit];
        assert!(s.issues().is_empty());
        assert!(!s.take_backlight_dismissed());
    }
}
