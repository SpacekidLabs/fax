//! One fax line, end to end (fax#2, fax#3, fax#4).
//!
//! **Scanner** (fax#2): one STFT frame becomes one scanline. The spectrum is spread over
//! `dots` dots (low notes on the left, high on the right, log-spaced), each dot is 1 bit:
//! ink or paper. Dither carries each dot's rounding error to its neighbours, so a dot's
//! loudness turns into how dense the ink is; with no dither it is a hard threshold.
//!
//! **Phone line** (fax#3): the bits are really sent, as an analog fax does: ink and paper
//! are two tones (1900 Hz ± 400 Hz), `K` samples per dot on a virtual 8 kHz phone line,
//! worked out as complex baseband. Line noise, crackle and dropouts are added to the tone,
//! and the receiver hears it again with an FM discriminator. Its clock can drift (skew),
//! so the line it prints is shifted and wraps round: the picture slants.
//!
//! **Printer** (fax#4): every bin takes the ink of the dot it falls in. Ink plays the
//! page's loudness, paper plays nothing; the sound's own phase carries it (the fax only
//! sends the picture). Paper feed: the printer's motor slips, so lines repeat or are skipped.

use std::f32::consts::TAU;

/// STFT size and hop (one scanline per hop).
pub const N: usize = 1024;
pub const HOP: usize = 256;
pub const BINS: usize = N / 2 + 1;
pub const MAX_DOTS: usize = 512;
pub const MIN_DOTS: usize = 12;
/// Line samples per dot on the virtual phone line.
pub const K: usize = 4;
const LINE_RATE: f32 = 8000.;
/// Tone shift for ink vs paper (Hz either side of the carrier).
const DEV: f32 = 400.;
/// How strongly dots crowd the low end (log spacing).
const WARP: f32 = 4.;
/// Lines the printer keeps for paper feed slips.
pub const FEED_LINES: usize = 24;

/// The loudness range the paper shows, in dB under the page's loudest dot.
const RANGE: f32 = 42.;
/// Grey curve: a little more paper than a straight dB scale, so quiet hiss stays light.
const GAMMA: f32 = 1.3;

/// Energy (as a share of the page's loudest) → grey, 0 (paper) .. 1 (ink).
pub fn grey(share: f32) -> f32 {
    if share <= 0. {
        return 0.;
    }
    ((10. * share.log10() + RANGE) / RANGE).clamp(0., 1.).powf(GAMMA)
}

/// Grey → magnitude as a share of the page's loudest (the inverse of `grey`).
pub fn loudness(grey: f32) -> f32 {
    let db = grey.clamp(0., 1.).powf(1. / GAMMA) * RANGE - RANGE;
    10f32.powf(db / 20.)
}

/// Where dot `x` (0..1 across the line) sits in bins.
fn edge(x: f32) -> f32 {
    1. + (BINS as f32 - 2.) * ((WARP * x).exp() - 1.) / (WARP.exp() - 1.)
}

/// Each bin's place across the line, 0..1 (the inverse of `edge`).
pub fn bin_places() -> Vec<f32> {
    (0..BINS)
        .map(|k| {
            if k == 0 {
                return 0.;
            }
            let t = (k as f32 - 1.) / (BINS as f32 - 2.);
            ((1. + t * (WARP.exp() - 1.)).ln() / WARP).clamp(0., 0.999_999)
        })
        .collect()
}

/// Resolution knob (0..1, 1 = Fine) → (dots per line, hops each line is held for).
pub fn resolution(r: f32) -> (usize, usize) {
    let r = r.clamp(0., 1.);
    let dots = (MIN_DOTS as f32 * (MAX_DOTS as f32 / MIN_DOTS as f32).powf(r)).round() as usize;
    let hold = if r >= 0.5 { 1 } else { 1 + ((0.5 - r) * 10.).round() as usize };
    (dots.clamp(MIN_DOTS, MAX_DOTS), hold)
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
        Self { dots: MAX_DOTS, ink: [false; MAX_DOTS] }
    }
}

/// The whole trip for one channel: scanner, phone line, printer. Allocates only in `new`.
pub struct Machine {
    rng: Rng,
    places: Vec<f32>,
    // scanner
    level: f32,
    level_fall: f32,
    err: [f32; MAX_DOTS],
    energy: [f32; MAX_DOTS],
    last_dots: usize,
    held: usize,
    // phone line
    phase: f32,
    prev: (f32, f32),
    drop_left: usize,
    skew_at: f32,
    // printer
    feed: [Line; FEED_LINES],
    feed_pos: usize,
    feed_t: f32,
    feed_target: f32,
    feed_lag: f32,
    /// The line printed last (for the paper on screen), and the two before it.
    pub printed: Line,
    before: [Line; 2],
    /// Each dot's grey as the printer reads it back.
    read: [f32; MAX_DOTS],
    /// Ink loudness the printer plays (a magnitude, like the input's bins).
    pub loudness: f32,
}

