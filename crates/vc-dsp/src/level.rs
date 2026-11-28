//! Loudness helpers. Levels are in dBFS (0 dBFS = full scale); the mic is not calibrated, so these
//! are relative levels only.

/// Level used for digital silence so logs never contain −∞.
pub const SILENCE_DBFS: f32 = -150.0;

/// RMS level of `x` in dBFS.
pub fn rms_dbfs(x: &[f32]) -> f32 {
    if x.is_empty() {
        return SILENCE_DBFS;
    }
    let mean_sq = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
    if mean_sq <= 0.0 { SILENCE_DBFS } else { (10.0 * mean_sq.log10()).max(SILENCE_DBFS) }
}

/// Peak absolute sample level of `x` in dBFS.
pub fn peak_dbfs(x: &[f32]) -> f32 {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak <= 0.0 { SILENCE_DBFS } else { (20.0 * peak.log10()).max(SILENCE_DBFS) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_levels() {
        assert_eq!(rms_dbfs(&[]), SILENCE_DBFS);
        assert_eq!(rms_dbfs(&[0.0; 10]), SILENCE_DBFS);
        assert!((rms_dbfs(&[1.0, -1.0]) - 0.0).abs() < 1e-6);
        let sine: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.1).sin()).collect();
        assert!((rms_dbfs(&sine) + 3.01).abs() < 0.05);
        assert!((peak_dbfs(&[0.5, -0.25]) + 6.02).abs() < 0.01);
    }
}
