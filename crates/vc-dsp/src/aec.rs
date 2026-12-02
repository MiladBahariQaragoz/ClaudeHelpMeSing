//! Acoustic echo canceller (P4-09): removes what the app played through the speakers from the mic
//! signal, so the singer can sing along with a drone or a reference.
//!
//! - A partitioned-block frequency-domain adaptive filter (multi-delay filter, NLMS per bin,
//!   overlap-save) models the speaker→room→mic path over the room's tail.
//! - Two copies of the filter: the background one adapts, the foreground one makes the output and
//!   takes over the background's weights only while they cancel better. A background filter pulled
//!   off course (by the singer's voice, a path change) is reset from the foreground.
//! - A double-talk detector freezes adaptation while the singer sings over the playback: mic energy
//!   in frequency bins the playback leaves empty means a voice (a sound the speakers did not make).
//!   It does not depend on the filter, so it works while the filter is still learning.
//! - A residual suppressor (per-bin gain, windowed overlap-add) takes out what the linear filter
//!   leaves, mostly speaker distortion and the start of each new sound.
//! - The bulk delay between what was played and the mic is found by generalized cross-correlation
//!   (PHAT) and tracked; the filter covers the tail from there.
//!
//! Input: the mic and the samples played, both on one timeline (sample `i` of each at the same
//! moment). Output: the mic with the echo removed, one block (5.3 ms at 48 kHz) behind when the
//! suppressor is on.

use realfft::num_complex::Complex32 as C;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

/// Settings of the canceller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AecConfig {
    pub sample_rate: u32,
    /// Samples per block (the filter's step); 256 at 48 kHz is 5.3 ms.
    pub block: usize,
    /// Room tail the filter covers after the bulk delay, seconds.
    pub tail_s: f32,
    /// Longest bulk delay searched for, seconds.
    pub max_delay_s: f32,
    /// Apply the residual suppressor (adds one block of delay).
    pub suppress: bool,
}

impl Default for AecConfig {
    fn default() -> Self {
        Self { sample_rate: 48_000, block: 256, tail_s: 0.16, max_delay_s: 0.12, suppress: true }
    }
}

/// What the canceller knows about itself, for the setup card and the session log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AecState {
    /// The filter cancels at least 6 dB of echo.
    pub converged: bool,
    /// Echo reduction while only the playback sounds (mic power over output power), dB.
    pub erle_db: Option<f32>,
    /// Bulk delay from the playback to the mic, once found, ms.
    pub delay_ms: Option<f32>,
    /// The singer is singing over the playback (adaptation frozen).
    pub double_talk: bool,
    /// The playback is sounding.
    pub far_active: bool,
}

/// Pre-delay kept in front of the delay estimate, so the filter also catches an early path, s.
const DELAY_MARGIN_S: f32 = 0.01;
/// Playback quieter than this (block mean square) does not adapt the filter: −70 dBFS.
const FAR_ACTIVE_MS: f32 = 1e-7;
/// Background step size (NLMS, per bin), and while the singer sings over the playback.
const MU: f32 = 0.5;
const MU_VOICE: f32 = 0.03;
/// Smallest suppressor gain (−40 dB).
const MIN_GAIN: f32 = 0.01;
/// The residual echo estimate is scaled up by this, to cover what the measure misses.
const OVERSUPPRESS: f32 = 2.0;
/// The delay estimator's window: 2^15 samples (0.68 s at 48 kHz), run about once a second.
const DELAY_WINDOW: usize = 1 << 15;
/// The double-talk detector's window, samples.
const NOVELTY_WINDOW: usize = 2048;

pub struct EchoCanceller {
    cfg: AecConfig,
    n: usize,
    parts: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    mic_in: VecDeque<f32>,
    far_in: VecDeque<f32>,
    /// Played samples, enough for the longest shift plus one block.
    far_hist: VecDeque<f32>,
    shift: usize,
    far_prev: Vec<f32>,
    /// Spectra of the playback frames, newest first, one per partition.
    x_spec: VecDeque<Vec<C>>,
    /// Sum over the partitions of |X|² per bin.
    x_pow: Vec<f32>,
    wb: Vec<Vec<C>>,
    wf: Vec<Vec<C>>,
    sb: f32,
    sf: f32,
    sb_slow: f32,
    sf_slow: f32,
    syf: f32,
    better: u32,
    worse: u32,
    /// Residual over echo estimate when only the playback sounds (slow average).
    rho: f32,
    /// Share of the mic's energy, in bins the playback leaves empty (smoothed).
    novelty: f32,
    /// Playback power per bin (Hann window), held and decaying over the room tail.
    far_env: Vec<f32>,
    /// Echo gain from playback to mic (mic over playback power, echo only), smoothed in dB:
    /// broadband, and per bin once a bin has been heard (rooms vary by ±10 dB across bins).
    erl: f32,
    erl_bin: Vec<f32>,
    erl_known: Vec<bool>,
    nov_fft: Arc<dyn RealToComplex<f32>>,
    nov_d: VecDeque<f32>,
    nov_x: VecDeque<f32>,
    dt_hang: u32,
    dt_run: u32,
    /// Samples since the last double talk (the delay is only estimated on echo alone).
    voice_free: usize,
    double_talk: bool,
    far_active: bool,
    ever_far: bool,
    pd_echo: f32,
    pe_echo: f32,
    blocks: u64,
    // Suppressor.
    win: Vec<f32>,
    e_prev: Vec<f32>,
    ola: Vec<f32>,
    e_psd: Vec<f32>,
    gain: Vec<f32>,
    /// Suppressor domain: the playback's power per bin held over the tail, the broadband echo
    /// gain, and how much the filter takes out per bin (1: nothing yet).
    s_env: Vec<f32>,
    s_gain: f32,
    s_erle: Vec<f32>,
    s_dprev: Vec<f32>,
    s_xprev: Vec<f32>,
    // Delay estimation.
    dly_fft: Arc<dyn RealToComplex<f32>>,
    dly_ifft: Arc<dyn ComplexToReal<f32>>,
    dly_far: VecDeque<f32>,
    dly_mic: VecDeque<f32>,
    since_est: usize,
    delay: Option<usize>,
    pending: Option<usize>,
    // Scratch.
    t2n: Vec<f32>,
    s1: Vec<C>,
    s2: Vec<C>,
}

