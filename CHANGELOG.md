# Changelog

## Unreleased

- The SpaceKidLabs logo in the header, after FAX with a thin line between: orange mark and LABS. The SOUND → PICTURE → PHONE LINE → PAPER → SOUND line is gone; only the version stays, after the logo.

## 0.1.0 (2026-12-09)

The first public release of FAX. It sends your sound down a phone line as a fax and plays back what prints. You only hear what came back, never the screech.

- **LINE:** *FAX* faxes the whole sound. *PHONE* squeezes it through an 8 kHz, 300–3400 Hz phone line first. Switching crossfades.
- **Scanner:** *Dither* (hard threshold to dotted 1-bit grain) and *Resolution* (one dot per sample down to 2.4 kHz).
- **Line damage:** *Line noise*, *Dropouts*, *Skew* and *Paper feed*.
- *Mix* and *Output*. The receiver levels what comes back to about the loudness of what went in.
- Stereo: left and right each get their own line and their own strip of thermal paper, printing as the sound plays.
- 14 factory presets, your own saved with *Save*, and *Random*.
- A resizable window, and a banner when a newer version is out.
- VST3, CLAP and AU (macOS 11 or later, Apple Silicon and Intel). Latency 390 samples at 48 kHz, reported to the host.
