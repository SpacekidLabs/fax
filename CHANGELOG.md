# Changelog

## 0.2.4 (2026-12-30)

Fixes only. The sound is the same, and your projects and presets work as before.

- Clicking, scrolling, typing or closing the window at the exact moment a knob moves can no longer crash the DAW.
- Two presets with almost the same name, such as “a?b” and “a_b”, are now both kept. Before, saving one could replace the other.
- In the AU (Logic Pro, GarageBand, Ableton Live), the DAW now shows the right knob values after a project loads. Before, it could show the ones from before. The sound was right all along.
- In the AU, knob moves from the DAW always arrive. Before, some could get lost while sound was playing, one made just before saving could be missing from the project, and one made just before loading could change the loaded project.
- Removing the plugin while it still has work waiting in the background can no longer crash the DAW. This was mostly a risk in the VST3 on Linux.
- The open window uses less CPU when nothing moves.
- On rare occasions, letters or digits in the window could stay invisible. They now come back by themselves.

## 0.2.3 (2026-12-23)

A fix for the window. The sound is the same.

- The window comes back whole when you close it and open it again. Before, the paper picture was missing.

## 0.2.2 (2026-12-22)

Fixes for the AU (Logic Pro, GarageBand, Ableton Live). The sound is the same.

- The AU opens its window when the VST3 is loaded in the same session (#20). Before, it stayed without a window.
- The AU no longer crashes when a host asks for a control's current value as text.

## 0.2.1 (2026-12-15)

Preset fixes.

- The preset menu scrolls when it is longer than the window. Before, a long list of your own presets ran off the bottom.
- Presets are saved in the same folder in sandboxed hosts (GarageBand) and Flatpak hosts.
- Windows: names like CON or COM1 can be saved.
- A failed save no longer loses the preset.
- The update banner asks for this system's build.

## 0.2.0 (2026-12-14)

A new look.

- The preset name sits in the middle of the top bar, with where you are in the list above it (FACTORY · 3 / 14).
- FAX | PHONE moved up into the top bar, next to the preset.
- Save and Random are now a floppy and a die.
- The knobs show their value with their dots: the dots up to the value light up in the section colour.
- The SpaceKidLabs logo after FAX.
- The macOS installer is signed and notarized by Apple, so macOS opens it without a warning.

## 0.1.1 (2026-12-13)

Buttons work in Cubase (macOS).

- Every button, switch and preset works in Cubase. Cubase didn't pass on a change that started and ended in the same instant, so buttons and presets did nothing there. Now every change stays open a moment, like a short knob turn.
- Cubase also kept the mouse release from the plugin, and buttons act on release. The plugin now notices the button is up and finishes the click itself.
- The first click after working in Live reaches the plugin, and counts once.
- *Output* at the very bottom (-24 dB) is silence.
- The installer removes older copies from your own Plug-Ins folder (~/Library/Audio/Plug-Ins), so your DAW can only load the new one.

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
