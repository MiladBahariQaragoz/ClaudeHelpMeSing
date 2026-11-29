//! Vocal Coach desktop app.

mod app;
mod drill;
mod engine;
mod face_meters;
mod face_setup;
mod lane;
mod record;
mod settings;
mod theme;
mod today;

fn main() -> eframe::Result {
    // `--mic <text>` picks a microphone by name; otherwise the built-in mic is used.
    // `--out <text>` picks the speakers or headphones; otherwise the system default output.
    // `--set-level` starts with a mic level check even if a level is saved for this mic.
    // `--drill <id>` (`pitch-match`, `five-note-scale`, `siren`) starts that drill as soon as the mic
    // is ready.
    // `--camera <text>` picks a webcam by name (or `/dev/videoN`); `--camera off` runs without one.
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned());
    let opts = engine::StartOptions {
        mic: value("--mic"),
        out: value("--out"),
        check_level: args.iter().any(|a| a == "--set-level"),
        drill: value("--drill"),
        camera: value("--camera"),
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Vocal Coach")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([860.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Vocal Coach",
        options,
        Box::new(move |cc| Ok(Box::new(app::VocalCoachApp::new(cc, &opts)))),
    )
}
