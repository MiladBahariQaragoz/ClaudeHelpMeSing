//! The contrast drill's side-by-side card (P4-06): the three takes of a set, measured by the log
//! writer (voice measures need the take's audio), shown as one table with a plain reading.

use crate::theme;
use eframe::egui;
use vc_drills::def::ContrastPair;
use vc_log::TakeSummary;

/// The measured takes of the current contrast set, in the order sung.
#[derive(Default)]
pub struct ContrastSet {
    takes: Vec<TakeSummary>,
}

impl ContrastSet {
    /// Adds a take the writer measured; other drills' takes are ignored. The first way of a pair
    /// starts a new set.
    pub fn add(&mut self, s: TakeSummary) {
        let Some(pair) = s.contrast.as_deref().and_then(ContrastPair::parse) else {
            return;
        };
        if s.way.as_deref() == Some(pair.ways()[0]) {
            self.takes.clear();
        }
        self.takes.push(s);
        if self.takes.len() > 3 {
            self.takes.remove(0);
        }
    }

    pub fn clear(&mut self) {
        self.takes.clear();
    }

    /// The set is complete: three takes of one pair.
    pub fn complete(&self) -> Option<ContrastPair> {
        let pair = self.takes.first()?.contrast.as_deref().and_then(ContrastPair::parse)?;
        (self.takes.len() == 3 && self.takes.iter().all(|t| t.contrast.as_deref() == Some(pair.as_str())))
            .then_some(pair)
    }

    /// The table, or a waiting line while the third take is being measured.
    pub fn ui(&self, ui: &mut egui::Ui) {
        let Some(pair) = self.complete() else {
            ui.label(
                egui::RichText::new("Measuring the three takes…").font(theme::mono(13.0)).color(theme::MUTED),
            );
            return;
        };
        let num = |v: Option<f64>, digits: usize| v.map_or("–".to_string(), |v| format!("{v:.digits$}"));
        egui::Grid::new("contrast-table").striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
            for h in [
                "",
                "Clarity (CPPS dB)",
                "Onset (ms)",
                "H1–H2 (dB)",
                "Level (dBFS)",
                "F1 (Hz)",
                "F2 (Hz)",
                "Mouth",
            ] {
                ui.label(egui::RichText::new(h).font(theme::mono(12.0)).color(theme::MUTED));
            }
            ui.end_row();
            for t in &self.takes {
                let m = &t.summary;
                ui.label(egui::RichText::new(t.way.as_deref().unwrap_or("")).font(theme::bold(14.0)));
                for v in [
                    num(m.cpps_db, 1),
                    num(m.onset_rise_ms, 0),
                    num(m.h1_h2_db, 1),
                    num(m.loudness_dbfs, 1),
                    num(m.f1_hz, 0),
                    num(m.f2_hz, 0),
                    num(m.mouth_open_median, 2),
                ] {
                    ui.label(egui::RichText::new(v).font(theme::mono(13.0)));
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        ui.label(egui::RichText::new(reading(pair, &self.takes)).color(theme::TEXT));
    }
}

/// One sentence on whether the measure that separates the pair's extremes did, and where the
/// middle way landed between them.
pub fn reading(pair: ContrastPair, takes: &[TakeSummary]) -> String {
    let (what, get): (&str, fn(&TakeSummary) -> Option<f64>) = match pair {
        ContrastPair::PressedBreathy => ("H1–H2", |t| t.summary.h1_h2_db),
        ContrastPair::Mouth => ("the mouth opening", |t| t.summary.mouth_open_median.or(t.summary.f1_hz)),
        ContrastPair::DarkBright => ("F2", |t| t.summary.f2_hz),
        ContrastPair::SoftLoud => ("the level", |t| t.summary.loudness_dbfs),
    };
    let [Some(a), Some(b), Some(mid)] = [0, 1, 2].map(|i| takes.get(i).and_then(get)) else {
        return format!("{what} could not be measured on all three takes; listen back instead.");
    };
    let ways = pair.ways();
    // The first extreme should read lower on each measure (pressed: lower H1–H2; closed mouth:
    // less open; dark: lower F2; soft: lower level).
    if a >= b {
        return format!(
            "{what} did not separate {} from {}: make the two extremes more different next time.",
            ways[0], ways[1]
        );
    }
    let share = (mid - a) / (b - a);
    if (0.2..=0.8).contains(&share) {
        format!("{} landed between the two on {what}: that is the middle you want.", capital(ways[2]))
    } else {
        let near = if share < 0.2 { ways[0] } else { ways[1] };
        format!("{} was close to {near} on {what}: aim further toward the middle.", capital(ways[2]))
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(way: &str, h1h2: f64) -> TakeSummary {
        let mut t: TakeSummary = serde_json::from_value(serde_json::json!({
            "index": 1, "drill_id": "contrast", "file": "", "started_s": 0.0, "ended_s": 1.0,
            "feedback_level": "after-take",
            "summary": serde_json::to_value(vc_log::TakeMetrics::default()).unwrap(),
        }))
        .unwrap();
        t.contrast = Some("pressed-breathy".into());
        t.way = Some(way.into());
        t.summary.h1_h2_db = Some(h1h2);
        t
    }

    #[test]
    fn a_set_collects_three_ways_and_reads_the_middle() {
        let mut set = ContrastSet::default();
        set.add(take("pressed", 9.0));
        set.add(take("pressed", 1.0));
        set.add(take("breathy", 12.0));
        assert!(set.complete().is_none());
        set.add(take("balanced", 6.0));
        assert_eq!(set.complete(), Some(ContrastPair::PressedBreathy));
        assert_eq!(
            reading(ContrastPair::PressedBreathy, &set.takes),
            "Balanced landed between the two on H1–H2: that is the middle you want."
        );
        let near = [take("pressed", 1.0), take("breathy", 12.0), take("balanced", 2.0)];
        assert!(reading(ContrastPair::PressedBreathy, &near).contains("close to pressed"));
        let flat = [take("pressed", 5.0), take("breathy", 4.0), take("balanced", 4.5)];
        assert!(reading(ContrastPair::PressedBreathy, &flat).contains("did not separate"));
    }
}