impl Machine {
    pub fn new(sample_rate: f32, seed: u32) -> Self {
        let lines_per_second = sample_rate / HOP as f32;
        Self {
            rng: Rng::new(seed),
            places: bin_places(),
            level: 0.,
            // The page's loudness falls back over ~1.5 s.
            level_fall: (-1. / (1.5 * lines_per_second)).exp(),
            err: [0.; MAX_DOTS],
            energy: [0.; MAX_DOTS],
            last_dots: 0,
            held: usize::MAX,
            phase: 0.,
            prev: (1., 0.),
            drop_left: 0,
            skew_at: 0.,
            feed: [Line::default(); FEED_LINES],
            feed_pos: 0,
            feed_t: 0.,
            feed_target: 0.,
            feed_lag: 0.,
            printed: Line::default(),
            before: [Line::default(); 2],
            read: [0.; MAX_DOTS],
            loudness: 0.,
        }
    }

    pub fn reset(&mut self) {
        self.level = 0.;
        self.err = [0.; MAX_DOTS];
        self.held = usize::MAX;
        self.drop_left = 0;
        self.skew_at = 0.;
        self.feed = [Line::default(); FEED_LINES];
        self.printed = Line::default();
        self.before = [Line::default(); 2];
    }

    /// Scanner: bin magnitudes → one 1-bit line.
    pub fn scan(&mut self, mags: &[f32], dots: usize, dither: f32) -> Line {
        if dots != self.last_dots {
            self.err = [0.; MAX_DOTS];
            self.last_dots = dots;
        }
        // Energy per dot (mean of its bins' energy; a dot narrower than a bin reads its bin).
        let mut peak = 0f32;
        for j in 0..dots {
            let a = edge(j as f32 / dots as f32);
            let b = edge((j + 1) as f32 / dots as f32);
            let (lo, hi) = (a.floor() as usize, (b.floor() as usize).max(a.floor() as usize + 1).min(BINS));
            let mut e = 0.;
            for m in &mags[lo..hi] {
                e += m * m;
            }
            let e = e / (hi - lo) as f32;
            self.energy[j] = e;
            peak = peak.max(e);
        }
        // The page's loudness: jumps up to the loudest dot, falls back slowly.
        // Floor ≈ -70 dBFS for a sine, so silence stays blank.
        self.level = (self.level * self.level_fall).max(peak).max(0.0064);
        let mut line = Line { dots, ink: [false; MAX_DOTS] };
        let mut left = 0.;
        for j in 0..dots {
            // How grey the dot is: its loudness on a RANGE dB scale under the page's loudest.
            let v = grey(self.energy[j] / self.level);
            let x = v + dither * (0.5 * left + 0.5 * self.err[j]);
            let ink = x > 0.5;
            let e = (x - if ink { 1. } else { 0. }).clamp(-1., 1.);
            self.err[j] = e;
            left = e;
            line.ink[j] = ink;
        }
        line
    }

