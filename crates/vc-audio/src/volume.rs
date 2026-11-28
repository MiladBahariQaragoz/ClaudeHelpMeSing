//! Microphone volume through PipeWire's PulseAudio interface (`pactl`).
//!
//! Lesson from spike S1: with a fixed system mic volume, loud singing either clipped (100%) or soft
//! singing drowned in noise (27%). The app therefore sets the source volume itself, once, from a
//! loud test take, and then leaves it alone for the session (no automatic gain control, so levels
//! stay comparable across takes).
//!
//! `pactl` volumes are on a cubic scale: gain in dB = 60 · log10(fraction), so 50% is −18 dB.

use crate::error::AudioError;
use std::process::Command;

/// Lowest volume the app will set. Below this a loud voice no longer clears the noise.
pub const MIN_VOLUME: f32 = 0.10;
/// Highest volume the app will set. Above 100% PipeWire boosts in software, which clips silently.
pub const MAX_VOLUME: f32 = 1.0;

/// Where the loudest peaks of loud singing should land, and the window accepted around it.
pub const TARGET_PEAK_DBFS: f32 = -6.0;
pub const PEAK_WINDOW_DB: f32 = 3.0;
/// More clipped samples than this (0.05%) count as clipping.
pub const MAX_CLIPPED_FRACTION: f32 = 0.0005;
/// How far to back off after clipping, since the true peak is unknown.
const CLIP_BACKOFF_DB: f32 = 12.0;

/// Current volume of the source `node`, as a fraction (0.5 = 50%). Uses the first channel.
pub fn source_volume(node: &str) -> Result<f32, AudioError> {
    let out = pactl(&["get-source-volume", node])?;
    parse_volume(&out).ok_or_else(|| AudioError::Volume(format!("could not read the volume from {out:?}")))
}

/// Sets every channel of the source `node` to `fraction` and unmutes it.
pub fn set_source_volume(node: &str, fraction: f32) -> Result<(), AudioError> {
    let raw = (fraction.clamp(0.0, MAX_VOLUME) * 65536.0).round() as u32;
    pactl(&["set-source-volume", node, &raw.to_string()])?;
    pactl(&["set-source-mute", node, "0"])?;
    Ok(())
}

/// Runs `pactl` (PipeWire's PulseAudio interface) with a fixed locale and returns its output.
pub(crate) fn pactl(args: &[&str]) -> Result<String, AudioError> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| AudioError::Volume(format!("could not run pactl: {e}")))?;
    if !out.status.success() {
        return Err(AudioError::Volume(format!(
            "pactl {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Reads the first `NN%` in `pactl get-source-volume` output.
fn parse_volume(text: &str) -> Option<f32> {
    let pct = text.split_whitespace().find_map(|w| w.strip_suffix('%'))?;
    pct.parse::<f32>().ok().map(|p| p / 100.0)
}

/// Volume change for a level change of `db` decibels on the cubic `pactl` scale.
pub fn scale_volume(fraction: f32, db: f32) -> f32 {
    fraction * 10f32.powf(db / 60.0)
}

/// What to do after one loud test take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GainStep {
    /// Peaks are in the target window: keep this volume.
    Keep,
    /// Change the volume to this fraction and test again.
    Set(f32),
    /// Already at the highest volume and still quiet: the best available. Move closer to the mic.
    TooQuiet,
    /// Already at the lowest volume and still too loud: move away from the mic.
    TooLoud,
}

/// Chooses the next volume from a loud take recorded at `current`, with its loudest peak and the
/// fraction of clipped samples.
pub fn next_volume(current: f32, peak_dbfs: f32, clipped_fraction: f32) -> GainStep {
    let wanted = if clipped_fraction > MAX_CLIPPED_FRACTION {
        scale_volume(current, -CLIP_BACKOFF_DB)
    } else if (peak_dbfs - TARGET_PEAK_DBFS).abs() <= PEAK_WINDOW_DB {
        return GainStep::Keep;
    } else {
        scale_volume(current, TARGET_PEAK_DBFS - peak_dbfs)
    };
    let next = wanted.clamp(MIN_VOLUME, MAX_VOLUME);
    if (next - current).abs() < 0.005 {
        return if wanted > current { GainStep::TooQuiet } else { GainStep::TooLoud };
    }
    GainStep::Set(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl_output() {
        let out = "Volume: front-left: 32768 /  50% / -18.06 dB,   front-right: 32768 /  50% / -18.06 dB\n        balance 0.00\n";
        assert_eq!(parse_volume(out), Some(0.5));
        assert_eq!(parse_volume("Volume: mono: 65536 / 100% / 0.00 dB"), Some(1.0));
        assert_eq!(parse_volume("garbage"), None);
    }

    #[test]
    fn cubic_scale_matches_pactl() {
        // pactl reports 50% as −18.06 dB.
        assert!((scale_volume(1.0, -18.06) - 0.5).abs() < 0.001);
        assert!((scale_volume(0.5, 18.06) - 1.0).abs() < 0.001);
    }

    #[test]
    fn keeps_peaks_in_the_window() {
        assert_eq!(next_volume(0.5, -6.0, 0.0), GainStep::Keep);
        assert_eq!(next_volume(0.5, -8.5, 0.0), GainStep::Keep);
        assert_eq!(next_volume(0.5, -3.5, 0.0), GainStep::Keep);
    }

    #[test]
    fn quiet_take_raises_the_volume_by_the_missing_decibels() {
        let GainStep::Set(v) = next_volume(0.3, -18.0, 0.0) else { panic!() };
        assert!((v - scale_volume(0.3, 12.0)).abs() < 1e-4);
        assert!(v > 0.3);
    }

    #[test]
    fn clipping_backs_off_hard_even_if_the_peak_looks_fine() {
        // Spike S1: 50% clipped 1–7% of samples.
        let GainStep::Set(v) = next_volume(0.5, -0.1, 0.03) else { panic!() };
        assert!((v - scale_volume(0.5, -12.0)).abs() < 1e-4);
        assert!(matches!(next_volume(0.5, -6.0, 0.01), GainStep::Set(_)));
    }

    #[test]
    fn limits_are_reported() {
        assert_eq!(next_volume(MAX_VOLUME, -20.0, 0.0), GainStep::TooQuiet);
        assert_eq!(next_volume(MIN_VOLUME, 0.0, 0.05), GainStep::TooLoud);
        assert_eq!(next_volume(0.9, -30.0, 0.0), GainStep::Set(MAX_VOLUME));
    }
}
