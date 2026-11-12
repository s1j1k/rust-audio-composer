"""Freesound APIv2 harvester: CC0 + Attribution instrument samples only.

Mirrors the app's Rust client (`src/library/freesound.rs`):
  * filter: category:"Instrument samples", loopable:false, duration 0.05-12 s,
    license:("Creative Commons 0" OR "Attribution")  <- query-time gate (belt)
  * every result is re-checked against our license gate before download (braces),
    because packs mix licenses and the API filter is not a legal guarantee;
  * we download the HQ OGG preview (needs only an API key; originals need OAuth2).

On top of the Rust filter we ask for single events (`ac_single_event:true`, from
Freesound's Audio Commons analysis); if the API rejects that field we retry
without it -- `process` slices multi-note files anyway.

The API key comes from the FREESOUND_API_KEY environment variable and is never
written anywhere. Freesound allows 60 requests/minute; we pace at ~1 req/s.

NOTE on terms: the *sounds* are CC0/CC BY, but Freesound's API terms of use cover
non-commercial use of the API itself; for a commercial product, check with the
Freesound team (MTG-UPF) before running a large harvest. See ml/README.md.
"""

from __future__ import annotations

import json
import os
import sys
import time
import urllib.parse
from pathlib import Path

from ..licenses import LicenseRejected, classify_license
from ..manifest import ManifestWriter, existing_ids, gate_row

API = "https://freesound.org/apiv2"
FIELDS = "id,name,username,license,pack,duration,previews,note_midi,note_confidence,url,tags"
USER_AGENT = "ChorDAW-dataset/0.1"
REQUEST_INTERVAL_S = 1.05

# Western + non-Western pitched instruments. Guzheng first: it's the user's example.
DEFAULT_QUERIES = [
    # East Asian
    "guzheng", "koto", "gayageum", "guqin", "pipa", "erhu", "yangqin", "dizi", "shakuhachi",
    "shamisen", "hulusi", "sheng",
    # South / West / Central Asian
    "sitar", "tanpura", "santoor", "bansuri", "oud", "saz", "qanun", "ney", "duduk", "kamancheh",
    # African
    "kalimba", "mbira", "kora", "ngoni", "balafon",
    # Southeast Asian / Americas / other
    "gamelan", "gong", "angklung", "steelpan", "handpan", "charango", "pan flute", "didgeridoo",
    # Western
    "piano", "electric piano", "harpsichord", "celesta", "organ", "harp", "acoustic guitar",
    "electric guitar", "bass guitar", "ukulele", "banjo", "mandolin", "violin", "viola", "cello",
    "double bass", "flute", "recorder", "clarinet", "oboe", "bassoon", "saxophone", "trumpet",
    "trombone", "french horn", "tuba", "marimba", "xylophone", "vibraphone", "glockenspiel",
    "tubular bells", "music box", "accordion", "harmonica", "synth",
]

FREESOUND_COMMERCIAL_OK = ("Creative Commons 0", "Attribution")


def build_filter(single_event: bool = True, detected_note_only: bool = False) -> str:
    """Same clauses as `build_filter` in src/library/freesound.rs (LicenseFilter::CommercialOk)."""
    f = ['category:"Instrument samples"', "loopable:false", "duration:[0.05 TO 12]"]
    if detected_note_only:
        f.append("note_confidence:[0.5 TO *]")
    if single_event:
        f.append("ac_single_event:true")
    f.append('license:("Creative Commons 0" OR "Attribution")')
    return " ".join(f)


def _get(url: str, api_key: str | None, timeout: float = 30.0):
    import requests

    headers = {"User-Agent": USER_AGENT}
    if api_key:
        headers["Authorization"] = f"Token {api_key.strip()}"
    return requests.get(url, headers=headers, timeout=timeout)


def search_url(query: str, page: int, single_event: bool) -> str:
    params = {
        "query": query.strip(),
        "filter": build_filter(single_event),
        "fields": FIELDS,
        "page_size": "100",
        "page": str(max(1, page)),
    }
    return f"{API}/search/?" + urllib.parse.urlencode(params, quote_via=urllib.parse.quote)


def license_ok(result: dict) -> tuple[bool, str]:
    """Query-side gate on one API result (license may be a name or a CC URL)."""
    v = classify_license(result.get("license"))
    return v.ok, v.reason


