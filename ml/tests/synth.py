"""Synthetic test signals with known pitch / brightness / envelope / noise."""

import numpy as np

SR = 44_100


def t(dur, sr=SR):
    return np.arange(int(dur * sr)) / sr


def harmonic(f0, dur, amps, sr=SR, stretch=0.0):
    """Sum of partials k*f0*sqrt(1+stretch*k^2) with given amplitudes (stretch>0 = inharmonic)."""
    x = t(dur, sr)
    y = np.zeros_like(x)
    for k, a in enumerate(amps, 1):
        fk = k * f0 * np.sqrt(1 + stretch * k * k)
        if fk < sr / 2 * 0.95:
            y += a * np.sin(2 * np.pi * fk * x + 0.3 * k)
    return y / np.max(np.abs(y))


def sine(f0, dur, sr=SR):
    return harmonic(f0, dur, [1.0], sr)


def saw(f0, dur, sr=SR):
    n = int(sr / 2 / f0)
    return harmonic(f0, dur, [1.0 / k for k in range(1, n + 1)], sr)


def pluck_env(dur, t60, sr=SR, attack_s=0.002):
    """Fast linear attack then exponential decay that falls 60 dB in t60 seconds."""
    x = t(dur, sr)
    env = np.exp(-6.907755 * x / t60)  # ln(1000) = 6.9078 -> -60 dB at t60
    na = max(1, int(attack_s * sr))
    env[:na] *= np.linspace(0, 1, na)
    return env


def swell_env(dur, attack_s, sr=SR):
    x = t(dur, sr)
    env = np.minimum(1.0, x / attack_s)
    return env


def noise(dur, sr=SR, seed=0):
    return np.random.default_rng(seed).standard_normal(int(dur * sr))
