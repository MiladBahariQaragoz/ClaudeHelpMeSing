//! Scores live-tracker settings against known truth (synthetic suite) and against offline pYIN
//! (real recordings). Used to choose the octave-check defaults.
//!
//!   cargo run --release -p vc-dsp --example eval_pitch                 # synthetic suite only
//!   cargo run --release -p vc-dsp --example eval_pitch -- a.wav b.wav  # plus real recordings

use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::pitch::offline::pyin_track;
use vc_dsp::pitch::{PitchFrame, PitchTracker};
use vc_dsp::testsignals::{PAD_S, TestSignal, standard_suite};

fn configs() -> Vec<(String, MpmConfig)> {
    let base = MpmConfig {
        octave_nsdf_margin: None,
        octave_hold_margin: None,
        octave_odd_harmonics_db: None,
        ..MpmConfig::default()
    };
    let mut v = vec![("plain MPM k=0.90".to_string(), base)];
    for k in [0.95, 0.97] {
        v.push((format!("plain MPM k={k:.2}"), MpmConfig { key_max_threshold: k, ..base }));
    }
    for m in [0.0, 0.02, 0.05, 0.08, 0.12] {
        v.push((format!("NSDF 2τ margin {m:.2}"), MpmConfig { octave_nsdf_margin: Some(m), ..base }));
    }
    for hold in [0.06, 0.08, 0.10, 0.12, 0.15] {
        v.push((
            format!("margin 0.02, hold {hold:.2}"),
            MpmConfig { octave_nsdf_margin: Some(0.02), octave_hold_margin: Some(hold), ..base },
        ));
    }
    for db in [-10.0, -15.0, -20.0, -25.0] {
        v.push((
            format!("odd harmonics {db:.0} dB"),
            MpmConfig { octave_odd_harmonics_db: Some(db), ..base },
        ));
    }
    for (m, db) in [(0.02, -15.0), (0.02, -20.0)] {
        v.push((
            format!("both: margin {m:.2}, odd {db:.0} dB"),
            MpmConfig { octave_nsdf_margin: Some(m), octave_odd_harmonics_db: Some(db), ..base },
        ));
    }
    v
}

fn run(cfg: MpmConfig, samples: &[f32]) -> Vec<PitchFrame> {
    let mut t = Mpm::new(cfg);
    let mut out = Vec::new();
    t.push(samples, &mut out);
    out
}

#[derive(Default)]
struct Score {
    voiced: usize,
    hits: usize,
    gross: usize,
    octave: usize,
    unvoiced: usize,
    false_voiced: usize,
    cents: Vec<f32>,
}

impl Score {
    fn add(&mut self, truth: f32, est: Option<f32>) {
        if truth > 0.0 {
            self.voiced += 1;
            if let Some(f) = est {
                self.hits += 1;
                let c = 1200.0 * (f / truth).log2();
                if c.abs() > 50.0 {
                    self.gross += 1;
                }
                if (c.abs() - 1200.0).abs() < 100.0 {
                    self.octave += 1;
                }
                self.cents.push(c.abs());
            }
        } else {
            self.unvoiced += 1;
            self.false_voiced += est.is_some() as usize;
        }
    }
    fn line(&self) -> String {
        let pct = |a: usize, b: usize| if b == 0 { f32::NAN } else { 100.0 * a as f32 / b as f32 };
        let mut c = self.cents.clone();
        c.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = c.get(c.len() / 2).copied().unwrap_or(f32::NAN);
        format!(
            "voiced {:5.1}%  gross {:5.1}%  octave {:5.1}%  false-voiced {:5.1}%  median {:4.1} c",
            pct(self.hits, self.voiced),
            pct(self.gross, self.hits),
            pct(self.octave, self.hits),
            pct(self.false_voiced, self.unvoiced),
            med
        )
    }
}

fn score_synthetic(cfg: MpmConfig, sigs: &[TestSignal], per_signal: bool) -> Score {
    let mut total = Score::default();
    for s in sigs {
        let mut one = Score::default();
        let sr = s.sample_rate as f32;
        let tone_start = (PAD_S * sr) as usize;
        let tone_end = s.truth.iter().rposition(|&f| f > 0.0).unwrap_or(0);
        for f in run(cfg, &s.samples) {
            let c = f.center_sample as usize;
            if c >= s.truth.len() {
                continue;
            }
            // Skip frames whose window straddles a tone edge.
            let near_edge =
                c.abs_diff(tone_start) < (0.15 * sr) as usize || c.abs_diff(tone_end) < (0.1 * sr) as usize;
            if !near_edge {
                one.add(s.truth[c], f.f0_hz);
                total.add(s.truth[c], f.f0_hz);
            }
        }
        if per_signal && (one.gross > 0 || one.false_voiced > 0) {
            println!("      {:<44} {}", s.name, one.line());
        }
    }
    total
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

fn main() {
    // `--total`: one line per setting over all recordings together, instead of one block per file.
    let total_only = std::env::args().any(|a| a == "--total");
    let wavs: Vec<String> = std::env::args().skip(1).filter(|a| a != "--total").collect();
    let sigs = standard_suite(48_000);
    println!("Synthetic suite ({} signals), scored against known truth:", sigs.len());
    for (name, cfg) in configs() {
        let s = score_synthetic(cfg, &sigs, false);
        println!("  {name:<32} {}", s.line());
    }
    println!("\nFailures of the current default (per signal):");
    score_synthetic(MpmConfig::default(), &sigs, true);

    let mut totals: Vec<Score> = configs().iter().map(|_| Score::default()).collect();
    for path in &wavs {
        let (x, sr) = read_wav(path);
        let reference = pyin_track(&x, sr).expect("pyin");
        if !total_only {
            println!(
                "\n{path}: scored against offline pYIN ({} voiced reference frames)",
                reference.iter().filter(|f| f.f0_hz.is_some()).count()
            );
        }
        for (k, (name, cfg)) in configs().into_iter().enumerate() {
            let frames = run(MpmConfig { sample_rate: sr, ..cfg }, &x);
            let mut s = Score::default();
            for r in reference.iter().filter(|r| r.f0_hz.is_some()) {
                // Nearest live frame to each reference frame.
                let idx = frames.partition_point(|f| f.center_sample < r.center_sample);
                let near = [idx.saturating_sub(1), idx.min(frames.len().saturating_sub(1))]
                    .into_iter()
                    .min_by_key(|&i| frames[i].center_sample.abs_diff(r.center_sample));
                if let Some(i) =
                    near.filter(|&i| frames[i].center_sample.abs_diff(r.center_sample) < (sr / 100) as u64)
                {
                    s.add(r.f0_hz.unwrap(), frames[i].f0_hz);
                    totals[k].add(r.f0_hz.unwrap(), frames[i].f0_hz);
                }
            }
            if !total_only {
                println!("  {name:<32} {}", s.line());
            }
        }
    }
    if wavs.len() > 1 {
        println!("\nAll {} recordings together, scored against offline pYIN:", wavs.len());
        for ((name, _), s) in configs().iter().zip(&totals) {
            println!("  {name:<32} {}", s.line());
        }
    }
}
