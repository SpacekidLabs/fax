# FAX

A SpaceKidLabs effect: it sends your sound down a phone line as a fax, and plays back what prints.

![FAX](docs/fax-editor.png)

Every few milliseconds of your sound become one line of a black-and-white picture: the waveform itself, one dot per sample, each dot 1 bit. The line goes down a simulated phone line as real fax tones, the far end hears them again and prints the line on thermal paper, and the printed line is played back. You only hear what came back, never the screech.

- **Line:** *FAX* faxes the whole sound (256-sample lines). *PHONE* squeezes it through an 8 kHz, 300–3400 Hz phone line first (64-sample lines). Switching crossfades.
- **Scanner:** *Dither* goes from a hard threshold (square-wave fuzz) to dotted dither (1-bit grain). *Resolution* goes from one dot per sample down to a 2.4 kHz sample rate.
- **Line damage:** *Line noise* (hiss and crackle flip dots), *Dropouts* (the line cuts out and the receiver loses its place), *Skew* (the receiver's clock drifts, so lines start in the wrong place), *Paper feed* (the motor slips, so lines repeat or are skipped).
- **Out:** *Mix* and *Output*. The receiver levels what comes back to about the loudness of what went in.
- Left and right each have their own line and their own strip of paper.
- Presets: 14 factory ones (9 FAX, 5 PHONE); *Save* keeps your own, *Random* rolls a new line.

Formats: VST3, CLAP and AU (macOS); VST3 and CLAP (Windows test builds). Latency: 390 samples at 48 kHz (358 at 44.1 kHz), reported to the host.

## Build

```bash
cargo xtask bundle fax --release
/usr/bin/python3 scripts/bundle-au.py   # the AU, macOS only
```

Bundles land in `target/bundled`. Copy them to `~/Library/Audio/Plug-Ins/{VST3,CLAP,Components}`.

Ear tests: `cargo run --release --example render -- <folder> [input.wav]` renders every factory preset on a made-up loop (or your WAV).

Screenshots: `cargo build --release --features demo --bin fax-demo`, then `FAX_PRESET="Office" target/release/fax-demo --backend dummy`.

## License

GPL-3.0-or-later. Third-party material: [THIRD_PARTY.md](THIRD_PARTY.md).
