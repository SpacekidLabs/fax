//! FAX: sends your sound down a phone line as a fax picture and plays back what prints
//! (VST3 / CLAP / AU).
//!
//! Each slice of the waveform is scanned as one line of a black-and-white picture, sent
//! as fax tones over a simulated phone line, received, printed, and the printed line is
//! played back. Only the sound that comes back is heard. The LINE switch picks a wide fax
//! line or an 8 kHz phone line. See fax.rs and engine.rs.

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::{
    atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
    Arc, RwLock,
};

mod editor;
pub mod engine;
pub mod fax;
pub mod presets;
mod update_check;

use engine::{Controls, Engine};

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0., max: 100. })
        .with_smoother(SmoothingStyle::Linear(30.))
        .with_step_size(0.1)
        .with_unit(" %")
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum LineKind {
    #[name = "Fax"]
    Fax,
    #[name = "Phone"]
    Phone,
}

#[derive(Params)]
pub struct FaxParams {
    /// Wide fax line, or the sound squeezed through an 8 kHz phone line first.
    #[id = "line"]
    pub line: EnumParam<LineKind>,
    /// Hard threshold (0 %) to dotted dither (100 %).
    #[id = "dither"]
    pub dither: FloatParam,
    /// Coarse (0 %) to Fine (100 %).
    #[id = "resolution"]
    pub resolution: FloatParam,
    #[id = "noise"]
    pub noise: FloatParam,
    #[id = "dropouts"]
    pub dropouts: FloatParam,
    #[id = "skew"]
    pub skew: FloatParam,
    #[id = "feed"]
    pub feed: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
    /// The last preset picked, shown in the editor ("*" added once a knob moves).
    #[persist = "preset"]
    pub preset: Arc<RwLock<String>>,
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
}

impl Default for FaxParams {
    fn default() -> Self {
        Self {
            line: EnumParam::new("Line", LineKind::Fax),
            dither: percent("Dither", 70.),
            resolution: percent("Resolution", 100.),
            noise: percent("Line noise", 8.),
            dropouts: percent("Dropouts", 0.),
            skew: percent("Skew", 0.),
            feed: percent("Paper feed", 0.),
            mix: FloatParam::new("Mix", 100., FloatRange::Linear { min: 0., max: 100. })
                .with_smoother(SmoothingStyle::Linear(20.))
                .with_step_size(1.)
                .with_unit(" %"),
            output: FloatParam::new(
                "Output",
                util::db_to_gain(0.),
                FloatRange::Skewed {
                    min: util::db_to_gain(-24.),
                    max: util::db_to_gain(12.),
                    factor: FloatRange::gain_skew_factor(-24., 12.),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.))
            .with_unit(" dB")
            .with_value_to_string(Arc::new(|g| {
                if g <= util::db_to_gain(-24.) * 1.006 {
                    "-inf".into()
                } else {
                    format!("{:.1}", util::gain_to_db(g))
                }
            }))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            preset: Arc::new(RwLock::new("Office".into())),
            editor_state: EguiState::from_size(editor::WIDTH as u32, editor::HEIGHT as u32),
        }
    }
}

/// Dots across a strip of paper on screen.
pub const PAPER_DOTS: usize = 256;
const WORDS: usize = PAPER_DOTS / 32;
/// Lines of paper the editor can show.
pub const PAPER_LINES: usize = 256;

/// The printed paper, written by the audio thread and read by the editor, without locks.
pub struct Shared {
    /// Per channel, per line: PAPER_DOTS bits.
    pub paper: [Vec<AtomicU32>; 2],
    /// Lines printed so far (the newest is `printed - 1`).
    pub printed: AtomicU64,
    pub channels: AtomicU32,
    /// Milliseconds of sound in one line (f32 bits).
    pub line_ms: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        let ring = || {
            (0..PAPER_LINES * WORDS)
                .map(|_| AtomicU32::new(0))
                .collect()
        };
        Self {
            paper: [ring(), ring()],
            printed: AtomicU64::new(0),
            channels: AtomicU32::new(2),
            line_ms: AtomicU32::new(0),
        }
    }
}

impl Shared {
    /// Line `n` (counting from the first ever printed) of channel `ch`, as bits.
    pub fn line(&self, ch: usize, n: u64, out: &mut [bool; PAPER_DOTS]) {
        let base = (n as usize % PAPER_LINES) * WORDS;
        for (w, chunk) in out.chunks_mut(32).enumerate() {
            let bits = self.paper[ch][base + w].load(Relaxed);
            for (b, v) in chunk.iter_mut().enumerate() {
                *v = bits >> b & 1 == 1;
            }
        }
    }

    fn store(&self, ch: usize, n: u64, line: &fax::Line) {
        let base = (n as usize % PAPER_LINES) * WORDS;
        for w in 0..WORDS {
            let mut bits = 0u32;
            for b in 0..32 {
                let px = w * 32 + b;
                let j = (px * line.dots / PAPER_DOTS).min(line.dots - 1);
                if line.ink[j] {
                    bits |= 1 << b;
                }
            }
            self.paper[ch][base + w].store(bits, Relaxed);
        }
    }
}

