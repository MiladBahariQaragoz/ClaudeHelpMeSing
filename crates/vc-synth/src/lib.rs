//! Reference tones, clicks and drones for Vocal Coach drills.
//!
//! Sounds are rendered ahead of time into mono `f32` buffers at the output sample rate; the audio
//! callback only mixes them.
//!
//! Reference tones are piano-like (quick attack, upper partials fading faster than the fundamental)
//! but strictly harmonic: real pianos have stretched partials that sound slightly sharp, which a
//! pitch reference must not do.

use std::f32::consts::TAU;

/// Which speaker the tone is voiced for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// Small laptop speakers: almost nothing below ~200 Hz comes out, and pushing those partials
    /// only adds distortion. Low partials are reduced and the middle harmonics carry the pitch (the
    /// ear hears the missing fundamental from them).
    Laptop,
    /// Headphones or proper speakers: full spectrum.
    FullRange,
}

impl Speaker {
    /// Partials below this are reduced (second-order roll-off).
    fn low_cut_hz(self) -> f32 {
        match self {
            Speaker::Laptop => 220.0,
            Speaker::FullRange => 0.0,
        }
    }
}

/// Attack time: short enough to sound like a struck note, long enough not to click.
const ATTACK_S: f32 = 0.006;
/// Fade at the end of every tone, so it never stops abruptly.
const RELEASE_S: f32 = 0.08;
/// Highest partial frequency rendered.
const MAX_PARTIAL_HZ: f32 = 10_000.0;
/// Decay time constant of the fundamental, seconds; higher partials decay faster.
const DECAY_S: f32 = 2.5;
/// Loudness of the first 300 ms of every tone (RMS, dBFS), so all notes sound about equally loud.
const TARGET_RMS_DBFS: f32 = -18.0;
/// Peak limit after loudness matching.
const MAX_PEAK: f32 = 0.7;

/// A piano-like reference tone of `dur_s` seconds at `hz`.
pub fn reference_tone(hz: f32, dur_s: f32, sample_rate: u32, speaker: Speaker) -> Vec<f32> {
    let sr = sample_rate as f32;
    let len = (dur_s * sr).round() as usize;
    let mut out = vec![0.0f32; len];
    add_piano(&mut out, hz, sr, speaker);
    apply_envelope(&mut out, sr);
    normalize(&mut out, sr);
    out
}

/// A chord: piano-like tones at every frequency in `hz`, struck together, `dur_s` long. Each note
/// has the same weight, and the sum is scaled like a single reference tone, so a chord is as loud
/// as one note and never clips.
pub fn chord(hz: &[f32], dur_s: f32, sample_rate: u32, speaker: Speaker) -> Vec<f32> {
    let sr = sample_rate as f32;
    let len = (dur_s * sr).round() as usize;
    let mut out = vec![0.0f32; len];
    for &f in hz {
        add_piano(&mut out, f, sr, speaker);
    }
    apply_envelope(&mut out, sr);
    normalize(&mut out, sr);
    out
}

/// Chords one after another, each `chord_s` long (a cadence that sets the key before a scale
/// degree question).
pub fn chord_sequence(chords: &[Vec<f32>], chord_s: f32, sample_rate: u32, speaker: Speaker) -> Vec<f32> {
    chords.iter().flat_map(|c| chord(c, chord_s, sample_rate, speaker)).collect()
}

/// Attack and release of a drone: slow enough that it fades in and out instead of striking.
const DRONE_FADE_S: f32 = 0.4;
/// Drone loudness (RMS, dBFS): below the reference tones, so it sits under the voice.
const DRONE_RMS_DBFS: f32 = -24.0;

