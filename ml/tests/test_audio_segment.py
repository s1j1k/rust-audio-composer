"""Resampling, loudness, single-note extraction, shards, and an offline end-to-end run."""

import json

import numpy as np
import pytest
import soundfile as sf

from chordaw_data import audio as A
from chordaw_data.labels import midi_to_hz
from chordaw_data.licenses import LicenseRejected
from chordaw_data.pipeline import process, verify
from chordaw_data.segment import extract_notes
from chordaw_data.shards import ShardWriter, read_shard, safe_key
from chordaw_data.sources.nsynth import manifest_row as nsynth_row, parse_note_str

from synth import SR, noise, pluck_env, saw, sine


def test_resample_16k_to_44k():
    y = sine(440.0, 1.0, sr=16000).astype(np.float32)
    z = A.resample(y, 16000)
    assert len(z) == 44100
    spec = np.abs(np.fft.rfft(z))
    assert abs(np.argmax(spec) * 44100 / len(z) - 440) < 2


def test_loudness_normalisation_hits_target_and_respects_peak():
    y = 0.05 * sine(440.0, 2.0)
    z, gain = A.normalize_loudness(y.astype(np.float32), SR)
    assert A.loudness_db(z, SR) == pytest.approx(A.TARGET_LUFS, abs=0.5)
    # A spiky signal: the peak ceiling wins over the loudness target.
    spiky = np.zeros(SR, dtype=np.float32)
    spiky[1000] = 0.5
    spiky += 0.001 * sine(440.0, 1.0).astype(np.float32)
    z2, _ = A.normalize_loudness(spiky, SR)
    assert 20 * np.log10(np.max(np.abs(z2))) <= A.PEAK_CEILING_DB + 1e-3


def test_flac_roundtrip():
    y = (0.5 * sine(440.0, 0.5)).astype(np.float32)
    import io

    z, sr = sf.read(io.BytesIO(A.encode_flac(y, SR)), dtype="float32")
    assert sr == SR and np.max(np.abs(z - y)) < 1e-5


def three_note_clip():
    gap = np.zeros(int(0.15 * SR))
    notes = [0.4 * saw(midi_to_hz(m), 0.7) * pluck_env(0.7, 0.6) for m in (60, 64, 67)]
    return np.concatenate([gap, notes[0], gap, notes[1], gap, notes[2], gap]).astype(np.float32)


def test_extract_splits_three_notes():
    res = extract_notes(three_note_clip(), SR)
    assert [n.pitch.midi for n in res.notes] == [60, 64, 67]
    for n in res.notes:
        assert n.sr == 44100 and len(n.audio) <= 4 * 44100
        assert np.max(np.abs(n.audio)) <= 10 ** (A.PEAK_CEILING_DB / 20) + 1e-4


def test_extract_caps_at_four_seconds_and_resamples():
    y = (0.4 * sine(220.0, 6.0, sr=16000)).astype(np.float32)
    res = extract_notes(y, 16000, single_note=True, expected_midi=57)
    assert len(res.notes) == 1
    assert len(res.notes[0].audio) <= 4 * 44100


def test_extract_rejects_noise_and_glide():
    res = extract_notes((0.3 * noise(1.0)).astype(np.float32), SR, single_note=True)
    assert not res.notes and res.rejected
    tt = np.arange(SR) / SR
    glide = 0.4 * np.sin(2 * np.pi * np.cumsum(np.linspace(200, 800, SR)) / SR)  # two-octave slide
    res = extract_notes(glide.astype(np.float32), SR, single_note=True)
    assert not res.notes and "unstable" in res.rejected[0].reason
    assert tt.size  # (keeps linters quiet about tt)


def test_extract_rejects_pitch_label_mismatch():
    y = (0.4 * sine(midi_to_hz(60), 1.0)).astype(np.float32)
    assert extract_notes(y, SR, single_note=True, expected_midi=60).notes
    assert extract_notes(y, SR, single_note=True, expected_midi=72).notes  # octave error tolerated
    assert not extract_notes(y, SR, single_note=True, expected_midi=65).notes


