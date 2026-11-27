"""Single-note extraction: slice a clip at onsets, keep monophonic pitched notes.

Freesound "single note" uploads often contain several notes (a scale, three
velocities, a note and its repeat). The model's contract is one note at a known
pitch, so we:

1. resample to 44.1 kHz mono;
2. find note onsets (spectral-flux onset detection, backtracked to the energy
   minimum before each onset so we don't chop the attack);
3. cut [onset_i, onset_{i+1}) -- each at most 4 s -- and trim trailing silence;
4. keep a segment only if pYIN says it's voiced most of the time *and* its f0 is
   stable (median deviation under ~40 cents): that rejects noise, drums, chords
   (pYIN's voicing collapses), glides and tremolo-heavy junk;
5. fade the edges and loudness-normalise.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np

from .audio import TARGET_SR, fade, normalize_loudness, resample
from .labels import PitchEstimate, estimate_pitch

MAX_NOTE_S = 4.0
MIN_NOTE_S = 0.12
SILENCE_DB = -60.0  # relative to the segment's peak
MIN_VOICED = 0.6
MAX_UNSTABLE_CENTS = 40.0
MIN_PEAK = 10 ** (-50 / 20)  # absolute: anything quieter than -50 dBFS is silence


@dataclass
class Note:
    audio: np.ndarray  # 44.1 kHz mono, normalised
    sr: int
    start_s: float  # position in the original clip
    pitch: PitchEstimate
    gain_db: float


@dataclass
class Rejection:
    start_s: float
    reason: str


@dataclass
class SegmentResult:
    notes: list[Note] = field(default_factory=list)
    rejected: list[Rejection] = field(default_factory=list)


def detect_onsets(y: np.ndarray, sr: int) -> np.ndarray:
    """Onset sample positions (always includes the first sound)."""
    import librosa

    hop = 512
    env = librosa.onset.onset_strength(y=y, sr=sr, hop_length=hop)
    on = librosa.onset.onset_detect(
        onset_envelope=env, sr=sr, hop_length=hop, backtrack=True, units="samples", delta=0.2, wait=int(0.1 * sr / hop)
    )
    first = first_sound(y)
    on = np.asarray(sorted(set(int(o) for o in on) | {first}))
    # Merge onsets closer than MIN_NOTE_S (flams, re-triggers of the same attack).
    merged: list[int] = []
    for o in on:
        if o < first:
            continue
        if not merged or o - merged[-1] >= MIN_NOTE_S * sr:
            merged.append(int(o))
    return np.asarray(merged, dtype=int)


def first_sound(y: np.ndarray, rel_db: float = -40.0) -> int:
    peak = np.max(np.abs(y)) if y.size else 0
    if peak == 0:
        return 0
    idx = np.nonzero(np.abs(y) >= peak * 10 ** (rel_db / 20))[0]
    return int(max(0, idx[0] - int(0.005 * TARGET_SR))) if idx.size else 0


def trim_tail(y: np.ndarray, sr: int, rel_db: float = SILENCE_DB) -> np.ndarray:
    """Drop the trailing part once the envelope stays below rel_db of the peak."""
    from .labels import envelope

    env, dt = envelope(y, sr, win_s=0.01, hop_s=0.005)
    if env.max() <= 0:
        return y[:0]
    loud = np.nonzero(env >= env.max() * 10 ** (rel_db / 20))[0]
    end = int((loud[-1] + 1) * dt * sr + 0.01 * sr)
    return y[: min(len(y), end)]


def check_note(seg: np.ndarray, sr: int, expected_midi: int | None = None) -> tuple[PitchEstimate | None, str | None]:
    """Run the pitch checks; returns (pitch, None) if kept, (pitch, reason) if not."""
    if len(seg) < MIN_NOTE_S * sr:
        return None, f"too short ({len(seg) / sr:.2f}s)"
    if np.max(np.abs(seg)) < MIN_PEAK:
        return None, "silent"
    if expected_midi is not None:
        # Known pitch: search +-14 semitones (enough to see octave errors), which
        # makes pYIN several times faster than scanning A0..C8.
        from .labels import midi_to_hz

        p = estimate_pitch(seg, sr, fmin=max(25.0, midi_to_hz(expected_midi - 14)), fmax=min(5000.0, midi_to_hz(expected_midi + 14)))
    else:
        p = estimate_pitch(seg, sr)
    if p.f0_hz is None or p.voiced_fraction < MIN_VOICED:
        return p, f"unpitched/polyphonic (voiced {p.voiced_fraction:.2f})"
    if p.stability_cents is None or p.stability_cents > MAX_UNSTABLE_CENTS:
        return p, f"unstable f0 ({p.stability_cents:.0f} cents)"
    if expected_midi is not None and p.midi is not None:
        # Allow octave errors (pYIN sometimes locks onto 2*f0 / f0/2) but not wrong notes.
        if (p.midi - expected_midi) % 12 not in (0,) and abs(p.midi - expected_midi) > 1:
            return p, f"pitch {p.midi} disagrees with label {expected_midi}"
    return p, None


def finish(seg: np.ndarray, sr: int) -> tuple[np.ndarray, float]:
    return normalize_loudness(fade(seg, sr), sr)


def extract_notes(y: np.ndarray, sr: int, single_note: bool = False, expected_midi: int | None = None) -> SegmentResult:
    """Slice a clip into kept notes + rejections.

    single_note=True (NSynth) skips onset slicing: the file *is* one note, we only
    trim it and verify it's pitched.
    """
    y = resample(y, sr, TARGET_SR)
    sr = TARGET_SR
    res = SegmentResult()
    if y.size == 0 or np.max(np.abs(y)) < MIN_PEAK:
        res.rejected.append(Rejection(0.0, "silent"))
        return res
    starts = [first_sound(y)] if single_note else list(detect_onsets(y, sr))
    bounds = starts + [len(y)]
    for a, b in zip(bounds[:-1], bounds[1:]):
        seg = y[a : min(b, a + int(MAX_NOTE_S * sr))]
        seg = trim_tail(seg, sr)
        pitch, reason = check_note(seg, sr, expected_midi)
        if reason:
            res.rejected.append(Rejection(a / sr, reason))
            continue
        audio, gain = finish(seg, sr)
        res.notes.append(Note(audio, sr, a / sr, pitch, gain))  # type: ignore[arg-type]
    return res