pub struct Fax {
    params: Arc<FaxParams>,
    shared: Arc<Shared>,
    engine: Engine,
    channels: usize,
    rate: f32,
    seen_lines: u64,
    #[cfg(feature = "demo")]
    demo_t: u64,
}

impl Default for Fax {
    fn default() -> Self {
        Self {
            params: Arc::new(FaxParams::default()),
            shared: Arc::new(Shared::default()),
            engine: Engine::new(48_000.),
            channels: 2,
            rate: 48_000.,
            seen_lines: 0,
            #[cfg(feature = "demo")]
            demo_t: 0,
        }
    }
}

impl Plugin for Fax {
    const NAME: &'static str = "FAX";
    const VENDOR: &'static str = "SpaceKidLabs";
    const URL: &'static str = "https://spacekidlabs.com";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.channels = layout
            .main_output_channels
            .map(|c| c.get() as usize)
            .unwrap_or(2)
            .min(2);
        self.shared.channels.store(self.channels as u32, Relaxed);
        self.rate = buffer_config.sample_rate;
        self.engine = Engine::new(self.rate);
        self.seen_lines = 0;
        context.set_latency_samples(self.engine.latency() as u32);
        // `demo` only: FAX_PRESET=<name> starts on that preset, for screenshots.
        #[cfg(feature = "demo")]
        if let Some(q) = std::env::var("FAX_PRESET")
            .ok()
            .and_then(|n| presets::FACTORY.iter().find(|q| q.name == n))
        {
            *self.params.preset.write().unwrap() = q.name.into();
        }
        true
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let p = &self.params;
        let n = self.channels;
        let phone = p.line.value() == LineKind::Phone;
        for mut frame in buffer.iter_samples() {
            let c = Controls {
                phone,
                fax: fax::Settings {
                    dither: p.dither.smoothed.next() / 100.,
                    resolution: p.resolution.smoothed.next() / 100.,
                    noise: p.noise.smoothed.next() / 100.,
                    dropouts: p.dropouts.smoothed.next() / 100.,
                    skew: p.skew.smoothed.next() / 100.,
                    feed: p.feed.smoothed.next() / 100.,
                },
                mix: p.mix.smoothed.next() / 100.,
                // The bottom of the Output knob (-24 dB) is silence.
                output: match p.output.smoothed.next() {
                    g if g <= util::db_to_gain(-24.) * 1.006 => 0.,
                    g => g,
                },
            };
            let mut x = [0f32; 2];
            for (i, s) in frame.iter_mut().enumerate().take(2) {
                x[i] = *s;
            }
            // `demo` only: a drum-ish loop with a chord in place of the input, for screenshots.
            #[cfg(feature = "demo")]
            {
                self.demo_t += 1;
                let t = self.demo_t as f32 / 48_000.;
                let beat = t * 2.;
                let ph = beat.fract();
                let kick = (-(ph * 18.)).exp()
                    * (std::f32::consts::TAU * (50. + 120. * (-(ph * 30.)).exp()) * ph).sin();
                let chord: f32 = [220., 277.18, 329.63, 440.]
                    .iter()
                    .map(|f| (std::f32::consts::TAU * f * t).sin())
                    .sum::<f32>()
                    * 0.12;
                let v = kick * 0.7 + chord * (0.6 + 0.4 * (t * 0.5).sin());
                x = [v, v * 0.9];
            }
            let y = self.engine.process(x, n, &c);
            for (i, s) in frame.iter_mut().enumerate().take(2) {
                *s = y[i];
            }
            let lines = self.engine.machine(0).lines;
            if lines != self.seen_lines {
                self.seen_lines = lines;
                let k = self.shared.printed.load(Relaxed);
                for ch in 0..n {
                    self.shared.store(ch, k, &self.engine.machine(ch).printed);
                }
                self.shared.printed.store(k + 1, Relaxed);
                self.shared
                    .line_ms
                    .store(self.engine.line_ms(self.rate).to_bits(), Relaxed);
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Fax {
    const CLAP_ID: &'static str = "com.spacekidlabs.fax";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Sends your sound down a fax or phone line and plays back what prints");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Distortion,
        ClapFeature::Glitch,
        ClapFeature::Stereo,
        ClapFeature::Mono,
    ];
}

impl Vst3Plugin for Fax {
    const VST3_CLASS_ID: [u8; 16] = *b"SpKLFaxMachine!!";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Distortion];
}

nih_export_clap!(Fax);
nih_export_vst3!(Fax);

// AU through clap-wrapper (fax#1); scripts/bundle-au.py makes the .component.
#[cfg(target_os = "macos")]
clap_wrapper::export_auv2!();
