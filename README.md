# FAX

A SpaceKidLabs effect: it sends your sound down a phone line as a fax, and plays back what prints.

![FAX](docs/fax-editor.png)

Every slice of sound is scanned as one line of a black-and-white picture: its spectrum, low notes on the left, high on the right. The line goes down a simulated phone line as real fax tones, the far end hears them again and prints the line on thermal paper, and the printed line is turned back into sound. You only hear what came back, never the screech.

- **Scanner:** *Dither* goes from a hard threshold (gated, robotic) to dotted dither (grainy but full). *Resolution* goes from Fine (512 dots a line) down to twelve blocky dots, held over several lines.
- **Phone line:** *Line noise* (hiss and crackle → speckles), *Dropouts* (the line cuts out and the receiver loses its place), *Skew* (the receiver's clock drifts, so the page slants and the pitch slides round), *Paper feed* (the motor slips, so lines repeat or are skipped).
- **Out:** *Mix* and *Output*. The receiver levels the page to about the loudness of what went in, so the damage changes the texture, not the volume.
- Left and right each have their own line and their own strip of paper.
- Presets: 13 factory ones; *Save* keeps your own, *Random* rolls a new line.

Formats: VST3, CLAP and AU (macOS); VST3 and CLAP (Windows test builds). Latency: 1024 samples, reported to the host.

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
