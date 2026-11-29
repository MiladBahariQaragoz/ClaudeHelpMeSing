//! The camera card: framing and lighting advice, and recording the neutral (relaxed) face that
//! face measures are relative to (P1-20).

use crate::theme;
use eframe::egui;
use std::time::{Duration, Instant};
use vc_vision::{
    Calibrator, CameraFrame, Face, FaceMetrics, FaceSample, FaceStatus, FramingIssue, NEUTRAL_S,
    check_framing,
};

/// How often the framing is checked; the advice should not flicker.
const FRAMING_EVERY: Duration = Duration::from_millis(500);
/// An issue is shown once it was seen in this many checks in a row (and hidden the same way).
const STEADY_CHECKS: u8 = 3;

#[derive(Default)]
pub struct FaceSetup {
    /// Newest tracked face and its capture time.
    face: Option<(u128, Face)>,
    newest_ns: u128,
    checked_at: Option<Instant>,
    /// Issues found in the last check, with how many checks in a row each was (or was not) seen.
    candidate: Vec<FramingIssue>,
    candidate_runs: u8,
    shown: Vec<FramingIssue>,
    calibrating: Option<Calibrator>,
    neutral: Option<FaceMetrics>,
    /// Outcome of the last neutral recording.
    message: Option<(String, bool)>,
}

impl FaceSetup {
    /// Takes the newest face results and frame; returns a neutral face once one is recorded.
    pub fn feed(&mut self, samples: &[FaceSample], frame: Option<&CameraFrame>) -> Option<FaceMetrics> {
        let mut recorded = None;
        for s in samples {
            self.newest_ns = s.ns;
            self.face = s.face.clone().map(|f| (s.ns, f));
            let Some(c) = self.calibrating.as_mut() else { continue };
            match c.push(s) {
                None => {}
                Some(Ok(n)) => {
                    self.calibrating = None;
                    self.neutral = Some(n);
                    self.message = Some(("Neutral face recorded.".into(), true));
                    recorded = Some(n);
                }
                Some(Err(e)) => {
                    self.calibrating = None;
                    self.message = Some((e.to_string(), false));
                }
            }
        }
        if let Some(frame) = frame
            && self.checked_at.is_none_or(|t| t.elapsed() >= FRAMING_EVERY)
        {
            self.checked_at = Some(Instant::now());
            // Use the face only if it was tracked in this very frame or just before.
            let face =
                self.face.as_ref().filter(|(ns, _)| frame.ns.abs_diff(*ns) < 200_000_000).map(|(_, f)| f);
            let issues = check_framing(frame, face);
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
        recorded
    }

    /// The neutral face recorded this session, if any.
    pub fn neutral(&self) -> Option<&FaceMetrics> {
        self.neutral.as_ref()
    }

    /// The card under the practice card.
    pub fn card(&mut self, ui: &mut egui::Ui, status: &FaceStatus) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("CAMERA").font(theme::font(12.0)).color(theme::MUTED));
            ui.add_space(8.0);
            match status {
                FaceStatus::Loading => {
                    ui.label(
                        egui::RichText::new("Loading face tracking…")
                            .font(theme::font(14.0))
                            .color(theme::MUTED),
                    );
                    return;
                }
                FaceStatus::Unavailable(_) => {
                    ui.label(
                        egui::RichText::new("No face tracking. Get the models with `vcoach models fetch`.")
                            .font(theme::font(14.0))
                            .color(theme::MUTED),
                    );
                    return;
                }
                FaceStatus::Ready => {}
            }
            if let Some(c) = &self.calibrating {
                let left = (NEUTRAL_S - c.elapsed_s(self.newest_ns)).max(0.0);
                ui.label(
                    egui::RichText::new("Relax your face, mouth closed, eyes on the camera.")
                        .font(theme::font(14.0))
                        .color(theme::TEXT),
                );
                ui.label(
                    egui::RichText::new(format!("{}", left.ceil().max(1.0)))
                        .font(theme::bold(40.0))
                        .color(theme::TEXT),
                );
                if ui.add(theme::secondary_button("Cancel")).clicked() {
                    self.calibrating = None;
                }
                return;
            }
            self.framing_ui(ui);
            ui.add_space(8.0);
            let label =
                if self.neutral.is_some() { "Record neutral face again" } else { "Record neutral face" };
            let can = self.face.is_some();
            if ui
                .add_enabled(can, theme::primary_button(label))
                .on_hover_text("Three seconds of a relaxed face; face measures are shown as changes from it.")
                .clicked()
            {
                self.calibrating = Some(Calibrator::new());
                self.message = None;
            }
            if let Some((text, ok)) = &self.message {
                ui.add_space(6.0);
                let colors = if *ok { theme::GOOD } else { theme::NEAR };
                ui.label(egui::RichText::new(text).font(theme::font(13.0)).color(colors.0));
            }
            if let (Some(n), Some((_, f))) = (&self.neutral, &self.face) {
                let d = FaceMetrics::from_face(f).minus(n);
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "vs relaxed: mouth {:+.2} · brows {:+.2} · chin {:+.0}°",
                        d.mouth_open, d.brow_raise, d.head_pitch_deg
                    ))
                    .font(theme::mono(12.0))
                    .color(theme::MUTED),
                );
            }
        });
    }

    fn framing_ui(&self, ui: &mut egui::Ui) {
        if self.shown.is_empty() {
            if self.candidate.is_empty() && self.candidate_runs >= STEADY_CHECKS {
                theme::pill(ui, "FRAMING GOOD", theme::GOOD);
            }
            return;
        }
        for issue in &self.shown {
            ui.horizontal_wrapped(|ui| {
                theme::pill(ui, label(*issue), theme::NEAR);
                ui.label(egui::RichText::new(issue.advice()).font(theme::font(13.0)).color(theme::TEXT));
            });
            ui.add_space(4.0);
        }
    }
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

/// The neutral face as logged in `setup.neutral_face`.
pub fn neutral_log(n: &FaceMetrics) -> std::collections::BTreeMap<String, f64> {
    n.named().iter().map(|(k, v)| ((*k).to_string(), vc_log::round(f64::from(*v), 4))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logged_neutral_face_has_every_metric_rounded() {
        let n = FaceMetrics { mouth_open: 0.012_345_6, head_pitch_deg: -4.257_19, ..FaceMetrics::default() };
        let logged = neutral_log(&n);
        assert_eq!(logged.len(), 11);
        assert_eq!(logged["mouth_open"], 0.0123);
        assert_eq!(logged["head_pitch_deg"], -4.2572);
    }
}
