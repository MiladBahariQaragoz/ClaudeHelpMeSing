//! Live pitch tracker: McLeod pitch method (MPM) with an octave-error check.
//!
//! MPM computes the normalized square difference function (NSDF) of a window, picks the first strong
//! peak, and refines it with parabolic interpolation (McLeod & Wyvill, 2005). On real voices through
//! a laptop mic, plain MPM jumps an octave up when the 2nd harmonic is the strongest (spike S1). Two
//! optional checks catch this:
//!
//! - **NSDF at double the period**: if the NSDF peak near twice the chosen period is clearly stronger,
//!   the chosen period was half the true one.
//! - **Odd harmonics**: if the spectrum has energy at the odd multiples (1×, 3×, 5×) of half the
//!   chosen frequency, the true pitch is that lower frequency.
//!
//! On a steady sung note the NSDF peaks at the period and at twice the period can both be near 1,
//! and the first check then flickers an octave down for single frames (the user's held G#3,
//! 2026-11-29). So the check also looks at the median pitch of the last 150 ms: a note that
//! continues it changes octave only on a clear win (`octave_hold_margin`). Measured with
//! `examples/eval_pitch.rs` against offline pYIN: on 50 drill takes, octave errors fell from 0.6% to
//! 0.2% of frames (the rest is mostly pYIN itself on fading speaker tones), and the spike
//! recordings stayed at 0%. A note that starts in the wrong octave can stay there for a moment.

use super::{PitchFrame, PitchTracker};
use crate::level::rms_dbfs;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Settings for [`Mpm`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MpmConfig {
    /// Input sample rate in Hz.
    pub sample_rate: u32,
    /// Analysis window in samples (2048 at 48 kHz covers 3 periods down to ~70 Hz).
    pub window: usize,
    /// Samples between frames (480 = 10 ms at 48 kHz).
    pub hop: usize,
    /// Lowest pitch reported, in Hz.
    pub fmin: f32,
    /// Highest pitch reported, in Hz.
    pub fmax: f32,
    /// MPM peak threshold: the first NSDF peak above `k × highest peak` wins (0.8–0.97).
    pub key_max_threshold: f32,
    /// Frames whose chosen NSDF peak is below this are unvoiced.
    pub clarity_min: f32,
    /// Frames quieter than this (dBFS) are unvoiced. Set it relative to the measured noise floor.
    pub gate_dbfs: f32,
    /// Octave check 1: prefer double the period if its NSDF peak is higher by more than this.
    pub octave_nsdf_margin: Option<f32>,
    /// Octave check 1 with continuity: while the pitch continues the one tracked up to
    /// [`HOLD_WINDOW_S`] ago, changing octave needs the 2τ peak to win by this larger margin, and a
    /// frame that jumped an octave up is brought back down unless its own peak wins by this margin.
    /// On a steady sung note both peaks are near 1, and without this the choice flickers between
    /// octaves frame by frame. `None`: the plain margin only.
    pub octave_hold_margin: Option<f32>,
    /// Octave check 2: prefer half the frequency if odd-harmonic energy of the lower candidate,
    /// relative to its even-harmonic energy, exceeds this many dB.
    pub octave_odd_harmonics_db: Option<f32>,
}

impl Default for MpmConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            window: 2048,
            hop: 480,
            fmin: 60.0,
            fmax: 1100.0,
            key_max_threshold: 0.9,
            clarity_min: 0.6,
            gate_dbfs: -60.0,
            // Chosen with `examples/eval_pitch.rs` (2026-11-28): margin 0.02 removed all octave errors on
            // the synthetic suite and on real laptop-mic recordings (siren, phrase, sustain, messa di voce).
            // A margin of 0.0 caused sub-octave errors on 28% of synthetic frames.
            octave_nsdf_margin: Some(0.02),
            // Chosen with `examples/eval_pitch.rs` (2026-11-29) on 50 takes from the user's first
            // drill sessions plus the spike recordings: see the module docs.
            octave_hold_margin: Some(0.10),
            // Off: on a real song phrase it halved correct pitches (5.9% of frames at −20 dB).
            octave_odd_harmonics_db: None,
        }
    }
}

