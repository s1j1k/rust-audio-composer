"""Manifests: one JSON line per clip, carrying provenance + license with the audio.

Two kinds of manifest use the same format and the same gate:

* raw manifests (`data/raw/<source>/manifest.jsonl`) written by the downloaders,
  one row per downloaded file, with `path` pointing at the local audio;
* the dataset manifest (`<dataset>/manifest.jsonl`), one row per extracted note,
  with `key`/`shard` pointing into the WebDataset tars and the auto-labels.

Every write *and* every read goes through `licenses.check_row`, so an NC row can't
slip in by someone hand-editing a file between steps.
"""

from __future__ import annotations

import json
from collections import defaultdict
from pathlib import Path
from typing import Iterable, Iterator

from .licenses import LicenseRejected, check_row, license_display, license_url


def gate_row(row: dict) -> dict:
    """Return a copy with canonical `license` and `license_url`, or raise."""
    lid = check_row(row)
    out = dict(row)
    out["license"] = lid
    out["license_url"] = license_url(lid)
    return out


class ManifestWriter:
    """Append-only JSONL writer that refuses rows failing the license gate."""

    def __init__(self, path: Path, append: bool = False):
        self.path = Path(path)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._f = open(self.path, "a" if append else "w", encoding="utf-8", newline="\n")
        self.count = 0

    def add(self, row: dict) -> dict:
        row = gate_row(row)  # raises LicenseRejected
        self._f.write(json.dumps(row, ensure_ascii=False, sort_keys=True) + "\n")
        self._f.flush()
        self.count += 1
        return row

    def close(self) -> None:
        self._f.close()

    def __enter__(self) -> "ManifestWriter":
        return self

    def __exit__(self, *exc) -> None:
        self.close()


def read_manifest(path: Path, strict: bool = True) -> Iterator[dict]:
    """Yield gated rows. strict=True raises on the first bad row (use for `verify`);
    strict=False skips bad rows and reports them on stderr (use when ingesting).
    """
    import sys

    with open(path, encoding="utf-8") as f:
        for lineno, line in enumerate(f, 1):
            if not line.strip():
                continue
            row = json.loads(line)
            try:
                yield gate_row(row)
            except LicenseRejected as e:
                if strict:
                    raise LicenseRejected(f"{path}:{lineno}: {e}") from None
                print(f"[license gate] skipping {path}:{lineno}: {e}", file=sys.stderr)


def existing_ids(path: Path) -> set[str]:
    """source_ids already present in a raw manifest (lets downloaders resume)."""
    if not Path(path).exists():
        return set()
    with open(path, encoding="utf-8") as f:
        return {json.loads(l)["source_id"] for l in f if l.strip()}


def write_attribution(rows: Iterable[dict], out_path: Path) -> int:
    """Write ATTRIBUTION.md from (already gated) rows. Returns the number of credits.

    One credit per original recording (many notes can come from one Freesound file;
    NSynth is a single dataset-level credit plus per-instrument lines are pointless,
    so it's grouped by source).
    """
    by_source: dict[str, dict[str, dict]] = defaultdict(dict)
    notes: dict[str, int] = defaultdict(int)
    for r in rows:
        r = gate_row(r)
        by_source[r["source"]].setdefault(r["original_url"], r)
        notes[r["source"]] += 1

    lines = [
        "# Training data attribution",
        "",
        "Generated from the dataset manifest by `python -m chordaw_data attribution`.",
        "Every clip below is CC0 / public domain or CC BY; no NonCommercial, ShareAlike,",
        "NoDerivatives, Sampling+ or unknown-license material is included.",
        "",
    ]
    n = 0
    for source in sorted(by_source):
        items = sorted(by_source[source].values(), key=lambda r: (r["license"], r["attribution"]))
        if source == "nsynth":
            lines.append(f"## {source} ({notes[source]} notes, one dataset credit)")
        else:
            lines.append(f"## {source} ({len(items)} recordings, {notes[source]} notes)")
        lines.append("")
        dataset_level = {r.get("dataset_attribution") for r in items if r.get("dataset_attribution")}
        for d in sorted(dataset_level):
            lines.append(f"{d}")
            lines.append("")
        if source == "nsynth":
            # One dataset credit covers every NSynth note; listing 300k notes adds nothing.
            n += 1
            continue
        for r in items:
            lic = license_display(r["license"])
            lines.append(f"- {r['attribution']} — [{lic}]({r['license_url']})")
            n += 1
        lines.append("")
    Path(out_path).write_text("\n".join(lines) + "\n", encoding="utf-8")
    return n
