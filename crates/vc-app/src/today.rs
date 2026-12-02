//! "Today's plan" (P1-27): the plan a coach left in `plan/current.json`, shown on the home screen
//! and run block by block. The file is checked again every few seconds, so a plan installed with
//! `vcoach plan install` while the app is open shows up without a restart.

use crate::drill::PlanRun;
use crate::theme;
use eframe::egui::{self, Vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use vc_drills::plan::{self, Plan};

/// How often the file is looked at.
const RECHECK: Duration = Duration::from_secs(3);
/// Problems listed on the card (the rest: `vcoach plan validate`).
const SHOWN_ERRORS: usize = 3;

/// What the plan file holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Loaded {
    /// No plan file.
    None,
    Plan(Box<Plan>),
    /// The file is there but cannot be used.
    Invalid(Vec<String>),
}

pub struct TodayPlan {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    checked: Option<Instant>,
    pub loaded: Loaded,
}

/// What the card asks for.
pub enum TodayAction {
    /// Run the plan from this block (0-based).
    Start(Plan, usize),
}

impl TodayPlan {
    pub fn new() -> Self {
        let mut t = Self {
            path: vc_log::paths::data_dir().map(|d| d.join(plan::CURRENT)),
            modified: None,
            checked: None,
            loaded: Loaded::None,
        };
        t.refresh();
        t
    }

    /// A plan that is never read from disk, for tests.
    #[cfg(test)]
    pub fn fixed(loaded: Loaded) -> Self {
        Self { path: None, modified: None, checked: None, loaded }
    }

    /// Reads the file again if it changed (at most every few seconds).
    pub fn refresh(&mut self) {
        if self.checked.is_some_and(|c| c.elapsed() < RECHECK) {
            return;
        }
        self.checked = Some(Instant::now());
        let Some(path) = &self.path else { return };
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if modified == self.modified && self.modified.is_some() {
            return;
        }
        self.modified = modified;
        self.loaded = match std::fs::read_to_string(path) {
            Err(_) => Loaded::None,
            Ok(text) => load(&text),
        };
    }

    /// The card on the home screen; nothing when there is no plan file.
    pub fn card(&self, ui: &mut egui::Ui, run: Option<&PlanRun>, enabled: bool) -> Option<TodayAction> {
        let mut action = None;
        match &self.loaded {
            Loaded::None => {}
            Loaded::Invalid(errors) => {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    caption(ui, "Today's plan");
                    ui.label(
                        egui::RichText::new("The plan file has problems, so it is not used:")
                            .font(theme::font(15.0))
                            .color(theme::OFF.0),
                    );
                    ui.add_space(4.0);
                    for e in errors.iter().take(SHOWN_ERRORS) {
                        ui.label(
                            egui::RichText::new(format!("• {e}")).font(theme::mono(12.0)).color(theme::TEXT),
                        );
                    }
                    let more = errors.len().saturating_sub(SHOWN_ERRORS);
                    let hint = if more > 0 {
                        format!("{more} more. Run vcoach plan validate to see them all.")
                    } else {
                        "Fix it, or ask your coach for a new plan.".to_string()
                    };
                    ui.label(egui::RichText::new(hint).color(theme::MUTED));
                });
            }
            Loaded::Plan(p) => {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    action = plan_card(ui, p, run.filter(|r| r.plan == **p), enabled);
                });
            }
        }
        action
    }
}

/// Checks a plan file's text, with today's experiment conditions applied; problems as sentences.
pub fn load(text: &str) -> Loaded {
    let experiments =
        vc_log::paths::data_dir().map(|root| vc_log::experiment::load_all(&root).0).unwrap_or_default();
    load_on(text, &experiments, vc_log::experiment::today())
}

/// [`load`] for a given day and set of experiments: blocks naming a running experiment get that
/// day's condition.
pub fn load_on(
    text: &str,
    experiments: &[vc_log::experiment::Experiment],
    date: jiff::civil::Date,
) -> Loaded {
    let applied = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(mut v) if !experiments.is_empty() => {
            vc_log::experiment::apply(&mut v, experiments, date);
            v.to_string()
        }
        _ => text.to_string(),
    };
    match plan::parse(&applied) {
        Ok(p) => Loaded::Plan(Box::new(p)),
        Err(e) => Loaded::Invalid(e.iter().map(ToString::to_string).collect()),
    }
}

