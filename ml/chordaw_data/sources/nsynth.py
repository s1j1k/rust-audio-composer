"""NSynth downloader/converter (Google Magenta, CC BY 4.0).

NSynth is ~305k four-second single notes at 16 kHz, each labelled with pitch,
velocity, instrument family (bass, guitar, mallet, ...), source (acoustic /
electronic / synthetic) and note qualities (bright, dark, percussive, ...).
It's the cleanest "one note at a known pitch" data there is, which is exactly the
model's output contract.

We *stream* the official .tar.gz and stop after `--limit` notes, so a sample run
downloads a few MB instead of the 22 GB train split. Labels are parsed from the
file name (`bass_electronic_018-022-100.wav` = family_source_id-pitch-velocity), so
we don't need examples.json; if the archive's examples.json streams past we save it
and `process` uses it for the quality labels.
"""

from __future__ import annotations

import json
import re
import sys
import tarfile
from pathlib import Path

from ..manifest import ManifestWriter, existing_ids

HOME = "https://magenta.tensorflow.org/datasets/nsynth"
ARCHIVE = "http://download.magenta.tensorflow.org/datasets/nsynth/nsynth-{split}.jsonwav.tar.gz"
SPLITS = ("test", "valid", "train")  # test = 4,096 notes (~0.3 GB), valid = 12,678, train = 289,205
AUTHOR = "Jesse Engel, Cinjon Resnick, Adam Roberts, Sander Dieleman, Douglas Eck, Karen Simonyan, Mohammad Norouzi (Google Magenta)"
ATTRIBUTION = (
    "NSynth Dataset by " + AUTHOR + ", licensed under CC BY 4.0 — " + HOME +
    " (Engel et al., \"Neural Audio Synthesis of Musical Notes with WaveNet Autoencoders\", 2017)"
)

NOTE_RE = re.compile(
    r"^(?P<family>[a-z_]+?)_(?P<source>acoustic|electronic|synthetic)_(?P<num>\d+)-(?P<pitch>\d{3})-(?P<velocity>\d{3})$"
)


def parse_note_str(note_str: str) -> dict | None:
    m = NOTE_RE.match(note_str)
    if not m:
        return None
    return {
        "note_str": note_str,
        "instrument_str": f"{m['family']}_{m['source']}_{m['num']}",
        "family": m["family"],
        "instrument_source": m["source"],
        "pitch": int(m["pitch"]),
        "velocity": int(m["velocity"]),
    }


def manifest_row(split: str, meta: dict, rel_path: str) -> dict:
    return {
        "source": "nsynth",
        "source_id": f"nsynth-{split}/{meta['note_str']}",
        "path": rel_path,
        "original_url": HOME,
        "archive_url": ARCHIVE.format(split=split),
        "author": AUTHOR,
        "license": "CC-BY-4.0",
        "license_url": "https://creativecommons.org/licenses/by/4.0/",
        "attribution": ATTRIBUTION,
        "dataset_attribution": ATTRIBUTION,
        "source_sample_rate": 16000,
        "nsynth": {"split": split, **meta},
    }


def download(out_dir: Path, split: str = "test", limit: int | None = None, timeout: float = 60.0) -> int:
    """Stream NSynth `split`, writing up to `limit` new wavs + raw manifest rows."""
    import requests

    if split not in SPLITS:
        raise ValueError(f"split must be one of {SPLITS}")
    out_dir = Path(out_dir)
    audio_dir = out_dir / "audio"
    audio_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = out_dir / "manifest.jsonl"
    have = existing_ids(manifest_path)
    url = ARCHIVE.format(split=split)
    print(f"[nsynth] streaming {url} (limit={limit})", file=sys.stderr)
    added = 0
    with requests.get(url, stream=True, timeout=timeout) as resp, ManifestWriter(manifest_path, append=True) as mw:
        resp.raise_for_status()
        resp.raw.decode_content = True
        with tarfile.open(fileobj=resp.raw, mode="r|gz") as tar:
            for member in tar:
                if not member.isfile():
                    continue
                name = Path(member.name).name  # never trust archive paths
                if name == "examples.json":
                    data = tar.extractfile(member).read()
                    (out_dir / f"examples-{split}.json").write_bytes(data)
                    continue
                if not name.endswith(".wav"):
                    continue
                meta = parse_note_str(name[:-4])
                if meta is None:
                    continue
                row = manifest_row(split, meta, f"audio/{name}")
                if row["source_id"] in have:
                    continue
                (audio_dir / name).write_bytes(tar.extractfile(member).read())
                mw.add(row)
                added += 1
                if limit is not None and added >= limit:
                    break
    print(f"[nsynth] added {added} notes to {manifest_path}", file=sys.stderr)
    return added


def load_qualities(raw_dir: Path) -> dict[str, list[str]]:
    """note_str -> qualities_str from any examples-*.json we managed to save."""
    out: dict[str, list[str]] = {}
    for p in Path(raw_dir).glob("examples-*.json"):
        for note_str, ex in json.loads(p.read_text(encoding="utf-8")).items():
            out[note_str] = list(ex.get("qualities_str") or [])
    return out
