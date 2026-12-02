//! vcoach: command-line access to Vocal Coach logs, digests and plans.

/// `println!` that stops quietly when the reader went away (`vcoach digest | head`).
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        if writeln!(std::io::stdout(), $($t)*).is_err() {
            std::process::exit(0);
        }
    }};
}

mod experiment_cmd;
mod models;
mod plan_cmd;
mod song_cmd;

use models::Outcome;
use std::process::ExitCode;
use vc_log::digest;

const USAGE: &str = "usage: vcoach <command>

commands:
  digest [--since 7d] [--json]
                  summary of the recent sessions (span: 7d, 2w, 36h, or a date 2026-12-01)
  session show <id> [--json]
                  one session take by take (id, folder name, or the start of either)
  problems [--since 14d] [--json]
                  problems the logs show, most likely first, with evidence, probe and drills
  ear [--json]    ear items (intervals, melodies, drone degrees, quiz answers) with their
                  spaced-repetition box, when each is due and recent accuracy
  analyze [session…] [--force]
                  fill in the voice measures of takes saved with audio (default: every session;
                  --force redoes takes that already have them)
  plan validate [file]
                  check a plan (default: the installed plan/current.json)
  plan install <file>
                  check a plan and make it the current one (the old one goes to plan/history/)
  plan show       the installed plan
  battery [--print]
                  make the diagnostic battery today's plan, on notes from the recent sirens
                  (--print: only print it)
  battery --ear [--headphones] [--print]
                  make the ear battery today's plan: ear check, interval and melody echoes,
                  an interval quiz, and with --headphones the drone (about 8 minutes)
  plan quiet [--print]
                  a listening-only plan for a voice rest day: the ear check and the quizzes
  experiment start <file> [--on <date>]
                  start a personal experiment: two or three conditions given to the days in a
                  balanced, shuffled order; plan blocks join it with \"experiment\": \"<id>\"
  experiment status [id] [--json]
                  where each experiment stands: per condition the median and spread of the
                  measure, the difference with a 90% interval and effect size, and a verdict
  experiment stop <id>
                  stop an experiment (its blocks run as written from today on)
  song list       the songs to learn: shipped ones and your own (songs/ in the data folder)
  song check <file.abc>
                  read a song file (ABC notation) and list its problems
  song show <file.abc> [--json]
                  a song phrase by phrase: each note with its syllable, to check a transcription
  reference list  the references to imitate: kept takes, imported recordings, old model takes
  reference add <file.wav> --name <text>
                  import a recording of one voice alone (up to 30 s) as a reference
  reference remove <id>
                  delete a reference
  styles          the singing styles and what each allows (set one with style = <id> in
                  ~/.config/vocal-coach/settings.toml; default pop)
  models fetch    download the face models (pinned files, SHA-256 checked)
  models status   check the face model files
  version         print the version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["digest", rest @ ..] => digest_cmd(rest),
        ["session", "show", key, rest @ ..] => session_cmd(key, rest),
        ["analyze", rest @ ..] => analyze_cmd(rest),
        ["problems", rest @ ..] => problems_cmd(rest),
        ["ear"] => ear_cmd(false),
        ["ear", "--json"] => ear_cmd(true),
        ["plan", "validate"] => plan_cmd::validate(None),
        ["plan", "validate", file] => plan_cmd::validate(Some(file)),
        ["plan", "install", file] => plan_cmd::install(file),
        ["plan", "show"] => plan_cmd::show(),
        ["battery", rest @ ..] => battery_cmd(rest),
        ["plan", "quiet"] => plan_cmd::generated(plan_cmd::Generated::Quiet, false),
        ["plan", "quiet", "--print"] => plan_cmd::generated(plan_cmd::Generated::Quiet, true),
        ["experiment", "start", file] => experiment_cmd::start(file, None),
        ["experiment", "start", file, "--on", on] => experiment_cmd::start(file, Some(on)),
        ["experiment", "status"] => experiment_cmd::status(None, false),
        ["experiment", "status", "--json"] => experiment_cmd::status(None, true),
        ["experiment", "status", id] => experiment_cmd::status(Some(id), false),
        ["experiment", "status", id, "--json"] => experiment_cmd::status(Some(id), true),
        ["experiment", "stop", id] => experiment_cmd::stop(id),
        ["song", "list"] => song_cmd::list(),
        ["song", "check", file] => song_cmd::check(file),
        ["song", "show", file] => song_cmd::show(file, false),
        ["song", "show", file, "--json"] => song_cmd::show(file, true),
        ["reference", "list"] => reference_list(),
        ["reference", "add", file, "--name", name] | ["reference", "add", "--name", name, file] => {
            reference_add(file, name)
        }
        ["reference", "remove", id] => reference_remove(id),
        ["styles"] => styles_cmd(),
        ["models", action @ ("fetch" | "status")] => models_cmd(action),
        ["version" | "--version"] => {
            out!("vcoach {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

fn problems_cmd(args: &[&str]) -> ExitCode {
    let mut since = vc_log::problems::DEFAULT_SINCE;
    let mut json = false;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match *a {
            "--json" => json = true,
            "--since" => match rest.next() {
                Some(s) => since = s,
                None => return usage(),
            },
            s if s.starts_with("--since=") => since = &s["--since=".len()..],
            _ => return usage(),
        }
    }
    let since = match digest::Since::parse(since) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vcoach: {e}");
            return ExitCode::from(2);
        }
    };
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (all, _) = digest::load_sessions(&root);
    let (now_s, _) = digest::now();
    let report = digest::problems(&root, &all, &since, now_s);
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => out!("{text}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        out!("{}", digest::render_problems(&report).trim_end());
    }
    ExitCode::SUCCESS
}

