//! Click test for output timing (P1-09): plays clicks at known output frames, finds them in the mic,
//! and compares when they arrived with when the backend said they would leave the speaker.
//!
//!   cargo run --release -p vc-audio --example output_delay                     # system default output
//!   cargo run --release -p vc-audio --example output_delay -- --out Built-in --clicks 20
//!
//! The "extra delay" is what the backend's timestamps miss: sound travel plus converter delays. On
//! laptop speakers it should be a few milliseconds and steady (spike S1: 4.4 ms). With headphones the
//! mic cannot hear the clicks; the reported delay is all there is. Nothing is recorded or saved.

use std::time::Duration;
use vc_audio::{
    Capture, CaptureConfig, PlaybackConfig, Player, list_inputs, list_outputs, select_input, select_output,
    system_default_output,
};
use vc_dsp::timing::{click_bias, click_onset};
use vc_synth::{click, long_click};

/// Pass mark: the predicted arrival must be within this of the measured one.
const TOLERANCE_MS: f64 = 5.0;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let clicks: usize = arg(&args, "--clicks").and_then(|s| s.parse().ok()).unwrap_or(10);
    let outputs = list_outputs()?;
    let output = select_output(&outputs, arg(&args, "--out").as_deref(), system_default_output().as_deref())?;
    let inputs = list_inputs()?;
    let input = select_input(&inputs, arg(&args, "--in").as_deref())?;
    println!("Output: {}  [{}]", output.description, output.node_name);
    println!("Mic:    {}  [{}]", input.description, input.node_name);

    let (_capture, mut reader) = Capture::start(input, CaptureConfig::default())?;
    let mut player = Player::start(output, PlaybackConfig::default())?;
    let sr = player.sample_rate();
    std::thread::sleep(Duration::from_millis(800));
    let mut rec = Vec::new();
    reader.read(&mut rec);
    rec.clear();
    let rec_start = reader.samples_read();

    let make_click = if output.is_bluetooth() { long_click } else { click };
    let sound: std::sync::Arc<[f32]> = make_click(sr).into();
    let bias = click_bias(&sound, sr).ok_or("click detector failed on the clean click")?;
    let mut scheduled = Vec::new();
    for _ in 0..clicks {
        // 100 ms ahead, well beyond one callback, so the start frame is exact.
        let frame = player.frames_played() + u64::from(sr) / 10;
        player.play_at(sound.clone(), frame);
        scheduled.push(frame);
        std::thread::sleep(Duration::from_millis(600));
        reader.read(&mut rec);
    }
    std::thread::sleep(Duration::from_millis(800));
    reader.read(&mut rec);

    let ms = |ns: i128| ns as f64 / 1e6;
    let mut extra = Vec::new();
    println!("\nclick  predicted→heard (extra delay)");
    for (k, &frame) in scheduled.iter().enumerate() {
        let leaves = player.playback_ns(frame).ok_or("no playback timestamp")?;
        let at_mic = reader.timeline().position_at(leaves).ok_or("no capture timestamp")?;
        // Search from 50 ms before to 500 ms after the predicted arrival.
        let from = (at_mic.saturating_sub(u64::from(sr) / 20)).max(rec_start);
        let to = (at_mic + u64::from(sr) / 2).min(rec_start + rec.len() as u64);
        let window = &rec[(from - rec_start) as usize..(to - rec_start) as usize];
        match click_onset(window, sr) {
            Some(o) => {
                let arrived = reader.timeline().ns_at(from + (o as u64).saturating_sub(bias as u64)).unwrap();
                let d = ms(arrived as i128 - leaves as i128);
                println!("{:>5}  {d:+.2} ms", k + 1);
                extra.push(d);
            }
            None => println!("{:>5}  not heard", k + 1),
        }
    }

    let s = player.stats();
    println!(
        "\nReported output delay: {:.1} ms now ({:.1} ms average); input delay {:.1} ms",
        s.latest_latency_us as f64 / 1000.0,
        s.reported_latency_us as f64 / 1000.0,
        _capture.stats().reported_latency_us as f64 / 1000.0
    );
    if extra.is_empty() {
        println!("No clicks heard: the mic cannot hear this output (headphones?) or the volume is too low.");
        println!("Result: UNMEASURED — use the reported delay.");
        return Ok(());
    }
    extra.sort_by(|a, b| a.total_cmp(b));
    let median = extra[extra.len() / 2];
    let spread = extra[extra.len() - 1] - extra[0];
    println!(
        "Extra delay beyond the timestamps: median {median:+.2} ms, spread {spread:.2} ms, heard {}/{}",
        extra.len(),
        clicks
    );
    if output.is_bluetooth() {
        // The timestamps are known to miss part of a Bluetooth delay; the measurement is the result.
        println!(
            "Bluetooth: real output delay ≈ {:.0} ms (reported {:.0} ms + {median:.0} ms). It changes between \
             connections, so measure again after reconnecting.",
            s.latest_latency_us as f64 / 1000.0 + median,
            s.latest_latency_us as f64 / 1000.0
        );
        println!("Result: MEASURED (spread {spread:.1} ms)");
        return Ok(());
    }
    let pass = median.abs() <= TOLERANCE_MS && extra.len() * 10 >= clicks * 8;
    println!(
        "Result: {} (timestamps predict arrival within ±{TOLERANCE_MS} ms)",
        if pass { "PASS" } else { "FAIL" }
    );
    Ok(())
}
