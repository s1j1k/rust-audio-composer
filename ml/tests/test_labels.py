"""Labeling functions on synthetic signals whose answer we know."""

import numpy as np
import pytest

from chordaw_data import labels as L
from chordaw_data.captions import captions
from chordaw_data.vocab import instrument_from_text, nsynth_instrument

from synth import SR, harmonic, noise, pluck_env, saw, sine, swell_env


@pytest.mark.parametrize("midi", [40, 57, 69, 81])
def test_pyin_pitch_on_sine_and_saw(midi):
    f0 = L.midi_to_hz(midi)
    for sig in (sine(f0, 1.0), saw(f0, 1.0)):
        p = L.estimate_pitch(0.5 * sig * pluck_env(1.0, 3.0), SR)
        assert p.midi == midi
        assert abs(p.cents) < 20
        assert p.voiced_fraction > 0.8
        assert p.stability_cents < 10


def test_pitch_detuned_reports_cents():
    p = L.estimate_pitch(0.5 * sine(L.midi_to_hz(69.3), 1.0), SR)
    assert p.midi == 69 and 15 < p.cents < 45


def test_noise_is_unvoiced():
    p = L.estimate_pitch(0.3 * noise(1.0), SR)
    assert p.f0_hz is None or p.voiced_fraction < 0.5


def test_hz_midi_roundtrip():
    assert L.hz_to_midi(440.0) == pytest.approx(69)
    assert L.midi_to_name(60) == "C4" and L.midi_to_name(69) == "A4"


def test_brightness_saw_vs_sine():
    f0 = 220.0
    bright = L.describe(0.5 * saw(f0, 1.0), SR, f0)
    dark = L.describe(0.5 * sine(f0, 1.0), SR, f0)
    assert bright.centroid_ratio > 6 > dark.centroid_ratio
    assert L.timbre_labels(bright)["brightness"] == "bright"
    assert L.timbre_labels(dark)["brightness"] == "dark"


def test_attack_fast_vs_slow():
    f0 = 330.0
    fast = 0.5 * sine(f0, 1.5) * pluck_env(1.5, 1.0, attack_s=0.002)
    soft = 0.5 * sine(f0, 1.5) * swell_env(1.5, 0.15)
    slow = 0.5 * sine(f0, 1.5) * swell_env(1.5, 0.6)
    a_fast, a_soft, a_slow = (L.attack_time(y, SR) for y in (fast, soft, slow))
    assert a_fast < 0.015
    assert 0.08 < a_soft < 0.2  # 10->90% of a 150 ms ramp = 120 ms
    assert a_slow > 0.3
    labels = [L.timbre_labels(L.describe(y, SR, f0)).get("attack") for y in (fast, soft, slow)]
    assert labels == ["punchy", "soft attack", "slow swell"]


@pytest.mark.parametrize("t60", [0.25, 0.8, 2.5])
def test_t60_estimate(t60):
    y = 0.5 * sine(440.0, 3.0) * pluck_env(3.0, t60)
    est, _ = L.decay_t60(y, SR)
    assert est == pytest.approx(t60, rel=0.15)


def test_tail_labels_and_sustain():
    f0 = 440.0
    short = 0.5 * sine(f0, 1.0) * pluck_env(1.0, 0.2)
    long_ = 0.5 * sine(f0, 3.0) * pluck_env(3.0, 3.0)
    organ = 0.5 * sine(f0, 2.0) * swell_env(2.0, 0.01)
    assert L.timbre_labels(L.describe(short, SR, f0))["tail"] == "short tail"
    assert L.timbre_labels(L.describe(long_, SR, f0))["tail"] == "long tail"
    d = L.describe(organ, SR, f0)
    assert d.t60_s == float("inf") and d.as_dict()["t60_s"] is None
    lab = L.timbre_labels(d)
    assert lab["envelope"] == "sustained" and lab["tail"] == "long tail"


def test_clean_vs_gritty_vs_metallic():
    f0 = 220.0
    amps = [1, 0.5, 0.33, 0.25, 0.2, 0.15, 0.1, 0.08]
    clean = 0.5 * harmonic(f0, 1.0, amps)
    gritty = clean + 0.35 * noise(1.0)
    gritty = 0.5 * gritty / np.max(np.abs(gritty))
    bell = 0.5 * harmonic(f0, 1.0, amps, stretch=0.004)  # partials drift sharp like a stiff bar
    dc, dg, db = (L.describe(y, SR, f0) for y in (clean, gritty, bell))
    assert dc.noise_fraction < 0.05 and dc.inharmonicity < 0.01
    assert dg.noise_fraction > 0.35
    assert db.inharmonicity > 0.1
    assert L.timbre_labels(dc)["texture"] == "clean"
    assert L.timbre_labels(dg)["texture"] == "gritty"
    assert L.timbre_labels(db)["texture"] == "metallic"