/// A drone: a steady tone at `hz` for `dur_s`, without the piano decay, with a few harmonics
/// (so it is heard on small speakers and is easy to tune against) and slow fades at both ends.
pub fn drone(hz: f32, dur_s: f32, sample_rate: u32, speaker: Speaker) -> Vec<f32> {
    let sr = sample_rate as f32;
    let len = (dur_s * sr).round() as usize;
    let mut out = vec![0.0f32; len];
    let cut = speaker.low_cut_hz();
    let mut k = 1u32;
    while k as f32 * hz <= MAX_PARTIAL_HZ.min(sr * 0.45) && k <= 8 {
        let f = k as f32 * hz;
        let mut amp = 1.0 / (k as f32).powf(1.5);
        if cut > 0.0 {
            let r = (f / cut).powi(2);
            amp *= r / (1.0 + r);
        }
        let phase = (k * k) as f32 * 0.37;
        let step = TAU * f / sr;
        for (i, v) in out.iter_mut().enumerate() {
            *v += amp * (phase + step * i as f32).sin();
        }
        k += 1;
    }
    let fade = ((DRONE_FADE_S * sr) as usize).min(len / 2).max(1);
    let rise = |i: usize| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / fade as f32).cos();
    for (i, v) in out.iter_mut().take(fade).enumerate() {
        *v *= rise(i);
    }
    for (i, v) in out.iter_mut().rev().take(fade).enumerate() {
        *v *= rise(i);
    }
    let rms = (out.iter().map(|v| v * v).sum::<f32>() / len.max(1) as f32).sqrt();
    if rms > 0.0 {
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let gain = (10f32.powf(DRONE_RMS_DBFS / 20.0) / rms).min(MAX_PEAK / peak.max(1e-9));
        out.iter_mut().for_each(|v| *v *= gain);
    }
    out
}

/// Adds the partials of a piano-like tone at `hz` to `out` (no envelope or level matching).
fn add_piano(out: &mut [f32], hz: f32, sr: f32, speaker: Speaker) {
    let nyquist_limit = MAX_PARTIAL_HZ.min(sr * 0.45);
    let cut = speaker.low_cut_hz();
    let mut k = 1u32;
    while k as f32 * hz <= nyquist_limit && k <= 40 {
        let f = k as f32 * hz;
        // Bright but falling spectrum, with a gentle hump around partials 2–4 like a piano string.
        let mut amp = 1.0 / (k as f32).powf(1.1) * (1.0 + 0.6 * (-((k as f32 - 3.0).powi(2)) / 4.0).exp());
        if cut > 0.0 {
            let r = (f / cut).powi(2);
            amp *= r / (1.0 + r);
        }
        let tau = DECAY_S / (1.0 + 0.35 * (k - 1) as f32);
        // Fixed, spread-out phases keep the peak level low.
        let phase = (k * k) as f32 * 0.37;
        let step = TAU * f / sr;
        for (i, v) in out.iter_mut().enumerate() {
            let t = i as f32 / sr;
            *v += amp * (-t / tau).exp() * (phase + step * i as f32).sin();
        }
        k += 1;
    }
}

/// The pitch (Hz) of a siren `x` of the way through (0–1): a smooth, symmetric rise from `low_hz`
/// to `top_hz` and back, slowing at the bottom and the top (raised cosine, equal steps in pitch).
pub fn siren_hz(low_hz: f32, top_hz: f32, x: f32) -> f32 {
    let up = 0.5 - 0.5 * (TAU * x.clamp(0.0, 1.0)).cos();
    low_hz * (top_hz / low_hz).powf(up)
}

/// A sustained siren tone: glides from `low_hz` up to `top_hz` and back down over `dur_s` (see
/// [`siren_hz`]). Same harmonic voicing as [`reference_tone`], but without the piano decay, so
/// the whole glide is heard.
pub fn siren_tone(low_hz: f32, top_hz: f32, dur_s: f32, sample_rate: u32, speaker: Speaker) -> Vec<f32> {
    let sr = sample_rate as f32;
    let len = (dur_s * sr).round() as usize;
    let mut out = vec![0.0f32; len];
    let nyquist_limit = MAX_PARTIAL_HZ.min(sr * 0.45);
    let cut = speaker.low_cut_hz();
    let f0: Vec<f32> = (0..len).map(|i| siren_hz(low_hz, top_hz, i as f32 / len.max(1) as f32)).collect();
    let mut k = 1u32;
    while k as f32 * top_hz.max(low_hz) <= nyquist_limit && k <= 40 {
        let base = 1.0 / (k as f32).powf(1.1) * (1.0 + 0.6 * (-((k as f32 - 3.0).powi(2)) / 4.0).exp());
        let mut phase = (k * k) as f32 * 0.37;
        for (v, &f) in out.iter_mut().zip(&f0) {
            let fk = k as f32 * f;
            let mut amp = base;
            if cut > 0.0 {
                let r = (fk / cut).powi(2);
                amp *= r / (1.0 + r);
            }
            *v += amp * phase.sin();
            phase = (phase + TAU * fk / sr) % TAU;
        }
        k += 1;
    }
    apply_envelope(&mut out, sr);
    normalize(&mut out, sr);
    out
}

