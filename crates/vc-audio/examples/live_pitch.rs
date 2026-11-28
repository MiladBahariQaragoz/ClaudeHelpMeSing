//! Terminal demo and acceptance check for capture + live pitch (P1-04 with P1-05).
//!
//!   cargo run --release -p vc-audio --example live_pitch                 # built-in mic, 30 s
//!   cargo run --release -p vc-audio --example live_pitch -- --list
//!   cargo run --release -p vc-audio --example live_pitch -- --in Scarlett --seconds 600
//!
//! Nothing is recorded or saved.

use std::io::Write;
use std::time::{Duration, Instant};
use vc_audio::{Capture, CaptureConfig, list_inputs, select_input};
use vc_core::Note;
use vc_dsp::filter::{InputCleaner, detect_mains_hum};
use vc_dsp::level::rms_dbfs;
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let inputs = list_inputs()?;
    if args.iter().any(|a| a == "--list") {
        for i in &inputs {
            let tag = if i.is_bluetooth() { "  (Bluetooth)" } else { "" };
            println!("{}  [{}]{tag}", i.description, i.node_name);
        }
        return Ok(());
    }
    let seconds: u64 = arg(&args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(30);
    let input = select_input(&inputs, arg(&args, "--in").as_deref())?;
    println!("Microphone: {}  [{}]", input.description, input.node_name);
    if input.is_bluetooth() {
        println!("WARNING: Bluetooth headset mic. Pitch may work; tone measurements will not.");
    }

    let (capture, mut reader) = Capture::start(input, CaptureConfig::default())?;
    let mut buf = Vec::new();
    // Discard the start-up silence of a resuming PipeWire source.
    std::thread::sleep(Duration::from_millis(800));
    reader.read(&mut buf);

    print!("Measuring room noise for 2 s, stay quiet… ");
    std::io::stdout().flush()?;
    buf.clear();
    std::thread::sleep(Duration::from_secs(2));
    reader.read(&mut buf);
    let median_db = |x: &[f32]| {
        let mut f: Vec<f32> = x.chunks(480).map(rms_dbfs).collect();
        f.sort_by(|a, b| a.partial_cmp(b).unwrap());
        f.get(f.len() / 2).copied().unwrap_or(-90.0)
    };
    let raw_floor = median_db(&buf);
    let hum = detect_mains_hum(&buf, 48_000);
    let mut cleaner = InputCleaner::new(48_000, hum.map(|h| h.mains_hz));
    let mut cleaned = buf.clone();
    cleaner.process(&mut cleaned);
    let floor = median_db(&cleaned[cleaned.len() / 4..]); // skip filter start-up
    let gate = floor + 10.0;
    match hum {
        Some(h) => println!(
            "\n  mains hum {:.0} Hz at {:.1} dBFS ({:.0} dB above its surroundings) → removed",
            h.mains_hz, h.level_dbfs, h.prominence_db
        ),
        None => println!("\n  no mains hum"),
    }
    println!("  noise floor {raw_floor:.1} dBFS raw, {floor:.1} dBFS cleaned → gate {gate:.1} dBFS");
    println!("Sing! ({seconds} s; Ctrl+C to stop early)\n");

    let mut tracker = Mpm::new(MpmConfig { gate_dbfs: gate, ..MpmConfig::default() });
    let mut out = Vec::new();
    let start = Instant::now();
    let mut last_print = Instant::now();
    let mut voiced = 0usize;
    let mut total = 0usize;
    while start.elapsed().as_secs() < seconds {
        std::thread::sleep(Duration::from_millis(5));
        buf.clear();
        reader.read(&mut buf);
        cleaner.process(&mut buf);
        out.clear();
        tracker.push(&buf, &mut out);
        total += out.len();
        voiced += out.iter().filter(|f| f.f0_hz.is_some()).count();
        if let Some(f) = out.last()
            && last_print.elapsed() >= Duration::from_millis(50)
        {
            last_print = Instant::now();
            let line = match f.f0_hz.and_then(|hz| Note::nearest(f64::from(hz)).map(|n| (hz, n))) {
                Some((hz, (note, cents))) => {
                    // A 21-character meter from −50 to +50 cents, centered on the note.
                    let pos = ((cents + 50.0) / 100.0 * 20.0).round().clamp(0.0, 20.0) as usize;
                    let meter: String = (0..21)
                        .map(|i| {
                            if i == pos {
                                '●'
                            } else if i == 10 {
                                '|'
                            } else {
                                '·'
                            }
                        })
                        .collect();
                    format!(
                        "{:>4} {:+4.0}c  {meter}  {hz:6.1} Hz  {:6.1} dBFS",
                        note.to_string(),
                        cents,
                        f.level_dbfs
                    )
                }
                None => format!("  —           {:21}             {:6.1} dBFS", "", f.level_dbfs),
            };
            print!("\r{line}   ");
            std::io::stdout().flush()?;
        }
    }
    let s = capture.stats();
    println!("\n\nStream health over {seconds} s:");
    println!(
        "  callbacks {}, frames per callback {}–{} (requested {:?}), longest gap {:.1} ms",
        s.callbacks,
        s.frames_per_callback_min,
        s.frames_per_callback_max,
        capture.buffer_frames(),
        s.max_callback_gap_us as f64 / 1000.0
    );
    println!(
        "  stream errors {}, dropped samples {}, reported input latency {:.1} ms, voiced frames {voiced}/{total}",
        s.stream_errors,
        s.dropped_samples,
        s.reported_latency_us as f64 / 1000.0
    );
    let ok = s.stream_errors == 0 && s.dropped_samples == 0;
    println!("  {}", if ok { "PASS: no dropouts" } else { "FAIL: dropouts happened" });
    Ok(())
}
