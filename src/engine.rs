//! The live effect (fax#8): per channel, two fax machines always run:
//!
//! - **FAX**: the waveform at the host rate, 256-sample lines.
//! - **PHONE**: the waveform inside a 300–3400 Hz phone band, resampled to 8 kHz,
//!   64-sample lines.
//!
//! The switch crossfades between them (20 ms), so it never clicks. Both are delayed to the
//! same fixed latency. A slow AGC keeps what comes back about as loud as what went in.
//! Allocates only in `new`.

use crate::fax::{Machine, Settings};

const FAX_LINE: usize = 256;
const PHONE_LINE: usize = 64;
const PHONE_RATE: f32 = 8000.;

pub struct Controls {
    pub fax: Settings,
    /// true = PHONE line.
    pub phone: bool,
    /// 0..1
    pub mix: f32,
    /// Gain.
    pub output: f32,
}

#[derive(Clone)]
struct Biquad([f32; 5], [f32; 4]);
impl Biquad {
    fn new(low_pass: bool, f: f32, rate: f32) -> Self {
        let w = std::f32::consts::TAU * f.min(rate * 0.45) / rate;
        let (c, sn) = (w.cos(), w.sin());
        let alpha = sn / (2. * std::f32::consts::FRAC_1_SQRT_2);
        let (b0, b1, b2) = if low_pass {
            ((1. - c) / 2., 1. - c, (1. - c) / 2.)
        } else {
            ((1. + c) / 2., -(1. + c), (1. + c) / 2.)
        };
        let a0 = 1. + alpha;
        Self(
            [b0 / a0, b1 / a0, b2 / a0, -2. * c / a0, (1. - alpha) / a0],
            [0.; 4],
        )
    }
    fn run(&mut self, x: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.0;
        let [x1, x2, y1, y2] = self.1;
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        self.1 = [x, x1, y, y1];
        y
    }
    fn reset(&mut self) {
        self.1 = [0.; 4];
    }
}

/// The phone band: two low-passes at 3.4 kHz and a high-pass at 300 Hz.
#[derive(Clone)]
struct Band([Biquad; 3]);
impl Band {
    fn new(rate: f32) -> Self {
        Self([
            Biquad::new(true, 3400., rate),
            Biquad::new(true, 3400., rate),
            Biquad::new(false, 300., rate),
        ])
    }
    fn run(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, b| b.run(v))
    }
    fn reset(&mut self) {
        self.0.iter_mut().for_each(Biquad::reset);
    }
}

/// A fixed delay.
struct Delay {
    buf: Vec<f32>,
    pos: usize,
}
impl Delay {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.; n],
            pos: 0,
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        if self.buf.is_empty() {
            return x;
        }
        let y = self.buf[self.pos];
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
        y
    }
    fn reset(&mut self) {
        self.buf.fill(0.);
    }
}

struct Channel {
    fax: Machine,
    phone: Machine,
    band_in: Band,
    band_out: Band,
    /// Where we are between two 8 kHz samples (0..1), and the last two 8 kHz outputs.
    tick: f32,
    up: (f32, f32),
    fax_delay: Delay,
    phone_delay: Delay,
    dry: Delay,
    /// DC blocker state.
    dc: (f32, f32),
    /// AGC: smoothed energy in and out, and the gain.
    sent: f32,
    got: f32,
    gain: f32,
}

pub struct Engine {
    channels: [Channel; 2],
    latency: usize,
    /// 0 = FAX, 1 = PHONE (crossfading between).
    blend: f32,
    blend_step: f32,
    agc_coef: f32,
    step8: f32,
}

impl Engine {
    pub fn new(rate: f32) -> Self {
        let ratio = rate / PHONE_RATE;
        // PHONE: one 64-sample line at 8 kHz plus one 8 kHz sample for the interpolation.
        let phone_latency = ((PHONE_LINE + 1) as f32 * ratio).round() as usize;
        let latency = phone_latency.max(FAX_LINE);
        let ch = |seed: u32| Channel {
            fax: Machine::new(rate, FAX_LINE, seed),
            phone: Machine::new(PHONE_RATE, PHONE_LINE, seed.wrapping_mul(31)),
            band_in: Band::new(rate),
            band_out: Band::new(rate),
            tick: 0.,
            up: (0., 0.),
            fax_delay: Delay::new(latency - FAX_LINE),
            phone_delay: Delay::new(latency - phone_latency),
            dry: Delay::new(latency),
            dc: (0., 0.),
            sent: 0.,
            got: 0.,
            gain: 1.,
        };
        Self {
            channels: [ch(0x2545_f491), ch(0x9e37_79b9)],
            latency,
            blend: 0.,
            blend_step: 1. / (0.02 * rate),
            // AGC over ~300 ms.
            agc_coef: (-1. / (0.3 * rate)).exp(),
            step8: PHONE_RATE / rate,
        }
    }

    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn reset(&mut self) {
        for c in &mut self.channels {
            c.fax.reset();
            c.phone.reset();
            c.band_in.reset();
            c.band_out.reset();
            c.tick = 0.;
            c.up = (0., 0.);
            c.fax_delay.reset();
            c.phone_delay.reset();
            c.dry.reset();
            c.dc = (0., 0.);
            c.sent = 0.;
            c.got = 0.;
            c.gain = 1.;
        }
    }

