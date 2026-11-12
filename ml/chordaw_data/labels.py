"""Weak auto-labels from DSP: pitch, and timbre words in the app's vocabulary.

Why weak labels: hand-labelling thousands of notes isn't practical, and Freesound
tags are inconsistent. Simple, explainable measurements get us most of the way:

    spectral centroid (relative to f0)  -> bright / dark
    attack time (10%->90% of peak)       -> punchy / soft attack / slow swell
    decay rate (T60) + sustain level     -> long / short tail, sustained
    noise fraction + inharmonicity       -> gritty / clean / metallic

They're noisy, which is fine: the diffusion model is trained with condition
dropout (classifier-free guidance), so a wrong word costs a little, a missing word
costs nothing. We also store the raw numbers (`descriptors`) so thresholds can be
re-tuned later without re-processing audio.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass

import numpy as np

# ---------------------------------------------------------------- thresholds
# Tunable; see README "Label thresholds". Centroid ratio = centroid / f0, so a high
# note isn't called "bright" just for being high (a sine has ratio 1, a sawtooth ~10+).
BRIGHT_RATIO, BRIGHT_MIN_HZ = 6.0, 1500.0
DARK_RATIO = 2.5
MIN_HARMONICS_IN_BAND = 4  # fewer than this below the source's Nyquist: skip brightness/texture
MIN_PARTIALS = 3  # strong overtone peaks needed before calling something metallic/clean
PUNCHY_ATTACK_S, SOFT_ATTACK_S, SWELL_ATTACK_S = 0.015, 0.08, 0.3
LONG_T60_S, SHORT_T60_S = 1.5, 0.4
SUSTAINED_RATIO = 0.5  # level at 75% of the note vs peak (linear amplitude)
GRITTY_NOISE, CLEAN_NOISE = 0.35, 0.12
CLEAN_INHARM, METALLIC_INHARM = 0.03, 0.1
LOW_MIDI, HIGH_MIDI = 48, 76  # below C3 = low register, above E5 = high


# ---------------------------------------------------------------- pitch
def hz_to_midi(f0: float) -> float:
    return 69.0 + 12.0 * np.log2(f0 / 440.0)


def midi_to_hz(m: float) -> float:
    return 440.0 * 2.0 ** ((m - 69.0) / 12.0)


NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]


def midi_to_name(m: int) -> str:
    return f"{NOTE_NAMES[m % 12]}{m // 12 - 1}"


@dataclass
class PitchEstimate:
    f0_hz: float | None
    midi: int | None
    cents: float | None  # offset from the nearest semitone
    voiced_fraction: float
    stability_cents: float | None  # median abs deviation of f0 over the note
    confidence: float  # mean voiced probability on voiced frames

    def as_dict(self) -> dict:
        return asdict(self)


ANALYSIS_SR = 22_050  # pYIN on a 22.05 kHz copy: plenty for f0 <= 4.2 kHz, 2x faster


def estimate_pitch(y: np.ndarray, sr: int, fmin: float = 27.5, fmax: float = 4186.0) -> PitchEstimate:
    """pYIN (probabilistic YIN, via librosa) over the note's active frames.

    pYIN gives a per-frame f0 plus a voiced probability; we ignore the first 30 ms
    (attack transients wobble) and the quiet release tail (-30 dB), then summarise.
    """
    import librosa

    from .audio import resample

    x = resample(y, sr, ANALYSIS_SR) if sr != ANALYSIS_SR else y
    if len(x) < 2048:
        x = np.pad(x, (0, 2048 - len(x)))
    hop = 256
    f0, voiced, vprob = librosa.pyin(
        x, fmin=fmin, fmax=fmax, sr=ANALYSIS_SR, frame_length=2048, hop_length=hop, center=True
    )
    rms = librosa.feature.rms(y=x, frame_length=2048, hop_length=hop, center=True)[0]
    n = min(len(f0), len(rms))
    f0, voiced, vprob, rms = f0[:n], voiced[:n], vprob[:n], rms[:n]
    active = rms >= rms.max() * 10 ** (-30 / 20) if rms.max() > 0 else np.zeros(n, bool)
    skip = int(0.03 * ANALYSIS_SR / hop)
    active[:skip] = False
    if not active.any():
        active = rms > 0
    sel = active & voiced & np.isfinite(f0)
    voiced_fraction = float(sel.sum() / max(1, active.sum()))
    if sel.sum() < 3:
        return PitchEstimate(None, None, None, voiced_fraction, None, 0.0)
    f = f0[sel]
    med = float(np.median(f))
    dev = 1200 * np.abs(np.log2(f / med))
    m = hz_to_midi(med)
    return PitchEstimate(
        f0_hz=med,
        midi=int(round(m)),
        cents=float(100 * (m - round(m))),
        voiced_fraction=voiced_fraction,
        stability_cents=float(np.median(dev)),
        confidence=float(np.mean(vprob[sel])),
    )


# ---------------------------------------------------------------- envelope
def envelope(y: np.ndarray, sr: int, win_s: float = 0.005, hop_s: float = 0.001) -> tuple[np.ndarray, float]:
    """RMS envelope with ~1 ms resolution (fine enough for 5 ms attacks)."""
    win, hop = max(1, int(sr * win_s)), max(1, int(sr * hop_s))
    if len(y) < win:
        return np.array([np.sqrt(np.mean(y**2))]), hop / sr
    sq = np.concatenate([[0.0], np.cumsum(y.astype(np.float64) ** 2)])
    starts = np.arange(0, len(y) - win + 1, hop)
    env = np.sqrt((sq[starts + win] - sq[starts]) / win)
    return env, hop / sr


def attack_time(y: np.ndarray, sr: int) -> float:
    """Seconds from 10% to 90% of the peak envelope (the classic rise-time measure)."""
    env, dt = envelope(y, sr)
    p = int(np.argmax(env))
    peak = env[p]
    if peak <= 0:
        return 0.0
    pre = env[: p + 1]
    i10 = int(np.argmax(pre >= 0.1 * peak))
    i90 = int(np.argmax(pre >= 0.9 * peak))
    return max(0.0, (i90 - i10) * dt)


def decay_t60(y: np.ndarray, sr: int) -> tuple[float, float]:
    """Estimate T60 (time to fall 60 dB) from the post-peak dB envelope, and the
    sustain ratio (level at 75% of the note's length vs the peak).

    We fit a line to the envelope between -5 dB and -35 dB below the peak (like the
    T30 method used for reverb) and extrapolate to 60 dB. A note that never drops
    5 dB in the clip is "infinitely" long (organ, bowed) -> T60 = inf.
    """
    env, dt = envelope(y, sr, win_s=0.02, hop_s=0.005)
    p = int(np.argmax(env))
    peak = env[p]
    if peak <= 0:
        return 0.0, 0.0
    db = 20 * np.log10(np.maximum(env[p:], 1e-10) / peak)
    sustain = float(env[min(len(env) - 1, int(0.75 * len(env)))] / peak)
    below5 = np.nonzero(db <= -5)[0]
    if below5.size == 0:
        return float("inf"), sustain
    start = int(below5[0])
    below35 = np.nonzero(db <= -35)[0]
    end = int(below35[0]) if below35.size else len(db) - 1
    if end - start < 3:
        # Dropped 30 dB within a few frames: extremely short.
        return float(max(dt, (end + 1) * dt * 2)), sustain
    t = np.arange(start, end + 1) * dt
    slope, _ = np.polyfit(t, db[start : end + 1], 1)  # dB per second (negative)
    if slope >= -1.0:
        return float("inf"), sustain
    return float(-60.0 / slope), sustain


# ---------------------------------------------------------------- spectrum
def spectral_centroid(y: np.ndarray, sr: int) -> float:
    """Energy-weighted mean of per-frame centroids over the active (<30 dB down) part."""
    n_fft, hop = 2048, 512
    if len(y) < n_fft:
        y = np.pad(y, (0, n_fft - len(y)))
    frames = np.lib.stride_tricks.sliding_window_view(y, n_fft)[::hop] * np.hanning(n_fft)
    mag = np.abs(np.fft.rfft(frames, axis=1))
    freqs = np.fft.rfftfreq(n_fft, 1 / sr)
    energy = (mag**2).sum(axis=1)
    if energy.max() <= 0:
        return 0.0
    keep = energy >= energy.max() * 1e-3
    cent = (mag[keep] * freqs).sum(axis=1) / np.maximum(mag[keep].sum(axis=1), 1e-12)
    return float(np.average(cent, weights=energy[keep]))


def harmonic_analysis(y: np.ndarray, sr: int, f0: float, max_peaks: int = 12) -> tuple[float, float, int]:
    """(noise_fraction, inharmonicity, n_partials) from one long FFT just after the attack.

    noise_fraction: a median filter one harmonic-spacing wide traces the spectrum's
    noise floor *between* the partials (peaks are a small share of each window, so the
    median ignores them). For white noise the median of a bin's power is ln2 x its
    mean, so floor/ln2 estimates the noise power per bin; summed and divided by the
    total it's ~0 for a clean tone and ~1 for pure noise.

    inharmonicity: pick the strongest spectral peaks (>= 10 dB above the floor and
    within 30 dB of the loudest) and measure how far each sits from the nearest
    multiple of f0, in units of f0 (0 = on the harmonic grid, 0.5 = halfway between),
    averaged with amplitude weights. Strings and winds sit near 0; bars, bells and
    gongs have strong partials at 2.76x, 5.4x... so they score high. The
    fundamental's own peak is skipped.

    The window is ~0.19 s: long enough to resolve partials of low notes, short
    enough that vibrato doesn't smear upper harmonics into "inharmonic" peaks (with
    a 0.37 s window a quarter of NSynth's string notes came out "metallic").
    """
    from scipy.ndimage import median_filter

    env, dt = envelope(y, sr)
    start = int((int(np.argmax(env)) * dt + 0.02) * sr)
    n_fft = 8192 if sr >= 32000 else 4096
    seg = y[start : start + n_fft]
    if len(seg) < n_fft // 4:
        seg = y[:n_fft]
    seg = np.pad(seg, (0, n_fft - len(seg))) * np.blackman(n_fft)  # -58 dB sidelobes
    spec = np.abs(np.fft.rfft(seg)) ** 2
    bin_hz = sr / n_fft
    fmax = min(sr / 2 * 0.95, 12000.0)
    lo, hi = max(1, int(0.5 * f0 / bin_hz)), int(fmax / bin_hz)
    if f0 <= 0 or hi - lo < 8:
        return 1.0, 0.0, 0
    band = spec[lo:hi]
    total = band.sum()
    if total <= 0:
        return 1.0, 0.0, 0
    width = max(9, int(f0 / bin_hz) | 1)
    floor = median_filter(spec, size=width, mode="nearest")[lo:hi]
    noise = float(np.clip(floor.sum() / np.log(2) / total, 0.0, 1.0))

    # local maxima, prominent over the floor and not far below the loudest peak
    is_pk = (band[1:-1] > band[:-2]) & (band[1:-1] >= band[2:])
    idx = np.nonzero(is_pk)[0] + 1
    idx = idx[(band[idx] >= 10 * floor[idx]) & (band[idx] >= band.max() * 1e-3)]
    idx = idx[np.argsort(band[idx])[::-1]]
    chosen: list[float] = []
    amps: list[float] = []
    for i in idx:
        if 0 < i < len(band) - 1:
            l, m, r = np.log(band[i - 1 : i + 2] + 1e-30)
            den = l - 2 * m + r
            off = 0.5 * (l - r) / den if den != 0 else 0.0
        else:
            off = 0.0
        f = (lo + i + off) * bin_hz
        if any(abs(f - c) < 0.25 * f0 for c in chosen):  # skirt of a stronger peak
            continue
        chosen.append(f)
        amps.append(float(np.sqrt(band[i])))
        if len(chosen) > max_peaks:
            break
    pairs = [(f / f0, a) for f, a in zip(chosen, amps) if abs(f / f0 - 1.0) > 0.1]
    ratios = [r for r, _ in pairs]
    inharm = float(np.average([abs(r - round(r)) for r in ratios], weights=[a for _, a in pairs])) if pairs else 0.0
    return noise, inharm, len(ratios)


# ---------------------------------------------------------------- descriptors -> words
@dataclass
class Descriptors:
    centroid_hz: float
    centroid_ratio: float | None
    attack_s: float
    t60_s: float
    sustain_ratio: float
    noise_fraction: float | None
    inharmonicity: float | None
    n_partials: int = 0  # strong non-fundamental peaks found (for inharmonicity)
    harmonics_in_band: int = 0  # how many harmonics fit below the source's bandwidth

    def as_dict(self) -> dict:
        d = asdict(self)
        if not np.isfinite(d["t60_s"]):
            d["t60_s"] = None  # JSON has no inf; None = "didn't decay in the clip"
        return d


def describe(
    y: np.ndarray, sr: int, f0: float | None, band_limit_hz: float | None = None, note_off_s: float | None = None
) -> Descriptors:
    """All descriptors for one note.

    band_limit_hz: the *source's* real bandwidth (NSynth = 8 kHz even after
    upsampling). A high note with only 2-3 harmonics in band would otherwise look
    "dark" and its stray peaks "inharmonic", so timbre_labels skips those axes.
    note_off_s: for datasets that hold the key then release (NSynth: 3 s), decay is
    measured before note-off so "tail" describes the instrument, not the release.
    """
    cent = spectral_centroid(y, sr)
    held = y[: int(note_off_s * sr)] if note_off_s else y
    t60, sustain = decay_t60(held, sr)
    noise, inharm, n_part = harmonic_analysis(y, sr, f0) if f0 else (None, None, 0)
    top = min(band_limit_hz or sr / 2, sr / 2) * 0.95
    return Descriptors(
        centroid_hz=cent,
        centroid_ratio=(cent / f0) if f0 else None,
        attack_s=attack_time(y, sr),
        t60_s=t60,
        sustain_ratio=sustain,
        noise_fraction=noise,
        inharmonicity=inharm,
        n_partials=n_part,
        harmonics_in_band=int(top // f0) if f0 else 0,
    )


def timbre_labels(d: Descriptors, midi: int | None = None) -> dict[str, str]:
    """Map descriptors to at most one word per axis (axis -> word)."""
    out: dict[str, str] = {}
    enough_harmonics = d.harmonics_in_band >= MIN_HARMONICS_IN_BAND
    if d.centroid_ratio is not None and enough_harmonics:
        if d.centroid_ratio >= BRIGHT_RATIO and d.centroid_hz >= BRIGHT_MIN_HZ:
            out["brightness"] = "bright"
        elif d.centroid_ratio <= DARK_RATIO:
            out["brightness"] = "dark"
    if d.attack_s <= PUNCHY_ATTACK_S:
        out["attack"] = "punchy"
    elif d.attack_s >= SWELL_ATTACK_S:
        out["attack"] = "slow swell"
    elif d.attack_s >= SOFT_ATTACK_S:
        out["attack"] = "soft attack"
    t60 = d.t60_s if d.t60_s is not None else float("inf")
    if d.sustain_ratio >= SUSTAINED_RATIO:
        out["envelope"] = "sustained"
    if t60 >= LONG_T60_S:
        out["tail"] = "long tail"
    elif t60 <= SHORT_T60_S:
        out["tail"] = "short tail"
    if d.noise_fraction is not None and d.inharmonicity is not None:
        if d.noise_fraction >= GRITTY_NOISE:
            out["texture"] = "gritty"
        elif not enough_harmonics or d.n_partials < MIN_PARTIALS:
            pass  # too few partials to judge harmonicity
        elif d.inharmonicity >= METALLIC_INHARM:
            out["texture"] = "metallic"
        elif d.noise_fraction <= CLEAN_NOISE and d.inharmonicity <= CLEAN_INHARM:
            out["texture"] = "clean"
    if midi is not None:
        if midi < LOW_MIDI:
            out["register"] = "low"
        elif midi > HIGH_MIDI:
            out["register"] = "high"
    return out
