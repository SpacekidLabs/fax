//! Presets (fax#6). Factory ones are built in; Save writes the user's own as small JSON
//! files (same scheme as FERRO).

use crate::FaxParams;
use nih_plug::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    #[serde(skip)]
    pub name: &'static str,
    /// The PHONE line (else FAX).
    #[serde(default)]
    pub phone: bool,
    /// Percent, as the knobs show them.
    pub dither: f32,
    pub resolution: f32,
    pub noise: f32,
    pub dropouts: f32,
    pub skew: f32,
    pub feed: f32,
    pub mix: f32,
    pub output_db: f32,
}

#[allow(clippy::too_many_arguments)]
const fn q(
    name: &'static str,
    phone: bool,
    dither: f32,
    resolution: f32,
    noise: f32,
    dropouts: f32,
    skew: f32,
    feed: f32,
) -> Preset {
    Preset {
        name,
        phone,
        dither,
        resolution,
        noise,
        dropouts,
        skew,
        feed,
        mix: 100.,
        output_db: 0.,
    }
}

const FAX: bool = false;
const PHONE: bool = true;

pub const FACTORY: &[Preset] = &[
    q("Office", FAX, 80., 100., 6., 0., 0., 0.),
    q("Fine mode", FAX, 100., 100., 0., 0., 0., 0.),
    q("Hard copy", FAX, 0., 100., 0., 0., 0., 0.),
    q("Thermal grain", FAX, 45., 85., 12., 0., 0., 0.),
    q("Standard mode", FAX, 70., 55., 5., 0., 0., 0.),
    q("Twelve dots", FAX, 20., 0., 4., 0., 0., 0.),
    q("Slanted page", FAX, 80., 95., 8., 0., 55., 0.),
    q("Paper jam", FAX, 70., 90., 10., 10., 0., 70.),
    q("Lost sync", FAX, 60., 80., 30., 70., 60., 15.),
    q("Collect call", PHONE, 100., 100., 4., 0., 0., 0.),
    q("Hold music", PHONE, 0., 90., 6., 0., 0., 0.),
    q("Long distance", PHONE, 75., 80., 40., 12., 0., 0.),
    q("Storm on the line", PHONE, 60., 70., 80., 45., 15., 20.),
    q("Crossed wires", PHONE, 60., 85., 15., 8., 45., 15.),
];

/// What the knobs say now, as a preset.
pub fn capture(p: &FaxParams) -> Preset {
    Preset {
        name: "",
        phone: p.line.value() == crate::LineKind::Phone,
        dither: p.dither.value(),
        resolution: p.resolution.value(),
        noise: p.noise.value(),
        dropouts: p.dropouts.value(),
        skew: p.skew.value(),
        feed: p.feed.value(),
        mix: p.mix.value(),
        output_db: util::gain_to_db(p.output.value()),
    }
}

/// Sets every knob to the preset's (through the host, so it can be undone).
pub fn apply(setter: &ParamSetter, p: &FaxParams, q: &Preset) {
    let set = |param: &FloatParam, v: f32| {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, v);
        setter.end_set_parameter(param);
    };
    setter.begin_set_parameter(&p.line);
    setter.set_parameter(
        &p.line,
        if q.phone {
            crate::LineKind::Phone
        } else {
            crate::LineKind::Fax
        },
    );
    setter.end_set_parameter(&p.line);
    set(&p.dither, q.dither);
    set(&p.resolution, q.resolution);
    set(&p.noise, q.noise);
    set(&p.dropouts, q.dropouts);
    set(&p.skew, q.skew);
    set(&p.feed, q.feed);
    set(&p.mix, q.mix);
    set(&p.output, util::db_to_gain(q.output_db));
}

const EXTENSION: &str = "faxpreset";
const MAX_FILE: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    name: String,
    #[serde(flatten)]
    preset: Preset,
}

pub fn to_json(name: &str, p: &Preset) -> String {
    serde_json::to_string_pretty(&File {
        format: "fax-preset".into(),
        version: 1,
        name: name.into(),
        preset: p.clone(),
    })
    .unwrap_or_default()
}

pub fn from_json(text: &str) -> Option<(String, Preset)> {
    let f: File = serde_json::from_str(text).ok()?;
    let p = f.preset;
    let ok = f.format == "fax-preset"
        && [
            p.dither,
            p.resolution,
            p.noise,
            p.dropouts,
            p.skew,
            p.feed,
            p.mix,
            p.output_db,
        ]
        .iter()
        .all(|v| v.is_finite());
    ok.then_some((f.name, p))
}

pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub preset: Preset,
}

/// An absolute path from the environment.
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The home folder other hosts see. A sandboxed Mac host (GarageBand) sets HOME to its
/// container, `~/Library/Containers/<app>/Data`; presets saved there would not show up in any
/// other host, so the real home is used whenever the sandbox lets the plugin see its
/// `Library/Audio`.
fn mac_home(home: PathBuf) -> PathBuf {
    let in_container = home.ends_with("Data")
        && home
            .ancestors()
            .nth(2)
            .is_some_and(|c| c.ends_with("Library/Containers"));
    match home.ancestors().nth(4) {
        Some(real) if in_container && real.join("Library/Audio").is_dir() => real.to_path_buf(),
        _ => home,
    }
}