    /// The machine the switch points at, for the paper on screen.
    pub fn machine(&self, ch: usize) -> &Machine {
        if self.blend >= 0.5 {
            &self.channels[ch].phone
        } else {
            &self.channels[ch].fax
        }
    }

    /// Milliseconds of sound in one line of the machine on screen.
    pub fn line_ms(&self, rate: f32) -> f32 {
        if self.blend >= 0.5 {
            PHONE_LINE as f32 / PHONE_RATE * 1000.
        } else {
            FAX_LINE as f32 / rate * 1000.
        }
    }

    /// One sample in, one out, per channel (`n` = 1 or 2 channels in use).
    pub fn process(&mut self, x: [f32; 2], n: usize, c: &Controls) -> [f32; 2] {
        let target = if c.phone { 1. } else { 0. };
        self.blend = if self.blend < target {
            (self.blend + self.blend_step).min(target)
        } else {
            (self.blend - self.blend_step).max(target)
        };
        let mut y = [0f32; 2];
        for (i, ch) in self.channels.iter_mut().enumerate().take(n) {
            let xi = x[i];
            // FAX
            let fax = ch.fax_delay.run(ch.fax.process(xi, &c.fax));
            // PHONE: band-limit, take every 8 kHz tick, run the machine, interpolate back up.
            let banded = ch.band_in.run(xi);
            ch.tick += self.step8;
            if ch.tick >= 1. {
                ch.tick -= 1.;
                let v = ch.phone.process(banded, &c.fax);
                ch.up = (ch.up.1, v);
            }
            let up = ch.up.0 + (ch.up.1 - ch.up.0) * ch.tick;
            let phone = ch.phone_delay.run(ch.band_out.run(up));
            let wet = fax * (1. - self.blend) + phone * self.blend;
            // DC blocker (a hard threshold has a little DC in quiet parts).
            let w = wet - ch.dc.0 + 0.995 * ch.dc.1;
            ch.dc = (wet, w);
            let dry = ch.dry.run(xi);
            // AGC: what came back, about as loud as what went in; never more than ±12 dB.
            ch.sent = ch.sent * self.agc_coef + dry * dry * (1. - self.agc_coef);
            ch.got = ch.got * self.agc_coef + w * w * (1. - self.agc_coef);
            let want = if ch.got > 1e-10 {
                (ch.sent / ch.got).sqrt().clamp(0.25, 4.)
            } else {
                ch.gain
            };
            ch.gain += (want - ch.gain) * 0.0005;
            y[i] = (dry * (1. - c.mix) + soft(w * ch.gain) * c.mix) * c.output;
        }
        y
    }
}

/// A soft ceiling: untouched below 0.9, never past 1.
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * ((a - 0.9) / 0.1).tanh())
    }
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
mod tests {
    use super::*;

    fn run(
        phone: bool,
        s: Settings,
        seconds: f32,
        input: impl Fn(usize) -> f32,
    ) -> (f32, f32, f32) {
        let mut e = Engine::new(48_000.);
        let lat = e.latency();
        let c = Controls {
            fax: s,
            phone,
            mix: 1.,
            output: 1.,
        };
        let total = (48_000. * seconds) as usize;
        let (mut ein, mut eout, mut cross) = (0f64, 0f64, 0f64);
        let mut ys = Vec::with_capacity(total);
        for t in 0..total {
            let y = e.process([input(t), input(t)], 2, &c);
            assert!(y[0].is_finite() && y[1].is_finite());
            ys.push(y[0]);
        }
        for t in total / 4..total {
            let x = input(t - lat) as f64;
            ein += x * x;
            eout += (ys[t] * ys[t]) as f64;
            cross += x * ys[t] as f64;
        }
        (
            ein.sqrt() as f32,
            eout.sqrt() as f32,
            (cross / (ein.sqrt() * eout.sqrt()).max(1e-9)) as f32,
        )
    }