impl std::fmt::Debug for EchoCanceller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EchoCanceller").field("config", &self.cfg).field("state", &self.state()).finish()
    }
}

impl EchoCanceller {
    pub fn new(cfg: AecConfig) -> Self {
        let n = cfg.block;
        let sr = cfg.sample_rate as f32;
        let parts = (((cfg.tail_s + 2.0 * DELAY_MARGIN_S) * sr) / n as f32).ceil() as usize;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(2 * n);
        let ifft = planner.plan_fft_inverse(2 * n);
        let dly_fft = planner.plan_fft_forward(2 * DELAY_WINDOW);
        let dly_ifft = planner.plan_fft_inverse(2 * DELAY_WINDOW);
        let bins = n + 1;
        let zeros = || vec![C::new(0.0, 0.0); bins];
        let max_shift = (cfg.max_delay_s * sr) as usize;
        Self {
            cfg,
            n,
            parts,
            fft,
            ifft,
            mic_in: VecDeque::new(),
            far_in: VecDeque::new(),
            far_hist: VecDeque::from(vec![0.0; max_shift + n]),
            shift: 0,
            far_prev: vec![0.0; n],
            x_spec: (0..parts).map(|_| zeros()).collect(),
            x_pow: vec![0.0; bins],
            wb: (0..parts).map(|_| zeros()).collect(),
            wf: (0..parts).map(|_| zeros()).collect(),
            sb: 0.0,
            sf: 0.0,
            sb_slow: 0.0,
            sf_slow: 0.0,
            syf: 0.0,
            better: 0,
            worse: 0,
            rho: 1.0,
            novelty: 0.0,
            far_env: vec![0.0; NOVELTY_WINDOW / 2 + 1],
            erl: 1.0,
            erl_bin: vec![1.0; NOVELTY_WINDOW / 2 + 1],
            erl_known: vec![false; NOVELTY_WINDOW / 2 + 1],
            nov_fft: planner.plan_fft_forward(NOVELTY_WINDOW),
            nov_d: VecDeque::from(vec![0.0; NOVELTY_WINDOW]),
            nov_x: VecDeque::from(vec![0.0; NOVELTY_WINDOW]),
            dt_hang: 0,
            dt_run: 0,
            voice_free: 0,
            double_talk: false,
            far_active: false,
            ever_far: false,
            pd_echo: 0.0,
            pe_echo: 0.0,
            blocks: 0,
            win: (0..2 * n).map(|i| (std::f32::consts::PI * i as f32 / (2 * n) as f32).sin()).collect(),
            e_prev: vec![0.0; n],
            ola: vec![0.0; n],
            e_psd: vec![0.0; bins],
            gain: vec![1.0; bins],
            s_env: vec![0.0; bins],
            s_gain: 1.0,
            s_erle: vec![1.0; bins],
            s_dprev: vec![0.0; n],
            s_xprev: vec![0.0; n],
            dly_fft,
            dly_ifft,
            dly_far: VecDeque::from(vec![0.0; DELAY_WINDOW]),
            dly_mic: VecDeque::from(vec![0.0; DELAY_WINDOW]),
            since_est: 0,
            delay: None,
            pending: None,
            t2n: vec![0.0; 2 * n],
            s1: zeros(),
            s2: zeros(),
        }
    }

    /// Output samples behind the input (one block with the suppressor, else none).
    pub fn latency(&self) -> usize {
        if self.cfg.suppress { self.n } else { 0 }
    }

    pub fn state(&self) -> AecState {
        let erle =
            (self.pe_echo > 0.0 && self.pd_echo > 0.0).then(|| 10.0 * (self.pd_echo / self.pe_echo).log10());
        AecState {
            converged: self.ever_far && self.rho < 0.25,
            erle_db: erle,
            delay_ms: self.delay.map(|d| d as f32 * 1000.0 / self.cfg.sample_rate as f32),
            double_talk: self.double_talk,
            far_active: self.far_active,
        }
    }

