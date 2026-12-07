//! The fax machine for one channel (fax#8): the waveform is the picture.
//!
//! **Scanner:** each line of the page is `line_len` samples of sound. Each dot is the
//! level of one sample (or a few, at lower Resolution), as grey: silence is half grey.
//! Each dot is 1 bit, ink or paper. Dither carries each dot's rounding error to the next,
//! so ink density follows the waveform (1-bit audio); with no dither it is a hard threshold
//! (a square wave: fuzz).
//!
//! **Phone line:** the bits are really sent, as an analog fax does: ink and paper are two
//! tones (1900 Hz ± 400 Hz), `K` samples per dot on a virtual 8 kHz phone line, worked out
//! as complex baseband. Line noise, crackle and dropouts are added to the tone, and the
//! receiver hears it again with an FM discriminator. Its clock can drift (skew), so the
//! line it prints is shifted and wraps round.
//!
//! **Printer:** the paper feed can slip (lines repeat or are skipped). The printed line is
//! read back by averaging the dots round each one (more with more dither), and played.
//!
//! Latency: one line. Allocates only in `new`.

use std::f32::consts::TAU;

pub const MAX_DOTS: usize = 512;
pub const MIN_DOTS: usize = 12;
/// Line samples per dot on the virtual phone line.
pub const K: usize = 4;
const LINE_RATE: f32 = 8000.;
/// Tone shift for ink vs paper (Hz either side of the carrier).
const DEV: f32 = 400.;
/// Lines the printer keeps for paper feed slips.
pub const FEED_LINES: usize = 24;
/// Bits of the last line kept for reading back the next.
const TAIL: usize = 8;

/// Resolution knob (0..1, 1 = Fine) → dots per line out of MAX_DOTS.
pub fn resolution(r: f32) -> usize {
    let r = r.clamp(0., 1.);
    ((MIN_DOTS as f32 * (MAX_DOTS as f32 / MIN_DOTS as f32).powf(r)).round() as usize)
        .clamp(MIN_DOTS, MAX_DOTS)
}

/// Dots in a line of `line_len` samples at `rate` and Resolution `r`: Fine = one dot per
/// sample, Coarse = a 2.4 kHz sample rate (any lower and the phone band has nothing left).
pub fn dots_for(r: f32, line_len: usize, rate: f32) -> usize {
    let least = (line_len as f32 * 2400. / rate).ceil().max(4.);
    let most = line_len as f32;
    ((least * (most / least).powf(r.clamp(0., 1.))).round() as usize).clamp(least as usize, line_len)
}