/// The data folder other hosts see. Inside a Flatpak, XDG_DATA_HOME is the app's own
/// `~/.var/app/<id>/data`; presets saved there would not show up in other hosts, so the
/// host's folder is used whenever the sandbox lets the plugin see it.
fn linux_data_home() -> Option<PathBuf> {
    let home_data = || env_path("HOME").map(|h| h.join(".local/share"));
    if std::env::var_os("FLATPAK_ID").is_some() {
        if let Some(host) = env_path("HOST_XDG_DATA_HOME")
            .or_else(home_data)
            .filter(|d| d.is_dir())
        {
            return Some(host);
        }
    }
    env_path("XDG_DATA_HOME").or_else(home_data)
}

/// Windows can't make a file whose name up to the first dot is CON, PRN, AUX, NUL, COM1–COM9
/// or LPT1–LPT9, whatever follows; such a name gets a `_` in front.
fn windows_safe(stem: &str) -> String {
    let first = stem.split('.').next().unwrap_or_default();
    let first = first.trim_end().to_ascii_uppercase();
    let numbered = first.len() == 4
        && (first.starts_with("COM") || first.starts_with("LPT"))
        && matches!(first.as_bytes()[3], b'1'..=b'9');
    if numbered || matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        format!("_{stem}")
    } else {
        stem.to_owned()
    }
}

/// `~/Library/Audio/Presets/SpaceKidLabs/FAX` on macOS,
/// `%APPDATA%\Audio\Presets\SpaceKidLabs\FAX` on Windows,
/// `~/.local/share/SpaceKidLabs/FAX/Presets` elsewhere.
fn user_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        env_path("HOME").map(|h| mac_home(h).join("Library/Audio/Presets/SpaceKidLabs/FAX"))
    } else if cfg!(target_os = "windows") {
        env_path("APPDATA")
            .or_else(|| env_path("USERPROFILE").map(|u| u.join("AppData").join("Roaming")))
            .map(|a| {
                a.join("Audio")
                    .join("Presets")
                    .join("SpaceKidLabs")
                    .join("FAX")
            })
    } else {
        linux_data_home().map(|d| d.join("SpaceKidLabs/FAX/Presets"))
    }
}

/// The user's own presets.
pub struct Library {
    dir: Option<PathBuf>,
    pub entries: Vec<Entry>,
}

impl Library {
    pub fn user() -> Self {
        Self::at_dir(user_folder())
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self::at_dir(Some(dir.into()))
    }

    fn at_dir(dir: Option<PathBuf>) -> Self {
        let mut l = Self {
            dir,
            entries: Vec::new(),
        };
        l.refresh();
        l
    }

    pub fn refresh(&mut self) {
        self.entries.clear();
        let Some(files) = self.dir.as_ref().and_then(|d| fs::read_dir(d).ok()) else {
            return;
        };
        for path in files.flatten().map(|f| f.path()) {
            let ok = path.extension().is_some_and(|e| e == EXTENSION)
                && fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            if let Some((name, preset)) = ok
                .then(|| fs::read_to_string(&path).ok().and_then(|t| from_json(&t)))
                .flatten()
            {
                self.entries.push(Entry { name, path, preset });
            }
        }
        self.entries.sort_by_key(|e| e.name.to_lowercase());
    }

    /// The file for this name: the one it has, or the first free one. Different names can ask for the
    /// same file ("a?b" and "a_b"); the second one gets a number, so neither is lost.
    fn path_for(&self, dir: &Path, name: &str, file: &str) -> PathBuf {
        if let Some(e) = self.entries.iter().find(|e| e.name == name && e.path.parent() == Some(dir)) {
            return e.path.clone();
        }
        let lower = |p: &Path| p.to_string_lossy().to_lowercase();
        let mut n = 1;
        loop {
            let path = dir.join(if n == 1 { format!("{file}.{EXTENSION}") } else { format!("{file} {n}.{EXTENSION}") });
            if !path.exists() {
                return path;
            }
            // Only the case differs: on most Macs and on Windows that is the same file.
            let same = |e: &&Entry| lower(&e.path) == lower(&path) && e.name.to_lowercase() == name.to_lowercase();
            if let Some(e) = self.entries.iter().find(same) {
                return e.path.clone();
            }
            n += 1;
        }
    }