    /// Feeds `mic` and `far` (the same length, on one timeline) and appends the echo-free mic to
    /// `out`, a whole block at a time.
    pub fn process(&mut self, mic: &[f32], far: &[f32], out: &mut Vec<f32>) {
        assert_eq!(mic.len(), far.len(), "mic and playback must cover the same samples");
        self.mic_in.extend(mic);
        self.far_in.extend(far);
        let n = self.n;
        let mut d = vec![0.0f32; n];
        let mut x = vec![0.0f32; n];
        while self.mic_in.len() >= n {
            for (i, v) in self.mic_in.drain(..n).enumerate() {
                d[i] = v;
            }
            for (i, v) in self.far_in.drain(..n).enumerate() {
                x[i] = v;
            }
            self.track_delay(&d, &x);
            // The playback, shifted by the bulk delay.
            self.far_hist.extend(&x);
            let excess =
                self.far_hist.len() - (self.cfg.max_delay_s * self.cfg.sample_rate as f32) as usize - n;
            self.far_hist.drain(..excess);
            let end = self.far_hist.len() - self.shift;
            for (i, v) in self.far_hist.range(end - n..end).enumerate() {
                x[i] = *v;
            }
            self.block(&d, &x, out);
        }
    }

    fn block(&mut self, d: &[f32], x: &[f32], out: &mut Vec<f32>) {
        let n = self.n;
        let bins = n + 1;
        let scale = 1.0 / (2 * n) as f32;
        // Playback frame [previous block, this block] into the partition history.
        self.t2n[..n].copy_from_slice(&self.far_prev);
        self.t2n[n..].copy_from_slice(x);
        self.far_prev.copy_from_slice(x);
        let mut xs = self.x_spec.pop_back().expect("partitions");
        self.fft.process(&mut self.t2n, &mut xs).expect("fft size");
        self.x_spec.push_front(xs);
        self.x_pow.fill(0.0);
        for xk in &self.x_spec {
            for (p, v) in self.x_pow.iter_mut().zip(xk) {
                *p += v.norm_sqr();
            }
        }

        // Echo estimates of both filters.
        let yb = self.filter(true);
        let yf = self.filter(false);
        let eb: Vec<f32> = d.iter().zip(&yb).map(|(a, b)| a - b).collect();
        let mut ef: Vec<f32> = d.iter().zip(&yf).map(|(a, b)| a - b).collect();
        let energy = |v: &[f32]| v.iter().map(|s| s * s).sum::<f32>();
        let (pb, pf, pyf, pd) = (energy(&eb), energy(&ef), energy(&yf), energy(d));
        // An echo estimate far louder than the mic itself is wrong (a bin the filter learned on
        // too little): pass the mic through rather than add an echo that was never there.
        if pf > 2.0 * pd + 1e-9 * n as f32 {
            ef.copy_from_slice(d);
        }
        let px = energy(x) / n as f32;
        self.far_active = px > FAR_ACTIVE_MS;
        self.ever_far |= self.far_active;
        const A: f32 = 0.15;
        self.sb += A * (pb - self.sb);
        self.sf += A * (pf - self.sf);
        self.syf += A * (pyf - self.syf);

        // Double talk: mic energy where the playback has none (a voice at its own pitch).
        let floor = 1e-9 * n as f32;
        let novelty = self.novelty_of(d, x);
        self.novelty += 0.5 * (novelty - self.novelty);
        let dt_now = pd > 30.0 * floor && self.novelty > 0.2;
        self.dt_hang = if dt_now { 30 } else { self.dt_hang.saturating_sub(1) };
        self.voice_free = if self.double_talk || dt_now { 0 } else { self.voice_free + n };
        self.double_talk = self.dt_hang > 0;
        // A "voice" lasting over 4 s with the playback on is more likely a changed room: the
        // per-bin echo gains start over.
        self.dt_run = if self.double_talk && self.far_active { self.dt_run + 1 } else { 0 };
        if self.dt_run as f32 * n as f32 > 4.0 * self.cfg.sample_rate as f32 {
            self.erl_known.fill(false);
            self.dt_run = 0;
        }
        // The echo-only residual ratio, slowly averaged (in dB) over blocks without a voice.
        let ratio = self.sf / (self.syf + 1e-12);
        if self.far_active && !self.double_talk && self.syf > floor {
            let r = ratio.clamp(1e-5, 4.0).log10();
            self.rho = 10f32.powf(self.rho.log10() + 0.02 * (r - self.rho.log10()));
        }
        if self.far_active && !self.double_talk {
            self.pd_echo += 0.02 * (pd - self.pd_echo);
            self.pe_echo += 0.02 * (pf.max(1e-12) - self.pe_echo);
        }

        // Adapt the background filter; slowly while a voice sounds, so a note or chord that
        // starts under the voice is still learned (the foreground stays as it was meanwhile).
        if self.far_active {
            let mu = if self.double_talk { MU_VOICE } else { MU };
            self.t2n[..n].fill(0.0);
            self.t2n[n..].copy_from_slice(&eb);
            let mut e = std::mem::take(&mut self.s1);
            self.fft.process(&mut self.t2n, &mut e).expect("fft size");
            // Bins the playback hardly excites must not take big steps on noise.
            let mean = self.x_pow.iter().sum::<f32>() / bins as f32;
            let delta = 1e-6 * (2 * n) as f32 + 0.05 * mean;
            for k in 0..self.parts {
                let xk = &self.x_spec[k];
                let w = &mut self.wb[k];
                for f in 0..bins {
                    let g = mu / (self.x_pow[f] + delta);
                    w[f] += xk[f].conj() * e[f] * g;
                }
            }
            self.s1 = e;
            // Gradient constraint on every partition: each must stay a causal filter of one
            // block (an unconstrained frequency-domain filter wraps around and slowly diverges).
            let mut buf = std::mem::take(&mut self.s2);
            for w in &mut self.wb {
                buf.copy_from_slice(w);
                buf[0].im = 0.0;
                buf[n].im = 0.0;
                self.ifft.process(&mut buf, &mut self.t2n).expect("fft size");
                for v in &mut self.t2n[..n] {
                    *v *= scale;
                }
                self.t2n[n..].fill(0.0);
                self.fft.process(&mut self.t2n, w).expect("fft size");
            }
            self.s2 = buf;
        }

        // Keep the better filter in front (never on a voice: the background may be cancelling it).
        if self.far_active && !self.double_talk {
            // The background takes over only well away from any voice: just as a voice starts,
            // before the detector has caught it, it may be cancelling the voice.
            let calm = self.voice_free as f32 >= 0.25 * self.cfg.sample_rate as f32;
            // Compared over about a quarter second: a filter that is better for a moment (one
            // note learned, others forgotten) must not take over.
            self.sb_slow += 0.02 * (pb - self.sb_slow);
            self.sf_slow += 0.02 * (pf - self.sf_slow);
            self.better = if calm && self.sb_slow < 0.7 * self.sf_slow { self.better + 1 } else { 0 };
            self.worse = if self.sb > 4.0 * self.sf && self.sf > floor { self.worse + 1 } else { 0 };
            if self.better >= 10 {
                self.wf.clone_from(&self.wb);
                self.better = 0;
            } else if self.worse >= 10 {
                self.wb.clone_from(&self.wf);
                self.worse = 0;
            }
        }
        self.blocks += 1;

        if self.cfg.suppress {
            self.suppress(d, x, &ef, out);
        } else {
            out.extend_from_slice(&ef);
        }
    }