/// How far back voiced frames count as "recent" for the octave continuity check, seconds. Their
/// median is the recent pitch, so a single wrong frame cannot pull the octave with it.
pub const HOLD_WINDOW_S: f32 = 0.15;
/// Fewest recent voiced frames for the continuity check to apply.
const HOLD_MIN_FRAMES: usize = 4;
/// Within this many cents of the recent pitch, a candidate "continues" it.
const CONTINUES_CENTS: f32 = 150.0;

/// Size of the spectrum used by the odd-harmonic check (85 ms at 48 kHz, ~12 Hz resolution).
const SPECTRUM_WINDOW: usize = 4096;

/// Streaming McLeod pitch tracker. See the module docs.
pub struct Mpm {
    cfg: MpmConfig,
    buf: Vec<f32>,
    fed: u64,
    pending: usize,
    // NSDF via FFT autocorrelation.
    fft_n: usize,
    r2c: Arc<dyn RealToComplex<f32>>,
    c2r: Arc<dyn ComplexToReal<f32>>,
    time_buf: Vec<f32>,
    freq_buf: Vec<Complex<f32>>,
    nsdf: Vec<f32>,
    // Odd-harmonic check.
    spec_r2c: Arc<dyn RealToComplex<f32>>,
    spec_in: Vec<f32>,
    spec_out: Vec<Complex<f32>>,
    hann: Vec<f32>,
    power: Vec<f32>,
    /// Recent voiced frames (center sample, pitch), for the octave continuity check.
    recent: std::collections::VecDeque<(u64, f32)>,
}

impl std::fmt::Debug for Mpm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mpm").field("cfg", &self.cfg).field("fed", &self.fed).finish_non_exhaustive()
    }
}

