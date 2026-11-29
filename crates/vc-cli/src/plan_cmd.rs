//! `vcoach plan validate | install | show` and `vcoach battery`: the practice plan the app runs
//! as "Today's plan".

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vc_drills::plan::{self, Plan};

/// Reads and checks a plan file; prints every problem.
fn check(path: &Path) -> Option<(Plan, String)> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("vcoach: cannot read {}: {e}", path.display());
            return None;
        }
    };
    match plan::parse(&text) {
        Ok(p) => Some((p, text)),
        Err(errors) => {
            eprintln!(
                "{} is not a valid plan ({} problem{}):",
                path.display(),
                errors.len(),
                plural(errors.len())
            );
            for e in errors {
                eprintln!("  - {e}");
            }
            None
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn print(p: &Plan) {
    out!("Plan {} by {}, written {}", p.plan_id, p.written_by, p.written_at);
    out!("Focus: {}", p.focus);
    if let Some(r) = &p.rationale {
        out!("Why: {r}");
    }
    if let Some(s) = &p.safety_note {
        out!("Safety: {s}");
    }
    for (i, b) in p.blocks.iter().enumerate() {
        out!("  {}. {}", i + 1, b.describe());
    }
    out!("About {:.0} minutes.", p.minutes().ceil());
}

fn current() -> Option<PathBuf> {
    crate::data_dir().map(|d| d.join(plan::CURRENT))
}

pub fn validate(file: Option<&str>) -> ExitCode {
    let path = match file {
        Some(f) => PathBuf::from(f),
        None => match current() {
            Some(p) => p,
            None => return ExitCode::FAILURE,
        },
    };
    match check(&path) {
        Some((p, _)) => {
            out!("{} is a valid plan.", path.display());
            print(&p);
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}

pub fn install(file: &str) -> ExitCode {
    let Some((new, text)) = check(Path::new(file)) else { return ExitCode::FAILURE };
    let Some(root) = crate::data_dir() else { return ExitCode::FAILURE };
    match install_at(&root, &new, &text) {
        Ok(archived) => {
            if let Some(a) = archived {
                out!("The previous plan is kept as {}.", a.display());
            }
            out!("Installed as {}; the app shows it as Today's plan.", root.join(plan::CURRENT).display());
            print(&new);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vcoach: could not install the plan: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Moves the current plan (if any) to the history and writes the new one. Returns where the old
/// one went.
fn install_at(root: &Path, new: &Plan, text: &str) -> std::io::Result<Option<PathBuf>> {
    let cur = root.join(plan::CURRENT);
    std::fs::create_dir_all(root.join(plan::HISTORY))?;
    let mut archived = None;
    if let Ok(old) = std::fs::read_to_string(&cur) {
        let name = match plan::parse(&old) {
            Ok(p) if p.plan_id != new.plan_id => p.plan_id,
            Ok(_) => String::new(),
            Err(_) => format!("unreadable-{}", std::process::id()),
        };
        if !name.is_empty() {
            let mut to = root.join(plan::HISTORY).join(format!("{name}.json"));
            let mut n = 2;
            while to.exists() {
                to = root.join(plan::HISTORY).join(format!("{name}-{n}.json"));
                n += 1;
            }
            std::fs::rename(&cur, &to)?;
            archived = Some(to);
        }
    }
    let tmp = cur.with_extension("tmp");
    let mut body = text.trim_end().to_string();
    body.push('\n');
    std::fs::write(&tmp, body)?;
    std::fs::rename(tmp, &cur)?;
    Ok(archived)
}

/// Writes the diagnostic battery as today's plan, on notes from the recent sirens.
/// A plan `vcoach` writes itself: which one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Generated {
    /// The voice battery.
    Battery,
    /// The ear battery, with the drone part when the singer has headphones.
    EarBattery { headphones: bool },
    /// A listening-only day.
    Quiet,
}

/// Writes a generated plan on notes from the recent sirens and installs it (or only prints it).
pub fn generated(kind: Generated, dry_run: bool) -> ExitCode {
    use vc_drills::battery;
    let Some(root) = crate::data_dir() else { return ExitCode::FAILURE };
    let (sessions, _) = vc_log::digest::load_sessions(&root);
    let range = vc_log::digest::siren_range(&sessions, vc_log::digest::RANGE_TAKES);
    let notes = battery::BatteryNotes::from_range(range);
    let (_, written_at) = vc_log::digest::now();
    let date = &written_at[..10];
    let (text, what) = match kind {
        Generated::Battery => (battery::plan_json(notes, range.is_some(), date, &written_at), "The battery"),
        Generated::EarBattery { headphones } => {
            (battery::ear_plan_json(notes, headphones, date, &written_at), "The ear battery")
        }
        Generated::Quiet => (battery::quiet_plan_json(notes, date, &written_at), "The quiet-day plan"),
    };
    let new = match plan::parse(&text) {
        Ok(p) => p,
        Err(errors) => {
            eprintln!("vcoach: the generated plan is not valid (a bug): {errors:?}");
            return ExitCode::FAILURE;
        }
    };
    if range.is_none() {
        out!("No sirens logged yet, so the plan uses the default notes (A2–A3).");
    }
    if kind == (Generated::EarBattery { headphones: false }) {
        out!("No drone part: it needs headphones. Add --headphones to include it.");
    }
    if dry_run {
        out!("{text}");
        return ExitCode::SUCCESS;
    }
    match install_at(&root, &new, &text) {
        Ok(archived) => {
            if let Some(a) = archived {
                out!("The previous plan is kept as {}.", a.display());
            }
            out!("{what} is today's plan.");
            print(&new);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vcoach: could not install the plan: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn show() -> ExitCode {
    let Some(path) = current() else { return ExitCode::FAILURE };
    if !path.is_file() {
        out!("No plan installed ({} does not exist).", path.display());
        return ExitCode::SUCCESS;
    }
    match check(&path) {
        Some((p, _)) => {
            print(&p);
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = r#"{"schema_version": 1, "plan_id": "p1", "written_by": "test",
        "written_at": "2026-12-02T21:00:00+01:00", "focus": "Steady notes",
        "blocks": [{"drill_id": "pitch-match"}]}"#;

    #[test]
    fn installing_keeps_the_previous_plan() {
        let root = std::env::temp_dir().join(format!("vcoach-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p1 = plan::parse(PLAN).unwrap();
        assert_eq!(install_at(&root, &p1, PLAN).unwrap(), None);
        // Same id again: replaced, nothing archived.
        assert_eq!(install_at(&root, &p1, PLAN).unwrap(), None);
        let text2 = PLAN.replace("\"p1\"", "\"p2\"");
        let p2 = plan::parse(&text2).unwrap();
        let archived = install_at(&root, &p2, &text2).unwrap().unwrap();
        assert!(archived.ends_with("plan/history/p1.json"), "{archived:?}");
        let now = plan::parse(&std::fs::read_to_string(root.join(plan::CURRENT)).unwrap()).unwrap();
        assert_eq!(now.plan_id, "p2");
        std::fs::remove_dir_all(root).unwrap();
    }
}