    /// Phone line: sends `line` as fax tones and returns what the far end hears.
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
        let mut out = Line { dots, ink: [false; MAX_DOTS] };
        for j in 0..dots {
            out.ink[j] = heard[(j + shift) % dots] > 0.;
        }
        out
    }

    /// Printer: the paper feed picks which received line prints now.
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

    /// One frame: spectrum in (`re`, `im` per bin), returned spectrum written back in place.
    pub fn frame(&mut self, re: &mut [f32], im: &mut [f32], mags: &mut [f32], s: &Settings) {
        let (dots, hold) = resolution(s.resolution);
        for k in 0..BINS {
            mags[k] = re[k].hypot(im[k]);
        }
        mags[0] = 0.;
        self.held = self.held.saturating_add(1);
        let line = if self.held >= hold || self.printed.dots != dots {
            self.held = 0;
            let scanned = self.scan(mags, dots, s.dither);
            let received = self.send(&scanned, s);
            let printed = self.print(received, s.feed);
            self.before = [self.printed, self.before[0]];
            printed
        } else {
            self.printed
        };
        self.printed = line;
        self.loudness = self.level.sqrt();
        self.descreen(&line);
        let loud = self.loudness;
        re[0] = 0.;
        im[0] = 0.;
        for k in 1..BINS {
            let j = ((self.places[k] * line.dots as f32) as usize).min(line.dots - 1);
            if !line.ink[j] {
                re[k] = 0.;
                im[k] = 0.;
                continue;
            }
            let want = loud * loudness(self.read[j]);
            let m = mags[k];
            if m > 1e-6 {
                let g = want / m;
                re[k] *= g;
                im[k] *= g;
            } else {
                // Ink where the sound has nothing (noise on the line): a random phase.
                let t = TAU * self.rng.uniform();
                re[k] = want * t.cos();
                im[k] = want * t.sin();
            }
        }
    }

    /// Reads each dot's grey back from the dots round it (this line and the two before, as
    /// your eye does with a dithered picture). Only inked dots play, at that grey's level.
    fn descreen(&mut self, line: &Line) {
        let dots = line.dots;
        let rows: [&Line; 3] = [line, &self.before[0], &self.before[1]];
        for j in 0..dots {
            let (mut ink, mut n) = (0u32, 0u32);
            for row in rows.iter().filter(|r| r.dots == dots) {
                for jj in j.saturating_sub(1)..=(j + 1).min(dots - 1) {
                    n += 1;
                    ink += row.ink[jj] as u32;
                }
            }
            self.read[j] = ink as f32 / n.max(1) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean() -> Settings {
        Settings { dither: 1., resolution: 1., ..Default::default() }
    }

    #[test]
    fn places_cover_the_line_in_order() {
        let p = bin_places();
        assert_eq!(p.len(), BINS);
        assert!(p.windows(2).skip(1).all(|w| w[1] >= w[0]));
        assert!(p[1] < 0.01 && p[BINS - 1] > 0.99);
        // edge and place agree.
        for k in [2usize, 10, 100, 400] {
            assert!((edge(p[k]) - k as f32).abs() < 0.01, "{k}");
        }
    }

    #[test]
    fn resolution_runs_from_fine_to_coarse() {
        assert_eq!(resolution(1.), (MAX_DOTS, 1));
        let (d, h) = resolution(0.);
        assert_eq!(d, MIN_DOTS);
        assert!(h > 3);
        assert_eq!(resolution(0.6).1, 1);
    }

    #[test]
    fn a_clean_line_arrives_exactly() {
        let mut m = Machine::new(48_000., 7);
        let mut r = Rng::new(3);
        let mut line = Line { dots: 300, ink: [false; MAX_DOTS] };
        for b in line.ink.iter_mut().take(300) {
            *b = r.uniform() > 0.5;
        }
        let got = m.send(&line, &clean());
        assert_eq!(&got.ink[..300], &line.ink[..300]);
    }

    #[test]
    fn line_noise_flips_some_dots_not_all() {
        let mut m = Machine::new(48_000., 7);
        let line = Line { dots: 512, ink: [true; MAX_DOTS] };
        let s = Settings { noise: 1., ..clean() };
        let mut wrong = 0;
        for _ in 0..20 {
            wrong += m.send(&line, &s).ink[..512].iter().filter(|b| !**b).count();
        }
        let share = wrong as f32 / (20. * 512.);
        assert!(share > 0.03 && share < 0.45, "{share}");
    }

    #[test]
    fn skew_slants_the_page() {
        let mut m = Machine::new(48_000., 7);
        let mut line = Line { dots: 100, ink: [false; MAX_DOTS] };
        line.ink[10] = true;
        let s = Settings { skew: 1., ..clean() };
        let first = m.send(&line, &s).ink[..100].iter().position(|b| *b);
        let mut later = first;
        for _ in 0..10 {
            later = m.send(&line, &s).ink[..100].iter().position(|b| *b);
        }
        assert_ne!(first, later);
    }

    #[test]
    fn dither_keeps_quiet_dots_and_threshold_drops_them() {
        // Half the bins loud, half 30 dB down.
        let mut mags = vec![0f32; BINS];
        for (k, m) in mags.iter_mut().enumerate().skip(1) {
            *m = if k % 2 == 0 { 100. } else { 3.2 };
        }
        let count = |dither: f32| {
            let mut m = Machine::new(48_000., 1);
            let mut n = 0;
            for _ in 0..50 {
                n += m.scan(&mags, 512, dither).ink[..512].iter().filter(|b| **b).count();
            }
            n
        };
        assert!(count(1.) > count(0.), "{} {}", count(1.), count(0.));
    }
}