fn plan_card(ui: &mut egui::Ui, p: &Plan, run: Option<&PlanRun>, enabled: bool) -> Option<TodayAction> {
    let mut action = None;
    caption(ui, "Today's plan");
    ui.label(egui::RichText::new(&p.focus).font(theme::bold(18.0)).color(theme::TEXT));
    if let Some(r) = &p.rationale {
        ui.add_space(2.0);
        ui.label(egui::RichText::new(r).font(theme::font(14.0)).color(theme::MUTED));
    }
    if let Some(s) = &p.safety_note {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(s).font(theme::font(14.0)).color(theme::NEAR.0));
    }
    ui.add_space(8.0);
    let done = |i: usize| run.is_some_and(|r| r.done.get(i).copied().unwrap_or(false));
    for (i, b) in p.blocks.iter().enumerate() {
        let name = plan::drill_name(&b.drill_id);
        let mark = if done(i) { "✓" } else { "·" };
        let amount = match &b.listen {
            Some(plan::Listen::Discrimination) => "about 3 minutes, listening".to_string(),
            Some(plan::Listen::Quiz { .. }) => format!("{} questions, listening", b.params.reps),
            None => format!("{} takes, {}", b.params.reps, feedback_word(b)),
        };
        let line = format!("{mark} {}. {name}  {amount}", i + 1);
        let color = if done(i) { theme::MUTED } else { theme::TEXT };
        ui.label(egui::RichText::new(line).font(theme::font(15.0)).color(color));
        let detail = b.cue.as_ref().map(|c| c.text.as_str()).or(b.note.as_deref());
        if let Some(d) = detail {
            ui.label(egui::RichText::new(format!("    {d}")).font(theme::font(13.0)).color(theme::MUTED));
        }
    }
    ui.add_space(6.0);
    let next = (0..p.blocks.len()).find(|&i| !done(i));
    let minutes = p.minutes().ceil().max(1.0);
    let sub = match next {
        None => "All blocks done this session.".to_string(),
        Some(0) => format!("About {minutes:.0} minutes. By {}.", p.written_by),
        Some(i) => format!("Next: block {} of {}.", i + 1, p.blocks.len()),
    };
    ui.label(egui::RichText::new(sub).color(theme::MUTED));
    if let Some(i) = next {
        ui.add_space(10.0);
        let label = if i == 0 { "Start plan" } else { "Continue plan" };
        if ui.add_enabled(enabled, theme::primary_button(label).min_size(Vec2::new(120.0, 32.0))).clicked() {
            action = Some(TodayAction::Start(p.clone(), i));
        }
    }
    action
}

fn feedback_word(b: &plan::Block) -> &'static str {
    match b.params.feedback {
        vc_drills::Feedback::Live => "seen",
        vc_drills::Feedback::AfterTake => "blind",
        vc_drills::Feedback::Summary => "summary only",
        vc_drills::Feedback::None => "no feedback",
    }
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::bold(13.0)).color(theme::MUTED));
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = r#"{"schema_version": 1, "plan_id": "p1", "written_by": "coach-skill",
        "written_at": "2026-12-02T21:00:00+01:00", "focus": "Open the mouth on rising notes",
        "rationale": "Mouth opening stays flat above A3.",
        "blocks": [
          {"drill_id": "siren", "reps": 3, "cue": {"type": "imagery", "text": "Let the jaw fall like a yawn"}},
          {"drill_id": "pitch-match", "feedback_level": "after-take"}]}"#;

    fn texts(f: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        crate::drill::tests::texts_of(f)
    }

    #[test]
    fn a_running_experiment_changes_its_blocks_for_the_day() {
        let plan = r#"{"schema_version": 1, "plan_id": "p2", "written_by": "coach-skill",
            "written_at": "2026-12-02T21:00:00+01:00", "focus": "Clearer tone",
            "blocks": [{"drill_id": "sustain", "reps": 3, "experiment": "straw-warm-up"},
                       {"drill_id": "pitch-match"}]}"#;
        let e: vc_log::experiment::Experiment = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "id": "straw-warm-up", "question": "Does a straw make my tone clearer?",
            "drill_id": "sustain", "measure": "cpps_db", "days": 4, "seed": 5, "started_on": "2026-12-03",
            "conditions": [{"id": "plain"}, {"id": "straw", "label": "Through a straw today",
                            "change": {"params": {"condition": "straw"}}}]
        }))
        .unwrap();
        let first: jiff::civil::Date = "2026-12-03".parse().unwrap();
        for day in 0..4 {
            let date = first.checked_add(jiff::Span::new().days(day)).unwrap();
            let Loaded::Plan(p) = load_on(plan, std::slice::from_ref(&e), date) else { panic!() };
            let want = &e.conditions[e.schedule()[day as usize]];
            let b = &p.blocks[0];
            assert_eq!(b.experiment.as_ref().unwrap().condition.as_deref(), Some(want.id.as_str()));
            let straw = b.params.condition == Some(vc_drills::def::Condition::Straw);
            assert_eq!(straw, want.id == "straw");
            assert_eq!(b.note.is_some(), straw, "the condition is named on the card");
            assert!(p.blocks[1].experiment.is_none());
        }
        // After the last day the block runs as written, untagged.
        let after = first.checked_add(jiff::Span::new().days(4)).unwrap();
        let Loaded::Plan(p) = load_on(plan, std::slice::from_ref(&e), after) else { panic!() };
        assert!(p.blocks[0].experiment.is_none() && p.blocks[0].params.condition.is_none());
    }

    #[test]
    fn the_card_lists_the_blocks_and_offers_to_start() {
        let Loaded::Plan(p) = load(PLAN) else { panic!() };
        let t = TodayPlan { path: None, modified: None, checked: None, loaded: Loaded::Plan(p) };
        let shown = texts(|ui| {
            t.card(ui, None, true);
        });
        for want in [
            "Today's plan",
            "Open the mouth on rising notes",
            "· 1. Siren  3 takes, seen",
            "    Let the jaw fall like a yawn",
            "· 2. Pitch matching  10 takes, blind",
            "Start plan",
        ] {
            assert!(shown.iter().any(|s| s == want), "{want:?} not in {shown:#?}");
        }
    }

    #[test]
    fn a_broken_plan_says_what_is_wrong() {
        let t = TodayPlan {
            path: None,
            modified: None,
            checked: None,
            loaded: load(&PLAN.replace("\"siren\"", "\"yodel\"")),
        };
        let shown = texts(|ui| {
            t.card(ui, None, true);
        });
        assert!(
            shown.iter().any(|s| s.starts_with("• blocks[0].drill_id: unknown drill \"yodel\"")),
            "{shown:#?}"
        );
        assert!(!shown.iter().any(|s| s == "Start plan"));
    }
}
