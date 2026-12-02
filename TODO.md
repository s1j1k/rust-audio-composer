# TODO — Rust Audio Composer

## High Priority

- [ ] **Project save/load** — serialize project (tracks, notes, BPM, instruments) to JSON
- [ ] **Undo/redo** — note editing history
- [ ] **Note editing in piano roll** — drag to move/resize notes, delete with key press
- [ ] **Proper note-off recording** — record actual note duration instead of fixed 1-beat length

## Mobile / iPad Interface

- [x] **Remote keyboard (MVP)** — iPhone/iPad web app served by the desktop over local Wi-Fi, WebSocket straight into the audio engine
- [x] **Touch-optimized piano** — multi-touch, glissando, sustain pedal, strike-position velocity, slide-for-pressure, optional accelerometer tap strength (HTTPS)
- [x] **Chain several devices into one long keyboard** (v1: uniform key size, manual ordering)
- [ ] Physical-size calibration across iPhone/iPad models; bezel compensation
- [ ] WebRTC DataChannel transport (LAN-only P2P) and A/B latency measurement
- [ ] Native iOS app (cloud-built) with Bluetooth LE MIDI for Wi-Fi-free playing
- [ ] Show the playhead / tempo on the phone; upload recordings from iPad

## AI / Composition

- [ ] **Cloud LLM integration** — connect OpenAI/Anthropic API for richer instrument descriptions
- [ ] **AI melody suggestions** — generate melodic ideas based on detected key
- [ ] **Smarter key detection** — weight by note duration and beat position
- [ ] **Chord name display** — show full chord names (e.g. "Am7") on piano roll

## Audio Engine

- [x] **Sample-based instruments** — multi-velocity piano and harp (CC0), genre synth presets and drum kits
- [ ] **Lower latency** — audio buffer-size setting, exclusive mode/ASIO, lock-free note queue into the audio thread
- [ ] **Effects chain** — reverb, delay, EQ per track
- [ ] **Audio export** — render project to WAV/MP3
- [ ] **MIDI input / MIDI instrument tracks** — support external MIDI keyboards via the
      midir crate (the "MIDI instrument" entry in Add track is disabled until then; needs a
      MIDI keyboard to test with)
- [x] **Audio tracks & audio clips** — record from the mic, drag/drop or paste sound files,
      Freesound sound browser (loops / one-shots), clip gain, waveform, export
- [ ] Audio clips: stereo, time-stretch to tempo (today they keep their speed), fades,
      reverse, input monitoring with latency compensation, input device picker
- [ ] Sampler **Pads** (trigger different sounds from pads, like a drum rack)
- [ ] **MIDI file import/export**

## Timing

- [x] **Basic quantize** — grid, strength, optional lengths (Ctrl+U)
- [x] **Clip speed** — half / double / ±5%, stretch a clip to N bars
- [x] **Metronome** during playback
- [ ] **Detect the implied beat of a free-time take** — estimate tempo and beat phase from
      note onsets (onset intervals → tempo histogram / autocorrelation, then phase fit), with
      tempo drift over the take; then offer "conform to song tempo" (warp the take onto the
      grid) or "set song tempo from take"
- [ ] Groove quantize (swing / humanize templates) instead of a straight grid

## UI / UX

- [ ] **Zoomable piano roll** — horizontal and vertical zoom
- [ ] **Snap to grid** — quantize note placement to 1/4, 1/8, 1/16 beats
- [ ] **Track colors and renaming** — inline track name editing
- [ ] **Waveform preview** — show rendered waveform per track
- [ ] **Dark/light theme toggle**

## Infrastructure

- [x] **Cross-platform CI** — GitHub Actions builds + tests Windows, macOS (arm64) and
      Linux on every push; pushes to master publish the "snapshot" pre-release
- [ ] **Test the macOS and Linux builds by hand** — only Windows has been tried. Check
      audio output/input (CoreAudio, ALSA/PulseAudio/PipeWire), microphone permission
      prompts on macOS, file dialogs and drag-and-drop on Wayland/X11, the phone remote
- [ ] Signed / notarized builds (Windows SmartScreen, macOS Gatekeeper), app bundle /
      installer (.msi, .dmg, AppImage), Intel Mac build
- [ ] **Unit and integration tests** — audio engine, music theory, project serialization
- [ ] **Plugin architecture** — VST/AU instrument plugins (long-term)

## Future work

- [ ] **Companion / native apps** — a native iOS/iPadOS (and Android) app instead of the
      browser remote: Bluetooth LE MIDI, works without Wi-Fi, maybe a standalone sketchpad
      that syncs ideas into desktop projects
- [ ] Web build (egui runs in the browser via WASM; audio via WebAudio) for trying the app
      without installing it
- [x] Larger stock instrument set — 18 more synth presets, 6 more synthesized kits, and
      four optional FreePats sound packs (CC0 / CC BY)
- [ ] More packs: velocity layers and round-robins from the SFZ files (packs keep one
      sample per key today), sampled 808/909 one-shots from a CC0 source, VCSL orchestral
      and percussion pack, loop/one-shot packs for audio clips
