//! Timing helpers: finding a played click in the mic signal, to measure the real speaker delay.
//!
//! Spike S1 found the backend's playback and capture timestamps trustworthy on laptop speakers
//! (4.4 ms acoustic delay, stable), so this is a check rather than something every session needs.

use crate::filter::Biquad;

/// Center of the click band; matches `vc_synth::click` (3 kHz), where laptop speakers are loud.
const BAND_HZ: f32 = 3000.0;
const BAND_Q: f32 = 1.2;
/// The click's peak must stand this far above the median background (band-passed magnitude).
const MIN_PROMINENCE: f32 = 12.0;
/// Onset = first sample reaching this fraction of the click's peak.
const ONSET_FRACTION: f32 = 0.25;
/// 5–20 ms after its peak a click must have died down below this fraction; a tone has not.
const MAX_TAIL_FRACTION: f32 = 0.5;

/// Index of the onset of the strongest click in `x`, or `None` if no clear click is present.
///
/// The index has a small fixed bias (the click's own rise time). Run the same function on the clean
/// click (padded with silence) and subtract its result to cancel it.
pub fn click_onset(x: &[f32], sample_rate: u32) -> Option<usize> {
    let n = x.len();
    if n == 0 {
        return None;
    }
    let sr = sample_rate as f32;
    let ms = |t: f32| (t * sr / 1000.0) as usize;
    let mut bp = Biquad::band_pass(sample_rate, BAND_HZ, BAND_Q);
    let mag: Vec<f32> = x.iter().map(|&v| bp.tick(v).abs()).collect();
    // Envelope: running maximum over half a cycle, which fills the gaps at zero crossings. It rises
    // exactly when the magnitude does, so onsets are not delayed.
    let half_cycle = (sr / BAND_HZ / 2.0).ceil() as usize;
    let env: Vec<f32> =
        (0..n).map(|i| mag[i.saturating_sub(half_cycle)..=i].iter().fold(0.0f32, |m, &v| m.max(v))).collect();
    // The filter rings for a moment when the window starts in the middle of a sound; ignore that.
    let settle = ms(2.0).min(n - 1);
    let (peak_i, peak) = env[settle..]
        .iter()
        .copied()
        .enumerate()
        .fold((settle, 0.0f32), |m, (i, v)| if v > m.1 { (i + settle, v) } else { m });
    let mut sorted = mag;
    let mid = (n - 1) / 2;
    let (_, &mut background, _) = sorted.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    if peak <= 0.0 || peak < MIN_PROMINENCE * background {
        return None;
    }
    let tail = &env[(peak_i + ms(5.0)).min(n)..(peak_i + ms(20.0)).min(n)];
    if tail.iter().any(|&v| v > MAX_TAIL_FRACTION * peak) {
        return None;
    }
    let threshold = (ONSET_FRACTION * peak).max(3.0 * background);
    let mut onset = peak_i;
    while onset > settle && env[onset - 1] >= threshold {
        onset -= 1;
    }
    Some(onset)
}

/// The fixed bias of [`click_onset`] for a given clean click: subtract it from onsets found in a
/// recording to get the sample where the click really started.
pub fn click_bias(click: &[f32], sample_rate: u32) -> Option<usize> {
    let lead = sample_rate as usize / 100;
    let mut padded = vec![0.0; lead];
    padded.extend_from_slice(click);
    padded.resize(padded.len() + sample_rate as usize / 10, 0.0);
    click_onset(&padded, sample_rate)?.checked_sub(lead)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsignals::{Timbre, noise, tone};
    use std::f32::consts::TAU;

    const SR: u32 = 48_000;

    /// Same shape as `vc_synth::click`, kept here so vc-dsp stays free of other crates.
    fn click() -> Vec<f32> {
        (0..96)
            .map(|i| {
                let w = 0.5 - 0.5 * (TAU * i as f32 / 95.0).cos();
                0.7 * w * (TAU * 3000.0 * i as f32 / SR as f32).sin()
            })
            .collect()
    }

    fn clean_bias() -> usize {
        let b = click_bias(&click(), SR).unwrap();
        assert!(b < 30, "bias {b} should be a fraction of a millisecond");
        b
    }

    fn with_click_at(mut bg: Vec<f32>, at: usize, gain: f32) -> Vec<f32> {
        for (i, c) in click().iter().enumerate() {
            bg[at + i] += c * gain;
        }
        bg
    }

    #[test]
    fn finds_a_quiet_click_in_room_noise_to_a_fraction_of_a_millisecond() {
        let bias = clean_bias();
        for at in [1_000, 7_777, 15_000] {
            let bg = noise("room", SR, 0.4, -45.0, false).samples;
            let x = with_click_at(bg, at, 0.05);
            let found = click_onset(&x, SR).unwrap() as i64 - bias as i64;
            assert!((found - at as i64).abs() <= 12, "click at {at}, found {found}"); // 0.25 ms
        }
    }

    #[test]
    fn a_click_over_a_sung_tone_is_still_found() {
        let bg = tone("ah", SR, Timbre::Voice, 0.4, 40.0, |_| 220.0).samples; // peaks at −12 dBFS
        let bias = clean_bias();
        let x = with_click_at(bg, 9_000, 0.3);
        let found = click_onset(&x, SR).unwrap() as i64 - bias as i64;
        assert!((found - 9_000).abs() <= 12, "found {found}");
    }

    #[test]
    fn no_click_means_none() {
        assert_eq!(click_onset(&noise("room", SR, 0.4, -45.0, false).samples, SR), None);
        assert_eq!(click_onset(&tone("ah", SR, Timbre::Voice, 0.4, 40.0, |_| 220.0).samples, SR), None);
        assert_eq!(click_onset(&[], SR), None);
        // A window cut from the middle of a sound starts with a filter transient, not a click.
        let mid_tone = tone("ah", SR, Timbre::Voice, 0.4, 40.0, |_| 220.0).samples;
        assert_eq!(click_onset(&mid_tone[20_000..30_000], SR), None);
    }
}
