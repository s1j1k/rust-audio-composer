"""The license gate: decides whether a clip may enter the dataset at all.

Why this exists
---------------
Songs made with ChorDAW must be commercially usable, and a model trained on a clip
can reproduce parts of it. So the only clips we ever train on are ones whose license
lets anyone use them commercially *without* extra strings beyond giving credit:

* CC0 1.0 / Public Domain Mark  -> "CC0-1.0" / "PDM-1.0"
* CC BY (Attribution) 3.0/4.0    -> "CC-BY-3.0" / "CC-BY-4.0" (we record the credit)

Everything else is rejected, including licenses that *do* allow commercial use but
add obligations we can't honour inside a model (ShareAlike, NoDerivatives), and of
course NonCommercial, Sampling+, "personal use", and missing/unknown licenses.

The gate is an **allowlist, default deny**: a string we don't recognise is rejected,
never guessed. NC is checked *before* anything else because the dangerous mistake is
"Attribution NonCommercial" matching a naive `"attribution" in s` test.

The same function runs at query time (filtering API results), at ingest (before any
audio is written), when a manifest is loaded, and in `verify`.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

# Canonical ids we allow, with the URL we cite in attribution.
ALLOWED: dict[str, str] = {
    "CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/",
    "PDM-1.0": "https://creativecommons.org/publicdomain/mark/1.0/",
    "CC-BY-3.0": "https://creativecommons.org/licenses/by/3.0/",
    "CC-BY-4.0": "https://creativecommons.org/licenses/by/4.0/",
}

# Licenses that need attribution text (CC0/PDM rows still carry one: good practice).
ATTRIBUTION_REQUIRED = {"CC-BY-3.0", "CC-BY-4.0"}

# Red flags: if any of these appear anywhere in the raw string, it's rejected even
# if another part of the string looks fine ("CC BY 4.0 (non-commercial use only)").
_DENY_PATTERNS: list[tuple[re.Pattern[str], str]] = [
    (re.compile(r"\bnc\b|by-nc|noncommercial|non-commercial|non commercial", re.I), "NonCommercial"),
    (re.compile(r"sampling\s*\+|sampling plus|samplingplus", re.I), "Sampling+"),
    (re.compile(r"personal\s+use|private\s+use|educational\s+use", re.I), "personal/educational use only"),
    (re.compile(r"\bnd\b|-nd\b|noderiv|no deriv", re.I), "NoDerivatives"),
    (re.compile(r"\bsa\b|-sa\b|sharealike|share alike|share-alike", re.I), "ShareAlike"),
    (re.compile(r"all rights reserved|copyright|proprietary|royalty", re.I), "not an open license"),
]

# Exact (normalised) names -> canonical id. Freesound uses "Creative Commons 0" and
# "Attribution"; NSynth's page says "CC BY 4.0".
_NAMES: dict[str, str] = {
    "cc0": "CC0-1.0",
    "cc0 1.0": "CC0-1.0",
    "cc0-1.0": "CC0-1.0",
    "cc-0": "CC0-1.0",
    "creative commons 0": "CC0-1.0",
    "creative commons zero": "CC0-1.0",
    "public domain": "PDM-1.0",
    "public domain mark": "PDM-1.0",
    "public domain mark 1.0": "PDM-1.0",
    "pdm-1.0": "PDM-1.0",
    "cc by 3.0": "CC-BY-3.0",
    "cc-by-3.0": "CC-BY-3.0",
    "cc by 4.0": "CC-BY-4.0",
    "cc-by-4.0": "CC-BY-4.0",
    "creative commons attribution 4.0": "CC-BY-4.0",
    "creative commons attribution 4.0 international": "CC-BY-4.0",
    "creative commons attribution 3.0": "CC-BY-3.0",
    # Freesound's bare "Attribution" doesn't carry a version; Freesound's API returns
    # the version in the license URL, which we prefer. Without it we assume 4.0
    # (Freesound's current CC BY) -- both versions allow commercial use with credit.
    "attribution": "CC-BY-4.0",
}

_URLS: list[tuple[re.Pattern[str], str]] = [
    (re.compile(r"^(https?://)?(www\.)?creativecommons\.org/publicdomain/zero/1\.0(/.*)?$", re.I), "CC0-1.0"),
    (re.compile(r"^(https?://)?(www\.)?creativecommons\.org/publicdomain/mark/1\.0(/.*)?$", re.I), "PDM-1.0"),
    (re.compile(r"^(https?://)?(www\.)?creativecommons\.org/licenses/by/3\.0(/.*)?$", re.I), "CC-BY-3.0"),
    (re.compile(r"^(https?://)?(www\.)?creativecommons\.org/licenses/by/4\.0(/.*)?$", re.I), "CC-BY-4.0"),
]


class LicenseRejected(ValueError):
    """Raised when a clip or manifest row fails the gate."""


@dataclass(frozen=True)
class Verdict:
    ok: bool
    license_id: str | None
    reason: str


def classify_license(raw: str | None) -> Verdict:
    """Map a raw license string (name or URL) to an allowed canonical id, or reject."""
    if raw is None or not str(raw).strip():
        return Verdict(False, None, "missing license")
    s = str(raw).strip()
    for pat, why in _DENY_PATTERNS:
        if pat.search(s):
            return Verdict(False, None, f"{why}: {s!r}")
    if s in ALLOWED:  # already canonical
        return Verdict(True, s, "ok")
    for pat, lid in _URLS:
        if pat.match(s):
            return Verdict(True, lid, "ok")
    norm = re.sub(r"\s+", " ", s.lower()).strip()
    if norm in _NAMES:
        return Verdict(True, _NAMES[norm], "ok")
    return Verdict(False, None, f"unknown license (default deny): {s!r}")


def is_allowed(raw: str | None) -> bool:
    return classify_license(raw).ok


REQUIRED_FIELDS = ("source", "original_url", "author", "license", "attribution")


def check_row(row: dict) -> str:
    """Validate a manifest row; returns the canonical license id or raises.

    A row must say where the clip came from, who made it, under what license, and
    the credit line we'd print. Missing provenance is treated like a bad license:
    if we can't prove a clip is usable, it isn't.
    """
    missing = [f for f in REQUIRED_FIELDS if not str(row.get(f) or "").strip()]
    if missing:
        raise LicenseRejected(f"row {row.get('key') or row.get('source_id')!r} missing {missing}")
    verdict = classify_license(row["license"])
    if not verdict.ok:
        raise LicenseRejected(f"row {row.get('key') or row.get('source_id')!r}: {verdict.reason}")
    # A row that was already canonicalised must not disagree with its URL, if given.
    lic_url = str(row.get("license_url") or "").strip()
    if lic_url:
        url_verdict = classify_license(lic_url)
        if not url_verdict.ok:
            raise LicenseRejected(f"row {row.get('key')!r}: license_url {url_verdict.reason}")
        if url_verdict.license_id != verdict.license_id:
            raise LicenseRejected(
                f"row {row.get('key')!r}: license {verdict.license_id} != license_url {url_verdict.license_id}"
            )
    return verdict.license_id  # type: ignore[return-value]


def license_url(license_id: str) -> str:
    return ALLOWED[license_id]


def license_display(license_id: str) -> str:
    return {
        "CC0-1.0": "CC0 1.0",
        "PDM-1.0": "Public Domain Mark 1.0",
        "CC-BY-3.0": "CC BY 3.0",
        "CC-BY-4.0": "CC BY 4.0",
    }[license_id]
