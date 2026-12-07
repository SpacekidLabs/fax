//! The live effect: an STFT per channel, one fax line per hop (fax#1, fax#4). Left and
//! right each have their own machine (their own phone line and paper). Latency is one
//! frame (`fax::N` samples). Allocates only in `new`.

use crate::fax::{Machine, Settings, BINS, HOP, N};
use realfft::{num_complex::Complex, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const LATENCY: usize = N;
/// AGC smoothing per frame (~100 ms at 48 kHz).
const AGC: f32 = 0.95;

/// A soft ceiling: untouched below 0.9, never past 1.
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * ((a - 0.9) / 0.1).tanh())
    }
}

pub struct Controls {
    pub fax: Settings,
    /// 0..1
    pub mix: f32,
    /// Gain.
    pub output: f32,
}

struct Channel {
    machine: Machine,
    /// Smoothed energy of what went in and what came back (the receiver's AGC).
    sent: f32,
    got: f32,
    input: Vec<f32>,
    acc: Vec<f32>,
    dry: Vec<f32>,
}

pub struct Engine {
    channels: [Channel; 2],
    window: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    frame: Vec<f32>,
    spec: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    re: Vec<f32>,
    im: Vec<f32>,
    mags: Vec<f32>,
    /// Samples since the last frame.
    fill: usize,
    /// Write position in the input ring and the dry delay.
    pos: usize,
    /// Frames run (the editor counts them to know a new line printed).
    pub lines: u64,
}

