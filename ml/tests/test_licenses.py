"""The license gate must reject anything that isn't CC0 / public domain / CC BY,
at query time (API results), at write time (ManifestWriter), at read time
(read_manifest) and in a built dataset (verify)."""

import json

import pytest

from chordaw_data.licenses import LicenseRejected, check_row, classify_license
from chordaw_data.manifest import ManifestWriter, gate_row, read_manifest, write_attribution
from chordaw_data.sources import freesound

REJECT = [
    # NonCommercial in every spelling we've seen
    "Attribution NonCommercial",
    "Attribution Noncommercial",
    "CC BY-NC 4.0",
    "CC-BY-NC-4.0",
    "cc by nc",
    "CC BY-NC-SA 3.0",
    "Creative Commons Attribution-NonCommercial 4.0 International",
    "http://creativecommons.org/licenses/by-nc/3.0/",
    "https://creativecommons.org/licenses/by-nc/4.0/",
    "https://creativecommons.org/licenses/by-nc-nd/4.0/",
    "CC BY 4.0 (non-commercial use only)",
    # Sampling+ and friends
    "Sampling+",
    "http://creativecommons.org/licenses/sampling+/1.0/",
    "Sampling Plus 1.0",
    "personal use only",
    "Free for personal use",
    "educational use",
    # commercial-OK but with obligations a model can't honour
    "CC BY-SA 4.0",
    "https://creativecommons.org/licenses/by-sa/4.0/",
    "CC BY-ND 4.0",
    "https://creativecommons.org/licenses/by-nd/3.0/",
    # missing / unknown / proprietary
    None,
    "",
    "   ",
    "unknown",
    "royalty free",
    "All rights reserved",
    "Copyright 2020 Someone",
    "MIT",  # a software license, not something we recognise for audio: default deny
    "https://creativecommons.org/licenses/by/2.0/",  # version we haven't vetted
    "https://example.com/creativecommons.org/licenses/by/4.0/",
]

ALLOW = {
    "Creative Commons 0": "CC0-1.0",
    "CC0": "CC0-1.0",
    "cc0 1.0": "CC0-1.0",
    "http://creativecommons.org/publicdomain/zero/1.0/": "CC0-1.0",
    "https://creativecommons.org/publicdomain/zero/1.0/legalcode": "CC0-1.0",
    "Public Domain Mark 1.0": "PDM-1.0",
    "Attribution": "CC-BY-4.0",
    "http://creativecommons.org/licenses/by/3.0/": "CC-BY-3.0",
    "https://creativecommons.org/licenses/by/4.0/": "CC-BY-4.0",
    "CC BY 4.0": "CC-BY-4.0",
    "CC-BY-4.0": "CC-BY-4.0",
}


@pytest.mark.parametrize("raw", REJECT)
def test_rejects_non_commercial_and_unknown(raw):
    v = classify_license(raw)
    assert not v.ok, f"{raw!r} must be rejected"
    assert v.license_id is None


@pytest.mark.parametrize("raw,expected", ALLOW.items())
def test_allows_cc0_and_cc_by(raw, expected):
    v = classify_license(raw)
    assert v.ok and v.license_id == expected


def good_row(**kw):
    row = {
        "key": "k1",
        "source": "freesound",
        "source_id": "freesound/1",
        "original_url": "https://freesound.org/s/1/",
        "author": "someone",
        "license": "http://creativecommons.org/licenses/by/4.0/",
        "attribution": '"Guzheng A4" by someone (https://freesound.org/s/1/)',
    }
    row.update(kw)
    return row


def test_row_needs_full_provenance():
    assert check_row(good_row()) == "CC-BY-4.0"
    for field in ("source", "original_url", "author", "license", "attribution"):
        with pytest.raises(LicenseRejected):
            check_row(good_row(**{field: ""}))


def test_row_license_url_must_agree():
    with pytest.raises(LicenseRejected):
        check_row(good_row(license="CC0", license_url="https://creativecommons.org/licenses/by-nc/4.0/"))
    with pytest.raises(LicenseRejected):
        check_row(good_row(license="CC0", license_url="https://creativecommons.org/licenses/by/4.0/"))


def test_manifest_writer_refuses_nc(tmp_path):
    path = tmp_path / "manifest.jsonl"
    with ManifestWriter(path) as mw:
        mw.add(good_row())
        with pytest.raises(LicenseRejected):
            mw.add(good_row(key="k2", license="Attribution NonCommercial"))
        with pytest.raises(LicenseRejected):
            mw.add(good_row(key="k3", license="Sampling+"))
        with pytest.raises(LicenseRejected):
            mw.add(good_row(key="k4", license=None))
    lines = path.read_text().splitlines()
    assert len(lines) == 1
    assert json.loads(lines[0])["license"] == "CC-BY-4.0"


def test_read_manifest_catches_hand_edited_nc_row(tmp_path):
    path = tmp_path / "manifest.jsonl"
    rows = [good_row(), good_row(key="bad", license="https://creativecommons.org/licenses/by-nc/4.0/")]
    path.write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    with pytest.raises(LicenseRejected):
        list(read_manifest(path, strict=True))
    kept = list(read_manifest(path, strict=False))
    assert [r["key"] for r in kept] == ["k1"]


def test_freesound_query_filter_only_asks_for_commercial_licenses():
    f = freesound.build_filter()
    assert 'license:("Creative Commons 0" OR "Attribution")' in f
    assert 'category:"Instrument samples"' in f
    assert "loopable:false" in f
    assert "NonCommercial" not in f


def test_freesound_results_post_filtered():
    results = [
        {"id": 1, "license": "http://creativecommons.org/publicdomain/zero/1.0/"},
        {"id": 2, "license": "http://creativecommons.org/licenses/by-nc/3.0/"},
        {"id": 3, "license": "Attribution NonCommercial"},
        {"id": 4, "license": "http://creativecommons.org/licenses/sampling+/1.0/"},
        {"id": 5, "license": "Attribution"},
        {"id": 6},
    ]
    ok = [r["id"] for r in results if freesound.license_ok(r)[0]]
    assert ok == [1, 5]


def test_freesound_row_is_gated_and_attributed():
    r = {"id": 42, "name": "Guzheng D4.wav", "username": "zheng_player", "license": "http://creativecommons.org/licenses/by/3.0/",
         "url": "https://freesound.org/people/zheng_player/sounds/42/", "tags": ["guzheng", "pluck"]}
    row = gate_row(freesound.to_manifest_row(r, "audio/42.ogg", "guzheng"))
    assert row["license"] == "CC-BY-3.0"
    assert "zheng_player" in row["attribution"] and "freesound.org" in row["attribution"]
    nc = dict(r, license="http://creativecommons.org/licenses/by-nc/3.0/")
    with pytest.raises(LicenseRejected):
        gate_row(freesound.to_manifest_row(nc, "audio/42.ogg", "guzheng"))


def test_attribution_file_lists_cc_by_authors(tmp_path):
    rows = [
        good_row(),
        good_row(key="k2", source_id="freesound/2", original_url="https://freesound.org/s/2/", author="cc0person",
                 license="Creative Commons 0", attribution='"Koto C4" by cc0person (https://freesound.org/s/2/)'),
    ]
    out = tmp_path / "ATTRIBUTION.md"
    n = write_attribution(rows, out)
    text = out.read_text(encoding="utf-8")
    assert n == 2
    assert '"Guzheng A4" by someone' in text and "CC BY 4.0" in text
    assert "cc0person" in text
    with pytest.raises(LicenseRejected):
        write_attribution([good_row(license="CC BY-NC 4.0")], out)