    /// Share of the mic's energy, over the last 2048 samples (23 Hz bins at 48 kHz, fine enough to
    /// tell a voice's harmonics from the playback's), in bins the playback cannot explain: more than
    /// 10 dB above the playback's power there (held over the room tail) times the echo gain.
    fn novelty_of(&mut self, d: &[f32], x: &[f32]) -> f32 {
        let l = NOVELTY_WINDOW;
        self.nov_d.extend(d);
        self.nov_x.extend(x);
        self.nov_d.drain(..d.len());
        self.nov_x.drain(..x.len());
        let hann = |i: usize| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / l as f32).cos();
        let mut fd: Vec<f32> = self.nov_d.iter().enumerate().map(|(i, v)| v * hann(i)).collect();
        let mut fx: Vec<f32> = self.nov_x.iter().enumerate().map(|(i, v)| v * hann(i)).collect();
        let mut ds = self.nov_fft.make_output_vec();
        let mut xs = self.nov_fft.make_output_vec();
        self.nov_fft.process(&mut fd, &mut ds).expect("fft size");
        self.nov_fft.process(&mut fx, &mut xs).expect("fft size");
        let n = self.n;
        let decay = 10f32.powf(-6.0 * n as f32 / (self.cfg.sample_rate as f32 * self.cfg.tail_s));
        let (mut new, mut all, mut env_sum) = (0.0f32, 0.0f32, 0.0f32);
        let lowest = 80 * l / self.cfg.sample_rate as usize;
        let top_bin = 8000 * l / self.cfg.sample_rate as usize;
        for f in 0..=l / 2 {
            self.far_env[f] = (self.far_env[f] * decay).max(xs[f].norm_sqr());
            if f < lowest || f > top_bin {
                continue;
            }
            let e = ds[f].norm_sqr();
            all += e;
            env_sum += self.far_env[f];
            let gain = if self.erl_known[f] { self.erl_bin[f] } else { 4.0 * self.erl };
            if e > 10.0 * gain * self.far_env[f] {
                new += e;
            }
        }
        let novelty = if all > 0.0 { new / all } else { 0.0 };
        // Per bin only once the delay is known (before, the echo may not have arrived yet).
        if self.far_active && novelty < 0.1 && self.delay.is_some() {
            let top = self.far_env.iter().fold(0.0f32, |m, v| m.max(*v));
            for f in lowest..=top_bin {
                if self.far_env[f] > 1e-3 * top {
                    let g = (ds[f].norm_sqr() / self.far_env[f]).clamp(1e-5, 1e3).log10();
                    // Up fast, down slowly: a window caught before the echo arrived must not
                    // teach a bin that it is quiet.
                    let cur = if self.erl_known[f] { self.erl_bin[f].log10() } else { g };
                    let rate = if g > cur { 0.3 } else { 0.01 };
                    self.erl_bin[f] = 10f32.powf(cur + rate * (g - cur));
                    self.erl_known[f] = true;
                }
            }
        }
        // The broadband echo gain, learned while the mic holds only echo.
        if self.far_active && novelty < 0.1 && env_sum > 0.0 && all > 0.0 {
            let g = (all / env_sum).clamp(1e-4, 1e2).log10();
            self.erl = 10f32.powf(self.erl.log10() + 0.05 * (g - self.erl.log10()));
        }
        novelty
    }

    /// The echo estimate of the background (`true`) or foreground filter for this block.
    fn filter(&mut self, background: bool) -> Vec<f32> {
        let n = self.n;
        let w = if background { &self.wb } else { &self.wf };
        let mut y = std::mem::take(&mut self.s1);
        y.fill(C::new(0.0, 0.0));
        for (wk, xk) in w.iter().zip(&self.x_spec) {
            for ((yv, a), b) in y.iter_mut().zip(wk).zip(xk) {
                *yv += a * b;
            }
        }
        y[0].im = 0.0;
        y[n].im = 0.0;
        self.ifft.process(&mut y, &mut self.t2n).expect("fft size");
        self.s1 = y;
        let scale = 1.0 / (2 * n) as f32;
        self.t2n[n..].iter().map(|v| v * scale).collect()
    }

    /// Per-bin gain on the residual. The echo left in a bin is estimated as the playback's power
    /// there (held over the room tail) times the echo gain, divided by what the filter already
    /// takes out of that bin: so bins the filter has not learned yet (a new note) are turned down
    /// too. Bins where the residual is well above that estimate (the singer) pass.
    fn suppress(&mut self, d: &[f32], x: &[f32], e: &[f32], out: &mut Vec<f32>) {
        let n = self.n;
        let frame = |prev: &[f32], cur: &[f32], win: &[f32]| -> Vec<f32> {
            (0..2 * n).map(|i| if i < n { prev[i] * win[i] } else { cur[i - n] * win[i] }).collect()
        };
        let mut fe = frame(&self.e_prev, e, &self.win);
        let mut fd = frame(&self.s_dprev, d, &self.win);
        let mut fx = frame(&self.s_xprev, x, &self.win);
        self.e_prev.copy_from_slice(e);
        self.s_dprev.copy_from_slice(d);
        self.s_xprev.copy_from_slice(x);
        let mut es = self.fft.make_output_vec();
        let mut ds = self.fft.make_output_vec();
        let mut xs = self.fft.make_output_vec();
        self.fft.process(&mut fe, &mut es).expect("fft size");
        self.fft.process(&mut fd, &mut ds).expect("fft size");
        self.fft.process(&mut fx, &mut xs).expect("fft size");
        let decay = 10f32.powf(-6.0 * n as f32 / (self.cfg.sample_rate as f32 * self.cfg.tail_s));
        for (env, v) in self.s_env.iter_mut().zip(&xs) {
            *env = (*env * decay).max(v.norm_sqr());
        }
        let learn = self.far_active && !self.double_talk;
        if learn {
            let pd: f32 = ds.iter().map(|v| v.norm_sqr()).sum();
            let px: f32 = self.s_env.iter().sum();
            if pd > 0.0 && px > 0.0 {
                let g = (pd / px).clamp(1e-4, 1e2).log10();
                self.s_gain = 10f32.powf(self.s_gain.log10() + 0.05 * (g - self.s_gain.log10()));
            }
            let top = self.s_env.iter().fold(0.0f32, |m, v| m.max(*v));
            for f in 0..=n {
                if self.s_env[f] > 1e-3 * top {
                    let r = (ds[f].norm_sqr() / (es[f].norm_sqr() + 1e-12)).clamp(1.0, 1e4).log10();
                    let cur = self.s_erle[f].log10();
                    self.s_erle[f] = 10f32.powf(cur + 0.1 * (r - cur));
                }
            }
        }
        for f in 0..=n {
            let pe = es[f].norm_sqr();
            self.e_psd[f] += 0.5 * (pe - self.e_psd[f]);
            let r = OVERSUPPRESS * self.s_gain * self.s_env[f] / self.s_erle[f];
            let g = (1.0 - r / (self.e_psd[f] + 1e-12)).max(MIN_GAIN);
            self.gain[f] = 0.5 * self.gain[f] + 0.5 * g;
            es[f] *= self.gain[f];
        }
        es[0].im = 0.0;
        es[n].im = 0.0;
        self.ifft.process(&mut es, &mut fe).expect("fft size");
        let scale = 1.0 / (2 * n) as f32;
        for i in 0..n {
            out.push(self.ola[i] + fe[i] * scale * self.win[i]);
            self.ola[i] = fe[n + i] * scale * self.win[n + i];
        }
    }

    /// Keeps the last window of both signals and, about once a second while the playback sounds,
    /// looks for the bulk delay. A new delay is taken when it is clear (the peak well above any
    /// other) and, after the first, when two estimates in a row agree.
    fn track_delay(&mut self, d: &[f32], x: &[f32]) {
        self.dly_far.extend(x);
        self.dly_mic.extend(d);
        self.dly_far.drain(..x.len());
        self.dly_mic.drain(..d.len());
        self.since_est += d.len();
        if self.since_est < self.cfg.sample_rate as usize || self.voice_free < DELAY_WINDOW {
            return;
        }
        let far_ms = self.dly_far.iter().map(|v| v * v).sum::<f32>() / DELAY_WINDOW as f32;
        if far_ms < 10.0 * FAR_ACTIVE_MS {
            return;
        }
        self.since_est = 0;
        let Some(lag) = self.estimate_delay() else { return };
        let sr = self.cfg.sample_rate as f32;
        let close = |a: usize, b: usize| (a as f32 - b as f32).abs() <= 0.002 * sr;
        let accept = match (self.delay, self.pending) {
            (None, _) => true,
            (Some(cur), _) if close(cur, lag) => false,
            (Some(_), Some(p)) if close(p, lag) => true,
            _ => {
                self.pending = Some(lag);
                false
            }
        };
        if accept {
            let first = self.delay.is_none();
            self.delay = Some(lag);
            self.pending = None;
            // The filter covers the shift plus two margins before the tail: a delay inside that
            // needs no new start.
            let margin = (DELAY_MARGIN_S * sr) as usize;
            let covered = lag >= self.shift && lag <= self.shift + 2 * margin;
            if first || !covered {
                let shift = lag.saturating_sub(margin);
                if shift != self.shift {
                    self.shift = shift;
                    self.reset_filters();
                }
            }
        }
    }

    fn reset_filters(&mut self) {
        for w in self.wb.iter_mut().chain(self.wf.iter_mut()) {
            w.fill(C::new(0.0, 0.0));
        }
        for x in &mut self.x_spec {
            x.fill(C::new(0.0, 0.0));
        }
        self.x_pow.fill(0.0);
        self.far_prev.fill(0.0);
        self.sb = 0.0;
        self.sf = 0.0;
        self.sb_slow = 0.0;
        self.sf_slow = 0.0;
        self.syf = 0.0;
        self.better = 0;
        self.worse = 0;
        self.dt_hang = 0;
        self.double_talk = false;
        self.rho = 1.0;
        self.pd_echo = 0.0;
        self.pe_echo = 0.0;
    }

    /// GCC-PHAT over the window, 100 Hz to 8 kHz; the lag (samples, mic behind playback) of the
    /// highest peak, when it stands 1.5 times above the highest one more than 1 ms away.
    fn estimate_delay(&mut self) -> Option<usize> {
        let w = DELAY_WINDOW;
        let mut a = vec![0.0f32; 2 * w];
        let mut b = vec![0.0f32; 2 * w];
        for (i, v) in self.dly_far.iter().enumerate() {
            a[i] = *v;
        }
        for (i, v) in self.dly_mic.iter().enumerate() {
            b[i] = *v;
        }
        let mut fa = self.dly_fft.make_output_vec();
        let mut fb = self.dly_fft.make_output_vec();
        self.dly_fft.process(&mut a, &mut fa).ok()?;
        self.dly_fft.process(&mut b, &mut fb).ok()?;
        let hz = self.cfg.sample_rate as f32 / (2 * w) as f32;
        // Only bins the playback really sounds in: between a tone's harmonics the phase is noise.
        let top = fa.iter().fold(0.0f32, |m, v| m.max(v.norm_sqr()));
        for (k, (x, y)) in fa.iter_mut().zip(&fb).enumerate() {
            let f = k as f32 * hz;
            let c = y * x.conj();
            let strong = x.norm_sqr() > 1e-4 * top;
            *x = if strong && (100.0..8000.0).contains(&f) {
                c / (c.norm() + 1e-12)
            } else {
                C::new(0.0, 0.0)
            };
        }
        fa[0].im = 0.0;
        let last = fa.len() - 1;
        fa[last].im = 0.0;
        self.dly_ifft.process(&mut fa, &mut a).ok()?;
        let max_lag = (self.cfg.max_delay_s * self.cfg.sample_rate as f32) as usize;
        let r = &a[..=max_lag];
        let (lag, peak) =
            r.iter().enumerate().fold((0, f32::MIN), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
        let guard = (0.001 * self.cfg.sample_rate as f32) as usize;
        let second = r
            .iter()
            .enumerate()
            .filter(|(i, _)| i.abs_diff(lag) > guard)
            .map(|(_, v)| *v)
            .fold(f32::MIN, f32::max);
        (peak > 0.0 && peak > 1.5 * second.max(0.0)).then_some(lag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsignals::{Timbre, tone};
    use std::f32::consts::TAU;

    const SR: u32 = 48_000;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// Piano-like reference tones as a scale drill plays them: a new note every 0.7 s (each
    /// decaying) from five notes within a fifth, the key moving every 7 s, `dur` seconds.
    fn playback(dur: f32, seed: u64) -> Vec<f32> {
        let mut rng = Rng(seed);
        let n = (dur * SR as f32) as usize;
        let note = (0.7 * SR as f32) as usize;
        let mut midi = 57.0f32;
        (0..n)
            .map(|i| {
                if i % note == 0 {
                    let key = 45.0 + 2.0 * ((i / (10 * note)) % 6) as f32;
                    let step = [0.0, 2.0, 4.0, 5.0, 7.0][((rng.next() + 1.0) * 2.5) as usize % 5];
                    midi = key + step;
                }
                let t = (i % note) as f32 / SR as f32;
                let f0 = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
                let env = (t / 0.01).min(1.0) * (-t * 2.5).exp();
                0.25 * env * (1..=8).map(|k| (TAU * f0 * k as f32 * t).sin() / k as f32).sum::<f32>()
            })
            .collect()
    }

    /// A speaker→room→mic path: `delay_s`, the direct sound, then a decaying tail of `tail_s`.
    fn room(delay_s: f32, tail_s: f32, seed: u64) -> Vec<f32> {
        let mut rng = Rng(seed);
        let d = (delay_s * SR as f32) as usize;
        let len = d + (tail_s * SR as f32) as usize;
        let mut h = vec![0.0f32; len];
        h[d] = 0.6;
        // Tail energy about 8 dB below the direct sound; −60 dB at its end.
        for (i, v) in h.iter_mut().enumerate().skip(d + 24) {
            let t = (i - d) as f32 / SR as f32;
            *v = 0.03 * rng.next() * (-6.9 * t / tail_s).exp();
        }
        h
    }

    /// Linear convolution, block by block through the FFT.
    fn convolve(x: &[f32], h: &[f32]) -> Vec<f32> {
        let block = 1 << 15;
        let size = (block + h.len()).next_power_of_two();
        let mut planner = RealFftPlanner::<f32>::new();
        let (fwd, inv) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
        let mut hb = vec![0.0f32; size];
        hb[..h.len()].copy_from_slice(h);
        let mut hs = fwd.make_output_vec();
        fwd.process(&mut hb, &mut hs).unwrap();
        let mut out = vec![0.0f32; x.len() + h.len()];
        for (b, chunk) in x.chunks(block).enumerate() {
            let mut buf = vec![0.0f32; size];
            buf[..chunk.len()].copy_from_slice(chunk);
            let mut s = fwd.make_output_vec();
            fwd.process(&mut buf, &mut s).unwrap();
            for (a, b) in s.iter_mut().zip(&hs) {
                *a *= b / size as f32;
            }
            inv.process(&mut s, &mut buf).unwrap();
            for (i, v) in buf.iter().enumerate().take(chunk.len() + h.len()) {
                if let Some(o) = out.get_mut(b * block + i) {
                    *o += v;
                }
            }
        }
        out.truncate(x.len());
        out
    }

    /// The mic: the playback through a slightly distorting speaker and the room, plus `near` and
    /// a little room noise.
    fn mic(far: &[f32], h: &[f32], near: &[f32]) -> Vec<f32> {
        let speaker: Vec<f32> = far.iter().map(|v| (1.5 * v).tanh() / 1.5).collect();
        let mut rng = Rng(99);
        convolve(&speaker, h)
            .iter()
            .enumerate()
            .map(|(i, e)| e + near.get(i).copied().unwrap_or(0.0) + 3e-4 * rng.next())
            .collect()
    }

    fn run(far: &[f32], mic: &[f32], suppress: bool) -> (Vec<f32>, EchoCanceller) {
        let mut aec = EchoCanceller::new(AecConfig { suppress, ..AecConfig::default() });
        let mut out = Vec::new();
        // Uneven chunks, as audio callbacks deliver them.
        let mut i = 0;
        let mut k = 0;
        while i < far.len() {
            let len = [480, 512, 1024, 333][k % 4].min(far.len() - i);
            aec.process(&mic[i..i + len], &far[i..i + len], &mut out);
            i += len;
            k += 1;
        }
        // Line the output up with the input.
        out.drain(..aec.latency().min(out.len()));
        (out, aec)
    }

    fn power(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32
    }

    #[test]
    fn the_echo_drops_by_20_db_over_every_path() {
        let far = playback(14.0, 3);
        for (delay, tail) in [(0.003, 0.05), (0.02, 0.15), (0.04, 0.15)] {
            let h = room(delay, tail, 11);
            let m = mic(&far, &h, &[]);
            let (out, aec) = run(&far, &m, true);
            let from = 6 * SR as usize;
            let to = out.len();
            let drop = 10.0 * (power(&m[from..to]) / power(&out[from..to])).log10();
            let s = aec.state();
            eprintln!("delay {delay} tail {tail}: {drop:.1} dB");
            assert!(drop >= 20.0, "delay {delay} tail {tail}: {drop:.1} dB, {s:?}");
            let d = s.delay_ms.expect("a delay");
            assert!((d - delay * 1000.0).abs() < 1.0, "delay {delay}: found {d} ms");
            assert!(s.converged, "{s:?}");
        }
    }

    /// A drone as the app plays it for sing-along: a root and its fifth, steady, the chord moving
    /// every 4 s.
    fn drone(dur: f32) -> Vec<f32> {
        let roots = [45.0f32, 50.0, 43.0, 48.0, 45.0, 52.0];
        (0..(dur * SR as f32) as usize)
            .map(|i| {
                let t = i as f32 / SR as f32;
                let root = roots[((t / 4.0) as usize).min(roots.len() - 1)];
                let fade = (t % 4.0 / 0.05).min(1.0).min((4.0 - t % 4.0) / 0.05);
                [root, root + 7.0]
                    .iter()
                    .map(|m| {
                        let f0 = 440.0 * 2f32.powf((m - 69.0) / 12.0);
                        (1..=6).map(|k| (TAU * f0 * k as f32 * t).sin() / k as f32).sum::<f32>()
                    })
                    .sum::<f32>()
                    * 0.06
                    * fade
            })
            .collect()
    }

    #[test]
    fn a_voice_over_the_playback_keeps_its_pitch_track() {
        // The drone throughout; from 3 s the singer sings 2 s phrases with 1 s breaths, A2 to E3,
        // about 8 dB above the echo at the mic.
        let far = drone(20.0);
        let mut near = vec![0.0f32; far.len()];
        for (k, start) in [3.0f32, 6.0, 9.0, 12.0, 15.0].iter().enumerate() {
            let f0 = 110.0 * 2f32.powf(k as f32 * 0.15);
            let v =
                tone("v", SR, Timbre::Voice, 2.0, 60.0, move |t| f0 * (1.0 + 0.01 * (TAU * 5.0 * t).sin()));
            let at = (start * SR as f32) as usize;
            for (i, s) in v.samples.iter().enumerate() {
                near[at + i] += 2.2 * s;
            }
        }
        let h = room(0.02, 0.15, 7);
        let m = mic(&far, &h, &near);
        let echo = mic(&far, &h, &[]);
        let level = |x: &[f32]| 10.0 * power(&x[3 * SR as usize..]).log10();
        assert!((level(&near) - level(&echo) - 8.0).abs() < 3.0, "{} {}", level(&near), level(&echo));
        let (out, _) = run(&far, &m, true);
        let clean = crate::track::track(&near[..out.len()], SR);
        let got = crate::track::track(&out, SR);
        let raw = crate::track::track(&m[..out.len()], SR);
        let from = clean.iter().position(|f| f.t >= 3.0).unwrap();
        let same = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 0.5,
            (None, None) => true,
            _ => false,
        };
        let share = |track: &[crate::expression::ExprFrame]| {
            let ok = clean[from..].iter().zip(&track[from..]).filter(|(a, b)| same(a.midi, b.midi)).count();
            ok as f32 / (clean.len() - from) as f32
        };
        let voiced = clean[from..].iter().filter(|f| f.midi.is_some()).count();
        assert!(voiced > 800, "{voiced}");
        // Without the canceller the drone is tracked in the breaths; with it, the voice alone.
        assert!(share(&raw) < 0.9, "raw {:.3}", share(&raw));
        eprintln!("raw {:.3}, cancelled {:.3}", share(&raw), share(&got));
        assert!(share(&got) >= 0.92, "{:.3} of {} frames match", share(&got), clean.len() - from);
    }

    #[test]
    fn ten_minutes_of_mixed_audio_do_not_diverge() {
        let dur = 600.0;
        let far = playback(dur, 9);
        // The singer sings 3 s in every 10, over the playback.
        let mut near = vec![0.0f32; far.len()];
        let v = tone("v", SR, Timbre::Voice, 3.0, 60.0, |t| 150.0 * (1.0 + 0.01 * (TAU * 5.0 * t).sin()));
        let mut at = 5 * SR as usize;
        while at + v.samples.len() < near.len() {
            for (i, s) in v.samples.iter().enumerate() {
                near[at + i] += s;
            }
            at += 10 * SR as usize;
        }
        let h = room(0.015, 0.12, 21);
        let m = mic(&far, &h, &near);
        let (out, aec) = run(&far, &m, true);
        // Each minute, over its playback-only seconds (no voice for a second around them): the
        // echo stays cancelled, and no second of output is louder than the mic.
        let sec = SR as usize;
        let quiet =
            |k: usize| (k.saturating_sub(1) * sec..((k + 2) * sec).min(near.len())).all(|i| near[i] == 0.0);
        for minute in 0..10 {
            let (mut pm, mut po) = (0.0f32, 0.0f32);
            for k in (minute * 60 + 2)..((minute + 1) * 60).min(out.len() / sec) {
                let span = k * sec..(k + 1) * sec;
                let (a, b) = (power(&m[span.clone()]), power(&out[span]));
                assert!(b <= 2.0 * a, "second {k}: output {b:.2e} over mic {a:.2e}");
                if quiet(k) {
                    pm += a;
                    po += b;
                }
            }
            let drop = 10.0 * (pm / po).log10();
            eprintln!("minute {minute}: {drop:.1} dB");
            assert!(drop >= 10.0, "minute {minute}: {drop:.1} dB");
        }
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(aec.state().converged);
    }
}
