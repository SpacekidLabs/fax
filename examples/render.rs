//! Renders every factory preset on a short test loop to WAVs, for ear tests:
//!     cargo run --release --example render -- <out folder> [input.wav]
//! The input (16-bit or float WAV, mono or stereo) is optional; without it a drum-and-chord
//! loop is made up.
use fax::engine::{Controls, Engine};
use fax::fax::Settings;
use fax::presets::FACTORY;
use std::{fs, path::PathBuf};

pub fn read_wav(path: &str) -> (Vec<[f32; 2]>, u32) {
    let b = fs::read(path).expect("input wav");
    let (mut i, mut ch, mut rate, mut bits, mut fmt) = (12, 2u16, 48_000u32, 16u16, 1u16);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let d = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " {
            fmt = u16::from_le_bytes([d[0], d[1]]);
            ch = u16::from_le_bytes([d[2], d[3]]);
            rate = u32::from_le_bytes(d[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([d[14], d[15]]);
        } else if id == b"data" {
            let w = (bits / 8) as usize;
            let frames = d.len() / (w * ch as usize);
            let s = |k: usize| -> f32 {
                let o = k * w;
                match (fmt, bits) {
                    (3, 32) => f32::from_le_bytes(d[o..o + 4].try_into().unwrap()),
                    (_, 24) => {
                        (i32::from_le_bytes([0, d[o], d[o + 1], d[o + 2]]) >> 8) as f32 / 8_388_608.
                    }
                    (_, 32) => {
                        i32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as f32 / 2_147_483_648.
                    }
                    _ => i16::from_le_bytes([d[o], d[o + 1]]) as f32 / 32768.,
                }
            };
            let out = (0..frames).map(|f| {
                let l = s(f * ch as usize);
                [l, if ch > 1 { s(f * ch as usize + 1) } else { l }]
            });
            return (out.collect(), rate);
        }
        i += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

pub fn write_wav(path: &PathBuf, x: &[[f32; 2]], rate: u32) {
    let mut b = Vec::new();
    let data = (x.len() * 4) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for v in [rate, rate * 4] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for v in [4u16, 16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for f in x {
        for s in f {
            b.extend_from_slice(&((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
        }
    }
    fs::write(path, b).unwrap();
}

fn made_up() -> Vec<[f32; 2]> {
    let mut r = fax::fax::Rng::new(5);
    (0..48_000 * 8)
        .map(|t| {
            let tt = t as f32 / 48_000.;
            let beat = (tt * 2.).fract();
            let half = (tt * 4.).fract();
            let kick = (-(beat * 16.)).exp()
                * (std::f32::consts::TAU * (48. + 110. * (-(beat * 28.)).exp()) * beat).sin();
            let hat = (-(half * 60.)).exp() * (r.uniform() - 0.5) * 0.5;
            let bar = (tt / 2.) as usize % 2;
            let root = [220., 196.][bar];
            let chord: f32 = [1., 1.26, 1.5, 2.]
                .iter()
                .map(|k| (std::f32::consts::TAU * root * k * tt).sin())
                .sum::<f32>()
                * 0.1;
            let v = kick * 0.6 + hat + chord;
            [v, v]
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).expect("out folder"));
    fs::create_dir_all(&out).unwrap();
    let (input, rate) = args
        .get(2)
        .map(|p| read_wav(p))
        .unwrap_or_else(|| (made_up(), 48_000));
    write_wav(&out.join("00 dry.wav"), &input, rate);
    for (i, q) in FACTORY.iter().enumerate() {
        let mut e = Engine::new(rate as f32);
        let c = Controls {
            phone: q.phone,
            fax: Settings {
                dither: q.dither / 100.,
                resolution: q.resolution / 100.,
                noise: q.noise / 100.,
                dropouts: q.dropouts / 100.,
                skew: q.skew / 100.,
                feed: q.feed / 100.,
            },
            mix: q.mix / 100.,
            output: nih_plug::util::db_to_gain(q.output_db),
        };
        let y: Vec<[f32; 2]> = input.iter().map(|x| e.process(*x, 2, &c)).collect();
        let rms =
            |v: &[[f32; 2]]| (v.iter().map(|f| f[0] * f[0]).sum::<f32>() / v.len() as f32).sqrt();
        let peak = y
            .iter()
            .map(|f| f[0].abs().max(f[1].abs()))
            .fold(0., f32::max);
        println!(
            "{:<20} rms {:+5.1} dB vs dry, peak {:.2}",
            q.name,
            20. * (rms(&y) / rms(&input)).log10(),
            peak
        );
        write_wav(&out.join(format!("{:02} {}.wav", i + 1, q.name)), &y, rate);
    }
}