def test_free_bar_partials_are_metallic():
    # An ideal free bar (glockenspiel-like) has partials at 1, 2.76, 5.40, 8.93 x f0.
    f0 = 523.25
    tt = np.arange(SR) / SR
    y = sum(a * np.sin(2 * np.pi * r * f0 * tt) for r, a in [(1, 1.0), (2.756, 0.5), (5.404, 0.3), (8.933, 0.2)])
    y = 0.5 * y / np.max(np.abs(y)) * pluck_env(1.0, 1.5)
    d = L.describe(y, SR, f0)
    assert d.inharmonicity > 0.2
    assert L.timbre_labels(d)["texture"] == "metallic"


def test_band_limited_high_note_gets_no_brightness_or_texture():
    # A 2.2 kHz note from a 16 kHz source has only 3 harmonics below 8 kHz: its
    # centroid/f0 is ~1 because of the source, not the instrument.
    f0 = 2217.5
    y = 0.5 * harmonic(f0, 1.0, [1, 0.5, 0.3])
    d = L.describe(y, SR, f0, band_limit_hz=8000)
    assert d.harmonics_in_band == 3
    lab = L.timbre_labels(d)
    assert "brightness" not in lab and "texture" not in lab
    assert L.timbre_labels(L.describe(y, SR, f0))["brightness"] == "dark"  # full-band: genuinely few harmonics


def test_note_off_limits_decay_measurement():
    # Held organ-like tone for 3 s, then a fast release: with note_off_s the tail is
    # "sustained/long", without it the release would dominate the fit.
    tt = np.arange(int(4 * SR)) / SR
    env = np.where(tt < 3.0, 1.0, np.exp(-6.9 * (tt - 3.0) / 0.3))
    y = 0.5 * sine(440.0, 4.0) * env
    d = L.describe(y, SR, 440.0, note_off_s=3.0)
    assert d.t60_s == float("inf")


def test_register():
    d = L.describe(0.5 * sine(110.0, 0.5), SR, 110.0)
    assert L.timbre_labels(d, midi=45)["register"] == "low"
    assert L.timbre_labels(d, midi=84)["register"] == "high"
    assert "register" not in L.timbre_labels(d, midi=60)


def test_instrument_from_tags():
    assert instrument_from_text("guzheng chinese pluck single-note") == ("guzheng", "zither", "plucked")
    assert instrument_from_text("Zheng_A4.wav")[0] == "guzheng"
    assert instrument_from_text("electric guitar clean")[0] == "electric guitar"
    assert instrument_from_text("violin pizzicato")[2] == "plucked"
    assert instrument_from_text("kalimba thumb piano")[0] == "kalimba"
    assert instrument_from_text("field recording birds") == (None, None, None)
    assert nsynth_instrument("guitar", "electronic") == ("electric guitar", "guitar", "plucked")
    assert nsynth_instrument("synth_lead", "synthetic")[0] == "synth lead"
    assert nsynth_instrument("keyboard", "acoustic")[0] == "piano"
    assert nsynth_instrument("string", "acoustic")[0] == "strings"
    assert nsynth_instrument("organ", "electronic")[0] == "electric organ"
    assert nsynth_instrument("bass", "synthetic") == ("synth bass", "bass", "synthesized")
    assert captions("synth bass", "synthesized", {})[0] == "synth bass note"


def test_caption_template():
    caps = captions("guzheng", "plucked", {"brightness": "bright", "attack": "punchy", "tail": "long tail"}, seed="x")
    assert caps[0] == "bright plucked guzheng note, fast attack, long ringing decay"
    assert len(caps) >= 2 and len(set(caps)) == len(caps)
    assert caps == captions("guzheng", "plucked", {"brightness": "bright", "attack": "punchy", "tail": "long tail"}, seed="x")
    organ = captions("organ", "sustained", {"brightness": "dark", "envelope": "sustained", "tail": "long tail"})
    assert organ[0] == "dark organ note, long sustained tone"
    assert captions(None, None, {})[0] == "instrument note"
