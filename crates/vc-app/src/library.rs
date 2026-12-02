//! The Exercises page: every drill the app has, in groups, each with its one-line summary and a
//! Start button. Plans and paths run the same drills; this page is for picking one by hand.

use crate::icons;
use crate::theme;
use eframe::egui;
use vc_drills::quiz::Family;

/// What the singer picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Drill(&'static str),
    EarCheck,
    Quiz(Family),
}

/// The sung drills by group: (title, description, drill ids in teaching order).
pub const GROUPS: [(&str, &str, &[&str]); 3] = [
    (
        "Pitch",
        "Hear notes, then sing them back. Start here.",
        &["pitch-match", "five-note-scale", "interval-echo", "interval-sing", "melody-echo", "drone"],
    ),
    (
        "Warm-up, breath and tone",
        "Glides, long notes and vowels that build a steady, easy voice.",
        &["siren", "sustain", "vowel-ladder", "messa-di-voce", "max-sustain", "s-z"],
    ),
    (
        "Songs and expression",
        "Lines of songs: learn them phrase by phrase, shape them, copy a recording, try a sound three ways.",
        &["song", "phrase", "imitate", "contrast"],
    ),
];

/// What the ear check does, in one line.
const EAR_CHECK: &str = "Two notes play; say which was higher. Finds the smallest step you can hear.";

/// What each listening quiz does, in one line.
fn quiz_summary(f: Family) -> &'static str {
    match f {
        Family::IntervalNames => "Two notes play; name the distance between them.",
        Family::ChordQuality => "A chord plays; say whether it is major, minor or another kind.",
        Family::ScaleDegrees => "A key is set, then one note plays; say which step of the scale it is.",
    }
}

/// The page. Buttons are disabled until the microphone is ready (`enabled`).
pub fn show(ui: &mut egui::Ui, enabled: bool) -> Option<Pick> {
    let mut pick = None;
    theme::page_header(ui, "Exercises", "Every exercise in the app. Pick one to practise it on its own.");
    let drills = vc_drills::def::builtin();
    for (title, description, ids) in GROUPS {
        theme::group(ui, title, description, |ui| {
            for (k, id) in ids.iter().enumerate() {
                let Some(def) = drills.iter().find(|d| d.id == *id) else { continue };
                if theme::row(ui, k == 0, &def.name, &def.summary, |ui| start(ui, enabled)) {
                    pick = Some(Pick::Drill(id));
                }
            }
        });
    }
    theme::group(
        ui,
        "Ear training",
        "Listening only: nothing to sing, answer with the keys or buttons.",
        |ui| {
            if theme::row(ui, true, "Ear check", EAR_CHECK, |ui| start(ui, enabled)) {
                pick = Some(Pick::EarCheck);
            }
            for f in Family::ALL {
                if theme::row(ui, false, f.name(), quiz_summary(f), |ui| start(ui, enabled)) {
                    pick = Some(Pick::Quiz(f));
                }
            }
        },
    );
    pick
}

fn start(ui: &mut egui::Ui, enabled: bool) -> bool {
    ui.add_enabled(enabled, theme::secondary_button(&format!("{}  Start", icons::PLAY)))
        .on_disabled_hover_text("Waiting for the microphone")
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_drill_is_in_exactly_one_group() {
        let listed: Vec<&str> = GROUPS.iter().flat_map(|g| g.2.iter().copied()).collect();
        for d in vc_drills::def::builtin() {
            let n = listed.iter().filter(|id| **id == d.id).count();
            assert_eq!(n, 1, "{} is listed {n} times on the Exercises page", d.id);
        }
        assert_eq!(listed.len(), vc_drills::def::builtin().len(), "a listed id is not a drill");
    }
}