impl Mpm {
    /// Creates a tracker. Panics if the window is smaller than 64 samples or the hop is zero.
    pub fn new(cfg: MpmConfig) -> Self {
        assert!(cfg.window >= 64 && cfg.hop > 0, "invalid MPM window or hop");
        let fft_n = (2 * cfg.window).next_power_of_two();
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(fft_n);
        let c2r = planner.plan_fft_inverse(fft_n);
        let spec_r2c = planner.plan_fft_forward(SPECTRUM_WINDOW);
        let hann = (0..SPECTRUM_WINDOW)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SPECTRUM_WINDOW as f32).cos())
            .collect();
        Self {
            time_buf: r2c.make_input_vec(),
            freq_buf: r2c.make_output_vec(),
            spec_in: spec_r2c.make_input_vec(),
            spec_out: spec_r2c.make_output_vec(),
            power: vec![0.0; SPECTRUM_WINDOW / 2 + 1],
            nsdf: vec![0.0; cfg.window],
            buf: Vec::with_capacity(SPECTRUM_WINDOW.max(cfg.window) * 2),
            fed: 0,
            pending: 0,
            fft_n,
            r2c,
            c2r,
            spec_r2c,
            hann,
            cfg,
            recent: std::collections::VecDeque::new(),
        }
    }

    /// Current settings.
    pub fn config(&self) -> &MpmConfig {
        &self.cfg
    }

    /// Updates the loudness gate, for example after measuring the noise floor.
    pub fn set_gate_dbfs(&mut self, gate_dbfs: f32) {
        self.cfg.gate_dbfs = gate_dbfs;
    }

    fn keep(&self) -> usize {
        SPECTRUM_WINDOW.max(self.cfg.window)
    }

    /// Analyzes the window that ends `pending` samples before the newest buffered sample.
    fn analyze(&mut self, end_in_buf: usize) -> PitchFrame {
        let w = self.cfg.window;
        let end_abs = self.fed - (self.buf.len() - end_in_buf) as u64;
        let center_sample = end_abs.saturating_sub((w / 2) as u64);
        let frame_start = end_in_buf - w;
        let level_dbfs = rms_dbfs(&self.buf[frame_start..end_in_buf]);
        let unvoiced = |clarity| PitchFrame { center_sample, f0_hz: None, clarity, level_dbfs };
        if level_dbfs < self.cfg.gate_dbfs {
            return unvoiced(0.0);
        }
        self.compute_nsdf(frame_start);

        let sr = self.cfg.sample_rate as f32;
        let tau_min = ((sr / self.cfg.fmax).floor() as usize).max(2);
        let tau_max = ((sr / self.cfg.fmin).ceil() as usize).min(w * 3 / 4);
        // Peaks are searched further out than tau_max so the octave check can look at 2τ.
        let scan_limit = (2 * tau_max + 4).min(w - 2);
        let peaks = key_maxima(&self.nsdf[..scan_limit]);
        let candidates: Vec<usize> =
            peaks.iter().copied().filter(|&t| (tau_min..=tau_max).contains(&t)).collect();
        let Some(highest) = candidates.iter().map(|&t| self.nsdf[t]).reduce(f32::max) else {
            return unvoiced(0.0);
        };
        let threshold = self.cfg.key_max_threshold * highest;
        let Some(&tau) = candidates.iter().find(|&&t| self.nsdf[t] >= threshold) else {
            return unvoiced(0.0);
        };
        let (mut period, mut clarity) = parabolic(&self.nsdf, tau);
        if clarity < self.cfg.clarity_min {
            return unvoiced(clarity);
        }

        // Octave check 1: a clearly stronger NSDF peak near twice the period, judged against the
        // recent pitch when there is one.
        if let Some(margin) = self.cfg.octave_nsdf_margin {
            let target = 2.0 * period;
            if let Some(&t2) = peaks.iter().find(|&&t| (t as f32 - target).abs() <= 0.1 * target) {
                let (p2, c2) = parabolic(&self.nsdf, t2);
                let window = (HOLD_WINDOW_S * sr) as u64;
                while self.recent.front().is_some_and(|(at, _)| center_sample.saturating_sub(*at) > window) {
                    self.recent.pop_front();
                }
                let recent = (self.recent.len() >= HOLD_MIN_FRAMES).then(|| {
                    let mut f: Vec<f32> = self.recent.iter().map(|(_, f)| *f).collect();
                    f.sort_by(f32::total_cmp);
                    f[f.len() / 2]
                });
                let continues = |f: f32, r: f32| (1200.0 * (f / r).log2()).abs() < CONTINUES_CENTS;
                let (high, low) = (sr / period, sr / p2);
                let double = match (recent, self.cfg.octave_hold_margin) {
                    // Holding the higher octave: drop only on a clear win.
                    (Some(r), Some(hold)) if continues(high, r) => c2 > clarity + hold,
                    // The previous frames were an octave lower: stay there unless the higher
                    // octave wins clearly.
                    (Some(r), Some(hold)) if continues(low, r) => c2 >= clarity - hold,
                    _ => c2 > clarity + margin,
                };
                if double && low >= self.cfg.fmin {
                    period = p2;
                    clarity = c2;
                }
            }
        }
        // Octave check 2: odd harmonics of half the frequency.
        if let Some(threshold_db) = self.cfg.octave_odd_harmonics_db {
            let low = sr / period / 2.0;
            if low >= self.cfg.fmin && end_in_buf >= SPECTRUM_WINDOW {
                self.compute_power(end_in_buf - SPECTRUM_WINDOW);
                if self.odd_to_even_db(low) > threshold_db {
                    period *= 2.0;
                }
            }
        }
        self.recent.push_back((center_sample, sr / period));
        PitchFrame { center_sample, f0_hz: Some(sr / period), clarity, level_dbfs }
    }

    /// Fills `self.nsdf[τ]` for the window starting at `start` in `self.buf`.
    fn compute_nsdf(&mut self, start: usize) {
        let w = self.cfg.window;
        let x = &self.buf[start..start + w];
        self.time_buf[..w].copy_from_slice(x);
        self.time_buf[w..].fill(0.0);
        self.r2c.process(&mut self.time_buf, &mut self.freq_buf).expect("forward FFT size");
        for c in self.freq_buf.iter_mut() {
            *c = Complex::new(c.norm_sqr(), 0.0);
        }
        self.c2r.process(&mut self.freq_buf, &mut self.time_buf).expect("inverse FFT size");
        let scale = 1.0 / self.fft_n as f32;
        // m(τ) = Σ (x_j² + x_{j+τ}²), updated incrementally.
        let mut m: f32 = 2.0 * x.iter().map(|v| v * v).sum::<f32>();
        for tau in 0..w {
            if tau > 0 {
                m -= x[tau - 1] * x[tau - 1] + x[w - tau] * x[w - tau];
            }
            let r = self.time_buf[tau] * scale;
            self.nsdf[tau] = if m > 1e-9 { (2.0 * r / m).clamp(-1.0, 1.0) } else { 0.0 };
        }
    }

    /// Hann-windowed power spectrum of `SPECTRUM_WINDOW` samples starting at `start`.
    fn compute_power(&mut self, start: usize) {
        for (i, v) in self.spec_in.iter_mut().enumerate() {
            *v = self.buf[start + i] * self.hann[i];
        }
        self.spec_r2c.process(&mut self.spec_in, &mut self.spec_out).expect("spectrum FFT size");
        for (p, c) in self.power.iter_mut().zip(&self.spec_out) {
            *p = c.norm_sqr();
        }
    }

    /// Energy at odd multiples (1, 3, 5) of `low` relative to even multiples (2, 4, 6), in dB.
    fn odd_to_even_db(&self, low: f32) -> f32 {
        let bin_hz = self.cfg.sample_rate as f32 / SPECTRUM_WINDOW as f32;
        let peak_near = |f: f32| {
            let lo = ((f * 0.97) / bin_hz).floor() as usize;
            let hi = (((f * 1.03) / bin_hz).ceil() as usize).min(self.power.len() - 1);
            if lo > hi { 0.0 } else { self.power[lo..=hi].iter().copied().fold(0.0, f32::max) }
        };
        let odd: f32 = [1.0, 3.0, 5.0].iter().map(|k| peak_near(low * k)).sum();
        let even: f32 = [2.0, 4.0, 6.0].iter().map(|k| peak_near(low * k)).sum();
        10.0 * ((odd + 1e-20) / (even + 1e-20)).log10()
    }
}