/// A short click for timing measurements: a 2 ms Hann-windowed burst at 3 kHz, where laptop
/// speakers are loud and the onset is sharp.
pub fn click(sample_rate: u32) -> Vec<f32> {
    click_of(sample_rate, 0.002)
}

/// A longer (8 ms) click for Bluetooth speakers, whose codecs and processing soften very short
/// sounds. The onset is as sharp; it only lasts longer.
pub fn long_click(sample_rate: u32) -> Vec<f32> {
    click_of(sample_rate, 0.008)
}

fn click_of(sample_rate: u32, dur_s: f32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let len = (dur_s * sr).round() as usize;
    (0..len)
        .map(|i| {
            let w = 0.5 - 0.5 * (TAU * i as f32 / (len - 1) as f32).cos();
            0.7 * w * (TAU * 3000.0 * i as f32 / sr).sin()
        })
        .collect()
}

/// Raised-cosine attack and release; the first and last samples are exactly zero.
fn apply_envelope(x: &mut [f32], sr: f32) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let attack = ((ATTACK_S * sr) as usize).min(n / 2).max(1);
    let release = ((RELEASE_S * sr) as usize).min(n / 2).max(1);
    let rise = |i: usize, len: usize| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / len as f32).cos();
    for (i, v) in x.iter_mut().take(attack).enumerate() {
        *v *= rise(i, attack);
    }
    // Counted from the end: i = 0 is the last sample.
    for (i, v) in x.iter_mut().rev().take(release).enumerate() {
        *v *= rise(i, release);
    }
}

