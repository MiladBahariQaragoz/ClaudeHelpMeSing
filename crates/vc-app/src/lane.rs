//! The scrolling pitch lane: the last few seconds of pitch drawn on a note grid. The visible range
//! follows the voice smoothly so the line stays on screen without manual zooming.

use crate::engine::Frame;
use crate::theme;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, StrokeKind};
use std::collections::VecDeque;
use vc_core::{Note, hz_to_midi};

/// Seconds of history shown.
pub const SPAN_S: f64 = 8.0;
/// Smallest and largest visible range, in semitones.
const MIN_RANGE: f32 = 12.0;
const MAX_RANGE: f32 = 26.0;
/// Space on the left for note labels.
const LABEL_W: f32 = 52.0;
/// Pitch moving faster than this counts as a slide (drawn neutral).
const SLIDE_SEMITONES_PER_S: f32 = 4.0;
/// A jump larger than this between neighboring frames breaks the line.
const MAX_STEP_SEMITONES: f32 = 1.0;
/// Runs shorter than this many frames (40 ms) are dropped as blips.
const MIN_RUN_FRAMES: usize = 4;
/// Frames further apart than this belong to different runs.
const MAX_GAP_S: f64 = 0.035;

/// Extra things drawn on the lane during a drill.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// Target pitch (MIDI) and tolerance (cents), drawn as a band.
    pub target: Option<(f32, f32)>,
    /// Other notes of the task (a scale's notes, a siren's start), drawn as thin lines.
    pub guides: Vec<f32>,
    /// Blind takes: hide the pitch line (and the target) until the result.
    pub hide_line: bool,
    /// A short line in the middle of the lane.
    pub message: Option<String>,
}

#[derive(Debug)]
pub struct PitchLane {
    /// Visible MIDI range (fractional), eased toward the target each frame.
    lo: f32,
    hi: f32,
}

impl Default for PitchLane {
    fn default() -> Self {
        // Start around C3–C4, a common range for speaking and singing.
        Self { lo: 46.0, hi: 64.0 }
    }
}

impl PitchLane {
    pub fn show(&mut self, ui: &mut egui::Ui, history: &VecDeque<Frame>, now: f64, overlay: &Overlay) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme::RADIUS, theme::SURFACE);
        // In blind takes the view must not move with the hidden voice, or it would give it away.
        let empty = VecDeque::new();
        self.follow(if overlay.hide_line { &empty } else { history }, now, overlay.target.map(|(m, _)| m));

        let plot =
            Rect::from_min_max(rect.min + egui::vec2(LABEL_W, 12.0), rect.max - egui::vec2(16.0, 12.0));
        let y = |midi: f32| plot.bottom() - (midi - self.lo) / (self.hi - self.lo) * plot.height();
        let x = |t: f64| plot.right() - ((now - t) / SPAN_S) as f32 * plot.width();

        // Note grid: every semitone; naturals stronger, C lines strongest and labeled with the octave.
        for m in self.lo.floor() as i32..=self.hi.ceil() as i32 {
            let Some(note) = Note::from_midi(m) else { continue };
            let yy = y(m as f32);
            if yy < plot.top() - 1.0 || yy > plot.bottom() + 1.0 {
                continue;
            }
            let natural = !note.pitch_class().contains('#');
            let is_c = note.pitch_class() == "C";
            let color = if is_c {
                theme::GRID_C
            } else if natural {
                theme::GRID_NATURAL
            } else {
                theme::GRID_SHARP
            };
            painter.hline(plot.x_range(), yy, Stroke::new(1.0, color));
            if natural {
                let label_color = if is_c { theme::TEXT } else { theme::MUTED };
                let font = if is_c { theme::bold(13.0) } else { theme::mono(12.0) };
                painter.text(
                    Pos2::new(rect.left() + 12.0, yy),
                    Align2::LEFT_CENTER,
                    note.to_string(),
                    font,
                    label_color,
                );
            }
        }

        // Time ticks every second, very faint, so the motion is readable.
        let first = (now - SPAN_S).ceil() as i64;
        for s in first..=now.floor() as i64 {
            painter.vline(x(s as f64), plot.y_range(), Stroke::new(1.0, theme::GRID_SHARP));
        }

        // Target band: the tolerance around the target, in the same pale green as "in tune".
        if let Some((m, tol)) = overlay.target.filter(|_| !overlay.hide_line) {
            let band = Rect::from_x_y_ranges(plot.x_range(), y(m + tol / 100.0)..=y(m - tol / 100.0));
            painter.rect_filled(band, 0.0, theme::GOOD.1);
            painter.hline(plot.x_range(), y(m), Stroke::new(1.5, theme::GOOD.0));
        }
        if !overlay.hide_line {
            for &g in &overlay.guides {
                painter.hline(plot.x_range(), y(g), Stroke::new(1.0, theme::GOOD.0.gamma_multiply(0.45)));
            }
        }

        // Pitch line: cleaned into runs (see `display_runs`). Held notes are colored by their distance
        // from the nearest note; slides are drawn neutral because their color would mean nothing.
        let runs = if overlay.hide_line { Vec::new() } else { display_runs(history, now - SPAN_S) };
        for run in &runs {
            for i in 1..run.len() {
                let ((t0, m0), (t1, m1)) = (run[i - 1], run[i]);
                // Speed over ~80 ms, so frame-to-frame jitter on a held note does not count as sliding.
                let (a, b) = (run[i.saturating_sub(4)], run[(i + 4).min(run.len() - 1)]);
                let speed = (b.1 - a.1).abs() / (b.0 - a.0).max(1e-3) as f32; // semitones per second
                let color = if speed > SLIDE_SEMITONES_PER_S {
                    theme::TEXT
                } else {
                    theme::cents_color((m1 - m1.round()) * 100.0)
                };
                painter.line_segment(
                    [Pos2::new(x(t0), y(m0)), Pos2::new(x(t1), y(m1))],
                    Stroke::new(3.5, color),
                );
            }
        }
        // Current position marker.
        if let Some(&(t, m)) = runs.last().and_then(|r| r.last())
            && now - t < 0.15
        {
            painter.circle_filled(Pos2::new(x(t), y(m)), 6.0, theme::TEXT);
        }
        painter.vline(plot.right(), plot.y_range(), Stroke::new(1.0, theme::BORDER));
        painter.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
        let message = match &overlay.message {
            Some(m) => Some(m.as_str()),
            None if history.iter().all(|f| f.f0_hz.is_none()) => {
                Some("Sing or hum, and your pitch appears here")
            }
            None => None,
        };
        if let Some(m) = message {
            painter.text(plot.center(), Align2::CENTER_CENTER, m, theme::font(18.0), theme::MUTED);
        }
    }

    /// Eases the visible range toward the recent voice (and the drill target), keeping headroom.
    fn follow(&mut self, history: &VecDeque<Frame>, now: f64, target: Option<f32>) {
        let mut recent: Vec<f32> = history
            .iter()
            .filter(|f| f.t >= now - 3.0)
            .filter_map(|f| f.f0_hz.and_then(|hz| hz_to_midi(f64::from(hz))).map(|m| m as f32))
            .collect();
        // The target weighs like a second of singing, so it stays in view even before the voice.
        if let Some(t) = target {
            recent.extend(std::iter::repeat_n(t, 100));
        }
        if recent.len() < 10 {
            return;
        }
        recent.sort_by(|a, b| a.total_cmp(b));
        let low = recent[recent.len() / 20];
        let high = recent[recent.len() * 19 / 20];
        let center = (low + high) / 2.0;
        let range = (high - low + 7.0).clamp(MIN_RANGE, MAX_RANGE);
        let (tlo, thi) = (center - range / 2.0, center + range / 2.0);
        // Only move when the voice approaches the edges, then ease (prevents constant drifting).
        let margin = 2.0;
        if low < self.lo + margin || high > self.hi - margin || (self.hi - self.lo) > range + 4.0 {
            self.lo += (tlo - self.lo) * 0.06;
            self.hi += (thi - self.hi) * 0.06;
        }
    }
}