impl PitchTracker for Mpm {
    fn push(&mut self, samples: &[f32], out: &mut Vec<PitchFrame>) {
        for chunk in samples.chunks(self.cfg.hop) {
            self.buf.extend_from_slice(chunk);
            self.fed += chunk.len() as u64;
            self.pending += chunk.len();
            while self.pending >= self.cfg.hop {
                self.pending -= self.cfg.hop;
                let end_in_buf = self.buf.len() - self.pending;
                if end_in_buf >= self.cfg.window {
                    let frame = self.analyze(end_in_buf);
                    out.push(frame);
                }
            }
            let keep = self.keep() + self.pending;
            if self.buf.len() > 2 * keep {
                let excess = self.buf.len() - keep;
                self.buf.drain(..excess);
            }
        }
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.fed = 0;
        self.pending = 0;
        self.recent.clear();
    }

    fn latency_samples(&self) -> usize {
        self.cfg.window / 2
    }
}

/// Indices of the highest NSDF value in each positive region after the first negative crossing.
fn key_maxima(n: &[f32]) -> Vec<usize> {
    let mut peaks = Vec::new();
    let mut i = 1;
    while i < n.len() && n[i] > 0.0 {
        i += 1; // skip the lobe around lag 0
    }
    while i < n.len() {
        while i < n.len() && n[i] <= 0.0 {
            i += 1;
        }
        let mut best = None::<usize>;
        while i < n.len() && n[i] > 0.0 {
            if best.is_none_or(|b| n[i] > n[b]) {
                best = Some(i);
            }
            i += 1;
        }
        // Only keep regions that closed inside the scanned range, so the peak is a real maximum.
        if let Some(b) = best.filter(|_| i < n.len()) {
            peaks.push(b);
        }
    }
    peaks
}

/// Parabolic interpolation around index `t`: returns (refined lag, refined peak value).
fn parabolic(n: &[f32], t: usize) -> (f32, f32) {
    if t == 0 || t + 1 >= n.len() {
        return (t as f32, n[t]);
    }
    let (a, b, c) = (n[t - 1], n[t], n[t + 1]);
    let denom = a - 2.0 * b + c;
    if denom.abs() < 1e-12 {
        return (t as f32, b);
    }
    let delta = 0.5 * (a - c) / denom;
    (t as f32 + delta, b - 0.25 * (a - c) * delta)
}