fn normalize(x: &mut [f32], sr: f32) {
    let head = &x[..x.len().min((0.3 * sr) as usize)];
    if head.is_empty() {
        return;
    }
    let rms = (head.iter().map(|v| v * v).sum::<f32>() / head.len() as f32).sqrt();
    if rms <= 0.0 {
        return;
    }
    let mut gain = 10f32.powf(TARGET_RMS_DBFS / 20.0) / rms;
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    gain = gain.min(MAX_PEAK / peak.max(1e-9));
    x.iter_mut().for_each(|v| *v *= gain);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn tones_start_and_end_silent_without_clicks() {
        for hz in [110.0, 261.63, 1046.5] {
            let x = reference_tone(hz, 1.0, SR, Speaker::Laptop);
            assert_eq!(x.len(), 48_000);
            assert_eq!(x[0], 0.0);
            assert!(x[x.len() - 1].abs() < 1e-6);
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            // The first and last millisecond stay far below the body of the tone.
            assert!(x[..48].iter().all(|v| v.abs() < 0.2 * peak), "attack at {hz} Hz");
            assert!(x[x.len() - 48..].iter().all(|v| v.abs() < 0.02 * peak), "release at {hz} Hz");
        }
    }

    #[test]
    fn tones_are_equally_loud_and_never_clip() {
        let levels: Vec<f32> = [110.0, 220.0, 440.0, 880.0, 1046.5]
            .iter()
            .map(|&hz| {
                let x = reference_tone(hz, 1.0, SR, Speaker::Laptop);
                assert!(x.iter().all(|v| v.abs() <= MAX_PEAK + 1e-6));
                20.0 * rms(&x[..14_400]).log10()
            })
            .collect();
        for l in &levels {
            assert!((l - TARGET_RMS_DBFS).abs() < 3.0, "levels {levels:?}");
        }
    }

    #[test]
    fn laptop_voicing_reduces_the_low_fundamental() {
        let band = |x: &[f32], f: f32| {
            // Correlation with a sine at f: amplitude of that partial over the first 100 ms.
            let n = 4_800;
            let (mut s, mut c) = (0.0f32, 0.0f32);
            for (i, v) in x[..n].iter().enumerate() {
                let p = TAU * f * i as f32 / SR as f32;
                s += v * p.sin();
                c += v * p.cos();
            }
            (s * s + c * c).sqrt() / n as f32
        };
        let laptop = reference_tone(110.0, 0.5, SR, Speaker::Laptop);
        let full = reference_tone(110.0, 0.5, SR, Speaker::FullRange);
        let ratio = |x: &[f32]| band(x, 110.0) / band(x, 330.0);
        assert!(ratio(&laptop) < 0.5 * ratio(&full), "{} vs {}", ratio(&laptop), ratio(&full));
    }

    /// Frequency of the strongest component within ±`search_cents` of `hz`, by a Hann-windowed
    /// single-frequency transform on a fine grid (0.05 cent).
    fn peak_near(x: &[f32], hz: f32, search_cents: f32) -> f32 {
        let n = x.len();
        let amp = |f: f32| {
            let (mut s, mut c) = (0.0f64, 0.0f64);
            for (i, v) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (TAU * i as f32 / (n - 1) as f32).cos();
                let p = f64::from(TAU * f / SR as f32) * i as f64;
                s += f64::from(v * w) * p.sin();
                c += f64::from(v * w) * p.cos();
            }
            s * s + c * c
        };
        let steps = (2.0 * search_cents / 0.05) as i32;
        (0..=steps)
            .map(|i| hz * 2f32.powf((-search_cents + i as f32 * 0.05) / 1200.0))
            .max_by(|a, b| amp(*a).total_cmp(&amp(*b)))
            .unwrap()
    }

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn chord_notes_are_where_they_should_be_and_never_clip() {
        // C major and a diminished chord near the user's range (full range voicing, 1 s).
        for hz in [[130.81f32, 164.81, 196.0], [123.47, 146.83, 174.61]] {
            let x = chord(&hz, 1.0, SR, Speaker::FullRange);
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(20.0 * peak.log10() <= -1.0, "peak {peak}");
            for &f in &hz {
                let got = peak_near(&x[4_800..43_200], f, 5.0);
                assert!(cents(got, f).abs() < 1.0, "{f} Hz came out at {got} Hz");
            }
        }
        let seq = chord_sequence(
            &[vec![130.81, 164.81, 196.0], vec![130.81, 174.61, 220.0]],
            0.6,
            SR,
            Speaker::Laptop,
        );
        assert_eq!(seq.len(), 2 * 28_800);
    }

    #[test]
    fn drone_is_steady_on_pitch_and_fades_in_and_out() {
        let x = drone(110.0, 3.0, SR, Speaker::FullRange);
        assert_eq!(x.len(), 144_000);
        assert_eq!(x[0], 0.0);
        let got = peak_near(&x[24_000..120_000], 110.0, 5.0);
        assert!(cents(got, 110.0).abs() < 1.0, "{got}");
        let level = |a: usize| 20.0 * rms(&x[a..a + 4_800]).log10();
        // Steady in the middle (within 0.5 dB), and the fades are slow (the first 50 ms is quiet).
        assert!((level(48_000) - level(96_000)).abs() < 0.5);
        assert!(level(0) < level(48_000) - 12.0);
        assert!((level(48_000) - DRONE_RMS_DBFS).abs() < 1.5, "{}", level(48_000));
    }

    #[test]
    fn click_is_short_and_bounded() {
        let c = click(SR);
        assert_eq!(c.len(), 96);
        assert_eq!(c[0], 0.0);
        assert!(c.iter().all(|v| v.abs() <= 0.7));
    }
}
