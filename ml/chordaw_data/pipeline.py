"""`process`: raw downloads -> single notes -> labels -> captions -> shards.

Input: one or more raw source dirs, each with `manifest.jsonl` + audio files.
Output (in `out_dir`):
    shards/shard-000000.tar ...   WebDataset: <key>.flac (44.1 kHz mono) + <key>.json
    manifest.jsonl                one row per note: provenance + license + labels
    ATTRIBUTION.md                credits generated from the manifest
    stats.json / stats.md         counts per instrument / license / pitch / label
    rejected.jsonl                every clip/segment we dropped and why

License check happens again here (ingest), independent of the downloaders.
"""

from __future__ import annotations

import json
import sys
from collections import Counter
from pathlib import Path

from . import audio as A
from .captions import captions
from .labels import describe, midi_to_hz, midi_to_name, timbre_labels
from .licenses import LicenseRejected
from .manifest import ManifestWriter, gate_row, write_attribution
from .segment import extract_notes
from .shards import ShardWriter, safe_key
from .sources.nsynth import load_qualities
from .stats import compute, write_report
from .vocab import NSYNTH_QUALITY_LABELS, instrument_from_text, nsynth_instrument

NSYNTH_NOTE_OFF_S = 3.0  # NSynth holds each note for 3 s, then releases

PROVENANCE_FIELDS = (
    "source", "source_id", "original_url", "author", "license", "license_url",
    "attribution", "dataset_attribution", "source_sample_rate",
)


def _raw_rows(raw_dir: Path, rej: Counter, rejected_log) -> list[dict]:
    """Read a raw manifest *non-strictly*: bad-license rows are logged and skipped."""
    rows = []
    path = raw_dir / "manifest.jsonl"
    if not path.exists():
        return rows
    with open(path, encoding="utf-8") as f:
        for line in f:
            if not line.strip():
                continue
            row = json.loads(line)
            try:
                rows.append(gate_row(row))
            except LicenseRejected as e:
                rej["license gate (ingest)"] += 1
                rejected_log.write(json.dumps({"source_id": row.get("source_id"), "stage": "ingest", "reason": str(e)}) + "\n")
    return rows


def label_note(raw: dict, note, nsynth_q: dict[str, list[str]]) -> dict:
    """Instrument + pitch + timbre labels + captions for one extracted note."""
    y, sr = note.audio, note.sr
    if raw["source"] == "nsynth":
        ns = raw["nsynth"]
        instrument, family, art = nsynth_instrument(ns["family"], ns["instrument_source"])
        pitch_midi, pitch_source = int(ns["pitch"]), "label"
        tags = []
        qualities = nsynth_q.get(ns["note_str"], ns.get("qualities") or [])
    else:
        fs = raw.get("freesound") or {}
        tags = list(fs.get("tags") or [])
        instrument, family, art = instrument_from_text(" ".join(tags), fs.get("name", ""), fs.get("query", ""))
        pitch_midi, pitch_source = note.pitch.midi, "pyin"
        qualities = []
    # NSynth's pitch label is ground truth, so the harmonic analysis uses its f0 even
    # when pYIN locked onto an octave above/below.
    f0 = midi_to_hz(pitch_midi) if pitch_source == "label" else note.pitch.f0_hz
    src_sr = raw.get("source_sample_rate")
    d = describe(
        y, sr, f0,
        band_limit_hz=src_sr / 2 if src_sr else None,
        note_off_s=NSYNTH_NOTE_OFF_S if raw["source"] == "nsynth" else None,
    )
    dsp = timbre_labels(d, pitch_midi)
    labels = dict(dsp)
    src_labels = {}
    for q in qualities:
        if q in NSYNTH_QUALITY_LABELS:
            axis, word = NSYNTH_QUALITY_LABELS[q]
            src_labels[axis] = word
    labels.update(src_labels)  # dataset annotations beat our DSP guess on the same axis
    return {
        "instrument": instrument,
        "family": family,
        "articulation": art,
        "pitch_midi": pitch_midi,
        "pitch_name": midi_to_name(pitch_midi) if pitch_midi is not None else None,
        "pitch_source": pitch_source,
        "pitch_estimate": note.pitch.as_dict(),
        "descriptors": d.as_dict(),
        "dsp_labels": dsp,
        "source_labels": src_labels,
        "labels": labels,
        "tags": tags,
    }


