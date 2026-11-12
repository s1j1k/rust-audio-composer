"""Dataset stats report: counts per source / license / instrument / pitch / label."""

from __future__ import annotations

import json
from collections import Counter
from pathlib import Path
from typing import Iterable

from .labels import midi_to_name


def compute(rows: Iterable[dict], rejections: dict[str, int] | None = None) -> dict:
    rows = list(rows)
    by = lambda f: Counter(f(r) for r in rows)  # noqa: E731
    pitches = [r["pitch_midi"] for r in rows if r.get("pitch_midi") is not None]
    octave_n = Counter(p // 12 for p in pitches)
    octave = {f"{midi_to_name(12 * o)}-{midi_to_name(12 * o + 11)}": octave_n[o] for o in sorted(octave_n)}
    labels = Counter(f"{axis}={word}" for r in rows for axis, word in (r.get("labels") or {}).items())
    return {
        "notes": len(rows),
        "total_seconds": round(sum(r.get("duration_s", 0.0) for r in rows), 1),
        "recordings": len({r.get("source_id") or r["original_url"] for r in rows}),
        "by_source": dict(by(lambda r: r["source"]).most_common()),
        "by_license": dict(by(lambda r: r["license"]).most_common()),
        "by_instrument": dict(by(lambda r: r.get("instrument") or "unknown").most_common()),
        "by_family": dict(by(lambda r: r.get("family") or "unknown").most_common()),
        "pitch_range": (
            {"min": min(pitches), "max": max(pitches), "min_name": midi_to_name(min(pitches)), "max_name": midi_to_name(max(pitches))}
            if pitches else None
        ),
        "by_octave": octave,
        "by_label": dict(labels.most_common()),
        "pitch_source": dict(by(lambda r: r.get("pitch_source") or "none").most_common()),
        "rejections": dict(sorted((rejections or {}).items(), key=lambda kv: -kv[1])),
    }


def _table(title: str, d: dict) -> list[str]:
    if not d:
        return []
    out = [f"### {title}", "", "| | count |", "|---|---:|"]
    out += [f"| {k} | {v} |" for k, v in d.items()]
    return out + [""]


def write_report(stats: dict, out_dir: Path) -> None:
    out_dir = Path(out_dir)
    (out_dir / "stats.json").write_text(json.dumps(stats, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    pr = stats.get("pitch_range")
    lines = [
        "# Dataset stats",
        "",
        f"- notes: **{stats['notes']}** ({stats['total_seconds']} s of audio) from {stats['recordings']} recordings",
        f"- pitch range: {pr['min_name']} (MIDI {pr['min']}) – {pr['max_name']} (MIDI {pr['max']})" if pr else "- pitch range: n/a",
        "",
    ]
    for title, key in [
        ("By license", "by_license"),
        ("By source", "by_source"),
        ("By instrument", "by_instrument"),
        ("By family", "by_family"),
        ("By octave", "by_octave"),
        ("Pitch label source", "pitch_source"),
        ("Auto-labels", "by_label"),
        ("Rejected segments / clips (reason)", "rejections"),
    ]:
        lines += _table(title, stats.get(key) or {})
    (out_dir / "stats.md").write_text("\n".join(lines), encoding="utf-8")
