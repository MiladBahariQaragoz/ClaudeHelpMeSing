//! Where the live tracker loses low notes (plan section 12, "very low sung notes are not captured"):
//! scores the live tracker against offline pYIN on real recordings, by pitch band, and says why
//! each missed frame was dropped (under the voicing gate, unclear period, or other).
//!
//!   cargo run --release -p vc-dsp --example low_notes -- --gate -23.9 a.wav b.wav …
//!
//! `--gate` is the session's voicing gate (`setup.gate_dbfs` in `session.json`). Each setting in
//! `configs` is scored the same way, so a fix can be compared with the current default.

use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::pitch::offline::pyin_track;
use vc_dsp::pitch::{PitchFrame, PitchTracker};

/// Upper edges of the pitch bands, Hz (the last band is everything above).
const BANDS: [f32; 5] = [80.0, 100.0, 125.0, 160.0, 250.0];

#[derive(Clone, Default)]
struct Band {
    frames: usize,
    voiced: usize,
    within_50: usize,
    gated: usize,
    unclear: usize,
    other: usize,
}

fn band_of(f: f32) -> usize {
    BANDS.iter().position(|&b| f < b).unwrap_or(BANDS.len())
}

fn band_name(i: usize) -> String {
    match i {
        0 => format!("< {:.0} Hz", BANDS[0]),
        i if i == BANDS.len() => format!(">= {:.0} Hz", BANDS[i - 1]),
        i => format!("{:.0}-{:.0} Hz", BANDS[i - 1], BANDS[i]),
    }
}

fn read_wav(path: &str) -> (Vec<f32>, u32) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    let ch = spec.channels as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.unwrap() as f32 / scale).collect()
        }
    };
    (raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect(), spec.sample_rate)
}

fn configs(gate: f32) -> Vec<(String, MpmConfig)> {
    let app = MpmConfig { gate_dbfs: gate, ..MpmConfig::default() };
    vec![
        ("app now (gate from session)".into(), app),
        ("gate -90 dBFS".into(), MpmConfig { gate_dbfs: -90.0, ..app }),
        ("gate 10 dB lower".into(), MpmConfig { gate_dbfs: gate - 10.0, ..app }),
        ("clarity 0.5".into(), MpmConfig { clarity_min: 0.5, ..app }),
        (
            "gate 10 dB lower, clarity 0.5".into(),
            MpmConfig { gate_dbfs: gate - 10.0, clarity_min: 0.5, ..app },
        ),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let gate: f32 = args
        .iter()
        .position(|a| a == "--gate")
        .and_then(|i| args.get(i + 1))
        .map(|g| g.parse().expect("--gate takes a number"))
        .unwrap_or(-60.0);
    let wavs: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| *a != "--gate" && (*i == 0 || args[i - 1] != "--gate"))
        .map(|(_, a)| a)
        .collect();
    let cfgs = configs(gate);
    let mut table: Vec<Vec<Band>> = vec![vec![Band::default(); BANDS.len() + 1]; cfgs.len()];
    // Frames pYIN calls unvoiced, and those the live tracker gave a pitch anyway.
    let mut quiet: Vec<(usize, usize)> = vec![(0, 0); cfgs.len()];
    for path in &wavs {
        let (x, sr) = read_wav(path);
        let Ok(reference) = pyin_track(&x, sr) else { continue };
        for (k, (_, cfg)) in cfgs.iter().enumerate() {
            let cfg = MpmConfig { sample_rate: sr, ..*cfg };
            let mut t = Mpm::new(cfg);
            let mut frames: Vec<PitchFrame> = Vec::new();
            t.push(&x, &mut frames);
            for r in reference.iter() {
                let idx = frames.partition_point(|f| f.center_sample < r.center_sample);
                let Some(f) = [idx.saturating_sub(1), idx.min(frames.len().saturating_sub(1))]
                    .into_iter()
                    .filter_map(|i| frames.get(i))
                    .min_by_key(|f| f.center_sample.abs_diff(r.center_sample))
                    .filter(|f| f.center_sample.abs_diff(r.center_sample) < u64::from(sr / 100))
                else {
                    continue;
                };
                let Some(truth) = r.f0_hz else {
                    quiet[k].0 += 1;
                    quiet[k].1 += f.f0_hz.is_some() as usize;
                    continue;
                };
                if k == 0 && truth < BANDS[0] && std::env::var_os("LOW_NOTES_SHOW").is_some() {
                    println!(
                        "{path} t={:.2}s pyin {truth:.1} Hz  live {:?}  clarity {:.2}  level {:.1} dBFS",
                        r.center_sample as f64 / f64::from(sr),
                        f.f0_hz.map(|v| (v * 10.0).round() / 10.0),
                        f.clarity,
                        f.level_dbfs
                    );
                }
                let b = &mut table[k][band_of(truth)];
                b.frames += 1;
                match f.f0_hz {
                    Some(est) => {
                        b.voiced += 1;
                        if (1200.0 * (est / truth).log2()).abs() <= 50.0 {
                            b.within_50 += 1;
                        }
                    }
                    None if f.level_dbfs < cfg.gate_dbfs => b.gated += 1,
                    None if f.clarity < cfg.clarity_min => b.unclear += 1,
                    None => b.other += 1,
                }
            }
        }
    }
    let pct = |a: usize, n: usize| if n == 0 { 0.0 } else { 100.0 * a as f32 / n as f32 };
    println!("{} recordings, gate {gate:.1} dBFS; frames where offline pYIN hears a pitch:", wavs.len());
    for (k, (name, _)) in cfgs.iter().enumerate() {
        println!(
            "\n{name}: pitch given on {:.1}% of the {} frames pYIN calls unvoiced",
            pct(quiet[k].1, quiet[k].0),
            quiet[k].0
        );
        for (i, b) in table[k].iter().enumerate() {
            if b.frames == 0 {
                continue;
            }
            println!(
                "  {:<12} {:6} frames  tracked {:5.1}%  right {:5.1}%  missed: gate {:5.1}%  unclear {:5.1}%  other {:5.1}%",
                band_name(i),
                b.frames,
                pct(b.voiced, b.frames),
                pct(b.within_50, b.frames),
                pct(b.gated, b.frames),
                pct(b.unclear, b.frames),
                pct(b.other, b.frames),
            );
        }
    }
}
