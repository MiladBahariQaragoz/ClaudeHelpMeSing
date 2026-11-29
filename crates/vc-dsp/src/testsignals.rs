//! Synthetic test signals with known pitch, used by tests and the evaluation example.
//!
//! Every signal has silence before and after the tone so onset and false-voicing behavior can be
//! checked. `truth[i]` is the true pitch at sample `i` (0.0 where there is no tone).

use std::f32::consts::TAU;

/// Harmonic recipe of a synthetic tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Timbre {
    /// Pure sine.
    Sine,
    /// Harmonics with a vowel-like formant envelope ("ah").
    Voice,
    /// Like `Voice` but without the fundamental (laptop mics lose low bass).
    VoiceNoFundamental,
    /// The 2nd harmonic is strongest and odd harmonics are weak (like "oo" through a laptop mic);
    /// this is what made plain MPM jump an octave up on real recordings.
    DominantSecond,
}

/// A generated signal and its true pitch per sample.
#[derive(Clone, Debug)]
pub struct TestSignal {
    pub name: String,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
    pub truth: Vec<f32>,
}

/// Silence before and after each tone, in seconds.
pub const PAD_S: f32 = 0.3;

fn formant_gain(f: f32) -> f32 {
    let r = |c: f32, b: f32| 1.0 / (1.0 + ((f - c) / b).powi(2));
    0.08 + r(700.0, 130.0) + 0.7 * r(1200.0, 150.0) + 0.3 * r(2600.0, 250.0)
}

fn harmonic_amp(timbre: Timbre, k: u32, f: f32) -> f32 {
    match timbre {
        Timbre::Sine => (k == 1) as u32 as f32,
        Timbre::Voice => formant_gain(f) / (k as f32).powf(1.2),
        Timbre::VoiceNoFundamental => {
            if k == 1 {
                0.0
            } else {
                formant_gain(f) / (k as f32).powf(1.2) * if k == 2 { 0.5 } else { 1.0 }
            }
        }
        // Levels relative to H2, roughly matching the S1 spectrum check (odd harmonics −8 to −16 dB).
        Timbre::DominantSecond => match k {
            1 => 0.32, // −10 dB
            2 => 1.0,
            3 => 0.22, // −13 dB
            4 => 0.35,
            5 => 0.08,
            6 => 0.15,
            _ => 0.05 / k as f32,
        },
    }
}

/// Generates a tone of `dur_s` seconds whose pitch follows `f0_at(t)` (t in seconds from tone start),
/// normalized to −12 dBFS peak, with white noise at `snr_db`.
pub fn tone(
    name: &str,
    sample_rate: u32,
    timbre: Timbre,
    dur_s: f32,
    snr_db: f32,
    f0_at: impl Fn(f32) -> f32,
) -> TestSignal {
    let sr = sample_rate as f32;
    let pad = (PAD_S * sr) as usize;
    let len = (dur_s * sr) as usize;
    let mut samples = vec![0.0f32; pad + len + pad];
    let mut truth = vec![0.0f32; samples.len()];
    let mut phase = 0.0f32;
    for i in 0..len {
        let t = i as f32 / sr;
        let f0 = f0_at(t);
        phase = (phase + f0 / sr).fract();
        let env = (t / 0.02).min(1.0).min((dur_s - t) / 0.02).max(0.0);
        let mut x = 0.0;
        let mut k = 1;
        while k as f32 * f0 < 8000.0 && k <= 60 {
            x += harmonic_amp(timbre, k, k as f32 * f0) * (TAU * phase * k as f32).sin();
            k += 1;
        }
        samples[pad + i] = x * env;
        truth[pad + i] = f0;
    }
    let peak = samples.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    let gain = 0.25 / peak;
    let rms = (samples.iter().map(|v| (v * gain).powi(2)).sum::<f32>() / len as f32).sqrt();
    let noise_amp = rms / 10f32.powf(snr_db / 20.0) * 3f32.sqrt();
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    for v in samples.iter_mut() {
        *v = *v * gain + noise_amp * rng.next_f32();
    }
    TestSignal { name: name.into(), sample_rate, samples, truth }
}