impl Engine {
    pub fn new(sample_rate: f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(N);
        let inv = planner.plan_fft_inverse(N);
        let scratch_len = fwd.get_scratch_len().max(inv.get_scratch_len());
        let ch = |seed| Channel { machine: Machine::new(sample_rate, seed), sent: 0., got: 0., input: vec![0.; N], acc: vec![0.; N], dry: vec![0.; N] };
        Self {
            channels: [ch(0x2545_f491), ch(0x9e37_79b9)],
            window: (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect(),
            fwd,
            inv,
            frame: vec![0.; N],
            spec: vec![Complex::default(); BINS],
            scratch: vec![Complex::default(); scratch_len],
            re: vec![0.; BINS],
            im: vec![0.; BINS],
            mags: vec![0.; BINS],
            fill: 0,
            pos: 0,
            lines: 0,
        }
    }

    pub fn reset(&mut self) {
        for c in &mut self.channels {
            c.machine.reset();
            c.input.fill(0.);
            c.acc.fill(0.);
            c.dry.fill(0.);
            c.sent = 0.;
            c.got = 0.;
        }
        self.fill = 0;
    }

    pub fn machine(&self, ch: usize) -> &Machine {
        &self.channels[ch].machine
    }

    /// One sample in, one out, per channel (`n` = 1 or 2 channels in use).
    pub fn process(&mut self, x: [f32; 2], n: usize, c: &Controls) -> [f32; 2] {
        let mut y = [0f32; 2];
        for (i, ch) in self.channels.iter_mut().enumerate().take(n) {
            // The ring holds the last N inputs; the dry signal comes out N samples late too.
            let dry = ch.dry[self.pos];
            ch.dry[self.pos] = x[i];
            ch.input[self.pos] = x[i];
            let wet = ch.acc[self.fill];
            y[i] = (dry * (1. - c.mix) + soft(wet) * c.mix) * c.output;
        }
        self.pos = (self.pos + 1) % N;
        self.fill += 1;
        if self.fill == HOP {
            self.fill = 0;
            self.lines += 1;
            for ch in 0..n {
                self.run_frame(ch, &c.fax);
            }
        }
        y
    }

    fn run_frame(&mut self, ch: usize, s: &Settings) {
        let c = &mut self.channels[ch];
        // The output accumulator moves on by one hop.
        c.acc.copy_within(HOP.., 0);
        c.acc[N - HOP..].fill(0.);
        // Oldest input first (pos is the oldest sample in the ring).
        for i in 0..N {
            self.frame[i] = c.input[(self.pos + i) % N] * self.window[i];
        }
        if self.fwd.process_with_scratch(&mut self.frame, &mut self.spec, &mut self.scratch).is_err() {
            return;
        }
        for k in 0..BINS {
            self.re[k] = self.spec[k].re;
            self.im[k] = self.spec[k].im;
        }
        let sent: f32 = self.spec.iter().map(|z| z.norm_sqr()).sum();
        c.machine.frame(&mut self.re, &mut self.im, &mut self.mags, s);
        let got: f32 = self.re.iter().zip(&self.im).map(|(a, b)| a * a + b * b).sum();
        // AGC: the page comes back about as loud as the sound went in (over ~100 ms), so the
        // damage changes the texture, not the level. Never more than +12 dB of make-up.
        c.sent = c.sent * AGC + sent * (1. - AGC);
        c.got = c.got * AGC + got * (1. - AGC);
        let g = if c.got > 1e-9 { (c.sent / c.got).sqrt().min(4.) } else { 1. };
        for k in 0..BINS {
            self.spec[k] = Complex::new(self.re[k] * g, self.im[k] * g);
        }
        self.spec[0].im = 0.;
        self.spec[BINS - 1].im = 0.;
        if self.inv.process_with_scratch(&mut self.spec, &mut self.frame, &mut self.scratch).is_err() {
            return;
        }
        // Hann in and out at 75 % overlap sums to 1.5; realfft's inverse is unscaled (× N).
        let g = 1. / (N as f32 * 1.5);
        for i in 0..N {
            c.acc[i] += self.frame[i] * self.window[i] * g;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: Settings, seconds: f32, input: impl Fn(usize) -> f32) -> (f32, f32) {
        let mut e = Engine::new(48_000.);
        let c = Controls { fax: s, mix: 1., output: 1. };
        let (mut ein, mut eout) = (0f64, 0f64);
        let total = (48_000. * seconds) as usize;
        for t in 0..total {
            let x = input(t);
            let y = e.process([x, x], 2, &c);
            assert!(y[0].is_finite() && y[1].is_finite());
            if t > total / 4 {
                ein += (x * x) as f64;
                eout += (y[0] * y[0]) as f64;
            }
        }
        ((ein.sqrt()) as f32, (eout.sqrt()) as f32)
    }

    fn noise(t: usize) -> f32 {
        let mut r = crate::fax::Rng::new(t as u32 * 2_654_435_761 + 1);
        (r.uniform() - 0.5) * 0.5
    }

    #[test]
    fn dry_mix_is_the_input_one_frame_late() {
        let mut e = Engine::new(48_000.);
        let c = Controls { fax: Settings::default(), mix: 0., output: 1. };
        let mut out = Vec::new();
        for t in 0..4000 {
            out.push(e.process([if t == 100 { 1. } else { 0. }; 2], 2, &c)[0]);
        }
        assert_eq!(out.iter().position(|v| *v == 1.), Some(100 + LATENCY));
    }

    #[test]
    fn fine_dithered_noise_comes_back_at_about_its_level() {
        let s = Settings { dither: 1., resolution: 1., ..Default::default() };
        let (i, o) = run(s, 2., noise);
        let db = 20. * (o / i).log10();
        assert!(db.abs() < 6., "{db} dB");
    }

    #[test]
    fn a_sine_survives_the_trip() {
        let s = Settings { dither: 0.7, resolution: 1., noise: 0.1, ..Default::default() };
        let (i, o) = run(s, 1.5, |t| 0.5 * (t as f32 * 440. / 48_000. * std::f32::consts::TAU).sin());
        let db = 20. * (o / i).log10();
        assert!(db > -9. && db < 6., "{db} dB");
    }

    #[test]
    fn heavy_damage_stays_finite_and_audible() {
        let s = Settings { dither: 0.5, resolution: 0.2, noise: 1., dropouts: 1., skew: 1., feed: 1. };
        let (_, o) = run(s, 2., noise);
        assert!(o > 0.);
    }

    #[test]
    fn silence_stays_quiet_with_a_clean_line() {
        let (_, o) = run(Settings { dither: 1., resolution: 1., ..Default::default() }, 1., |_| 0.);
        assert!(o < 1e-3, "{o}");
    }
}
