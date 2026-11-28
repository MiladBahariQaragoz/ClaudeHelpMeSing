//! Terminal demo and acceptance check for reference tones and playback (P1-08).
//!
//!   cargo run --release -p vc-audio --example play_tones                  # system default output
//!   cargo run --release -p vc-audio --example play_tones -- --list
//!   cargo run --release -p vc-audio --example play_tones -- --out Built-in --verify
//!   cargo run --release -p vc-audio --example play_tones -- --notes A2,E3,A3 --full-range
//!
//! `--verify` also listens through the built-in mic and reports the pitch it hears for each tone,
//! which checks that low notes are really audible on small speakers. Nothing is recorded or saved.

use std::sync::Arc;
use std::time::Duration;
use vc_audio::{
    Capture, CaptureConfig, PlaybackConfig, Player, list_inputs, list_outputs, select_input, select_output,
    system_default_output,
};
use vc_core::Note;
use vc_dsp::level::rms_dbfs;
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_synth::{Speaker, reference_tone};

const TONE_S: f32 = 1.2;
const GAP_S: f32 = 0.5;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outputs = list_outputs()?;
    let default = system_default_output();
    if args.iter().any(|a| a == "--list") {
        for o in &outputs {
            let mut tags = String::new();
            if default.as_deref() == Some(o.node_name.as_str()) {
                tags.push_str("  (system default)");
            }
            if o.is_bluetooth() {
                tags.push_str("  (Bluetooth)");
            }
            println!("{}  [{}]{tags}", o.description, o.node_name);
        }
        return Ok(());
    }
    let output = select_output(&outputs, arg(&args, "--out").as_deref(), default.as_deref())?;
    let speaker = if args.iter().any(|a| a == "--full-range") || !output.is_builtin_analog() {
        Speaker::FullRange
    } else {
        Speaker::Laptop
    };
    let notes: Vec<Note> = arg(&args, "--notes")
        .unwrap_or_else(|| "A2,C3,A3,C4,A4,C5,A5,C6".into())
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()?;
    println!("Output: {}  [{}]  voicing {speaker:?}", output.description, output.node_name);
    if output.is_bluetooth() {
        println!("Note: Bluetooth output adds a large delay; fine for listening, measured in P1-09.");
    }

    let mut player = Player::start(output, PlaybackConfig::default())?;
    let sr = player.sample_rate();
    let mut mic = if args.iter().any(|a| a == "--verify") {
        let inputs = list_inputs()?;
        let input = select_input(&inputs, None)?.clone();
        println!("Listening through: {}", input.description);
        let (capture, mut reader) = Capture::start(&input, CaptureConfig::default())?;
        std::thread::sleep(Duration::from_millis(800));
        reader.read(&mut Vec::new());
        Some((capture, reader))
    } else {
        None
    };
    println!();
    println!("{:<6}{:>10}{:>12}{:>10}{:>10}", "note", "Hz", "heard", "cents", "level");

    let mut buf = Vec::new();
    for note in notes {
        let hz = note.hz() as f32;
        let tone: Arc<[f32]> = reference_tone(hz, TONE_S, sr, speaker).into();
        if let Some((_, reader)) = &mut mic {
            reader.read(&mut Vec::new());
        }
        player.play(tone);
        std::thread::sleep(Duration::from_secs_f32(TONE_S + GAP_S));
        let mut heard = String::from("-");
        let mut cents = String::from("-");
        let mut level = String::from("-");
        if let Some((_, reader)) = &mut mic {
            buf.clear();
            reader.read(&mut buf);
            let mut frames = Vec::new();
            Mpm::new(MpmConfig::default()).push(&buf, &mut frames);
            let mut f0: Vec<f32> = frames.iter().filter_map(|f| f.f0_hz).collect();
            if f0.len() >= 20 {
                f0.sort_by(|a, b| a.total_cmp(b));
                let m = f0[f0.len() / 2];
                heard = format!("{m:.1}");
                cents = format!("{:+.1}", 1200.0 * (m / hz).log2());
            } else {
                heard = "not heard".into();
            }
            level = format!("{:.0} dB", rms_dbfs(&buf));
        }
        println!("{:<6}{:>10.1}{:>12}{:>10}{:>10}", note.to_string(), hz, heard, cents, level);
    }
    let s = player.stats();
    println!(
        "\nOutput stream: {} callbacks, buffer {}, reported delay {:.1} ms, max callback gap {:.1} ms, errors {}",
        s.callbacks,
        player.buffer_frames().map_or("default".into(), |b| b.to_string()),
        s.reported_latency_us as f64 / 1000.0,
        s.max_callback_gap_us as f64 / 1000.0,
        s.stream_errors
    );
    Ok(())
}