/// Noise without any tone: white (room hiss) or low-passed (fan-like), at an RMS level in dBFS.
pub fn noise(name: &str, sample_rate: u32, dur_s: f32, level_dbfs: f32, fan_like: bool) -> TestSignal {
    let n = (dur_s * sample_rate as f32) as usize;
    let mut rng = XorShift(12345);
    let mut acc = 0.0f32;
    let mut samples: Vec<f32> = (0..n)
        .map(|_| {
            let w = rng.next_f32();
            if fan_like {
                acc = 0.98 * acc + 0.2 * w;
                acc
            } else {
                w
            }
        })
        .collect();
    let rms = (samples.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt().max(1e-9);
    let target = 10f32.powf(level_dbfs / 20.0);
    samples.iter_mut().for_each(|v| *v *= target / rms);
    TestSignal { name: name.into(), sample_rate, samples, truth: vec![0.0; n] }
}

/// The standard suite: steady tones across the vocal range, missing fundamentals, dominant 2nd
/// harmonics, noise, vibrato, glides, and pure noise.
pub fn standard_suite(sample_rate: u32) -> Vec<TestSignal> {
    let mut v = Vec::new();
    for f in [70.0f32, 110.0, 220.0, 440.0, 880.0, 1046.5] {
        v.push(tone(&format!("sine {f:.0} Hz"), sample_rate, Timbre::Sine, 2.0, 40.0, move |_| f));
    }
    for f in [82.4f32, 98.0, 146.8, 220.0, 329.6, 523.3, 784.0] {
        v.push(tone(&format!("voice {f:.0} Hz"), sample_rate, Timbre::Voice, 2.0, 30.0, move |_| f));
    }
    for f in [82.4f32, 110.0] {
        let name = format!("voice {f:.0} Hz, no fundamental");
        v.push(tone(&name, sample_rate, Timbre::VoiceNoFundamental, 2.0, 30.0, move |_| f));
    }
    for f in [98.0f32, 140.0, 182.0, 260.0, 392.0] {
        let name = format!("dominant 2nd harmonic {f:.0} Hz");
        v.push(tone(&name, sample_rate, Timbre::DominantSecond, 2.0, 30.0, move |_| f));
    }
    v.push(tone(
        "dominant 2nd harmonic siren 87→182→87 Hz",
        sample_rate,
        Timbre::DominantSecond,
        4.0,
        30.0,
        |t| 87.0 * 2.09f32.powf(1.0 - (1.0 - t / 2.0).abs()),
    ));
    v.push(tone("voice 220 Hz, 15 dB SNR", sample_rate, Timbre::Voice, 2.0, 15.0, |_| 220.0));
    v.push(tone("vibrato 220 Hz ±50 c at 5.5 Hz", sample_rate, Timbre::Voice, 2.5, 30.0, |t| {
        220.0 * 2f32.powf(50.0 * (TAU * 5.5 * t).sin() / 1200.0)
    }));
    v.push(tone("glide 110→440 Hz", sample_rate, Timbre::Voice, 2.5, 30.0, |t| 110.0 * 4f32.powf(t / 2.5)));
    v.push(noise("silence (−70 dBFS hiss)", sample_rate, 2.0, -70.0, false));
    v.push(noise("fan noise (−40 dBFS)", sample_rate, 2.0, -40.0, true));
    v.push(noise("room hiss (−45 dBFS)", sample_rate, 2.0, -45.0, false));
    v
}

/// Small deterministic noise source (no external RNG dependency).
#[derive(Debug)]
struct XorShift(u64);

impl XorShift {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

/// A synthetic vowel: a glottal-like harmonic source (−12 dB per octave, plus +6 dB for lip
/// radiation) at `f0` through a cascade of resonators at `formants` (bandwidths 60, 90 and 150 Hz),
/// `dur_s` long, peak −6 dBFS, with a trace of noise (about 90 dB below).
pub fn vowel(sample_rate: u32, f0: f32, formants: [f32; 3], dur_s: f32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let n = (dur_s * sr) as usize;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let mut v = 0.0;
            let mut k = 1;
            while k as f32 * f0 < sr / 2.0 - 1000.0 {
                v += (TAU * f0 * k as f32 * t).sin() / k as f32;
                k += 1;
            }
            v
        })
        .collect();
    for (f, bw) in formants.iter().zip([60.0f32, 90.0, 150.0]) {
        let r = (-std::f32::consts::PI * bw / sr).exp();
        let (a1, a2) = (2.0 * r * (TAU * f / sr).cos(), -r * r);
        let gain = 1.0 - a1 - a2;
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        for v in x.iter_mut() {
            let y = gain * *v + a1 * y1 + a2 * y2;
            y2 = y1;
            y1 = y;
            *v = y;
        }
    }
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    let mut rng = XorShift(99);
    x.iter().map(|v| v / peak * 0.5 + 2e-5 * rng.next_f32()).collect()
}
