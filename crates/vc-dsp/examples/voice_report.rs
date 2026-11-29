//! Prints the voice measures of WAV files as JSON lines, one per file (or per segment), for
//! comparison with Praat (`tools/praat_compare.py`) and for checking real takes.
//!
//! ```text
//! cargo run --release -p vc-dsp --example voice_report -- a.wav b.wav
//! cargo run --release -p vc-dsp --example voice_report -- --from 1.2 --to 3.4 a.wav
//! cargo run --release -p vc-dsp --example voice_report -- --voiced a.wav   # one line per voiced stretch
//! ```

use vc_dsp::notes::points_from_frames;
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::voice::{cpps, formant_track, vocal_tract_length_cm};

/// Shortest voiced stretch reported with `--voiced`, seconds.
const MIN_STRETCH_S: f64 = 0.4;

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

/// Voiced stretches of at least `MIN_STRETCH_S` (gaps under 50 ms bridged), in seconds.
fn voiced_stretches(x: &[f32], sr: u32) -> Vec<(f64, f64)> {
    let mut mpm = Mpm::new(MpmConfig { sample_rate: sr, hop: sr as usize / 100, ..MpmConfig::default() });
    let mut frames = Vec::new();
    mpm.push(x, &mut frames);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for f in frames.iter().filter(|f| f.f0_hz.is_some()) {
        let t = f.center_sample as f64 / f64::from(sr);
        match out.last_mut() {
            Some(last) if t - last.1 <= 0.05 => last.1 = t,
            _ => out.push((t, t)),
        }
    }
    out.retain(|(a, b)| b - a >= MIN_STRETCH_S);
    out
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

fn json(v: Option<f32>) -> String {
    v.map_or("null".into(), |v| format!("{v:.2}"))
}

fn report(path: &str, x: &[f32], sr: u32, from: f64, to: f64) {
    let s = |t: f64| ((t * f64::from(sr)) as usize).min(x.len());
    let seg = &x[s(from)..s(to)];
    let c = cpps(seg, sr, 60.0, 330.0);
    let mut mpm = Mpm::new(MpmConfig { sample_rate: sr, hop: sr as usize / 100, ..MpmConfig::default() });
    let mut frames = Vec::new();
    mpm.push(seg, &mut frames);
    let f = formant_track(seg, sr, &points_from_frames(&frames, sr));
    let fk = |k: usize| median(f.iter().filter_map(|x| [x.f1, x.f2, x.f3][k]).collect());
    let vtl = median(f.iter().filter_map(|x| x.all()).map(vocal_tract_length_cm).collect());
    println!(
        "{{\"file\": {path:?}, \"from\": {from:.3}, \"to\": {to:.3}, \"cpps\": {}, \"f1\": {}, \"f2\": {}, \"f3\": {}, \"vtl_cm\": {}}}",
        json(c),
        json(fk(0)),
        json(fk(1)),
        json(fk(2)),
        json(vtl)
    );
}

fn main() {
    let mut voiced = false;
    let mut from = None;
    let mut to = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--from" => from = args.next().and_then(|v| v.parse::<f64>().ok()),
            "--to" => to = args.next().and_then(|v| v.parse::<f64>().ok()),
            "--voiced" => voiced = true,
            path => {
                let (x, sr) = read_wav(path);
                if voiced {
                    for (a, b) in voiced_stretches(&x, sr) {
                        report(path, &x, sr, a, b);
                    }
                } else {
                    report(path, &x, sr, from.unwrap_or(0.0), to.unwrap_or(x.len() as f64 / f64::from(sr)));
                }
            }
        }
    }
}