/// Turns raw frames into clean line runs of (time, MIDI pitch) for display:
/// 3-frame median smoothing, breaks at unvoiced frames, gaps and sudden jumps, and no blips.
pub fn display_runs(history: &VecDeque<Frame>, from_t: f64) -> Vec<Vec<(f64, f32)>> {
    let pts: Vec<(f64, Option<f32>)> = history
        .iter()
        .filter(|f| f.t >= from_t)
        .map(|f| (f.t, f.f0_hz.and_then(|hz| hz_to_midi(f64::from(hz))).map(|m| m as f32)))
        .collect();
    let smoothed: Vec<(f64, Option<f32>)> = (0..pts.len())
        .map(|i| {
            let (t, m) = pts[i];
            let neighbors = (i > 0 && i + 1 < pts.len()).then(|| (pts[i - 1].1, pts[i + 1].1));
            match (m, neighbors) {
                (Some(m), Some((Some(a), Some(b)))) => {
                    let mut v = [a, m, b];
                    v.sort_by(|x, y| x.total_cmp(y));
                    (t, Some(v[1]))
                }
                _ => (t, m),
            }
        })
        .collect();
    let mut runs: Vec<Vec<(f64, f32)>> = Vec::new();
    let mut cur: Vec<(f64, f32)> = Vec::new();
    for (t, m) in smoothed {
        match m {
            Some(m) => {
                let breaks = cur
                    .last()
                    .is_some_and(|&(pt, pm)| t - pt > MAX_GAP_S || (m - pm).abs() > MAX_STEP_SEMITONES);
                if breaks {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.push((t, m));
            }
            None => runs.push(std::mem::take(&mut cur)),
        }
    }
    runs.push(cur);
    runs.retain(|r| r.len() >= MIN_RUN_FRAMES);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(hz: &[Option<f32>]) -> VecDeque<Frame> {
        hz.iter()
            .enumerate()
            .map(|(i, &f0_hz)| Frame { t: i as f64 * 0.01, f0_hz, clarity: 0.9, level_dbfs: -20.0 })
            .collect()
    }

    #[test]
    fn single_wild_frame_is_smoothed_away() {
        let mut hz = vec![Some(220.0); 20];
        hz[10] = Some(110.0); // octave blip
        let runs = display_runs(&frames(&hz), 0.0);
        assert_eq!(runs.len(), 1, "one unbroken run");
        assert!(runs[0].iter().all(|&(_, m)| (m - 57.0).abs() < 0.01));
    }

    #[test]
    fn jumps_and_silence_break_the_line_and_blips_are_dropped() {
        let mut hz = vec![Some(220.0); 10];
        hz.extend([None; 3]);
        hz.extend([Some(330.0); 2]); // 20 ms blip
        hz.extend([None; 3]);
        hz.extend([Some(440.0); 10]);
        let runs = display_runs(&frames(&hz), 0.0);
        assert_eq!(runs.len(), 2);
        assert!((runs[1][0].1 - 69.0).abs() < 0.01);
    }

    #[test]
    fn a_slide_stays_one_run() {
        let hz: Vec<Option<f32>> = (0..50).map(|i| Some(220.0 * 2f32.powf(i as f32 * 0.02 / 12.0))).collect();
        assert_eq!(display_runs(&frames(&hz), 0.0).len(), 1);
    }
}