    fn noise(t: usize) -> f32 {
        let mut r = crate::fax::Rng::new((t as u32).wrapping_mul(2_654_435_761).wrapping_add(1));
        (r.uniform() - 0.5) * 0.5
    }

    fn chord(t: usize) -> f32 {
        let tt = t as f32 / 48_000.;
        [220., 277.18, 329.63]
            .iter()
            .map(|f| (std::f32::consts::TAU * f * tt).sin())
            .sum::<f32>()
            * 0.2
    }

    #[test]
    fn latency_is_fixed_and_the_dry_lines_up() {
        let mut e = Engine::new(48_000.);
        assert_eq!(e.latency(), 390);
        assert_eq!(Engine::new(44_100.).latency(), 358);
        assert_eq!(Engine::new(22_050.).latency(), 256);
        let c = Controls {
            fax: Settings::default(),
            phone: false,
            mix: 0.,
            output: 1.,
        };
        let out: Vec<f32> = (0..2000)
            .map(|t| e.process([if t == 100 { 1. } else { 0. }; 2], 2, &c)[0])
            .collect();
        assert_eq!(out.iter().position(|v| *v == 1.), Some(100 + 390));
    }

    #[test]
    fn a_clean_fax_keeps_the_sound_in_time() {
        let (_, _, corr) = run(
            false,
            Settings {
                dither: 1.,
                resolution: 1.,
                ..Default::default()
            },
            1.5,
            chord,
        );
        assert!(corr > 0.8, "{corr}");
    }

    #[test]
    fn a_clean_phone_keeps_the_sound_in_time() {
        // A chord inside the phone band; the band's filters shift its phase, so allow a few
        // samples' lag.
        let x = |t: usize| {
            [700., 900., 1200.]
                .iter()
                .map(|f| (std::f32::consts::TAU * f * t as f32 / 48_000.).sin())
                .sum::<f32>()
                * 0.2
        };
        let mut e = Engine::new(48_000.);
        let lat = e.latency();
        let c = Controls {
            fax: Settings {
                dither: 1.,
                resolution: 1.,
                ..Default::default()
            },
            phone: true,
            mix: 1.,
            output: 1.,
        };
        let ys: Vec<f32> = (0..72_000).map(|t| e.process([x(t); 2], 2, &c)[0]).collect();
        let best = (0..48)
            .map(|lag| {
                let (mut xy, mut xx, mut yy) = (0f64, 0f64, 0f64);
                for t in 24_000..72_000 {
                    let (a, b) = (x(t - lat - lag) as f64, ys[t] as f64);
                    xy += a * b;
                    xx += a * a;
                    yy += b * b;
                }
                xy / (xx * yy).sqrt()
            })
            .fold(f64::MIN, f64::max);
        assert!(best > 0.7, "{best}");
    }

    #[test]
    fn levels_stay_about_even() {
        for phone in [false, true] {
            for s in [
                Settings {
                    dither: 1.,
                    resolution: 1.,
                    ..Default::default()
                },
                Settings {
                    dither: 0.,
                    resolution: 0.6,
                    ..Default::default()
                },
                Settings {
                    dither: 0.5,
                    resolution: 0.3,
                    noise: 0.8,
                    dropouts: 0.6,
                    skew: 0.6,
                    feed: 0.6,
                },
            ] {
                let (i, o, _) = run(phone, s, 2., noise);
                let db = 20. * (o / i).log10();
                assert!(db.abs() < 6., "phone {phone} {s:?}: {db} dB");
            }
        }
    }

    #[test]
    fn silence_stays_quiet() {
        for phone in [false, true] {
            for dither in [0., 1.] {
                let (_, o, _) = run(
                    phone,
                    Settings {
                        dither,
                        resolution: 1.,
                        ..Default::default()
                    },
                    1.,
                    |_| 0.,
                );
                assert!(o < 0.05, "phone {phone} dither {dither}: {o}");
            }
        }
    }

    #[test]
    fn switching_does_not_jump() {
        let mut e = Engine::new(48_000.);
        let mut c = Controls {
            fax: Settings {
                dither: 1.,
                resolution: 1.,
                ..Default::default()
            },
            phone: false,
            mix: 1.,
            output: 1.,
        };
        let mut prev = 0f32;
        let mut worst = 0f32;
        for t in 0..48_000 {
            c.phone = (t / 6000) % 2 == 1;
            let y = e.process([chord(t); 2], 2, &c)[0];
            if t > 4800 {
                worst = worst.max((y - prev).abs());
            }
            prev = y;
        }
        assert!(worst < 0.5, "{worst}");
    }
}
