"""Audio basics: load, resample to 44.1 kHz mono, loudness-normalise, encode FLAC.

Why 44.1 kHz mono: the app's `NoteSample` is mono f32 at a known rate, and 44.1 kHz
is what the engine plays. Doing the conversion once here means the VAE always sees
one sample rate.

Why our own loudness code instead of a library: ITU-R BS.1770 integrated loudness
uses 400 ms gating blocks, which breaks on short plucks (< 0.4 s). We use the same
K-weighting filter but take the mean square over the note's *active* region (where
it's within 40 dB of its peak), which is defined for any length. Then we make sure
the peak stays under -1 dBFS so normalising never clips.
"""

from __future__ import annotations

import io
from fractions import Fraction

import numpy as np
from scipy import signal

TARGET_SR = 44_100
TARGET_LUFS = -20.0  # leaves headroom for loud attacks; the app rescales anyway
PEAK_CEILING_DB = -1.0


def load_audio(path_or_bytes, mono: bool = True) -> tuple[np.ndarray, int]:
    """Read any format libsndfile knows (wav/flac/ogg/mp3...) as float32."""
    import soundfile as sf

    src = io.BytesIO(path_or_bytes) if isinstance(path_or_bytes, (bytes, bytearray)) else path_or_bytes
    y, sr = sf.read(src, dtype="float32", always_2d=True)
    if mono:
        y = y.mean(axis=1)
    return y.astype(np.float32), int(sr)


def resample(y: np.ndarray, sr: int, target: int = TARGET_SR) -> np.ndarray:
    """Polyphase resampling (exact rational ratio, e.g. 16k->44.1k = 441/160).

    Note: upsampling NSynth's 16 kHz audio doesn't invent content above 8 kHz; the
    manifest keeps `source_sample_rate` so training can tell band-limited clips apart.
    """
    if sr == target:
        return y.astype(np.float32)
    ratio = Fraction(target, sr).limit_denominator(10_000)
    return signal.resample_poly(y, ratio.numerator, ratio.denominator).astype(np.float32)


def _k_weighting(sr: int) -> tuple[np.ndarray, np.ndarray]:
    """BS.1770 K-weighting (high-shelf + high-pass) as one IIR, for any sample rate."""
    # Stage 1: high shelf (+4 dB above ~1.5 kHz), the "head" model.
    f0, G, Q = 1681.974450955533, 3.999843853973347, 0.7071752369554196
    K = np.tan(np.pi * f0 / sr)
    Vh = 10 ** (G / 20)
    Vb = Vh**0.4996667741545416
    a0 = 1 + K / Q + K * K
    b1 = np.array([(Vh + Vb * K / Q + K * K) / a0, 2 * (K * K - Vh) / a0, (Vh - Vb * K / Q + K * K) / a0])
    a1 = np.array([1.0, 2 * (K * K - 1) / a0, (1 - K / Q + K * K) / a0])
    # Stage 2: high-pass at ~38 Hz (RLB weighting).
    f0, Q = 38.13547087602444, 0.5003270373238773
    K = np.tan(np.pi * f0 / sr)
    a0 = 1 + K / Q + K * K
    b2 = np.array([1.0, -2.0, 1.0])
    a2 = np.array([1.0, 2 * (K * K - 1) / a0, (1 - K / Q + K * K) / a0])
    return np.convolve(b1, b2), np.convolve(a1, a2)


def loudness_db(y: np.ndarray, sr: int, active_range_db: float = 40.0) -> float:
    """K-weighted loudness (LUFS-like) over the note's active region."""
    if y.size == 0 or not np.any(y):
        return -np.inf
    b, a = _k_weighting(sr)
    k = signal.lfilter(b, a, y.astype(np.float64))
    hop = max(1, sr // 100)  # 10 ms blocks
    n = len(k) // hop
    if n == 0:
        ms = np.mean(k**2)
    else:
        blocks = (k[: n * hop] ** 2).reshape(n, hop).mean(axis=1)
        peak = blocks.max()
        active = blocks[blocks >= peak * 10 ** (-active_range_db / 10)]
        ms = active.mean()
    return float(-0.691 + 10 * np.log10(ms + 1e-20))


def normalize_loudness(
    y: np.ndarray, sr: int, target_lufs: float = TARGET_LUFS, peak_db: float = PEAK_CEILING_DB
) -> tuple[np.ndarray, float]:
    """Scale to target loudness, then back off if the peak would exceed the ceiling.

    Returns (audio, applied_gain_db). Pure gain: no compression or limiting, so the
    note's envelope (and our attack/decay labels) are untouched.
    """
    lufs = loudness_db(y, sr)
    if not np.isfinite(lufs):
        return y, 0.0
    gain_db = target_lufs - lufs
    peak = float(np.max(np.abs(y)))
    if peak > 0:
        gain_db = min(gain_db, peak_db - 20 * np.log10(peak))
    return (y * 10 ** (gain_db / 20)).astype(np.float32), float(gain_db)


def fade(y: np.ndarray, sr: int, fade_in_ms: float = 2.0, fade_out_ms: float = 10.0) -> np.ndarray:
    """Tiny fades so slicing never leaves a click. 2 ms in keeps the attack intact."""
    y = y.copy()
    ni, no = int(sr * fade_in_ms / 1000), int(sr * fade_out_ms / 1000)
    if 0 < ni < len(y):
        y[:ni] *= np.linspace(0, 1, ni, dtype=np.float32)
    if 0 < no < len(y):
        y[-no:] *= np.linspace(1, 0, no, dtype=np.float32)
    return y


def encode_flac(y: np.ndarray, sr: int) -> bytes:
    """Lossless 24-bit FLAC in memory (what goes into the WebDataset shards)."""
    import soundfile as sf

    buf = io.BytesIO()
    sf.write(buf, np.clip(y, -1, 1), sr, format="FLAC", subtype="PCM_24")
    return buf.getvalue()