def process_clip(raw_dir: Path, raw: dict, nsynth_q: dict[str, list[str]]) -> tuple[list[tuple[str, bytes, dict]], list[dict]]:
    """Everything CPU-heavy for one raw clip: load, slice, label, caption, encode.

    Returns (examples, rejections). Runs in worker processes when --workers > 1, so it
    only takes/returns plain picklable data; the parent does all the writing.
    """
    rejections: list[dict] = []
    try:
        y, sr = A.load_audio(Path(raw_dir) / raw["path"])
    except Exception as e:
        return [], [{"source_id": raw["source_id"], "stage": "load", "reason": f"unreadable audio ({e})"}]
    is_nsynth = raw["source"] == "nsynth"
    expected = int(raw["nsynth"]["pitch"]) if is_nsynth else None
    result = extract_notes(y, sr, single_note=is_nsynth, expected_midi=expected)
    for r in result.rejected:
        rejections.append({"source_id": raw["source_id"], "stage": "segment", "start_s": round(r.start_s, 3), "reason": r.reason})
    examples = []
    for i, note in enumerate(result.notes):
        key = safe_key(f"{raw['source_id']}-{i:02d}")
        lab = label_note(raw, note, nsynth_q)
        caps = captions(lab["instrument"], lab["articulation"], lab["labels"], seed=key)
        row = {k: raw.get(k) for k in PROVENANCE_FIELDS}
        row.update(lab)
        row.update({
            "key": key,
            "segment_index": i,
            "segment_start_s": round(note.start_s, 4),
            "duration_s": round(len(note.audio) / note.sr, 4),
            "sample_rate": note.sr,
            "loudness_gain_db": round(note.gain_db, 2),
            "caption": caps[0],
            "captions": caps,
        })
        if is_nsynth:
            row["velocity"] = raw["nsynth"]["velocity"]
            row["nsynth_instrument"] = raw["nsynth"]["instrument_str"]
        examples.append((key, A.encode_flac(note.audio, note.sr), row))
    return examples, rejections


def _clip_job(job):
    return process_clip(*job)


def process(raw_dirs: list[Path], out_dir: Path, shard_size: int = 1000, limit: int | None = None, workers: int = 1) -> dict:
    """workers > 1 uses a process pool (pYIN is ~0.3-1 s per note on one core, so a
    full NSynth pass wants every core of the rented box). Output order is the input
    order either way, so runs are reproducible."""
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    rej: Counter = Counter()
    rejected_log = open(out_dir / "rejected.jsonl", "w", encoding="utf-8")
    kept_rows: list[dict] = []

    jobs = []
    for raw_dir in map(Path, raw_dirs):
        nsynth_q = load_qualities(raw_dir)
        for raw in _raw_rows(raw_dir, rej, rejected_log):  # ingest-time license gate
            q = {raw["nsynth"]["note_str"]: nsynth_q[raw["nsynth"]["note_str"]]} if raw["source"] == "nsynth" and raw["nsynth"]["note_str"] in nsynth_q else {}
            jobs.append((raw_dir, raw, q))

    pool = None
    if workers > 1:
        from concurrent.futures import ProcessPoolExecutor

        pool = ProcessPoolExecutor(max_workers=workers)
        results = pool.map(_clip_job, jobs, chunksize=4)
    else:
        results = map(_clip_job, jobs)
    try:
        with ShardWriter(out_dir / "shards", shard_size) as shards, ManifestWriter(out_dir / "manifest.jsonl") as mw:
            for done, (examples, rejections) in enumerate(results, 1):
                for r in rejections:
                    rej[r["reason"].split(" (")[0]] += 1
                    rejected_log.write(json.dumps(r) + "\n")
                for key, flac, row in examples:
                    if limit is not None and len(kept_rows) >= limit:
                        break
                    row = gate_row(row)  # last check before audio is written
                    row["shard"] = shards.write(key, flac, row)
                    mw.add(row)
                    kept_rows.append(row)
                if done % 100 == 0:
                    print(f"[process] {done}/{len(jobs)} clips, {len(kept_rows)} notes", file=sys.stderr)
                if limit is not None and len(kept_rows) >= limit:
                    break
    finally:
        if pool:
            pool.shutdown(cancel_futures=True)
    rejected_log.close()
    n_credits = write_attribution(kept_rows, out_dir / "ATTRIBUTION.md")
    stats = compute(kept_rows, dict(rej))
    write_report(stats, out_dir)
    print(f"[process] {len(kept_rows)} notes, {n_credits} credits -> {out_dir}", file=sys.stderr)
    return stats


def verify(dataset_dir: Path) -> int:
    """Re-check every manifest row *and* every JSON inside the shards. Raises on any
    disallowed license; returns the number of examples checked."""
    from .manifest import read_manifest
    from .shards import read_shard

    dataset_dir = Path(dataset_dir)
    keys = {r["key"] for r in read_manifest(dataset_dir / "manifest.jsonl", strict=True)}
    n = 0
    for shard in sorted((dataset_dir / "shards").glob("*.tar")):
        for key, _, meta in read_shard(shard):
            gate_row(meta)
            if key not in keys:
                raise LicenseRejected(f"{shard.name}:{key} is not in the manifest (no provenance)")
            n += 1
    if n != len(keys):
        raise LicenseRejected(f"manifest has {len(keys)} rows but shards hold {n} examples")
    return n
