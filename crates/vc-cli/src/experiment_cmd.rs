//! `vcoach experiment start|status|stop`: personal experiments (P4-12).

use std::process::ExitCode;
use vc_log::experiment::{self, Day, Experiment};

/// `vcoach experiment start <file> [--on <date>]`: checks the experiment, gives it its first day
/// and copies it into the data folder.
pub fn start(file: &str, on: Option<&str>) -> ExitCode {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("vcoach: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut e: Experiment = match serde_json::from_str(&text) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("vcoach: {file} is not an experiment: {err}");
            return ExitCode::from(2);
        }
    };
    let date = match on.map(str::parse::<jiff::civil::Date>) {
        None => experiment::today(),
        Some(Ok(d)) => d,
        Some(Err(_)) => {
            eprintln!("vcoach: --on needs a date like 2026-12-03");
            return ExitCode::from(2);
        }
    };
    e.started_on = Some(date.to_string());
    e.stopped_on = None;
    let problems = check(&e);
    if !problems.is_empty() {
        eprintln!("vcoach: the experiment cannot start:");
        for p in problems {
            eprintln!("  {p}");
        }
        return ExitCode::from(2);
    }
    let Some(root) = crate::data_dir() else { return ExitCode::FAILURE };
    let (existing, _) = experiment::load_all(&root);
    if let Some(old) = existing.iter().find(|x| x.id == e.id)
        && matches!(old.day(date), Day::Running { .. })
    {
        eprintln!("vcoach: {} is already running; stop it first (vcoach experiment stop {})", e.id, e.id);
        return ExitCode::from(2);
    }
    match experiment::save(&root, &e) {
        Ok(p) => {
            let last = date.checked_add(jiff::Span::new().days(i64::from(e.days) - 1)).unwrap_or(date);
            out!("Started {}: {} days, {} to {last}.", e.id, e.days, date);
            out!("Saved as {}.", p.display());
            if let Some(c) = e.condition_on(experiment::today()) {
                out!("Today: {}.", c.id);
            }
            out!("Plan blocks join it with \"experiment\": \"{}\" (on {} blocks).", e.id, e.drill_id);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("vcoach: cannot save the experiment: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The file's own problems, plus each condition applied to a block of the drill must make a
/// valid plan (unknown params or values are caught here, not on the day).
pub fn check(e: &Experiment) -> Vec<String> {
    let mut out = e.problems();
    if vc_drills::def::find(&e.drill_id).is_none() {
        out.push(format!("drill_id: {} is not a sung drill", e.drill_id));
    }
    if !out.is_empty() {
        return out;
    }
    let Some(start) = e.started_on.as_deref().and_then(|d| d.parse::<jiff::civil::Date>().ok()) else {
        return out;
    };
    let schedule = e.schedule();
    for (k, c) in e.conditions.iter().enumerate() {
        let Some(day) = schedule.iter().position(|&x| x == k) else { continue };
        let Ok(date) = start.checked_add(jiff::Span::new().days(day as i64)) else { continue };
        let mut plan = serde_json::json!({
            "schema_version": 1, "plan_id": "experiment-check", "written_by": "vcoach",
            "written_at": "2026-01-01T00:00:00+00:00", "focus": "check",
            "blocks": [{"drill_id": e.drill_id, "experiment": e.id}]
        });
        experiment::apply(&mut plan, std::slice::from_ref(e), date);
        if let Err(errors) = vc_drills::plan::parse(&plan.to_string()) {
            for err in errors {
                out.push(format!("condition {}: {err}", c.id));
            }
        }
    }
    out
}

/// `vcoach experiment status [id] [--json]`: each started experiment's result so far.
pub fn status(id: Option<&str>, json: bool) -> ExitCode {
    let Some(root) = crate::data_dir() else { return ExitCode::FAILURE };
    let (all, bad) = experiment::load_all(&root);
    for b in bad {
        eprintln!("vcoach: cannot read {b}");
    }
    if let Some(i) = id
        && !all.iter().any(|e| e.id == i)
    {
        eprintln!("vcoach: no experiment {i}");
        return ExitCode::FAILURE;
    }
    let (sessions, _) = vc_log::digest::load_sessions(&root);
    let results: Vec<_> = experiment::analyze_all(&root, &sessions, experiment::today())
        .into_iter()
        .filter(|r| id.is_none_or(|i| r.id == i))
        .collect();
    if json {
        match serde_json::to_string_pretty(&results) {
            Ok(text) => out!("{text}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    if results.is_empty() {
        out!("No experiments. Start one with vcoach experiment start <file>.");
    }
    for (n, r) in results.iter().enumerate() {
        if n > 0 {
            out!("");
        }
        out!("{}", experiment::render(r).trim_end());
    }
    ExitCode::SUCCESS
}

/// `vcoach experiment stop <id>`: no condition is applied from today on.
pub fn stop(id: &str) -> ExitCode {
    let Some(root) = crate::data_dir() else { return ExitCode::FAILURE };
    let (all, _) = experiment::load_all(&root);
    let Some(mut e) = all.into_iter().find(|e| e.id == id) else {
        eprintln!("vcoach: no experiment {id}");
        return ExitCode::FAILURE;
    };
    e.stopped_on = Some(experiment::today().to_string());
    match experiment::save(&root, &e) {
        Ok(_) => {
            out!("Stopped {id}. Its blocks run as written from today on.");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("vcoach: cannot save the experiment: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exp(change: serde_json::Value) -> Experiment {
        serde_json::from_value(serde_json::json!({
            "schema_version": 1, "id": "blind-feedback", "question": "Do I match better without the live line?",
            "drill_id": "pitch-match", "measure": "median_abs_cents", "days": 8, "seed": 1,
            "conditions": [{"id": "seen", "change": {"feedback_level": "live"}},
                           {"id": "blind", "change": change}],
            "started_on": "2026-12-03"
        }))
        .unwrap()
    }

    #[test]
    fn each_condition_must_make_a_valid_block() {
        let ok = exp(serde_json::json!({"feedback_level": "after-take"}));
        assert!(check(&ok).is_empty(), "{:?}", check(&ok));
        assert!(ok.blindable());
        let bad = exp(serde_json::json!({"feedback_level": "sometimes"}));
        let p = check(&bad);
        assert!(p.iter().any(|e| e.starts_with("condition blind:") && e.contains("feedback_level")), "{p:?}");
        let mut unknown = ok.clone();
        unknown.drill_id = "yodel".into();
        assert!(check(&unknown).iter().any(|e| e.contains("not a sung drill")));
    }
}