def to_manifest_row(result: dict, rel_path: str, query: str) -> dict:
    sid = int(result["id"])
    name = result.get("name") or f"sound {sid}"
    user = result.get("username") or ""
    page = result.get("url") or f"https://freesound.org/s/{sid}/"
    return {
        "source": "freesound",
        "source_id": f"freesound/{sid}",
        "path": rel_path,
        "original_url": page,
        "author": user,
        "license": result.get("license"),  # canonicalised by the gate on write
        "attribution": f"\"{name}\" by {user} ({page})",
        "source_sample_rate": None,  # previews are 44.1 kHz OGG
        "freesound": {
            "id": sid,
            "name": name,
            "tags": list(result.get("tags") or []),
            "pack": result.get("pack"),
            "duration": result.get("duration"),
            "note_midi": result.get("note_midi"),
            "note_confidence": result.get("note_confidence"),
            "query": query,
            "audio": "preview-hq-ogg",
        },
    }


def preview_url(result: dict) -> str | None:
    p = result.get("previews") or {}
    return p.get("preview-hq-ogg") or p.get("preview-hq-mp3")


def harvest(
    out_dir: Path,
    queries: list[str] | None = None,
    per_query: int = 20,
    api_key: str | None = None,
    single_event: bool = True,
) -> dict:
    """Search each query, gate, download previews; returns counters."""
    api_key = api_key or os.environ.get("FREESOUND_API_KEY", "")
    if not api_key.strip():
        raise SystemExit(
            "Set FREESOUND_API_KEY (get one at https://freesound.org/apiv2/apply). It's read from the "
            "environment only and never saved."
        )
    out_dir = Path(out_dir)
    (out_dir / "audio").mkdir(parents=True, exist_ok=True)
    manifest_path = out_dir / "manifest.jsonl"
    have = existing_ids(manifest_path)
    counts = {"downloaded": 0, "rejected_license": 0, "skipped_existing": 0, "errors": 0}
    rejected_log = open(out_dir / "rejected.jsonl", "a", encoding="utf-8")
    with ManifestWriter(manifest_path, append=True) as mw:
        for q in queries or DEFAULT_QUERIES:
            got, page = 0, 1
            while got < per_query:
                time.sleep(REQUEST_INTERVAL_S)
                resp = _get(search_url(q, page, single_event), api_key)
                if resp.status_code == 400 and single_event:
                    print("[freesound] API rejected ac_single_event; continuing without it", file=sys.stderr)
                    single_event = False
                    continue
                if resp.status_code in (401, 403):
                    raise SystemExit("Freesound didn't accept the API key.")
                if resp.status_code == 429:
                    print("[freesound] rate limited; sleeping 60 s", file=sys.stderr)
                    time.sleep(60)
                    continue
                resp.raise_for_status()
                data = resp.json()
                results = data.get("results") or []
                if not results:
                    break
                for r in results:
                    if got >= per_query:
                        break
                    ok, why = license_ok(r)
                    if not ok:
                        counts["rejected_license"] += 1
                        rejected_log.write(json.dumps({"id": r.get("id"), "license": r.get("license"), "reason": why}) + "\n")
                        continue
                    sid = f"freesound/{r['id']}"
                    if sid in have:
                        counts["skipped_existing"] += 1
                        continue
                    url = preview_url(r)
                    if not url:
                        continue
                    try:  # full row check (author, attribution...) *before* downloading
                        gate_row(to_manifest_row(r, "", q))
                    except LicenseRejected as e:
                        counts["rejected_license"] += 1
                        rejected_log.write(json.dumps({"id": r.get("id"), "reason": str(e)}) + "\n")
                        continue
                    ext = ".ogg" if url.endswith(".ogg") else ".mp3"
                    rel = f"audio/{int(r['id'])}{ext}"
                    try:
                        time.sleep(REQUEST_INTERVAL_S)
                        a = _get(url, None)
                        if a.status_code != 200:
                            a = _get(url, api_key)
                        a.raise_for_status()
                    except Exception as e:  # network hiccup: skip this one
                        counts["errors"] += 1
                        print(f"[freesound] download failed for {sid}: {e}", file=sys.stderr)
                        continue
                    row = to_manifest_row(r, rel, q)
                    (out_dir / rel).write_bytes(a.content)
                    mw.add(row)  # second gate: raises on anything not CC0/CC BY
                    have.add(sid)
                    got += 1
                    counts["downloaded"] += 1
                if not data.get("next"):
                    break
                page += 1
            print(f"[freesound] {q!r}: {got} new", file=sys.stderr)
    rejected_log.close()
    return counts
