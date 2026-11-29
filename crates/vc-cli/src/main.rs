//! vcoach: command-line access to Vocal Coach logs, digests and plans.

mod models;

use models::Outcome;

const USAGE: &str = "usage: vcoach <command>

commands:
  models fetch    download the face models (pinned files, SHA-256 checked)
  models status   check the face model files
  version         print the version";

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["models", action @ ("fetch" | "status")] => models_cmd(action),
        ["version" | "--version"] => {
            println!("vcoach {}", env!("CARGO_PKG_VERSION"));
            std::process::ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::ExitCode::from(2)
        }
    }
}

fn models_cmd(action: &str) -> std::process::ExitCode {
    let Some(data) = vc_log::paths::data_dir() else {
        eprintln!("vcoach: no home folder, so no data folder");
        return std::process::ExitCode::FAILURE;
    };
    let dir = vc_vision::models::models_dir(&data);
    let results = if action == "fetch" {
        println!("Fetching face models into {}", dir.display());
        models::fetch(&dir, &models::download)
    } else {
        println!("Face models in {}", dir.display());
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
        println!("  {name:<24} {text}");
    }
    if action == "fetch" && ok {
        println!(
            "Models: MediaPipe Face Landmarker (Apache-2.0), ONNX conversion from {} at revision {}.",
            vc_vision::models::REPO,
            &vc_vision::models::REVISION[..12]
        );
    }
    if ok { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE }
}