    /// Saves (replacing one of the same name); returns its index.
    pub fn save(&mut self, name: &str, p: &Preset) -> Option<usize> {
        let name: String = name
            .trim()
            .trim_end_matches('*')
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        if name.is_empty() {
            return None;
        }
        let file: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let file = file.trim();
        let file = if cfg!(windows) {
            windows_safe(file)
        } else {
            file.to_owned()
        };
        let dir = self.dir.clone()?;
        self.refresh();
        let path = self.path_for(&dir, &name, &file);
        // Written beside the target first, so a failed save leaves the old file whole.
        let partial = path.with_extension("partial");
        let saved = fs::create_dir_all(&dir)
            .and_then(|_| fs::write(&partial, to_json(&name, p)))
            .and_then(|_| fs::rename(&partial, &path));
        if saved.is_err() {
            let _ = fs::remove_file(&partial);
            return None;
        }
        self.refresh();
        self.entries.iter().position(|e| e.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Controls, Engine};
    use crate::fax::{Rng, Settings};

    #[test]
    fn windows_reserved_names_get_a_prefix() {
        assert_eq!(windows_safe("con"), "_con");
        assert_eq!(windows_safe("Nul.old"), "_Nul.old");
        assert_eq!(windows_safe("COM7"), "_COM7");
        assert_eq!(windows_safe("COM0"), "COM0");
        assert_eq!(windows_safe("Console"), "Console");
        assert_eq!(windows_safe("Ñandú"), "Ñandú");
    }

    #[test]
    fn a_mac_sandbox_container_leads_back_to_the_real_home() {
        let real = std::env::temp_dir().join(format!("skl-home-{}", std::process::id()));
        let container = real.join("Library/Containers/com.apple.garageband10/Data");
        fs::create_dir_all(&container).unwrap();
        assert_eq!(mac_home(container.clone()), container, "no Library/Audio to see");
        fs::create_dir_all(real.join("Library/Audio")).unwrap();
        assert_eq!(mac_home(container), real);
        assert_eq!(mac_home(real.clone()), real);
        let _ = fs::remove_dir_all(&real);
    }

    /// A preset's sound on a noisy chord: a few numbers that describe it.
    fn sound(p: &Preset) -> Vec<f32> {
        let mut e = Engine::new(48_000.);
        let c = Controls {
            phone: p.phone,
            fax: Settings {
                dither: p.dither / 100.,
                resolution: p.resolution / 100.,
                noise: p.noise / 100.,
                dropouts: p.dropouts / 100.,
                skew: p.skew / 100.,
                feed: p.feed / 100.,
            },
            mix: p.mix / 100.,
            output: util::db_to_gain(p.output_db),
        };
        let mut r = Rng::new(9);
        let mut out = Vec::new();
        for t in 0..48_000 {
            let tt = t as f32 / 48_000.;
            let x = [220., 330., 440.]
                .iter()
                .map(|f| (std::f32::consts::TAU * f * tt).sin())
                .sum::<f32>()
                * 0.15
                + (r.uniform() - 0.5) * 0.05;
            let y = e.process([x, x], 2, &c)[0];
            assert!(y.is_finite());
            if t > 12_000 && t % 64 == 0 {
                out.push(y);
            }
        }
        out
    }

    #[test]
    fn factory_presets_all_sound_and_differ() {
        let sounds: Vec<Vec<f32>> = FACTORY.iter().map(sound).collect();
        for (i, a) in sounds.iter().enumerate() {
            let rms = (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
            assert!(rms > 0.01, "{} is silent ({rms})", FACTORY[i].name);
            for (j, b) in sounds.iter().enumerate().skip(i + 1) {
                let diff: f32 = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum();
                assert!(
                    diff > 1.,
                    "{} and {} sound the same",
                    FACTORY[i].name,
                    FACTORY[j].name
                );
            }
        }
        let mut names: Vec<_> = FACTORY.iter().map(|q| q.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), FACTORY.len());
    }

    #[test]
    fn a_preset_survives_json_and_saving() {
        let dir = std::env::temp_dir().join(format!("fax-presets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut lib = Library::at(&dir);
        let p = Preset {
            name: "",
            ..FACTORY[12].clone()
        };
        let i = lib.save("My line*", &p).unwrap();
        assert_eq!(lib.entries[i].name, "My line");
        assert_eq!(lib.entries[i].preset, p);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn junk_files_are_ignored() {
        assert!(from_json("{}").is_none());
        assert!(from_json(r#"{"format":"ferro-preset","version":1,"name":"x"}"#).is_none());
    }

    /// fax#17: "a?b" and "a_b" are the same file name.
    #[test]
    fn names_that_share_a_file_name_are_both_kept() {
        let dir = std::env::temp_dir().join(format!("skl-clash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut l = Library::at(&dir);
        let names = |l: &Library| l.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        for name in ["a_b", "a?b", "a*b"] {
            let i = l.save(name, &FACTORY[0]).unwrap();
            assert_eq!(l.entries[i].name, name);
        }
        assert_eq!(l.entries.len(), 3, "{:?}", names(&l));
        // The same name again replaces its own, and nothing else.
        for name in ["a?b", "a_b", "a*b"] {
            let i = l.save(name, &FACTORY[1]).unwrap();
            let (e, wanted) = (&l.entries[i], FACTORY[1].clone());
            assert_eq!((e.name.as_str(), &e.preset), (name, &Preset { name: e.preset.name.clone(), ..wanted }));
        }
        assert_eq!(l.entries.len(), 3, "{:?}", names(&l));
        fs::remove_dir_all(&dir).unwrap();
    }
}