/// A small, allocation-free random source.
#[derive(Clone)]
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    pub fn uniform(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x as f32 / u32::MAX as f32
    }
    /// Roughly normal, mean 0, spread 1.
    pub fn gauss(&mut self) -> f32 {
        (self.uniform() + self.uniform() + self.uniform() + self.uniform() - 2.) * 1.732
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Settings {
    /// 0..1 each.
    pub dither: f32,
    pub resolution: f32,
    pub noise: f32,
    pub dropouts: f32,
    pub skew: f32,
    pub feed: f32,
}

/// One scanline: `dots` bits.
#[derive(Clone, Copy)]
pub struct Line {
    pub dots: usize,
    pub ink: [bool; MAX_DOTS],
}
impl Default for Line {
    fn default() -> Self {
        Self {
            dots: MAX_DOTS,
            ink: [false; MAX_DOTS],
        }
    }
}

/// The phone line and the printer's paper feed.
pub struct Wire {
    rng: Rng,
    phase: f32,
    prev: (f32, f32),
    drop_left: usize,
    skew_at: f32,
    feed: [Line; FEED_LINES],
    feed_pos: usize,
    feed_t: f32,
    feed_target: f32,
    feed_lag: f32,
}

impl Wire {
    pub fn new(seed: u32) -> Self {
        Self {
            rng: Rng::new(seed),
            phase: 0.,
            prev: (1., 0.),
            drop_left: 0,
            skew_at: 0.,
            feed: [Line::default(); FEED_LINES],
            feed_pos: 0,
            feed_t: 0.,
            feed_target: 0.,
            feed_lag: 0.,
        }
    }

    pub fn reset(&mut self) {
        self.drop_left = 0;
        self.skew_at = 0.;
        self.feed = [Line::default(); FEED_LINES];
        self.feed_lag = 0.;
    }

    /// Sends `line` as fax tones and returns what the far end hears.
    pub fn send(&mut self, line: &Line, s: &Settings) -> Line {
        let dots = line.dots;
        let noise = s.noise * s.noise * 1.6;
        let crackle = s.noise * 0.004;
        let drop_rate = s.dropouts.powf(1.5) * 0.3;
        let step = TAU * DEV / LINE_RATE;
        let samples = dots * K;
        if self.drop_left == 0 && self.rng.uniform() < drop_rate {
            // Lost line: 10 % to 150 % of a line goes; the receiver loses its place too.
            self.drop_left = ((0.1 + 1.4 * self.rng.uniform()) * samples as f32) as usize;
            self.skew_at += self.rng.uniform() * dots as f32 * s.skew * 0.5;
        }
        let mut heard = [0f32; MAX_DOTS];
        for (j, h) in heard.iter_mut().enumerate().take(dots) {
            let dir = if line.ink[j] { 1. } else { -1. };
            let mut sum = 0.;
            for _ in 0..K {
                self.phase = (self.phase + dir * step) % TAU;
                let gain = if self.drop_left > 0 {
                    self.drop_left -= 1;
                    0.
                } else {
                    1.
                };
                let (mut re, mut im) = (gain * self.phase.cos(), gain * self.phase.sin());
                if noise > 0. {
                    re += noise * self.rng.gauss();
                    im += noise * self.rng.gauss();
                }
                if crackle > 0. && self.rng.uniform() < crackle {
                    let a = 3. + 6. * self.rng.uniform();
                    let t = TAU * self.rng.uniform();
                    re += a * t.cos();
                    im += a * t.sin();
                }
                // FM discriminator: which way the tone turned since the last sample.
                sum += im * self.prev.0 - re * self.prev.1;
                self.prev = (re, im);
            }
            *h = sum;
        }
        // Skew: the receiver's clock runs fast, so each line starts a little later.
        self.skew_at = (self.skew_at + s.skew * s.skew * dots as f32 * 0.015) % dots as f32;
        let shift = self.skew_at as usize;
        let mut out = Line {
            dots,
            ink: [false; MAX_DOTS],
        };
        for j in 0..dots {
            out.ink[j] = heard[(j + shift) % dots] > 0.;
        }
        out
    }

    /// The paper feed picks which received line prints now.
    pub fn print(&mut self, received: Line, feed: f32) -> Line {
        self.feed_pos = (self.feed_pos + 1) % FEED_LINES;
        self.feed[self.feed_pos] = received;
        if feed <= 0. {
            self.feed_lag = 0.;
            return received;
        }
        // The motor slips: the lag wanders towards a new target every few lines and jumps.
        self.feed_t += 1.;
        if self.feed_t >= 3. + 6. * self.rng.uniform() {
            self.feed_t = 0.;
            self.feed_target = self.rng.uniform() * feed * (FEED_LINES - 2) as f32;
        }
        let speed = 0.25 + 0.75 * self.rng.uniform();
        self.feed_lag += (self.feed_target - self.feed_lag) * speed;
        let lag = (self.feed_lag.round() as usize).min(FEED_LINES - 1);
        self.feed[(self.feed_pos + FEED_LINES - lag) % FEED_LINES]
    }
}

/// Scanner, wire and printer for one channel at one sample rate.
pub struct Machine {
    pub line_len: usize,
    rate: f32,
    wire: Wire,
    input: Vec<f32>,
    output: Vec<f32>,
    pos: usize,
    /// The sound's recent peak (sets the page's contrast), and how fast it falls per sample.
    peak: f32,
    fall: f32,
    peaks: [f32; MAX_DOTS],
    err: f32,
    tail: [f32; TAIL],
    /// The line printed last, and how many have printed.
    pub printed: Line,
    pub lines: u64,
}

impl Machine {
    /// `rate`: the rate this machine runs at; `line_len`: samples per line (≤ MAX_DOTS).
    pub fn new(rate: f32, line_len: usize, seed: u32) -> Self {
        let line_len = line_len.min(MAX_DOTS);
        Self {
            line_len,
            rate,
            wire: Wire::new(seed),
            input: vec![0.; line_len],
            output: vec![0.; line_len],
            pos: 0,
            peak: FLOOR,
            // Contrast falls back over about 50 ms, so the 1-bit hiss drops with the sound.
            fall: (-1. / (0.05 * rate)).exp(),
            peaks: [FLOOR; MAX_DOTS],
            err: 0.,
            tail: [0.; TAIL],
            printed: Line::default(),
            lines: 0,
        }
    }

    pub fn reset(&mut self) {
        self.wire.reset();
        self.input.fill(0.);
        self.output.fill(0.);
        self.pos = 0;
        self.peak = FLOOR;
        self.err = 0.;
        self.tail = [0.; TAIL];
    }

    /// One sample in, one out (one line late).
    pub fn process(&mut self, x: f32, s: &Settings) -> f32 {
        let y = self.output[self.pos];
        self.input[self.pos] = x;
        self.pos += 1;
        if self.pos == self.line_len {
            self.pos = 0;
            self.run_line(s);
        }
        y
    }

    fn run_line(&mut self, s: &Settings) {
        let n = self.line_len;
        let dots = dots_for(s.resolution, n, self.rate);
        let per = n as f32 / dots as f32;
        // Scan.
        let mut line = Line {
            dots,
            ink: [false; MAX_DOTS],
        };
        for j in 0..dots {
            let a = (j as f32 * per) as usize;
            let b = (((j + 1) as f32 * per) as usize).clamp(a + 1, n);
            let v = self.input[a..b].iter().sum::<f32>() / (b - a) as f32;
            self.peak = (self.peak * self.fall.powf(b as f32 - a as f32))
                .max(v.abs())
                .max(FLOOR);
            self.peaks[j] = self.peak;
            let grey = (v / self.peak * 0.5 + 0.5).clamp(0., 1.);
            let q = grey + s.dither * self.err;
            let ink = q > 0.5;
            self.err = q - if ink { 1. } else { 0. };
            line.ink[j] = ink;
        }
        // Send and print.
        let got = self.wire.send(&line, s);
        let printed = self.wire.print(got, s.feed);
        self.printed = printed;
        self.lines += 1;
        // Read back: each dot is the average of the last `width` bits (carrying the tail
        // of the line before), times the contrast it was scanned at.
        let width = 1 + (s.dither * 5.).round() as usize;
        let pd = printed.dots.min(dots);
        let bit = |j: isize, tail: &[f32; TAIL]| -> f32 {
            if j >= 0 {
                if printed.ink[j as usize] {
                    1.
                } else {
                    -1.
                }
            } else {
                tail[(TAIL as isize + j).max(0) as usize]
            }
        };
        let mut level = [0f32; MAX_DOTS];
        for (j, l) in level.iter_mut().enumerate().take(pd) {
            let mut sum = 0.;
            for w in 0..width {
                sum += bit(j as isize - w as isize, &self.tail);
            }
            *l = sum / width as f32 * self.peaks[j];
        }
        for i in 0..n {
            let j = ((i as f32 / per) as usize).min(pd - 1);
            self.output[i] = level[j];
        }
        for t in 0..TAIL {
            self.tail[t] = bit(pd as isize - TAIL as isize + t as isize, &self.tail);
        }
    }
}

/// Quietest contrast (about -60 dBFS), so silence stays near silent.
const FLOOR: f32 = 0.001;

#[cfg(test)]
mod tests {
    use super::*;

    fn clean() -> Settings {
        Settings {
            dither: 1.,
            resolution: 1.,
            ..Default::default()
        }
    }

    #[test]
    fn resolution_runs_from_fine_to_coarse() {
        assert_eq!(resolution(1.), MAX_DOTS);
        assert_eq!(resolution(0.), MIN_DOTS);
        assert_eq!(dots_for(1., 256, 48_000.), 256);
        assert_eq!(dots_for(0., 256, 48_000.), 13);
        assert_eq!(dots_for(0., 64, 8000.), 20);
        assert!(dots_for(0.5, 256, 48_000.) < 80);
    }

    #[test]
    fn a_clean_line_arrives_exactly() {
        let mut w = Wire::new(7);
        let mut r = Rng::new(3);
        let mut line = Line {
            dots: 300,
            ink: [false; MAX_DOTS],
        };
        for b in line.ink.iter_mut().take(300) {
            *b = r.uniform() > 0.5;
        }
        let got = w.send(&line, &clean());
        assert_eq!(&got.ink[..300], &line.ink[..300]);
    }

    #[test]
    fn line_noise_flips_some_dots_not_all() {
        let mut w = Wire::new(7);
        let line = Line {
            dots: 512,
            ink: [true; MAX_DOTS],
        };
        let s = Settings {
            noise: 1.,
            ..clean()
        };
        let mut wrong = 0;
        for _ in 0..20 {
            wrong += w.send(&line, &s).ink[..512].iter().filter(|b| !**b).count();
        }
        let share = wrong as f32 / (20. * 512.);
        assert!(share > 0.03 && share < 0.45, "{share}");
    }

    #[test]
    fn skew_slants_the_page() {
        let mut w = Wire::new(7);
        let mut line = Line {
            dots: 100,
            ink: [false; MAX_DOTS],
        };
        line.ink[10] = true;
        let s = Settings {
            skew: 1.,
            ..clean()
        };
        let first = w.send(&line, &s).ink[..100].iter().position(|b| *b);
        let mut later = first;
        for _ in 0..10 {
            later = w.send(&line, &s).ink[..100].iter().position(|b| *b);
        }
        assert_ne!(first, later);
    }

    #[test]
    fn a_clean_trip_keeps_the_waveform_one_line_late() {
        let mut m = Machine::new(48_000., 256, 1);
        let x = |t: usize| 0.5 * (t as f32 * 220. / 48_000. * TAU).sin();
        let (mut num, mut den) = (0f32, 0f32);
        for t in 0..48_000 {
            let y = m.process(x(t), &clean());
            if t > 4800 {
                let d = x(t - 256);
                num += y * d;
                den += d * d;
            }
        }
        // The read-back averages 6 bits, so a 220 Hz sine comes back nearly whole.
        let fit = num / den;
        assert!(fit > 0.8 && fit < 1.2, "{fit}");
    }

    #[test]
    fn hard_threshold_is_a_square() {
        let mut m = Machine::new(48_000., 256, 1);
        let s = Settings {
            dither: 0.,
            resolution: 1.,
            ..Default::default()
        };
        let mut levels = Vec::new();
        for t in 0..9600 {
            let y = m.process(0.3 * (t as f32 * 110. / 48_000. * TAU).sin(), &s);
            if t > 4800 {
                levels.push(y.abs());
            }
        }
        // Every sample sits at the peak level (±), give or take the slow contrast fall.
        let lo = levels.iter().cloned().fold(f32::MAX, f32::min);
        assert!(lo > 0.25, "{lo}");
    }
}