def test_shard_roundtrip(tmp_path):
    with ShardWriter(tmp_path, max_per_shard=2) as w:
        for i in range(3):
            w.write(safe_key(f"freesound/{i}-00"), A.encode_flac(np.zeros(100, np.float32), SR), {"i": i})
    shards = sorted(tmp_path.glob("*.tar"))
    assert len(shards) == 2
    got = [m["i"] for s in shards for _, _, m in read_shard(s)]
    assert got == [0, 1, 2]
    assert safe_key("nsynth-test/bass_x.1") == "nsynth-test_bass_x_1"


def test_nsynth_filename_parsing():
    m = parse_note_str("synth_lead_synthetic_000-100-025")
    assert m["family"] == "synth_lead" and m["instrument_source"] == "synthetic"
    assert m["pitch"] == 100 and m["velocity"] == 25
    assert parse_note_str("guitar_acoustic_010-060-127")["family"] == "guitar"
    assert parse_note_str("README") is None
    row = nsynth_row("test", m, "audio/x.wav")
    assert row["license"] == "CC-BY-4.0" and "NSynth" in row["attribution"]


def _write_raw(tmp_path):
    """A fake raw source: two good clips + one NC clip smuggled into the manifest."""
    raw = tmp_path / "raw" / "freesound"
    (raw / "audio").mkdir(parents=True)
    rows = []
    for i, (lic, tags) in enumerate([
        ("http://creativecommons.org/licenses/by/4.0/", ["guzheng", "pluck"]),
        ("http://creativecommons.org/publicdomain/zero/1.0/", ["koto"]),
        ("http://creativecommons.org/licenses/by-nc/4.0/", ["guzheng"]),  # must never get in
    ]):
        sf.write(raw / "audio" / f"{i}.flac", three_note_clip(), SR)
        rows.append({
            "source": "freesound", "source_id": f"freesound/{i}", "path": f"audio/{i}.flac",
            "original_url": f"https://freesound.org/s/{i}/", "author": f"user{i}", "license": lic,
            "attribution": f'"clip {i}" by user{i} (https://freesound.org/s/{i}/)',
            "freesound": {"id": i, "name": f"clip {i}", "tags": tags, "query": tags[0]},
        })
    (raw / "manifest.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    return raw


def test_end_to_end_offline(tmp_path):
    raw = _write_raw(tmp_path)
    out = tmp_path / "dataset"
    stats = process([raw], out, shard_size=4)
    assert stats["notes"] == 6  # 2 allowed clips x 3 notes
    assert set(stats["by_license"]) == {"CC-BY-4.0", "CC0-1.0"}
    assert stats["rejections"]["license gate (ingest)"] == 1
    rows = [json.loads(l) for l in (out / "manifest.jsonl").read_text().splitlines()]
    assert all("by-nc" not in json.dumps(r).lower() for r in rows)
    assert {r["instrument"] for r in rows} == {"guzheng", "koto"}
    assert sorted({r["pitch_midi"] for r in rows}) == [60, 64, 67]
    assert all(r["caption"].endswith(("decay", "tail", "tone", "sustain")) or "note" in r["caption"] for r in rows)
    assert all(r["tags"] for r in rows)
    assert verify(out) == 6
    text = (out / "ATTRIBUTION.md").read_text(encoding="utf-8")
    assert "user0" in text and "user1" in text and "user2" not in text
    assert (out / "stats.md").exists()


def test_verify_catches_tampered_shard(tmp_path):
    raw = _write_raw(tmp_path)
    out = tmp_path / "dataset"
    process([raw], out)
    with ShardWriter(out / "shards", prefix="evil") as w:
        w.write("sneaky", A.encode_flac(np.zeros(100, np.float32), SR), {
            "source": "x", "original_url": "u", "author": "a", "attribution": "t",
            "license": "Attribution NonCommercial"})
    with pytest.raises(LicenseRejected):
        verify(out)


def test_parallel_matches_serial(tmp_path):
    raw = _write_raw(tmp_path)
    process([raw], tmp_path / "serial")
    process([raw], tmp_path / "parallel", workers=2)
    a = (tmp_path / "serial" / "manifest.jsonl").read_text()
    b = (tmp_path / "parallel" / "manifest.jsonl").read_text()
    assert a == b
