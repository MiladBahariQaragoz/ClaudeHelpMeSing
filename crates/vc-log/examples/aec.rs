//! Checks the echo canceller on the user's own recorded takes (P4-09), read only: each take is
//! mixed with a drone played through a simulated laptop speaker and room (20 ms, a 150 ms tail,
//! mild distortion), the drone starting 2 s before the voice; then the canceller runs and the take's
//! pitch track is compared with the clean take's. Prints one line per take and a summary.
//! `cargo run --release -p vc-log --example aec [max takes]`.

use realfft::RealFftPlanner;
use std::f32::consts::TAU;
use vc_dsp::aec::{AecConfig, EchoCanceller};
use vc_dsp::track::track;

const SR: u32 = 48_000;

fn drone(len: usize, root: f32) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let t = i as f32 / SR as f32;
            [root, root + 7.0]
                .iter()
                .map(|m| {
                    let f0 = 440.0 * 2f32.powf((m - 69.0) / 12.0);
                    (1..=6).map(|k| (TAU * f0 * k as f32 * t).sin() / k as f32).sum::<f32>()
                })
                .sum::<f32>()
                * 0.06
                * (t / 0.05).min(1.0)
        })
        .collect()
}

fn room() -> Vec<f32> {
    let d = (0.02 * SR as f32) as usize;
    let mut h = vec![0.0f32; d + (0.15 * SR as f32) as usize];
    h[d] = 0.6;
    let mut seed = 11u64;
    for (i, v) in h.iter_mut().enumerate().skip(d + 24) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let r = (seed >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
        *v = 0.03 * r * (-6.9 * (i - d) as f32 / SR as f32 / 0.15).exp();
    }
    h
}

fn convolve(x: &[f32], h: &[f32]) -> Vec<f32> {
    let size = (x.len() + h.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let mut a = vec![0.0f32; size];
    a[..x.len()].copy_from_slice(x);
    let mut b = vec![0.0f32; size];
    b[..h.len()].copy_from_slice(h);
    let (mut fa, mut fb) = (fwd.make_output_vec(), fwd.make_output_vec());
    fwd.process(&mut a, &mut fa).unwrap();
    fwd.process(&mut b, &mut fb).unwrap();
    for (p, q) in fa.iter_mut().zip(&fb) {
        *p *= q / size as f32;
    }
    inv.process(&mut fa, &mut a).unwrap();
    a.truncate(x.len());
    a
}

fn power(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32
}

fn main() {
    let max: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(40);
    let root = vc_log::paths::data_dir().expect("a data folder");
    let mut folders: Vec<_> =
        std::fs::read_dir(root.join("sessions")).unwrap().flatten().map(|e| e.path()).collect();
    folders.sort();
    let h = room();
    let (mut drops, mut shares) = (Vec::new(), Vec::new());
    'outer: for dir in folders {
        let Ok(text) = std::fs::read(dir.join("session.json")) else { continue };
        let Ok(s) = serde_json::from_slice::<vc_log::Session>(&text) else { continue };
        for t in &s.takes {
            let Some(flac) = &t.audio_flac else { continue };
            if t.summary.phonation_s < 1.0 {
                continue;
            }
            let Ok((voice, sr)) = vc_log::voice::read_flac(&dir.join(flac)) else { continue };
            let voice = if sr == SR { voice } else { vc_dsp::voice::resample(&voice, sr, SR) };
            // Two seconds of drone alone, then the take over it.
            let lead = 2 * SR as usize;
            let mut near = vec![0.0f32; lead];
            near.extend(&voice);
            let root_midi =
                t.summary.target_hz.map_or(45.0, |hz| (69.0 + 12.0 * (hz / 440.0).log2()) as f32 - 12.0);
            let far = drone(near.len(), root_midi.round());
            let speaker: Vec<f32> = far.iter().map(|v| (1.5 * v).tanh() / 1.5).collect();
            let echo = convolve(&speaker, &h);
            let mic: Vec<f32> = echo.iter().zip(&near).map(|(e, v)| e + v).collect();
            let mut aec = EchoCanceller::new(AecConfig::default());
            let mut out = Vec::new();
            for (m, f) in mic.chunks(480).zip(far.chunks(480)) {
                aec.process(m, f, &mut out);
            }
            out.drain(..aec.latency().min(out.len()));
            let span = SR as usize..lead.min(out.len());
            let drop = 10.0 * (power(&mic[span.clone()]) / power(&out[span])).log10();
            let clean = track(&near[..out.len()], SR);
            let got = track(&out, SR);
            let from = clean.iter().position(|f| f.t >= 2.0).unwrap_or(0);
            let same = clean[from..]
                .iter()
                .zip(&got[from..])
                .filter(|(a, b)| match (a.midi, b.midi) {
                    (Some(a), Some(b)) => (a - b).abs() < 0.5,
                    (None, None) => true,
                    _ => false,
                })
                .count();
            let share = same as f32 / (clean.len() - from).max(1) as f32;
            let snr = 10.0 * (power(&near[lead..]) / power(&echo[lead..])).log10();
            println!(
                "{} take {:>3} {:>16}: voice {snr:+.1} dB over the echo, echo drop {drop:.1} dB, pitch frames matching {:.1}%",
                dir.file_name().unwrap().to_string_lossy(),
                t.index,
                t.drill_id,
                share * 100.0
            );
            drops.push(drop);
            shares.push(share);
            if drops.len() >= max {
                break 'outer;
            }
        }
    }
    let median = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
    };
    let low = |v: &[f32]| v.iter().copied().fold(f32::INFINITY, f32::min);
    println!(
        "{} takes: echo drop median {:.1} dB (lowest {:.1}); pitch frames matching median {:.1}% (lowest {:.1}%)",
        drops.len(),
        median(drops.clone()),
        low(&drops),
        median(shares.clone()) * 100.0,
        low(&shares) * 100.0
    );
}