fn battery_cmd(args: &[&str]) -> ExitCode {
    let (mut ear, mut headphones, mut print) = (false, false, false);
    for a in args {
        match *a {
            "--ear" => ear = true,
            "--headphones" => headphones = true,
            "--print" => print = true,
            _ => return usage(),
        }
    }
    let kind = match (ear, headphones) {
        (true, h) => plan_cmd::Generated::EarBattery { headphones: h },
        (false, false) => plan_cmd::Generated::Battery,
        (false, true) => return usage(),
    };
    plan_cmd::generated(kind, print)
}

fn ear_cmd(json: bool) -> ExitCode {
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (all, _) = digest::load_sessions(&root);
    let today = vc_log::ear::today();
    let states = vc_log::ear::states(&vc_log::ear::attempts(&all), today);
    if json {
        let doc = serde_json::json!({"today": today.to_string(), "items": states});
        match serde_json::to_string_pretty(&doc) {
            Ok(text) => out!("{text}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        out!("{}", vc_log::ear::render(&states, today).trim_end());
    }
    ExitCode::SUCCESS
}

fn styles_cmd() -> ExitCode {
    for s in vc_log::styles::all() {
        let default = if s.id == vc_log::styles::DEFAULT_STYLE { " (default)" } else { "" };
        out!("{}: {}{default}", s.id, s.name);
        out!("  {}", s.description);
        out!(
            "  resonance {}, vibrato {} ({:.0}–{:.0} cents), in tune within ±{:.0} cents, scoops past {:.0} cents, breathy above H1–H2 {:.0} dB{}",
            s.resonance,
            s.vibrato,
            s.vibrato_extent_cents[0],
            s.vibrato_extent_cents[1],
            s.pitch_tolerance_cents,
            s.scoop_tolerance_cents,
            s.max_h1_h2_db,
            if s.loud_high_notes { ", high notes loud" } else { "" }
        );
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

pub(crate) fn data_dir() -> Option<std::path::PathBuf> {
    let d = vc_log::paths::data_dir();
    if d.is_none() {
        eprintln!("vcoach: no home folder, so no data folder");
    }
    d
}

fn digest_cmd(args: &[&str]) -> ExitCode {
    let mut since = "7d";
    let mut json = false;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match *a {
            "--json" => json = true,
            "--since" => match rest.next() {
                Some(s) => since = s,
                None => return usage(),
            },
            s if s.starts_with("--since=") => since = &s["--since=".len()..],
            _ => return usage(),
        }
    }
    let since = match digest::Since::parse(since) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vcoach: {e}");
            return ExitCode::from(2);
        }
    };
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (sessions, skipped) = digest::load_sessions(&root);
    let (now_s, now) = digest::now();
    let d = digest::build(&sessions, &since, now_s, &now, &skipped);
    let d = digest::with_map(d, &root, &sessions, &since, now_s);
    let d = digest::with_ear(d, &root, &sessions, &since, now_s, vc_log::ear::today());
    let d = digest::with_art(d, &root, &sessions, &since, now_s);
    let d = digest::with_experiments(d, &root, &sessions, vc_log::experiment::today());
    if json {
        match serde_json::to_string_pretty(&d) {
            Ok(text) => out!("{text}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        out!("{}", digest::render(&d).trim_end());
    }
    ExitCode::SUCCESS
}

fn reference_list() -> ExitCode {
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let all = vc_log::reference::list(&root);
    if all.is_empty() {
        out!(
            "No references yet: keep a take with \"Keep as reference\" in the app, or import one with vcoach reference add."
        );
    }
    for r in all {
        out!("{}", r.describe());
    }
    ExitCode::SUCCESS
}

fn reference_add(file: &str, name: &str) -> ExitCode {
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (now, stamp) = vc_log::reference::now_stamps();
    match vc_log::reference::import_wav(&root, std::path::Path::new(file), name, &now, &stamp) {
        Ok(r) => {
            out!("Imported: {}", r.describe());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vcoach: {file}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn reference_remove(id: &str) -> ExitCode {
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let Some(r) = vc_log::reference::list(&root).into_iter().find(|r| r.id == id) else {
        eprintln!("vcoach: no reference {id:?} (see vcoach reference list)");
        return ExitCode::FAILURE;
    };
    match vc_log::reference::delete(&root, &r) {
        Ok(()) => {
            out!("Removed: {}", r.describe());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vcoach: could not remove {id}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn analyze_cmd(args: &[&str]) -> ExitCode {
    let force = args.contains(&"--force");
    let keys: Vec<&str> = args.iter().copied().filter(|a| *a != "--force").collect();
    if keys.iter().any(|k| k.starts_with("--")) {
        return usage();
    }
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (sessions, _) = digest::load_sessions(&root);
    let chosen: Vec<&digest::Loaded> = if keys.is_empty() {
        sessions.iter().collect()
    } else {
        let mut v = Vec::new();
        for k in keys {
            match digest::find_session(&sessions, k) {
                Ok(s) => v.push(s),
                Err(e) => {
                    eprintln!("vcoach: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        v
    };
    if chosen.is_empty() {
        out!("No sessions yet.");
        return ExitCode::SUCCESS;
    }
    let mut ok = true;
    for s in chosen {
        match vc_log::voice::analyze_session(&root, &s.folder, force) {
            Ok(r) => {
                out!(
                    "{}: {} analyzed, {} already done, {} without audio",
                    s.folder,
                    r.analyzed,
                    r.up_to_date,
                    r.without_audio
                );
                for (file, why) in r.failed {
                    ok = false;
                    out!("  could not analyze {file}: {why}");
                }
            }
            Err(e) => {
                ok = false;
                eprintln!("vcoach: {}: {e}", s.folder);
            }
        }
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn session_cmd(key: &str, args: &[&str]) -> ExitCode {
    let json = match args {
        [] => false,
        ["--json"] => true,
        _ => return usage(),
    };
    let Some(root) = data_dir() else { return ExitCode::FAILURE };
    let (sessions, _) = digest::load_sessions(&root);
    let s = match digest::find_session(&sessions, key) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vcoach: {e}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        match serde_json::to_string_pretty(&s.session) {
            Ok(text) => out!("{text}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        out!("{}", digest::render_session(s).trim_end());
    }
    ExitCode::SUCCESS
}

fn models_cmd(action: &str) -> ExitCode {
    let Some(data) = data_dir() else { return ExitCode::FAILURE };
    let dir = vc_vision::models::models_dir(&data);
    let results = if action == "fetch" {
        out!("Fetching face models into {}", dir.display());
        models::fetch(&dir, &models::download)
    } else {
        out!("Face models in {}", dir.display());
        models::status(&dir)
    };
    let mut ok = true;
    for (name, o) in results {
        let text = match o {
            Outcome::Ok => "ok".to_string(),
            Outcome::Fetched => "fetched".to_string(),
            Outcome::Missing => "missing (run: vcoach models fetch)".to_string(),
            Outcome::Damaged => "damaged (run: vcoach models fetch)".to_string(),
            Outcome::Failed(e) => format!("failed: {e}"),
        };
        ok &= !text.starts_with("missing") && !text.starts_with("damaged") && !text.starts_with("failed");
        out!("  {name:<24} {text}");
    }
    if action == "fetch" && ok {
        out!(
            "Models: MediaPipe Face Landmarker (Apache-2.0), ONNX conversion from {} at revision {}.",
            vc_vision::models::REPO,
            &vc_vision::models::REVISION[..12]
        );
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    #[test]
    fn plans_probe_the_problems_vcoach_reports() {
        assert_eq!(vc_drills::plan::PROBE_PROBLEMS, vc_log::problems::IDS);
    }
}
