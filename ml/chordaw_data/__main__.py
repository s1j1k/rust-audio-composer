"""Command line: `python -m chordaw_data <command> ...` (run from the ml/ folder).

    nsynth       stream NSynth notes into data/raw/nsynth
    freesound    harvest CC0/CC BY instrument samples into data/raw/freesound
    process      raw -> single notes -> labels -> captions -> WebDataset shards
    verify       re-check every manifest row and shard example against the license gate
    attribution  regenerate ATTRIBUTION.md from a manifest
    stats        regenerate stats.json / stats.md from a manifest
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="chordaw_data", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("nsynth", help="stream NSynth (CC BY 4.0) notes")
    p.add_argument("--split", default="test", choices=["test", "valid", "train"])
    p.add_argument("--limit", type=int, default=None, help="stop after N new notes (default: whole split)")
    p.add_argument("--out", type=Path, default=Path("data/raw/nsynth"))

    p = sub.add_parser("freesound", help="harvest Freesound CC0/CC BY instrument samples (needs FREESOUND_API_KEY)")
    p.add_argument("--queries", nargs="*", default=None, help="instrument queries (default: built-in list)")
    p.add_argument("--per-query", type=int, default=20)
    p.add_argument("--no-single-event", action="store_true", help="don't add the ac_single_event filter")
    p.add_argument("--out", type=Path, default=Path("data/raw/freesound"))

    p = sub.add_parser("process", help="extract, label and shard")
    p.add_argument("--raw", type=Path, nargs="+", default=[Path("data/raw/nsynth"), Path("data/raw/freesound")])
    p.add_argument("--out", type=Path, default=Path("data/dataset"))
    p.add_argument("--shard-size", type=int, default=1000)
    p.add_argument("--limit", type=int, default=None, help="stop after N kept notes")
    p.add_argument("--workers", type=int, default=1, help="parallel processes (use all cores on the GPU box)")

    p = sub.add_parser("verify", help="license-check a built dataset")
    p.add_argument("dataset", type=Path, nargs="?", default=Path("data/dataset"))

    p = sub.add_parser("attribution", help="write ATTRIBUTION.md from a manifest")
    p.add_argument("manifest", type=Path)
    p.add_argument("--out", type=Path, default=None)

    p = sub.add_parser("stats", help="write stats.json/.md from a manifest")
    p.add_argument("manifest", type=Path)

    a = ap.parse_args(argv)
    if a.cmd == "nsynth":
        from .sources.nsynth import download

        download(a.out, a.split, a.limit)
    elif a.cmd == "freesound":
        from .sources.freesound import harvest

        print(json.dumps(harvest(a.out, a.queries, a.per_query, single_event=not a.no_single_event), indent=2))
    elif a.cmd == "process":
        from .pipeline import process

        raws = [r for r in a.raw if (r / "manifest.jsonl").exists()]
        if not raws:
            print("no raw manifests found; run `nsynth` or `freesound` first", file=sys.stderr)
            return 1
        stats = process(raws, a.out, a.shard_size, a.limit, a.workers)
        print(json.dumps({k: stats[k] for k in ("notes", "by_license", "by_source")}, indent=2))
    elif a.cmd == "verify":
        from .pipeline import verify

        n = verify(a.dataset)
        print(f"OK: {n} examples, all CC0 / public domain / CC BY with provenance")
    elif a.cmd == "attribution":
        from .manifest import read_manifest, write_attribution

        out = a.out or a.manifest.parent / "ATTRIBUTION.md"
        n = write_attribution(read_manifest(a.manifest), out)
        print(f"{n} credits -> {out}")
    elif a.cmd == "stats":
        from .manifest import read_manifest
        from .stats import compute, write_report

        write_report(compute(read_manifest(a.manifest)), a.manifest.parent)
        print(f"stats -> {a.manifest.parent / 'stats.md'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
