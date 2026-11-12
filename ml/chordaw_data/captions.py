"""Template captions from labels, e.g.
"bright plucked guzheng note, fast attack, long ringing decay".

Why templates: they're consistent, and they use exactly the words the app's prompt
box understands. We emit one canonical caption plus a few paraphrases (synonyms the
app also accepts, shuffled clause order) so the text encoder sees variety and the
model doesn't learn one rigid sentence shape.

Pitch is deliberately *not* in the caption: it's a separate conditioning input, and
putting it in the text would let the two disagree.
"""

from __future__ import annotations

import hashlib
import random

SYNONYMS = {
    "bright": ["bright", "crisp", "brilliant"],
    "dark": ["dark", "warm", "mellow"],
    "gritty": ["gritty", "dirty", "noisy"],
    "clean": ["clean", "pure"],
    "metallic": ["metallic", "bell-like", "shimmering"],
}

ATTACK_PHRASE = {
    "punchy": ["fast attack", "punchy attack", "sharp attack"],
    "soft attack": ["soft attack", "gentle attack"],
    "slow swell": ["slow swelling attack", "slow swell-in"],
}


def _tail_phrases(labels: dict[str, str]) -> list[str]:
    tail, env = labels.get("tail"), labels.get("envelope")
    if env == "sustained" and tail != "short tail":
        return ["long sustained tone", "steady sustain"]
    if tail == "long tail":
        return ["long ringing decay", "long tail", "long ringing sustain"]
    if tail == "short tail":
        return ["short decay", "short tail", "quick decay"]
    return []


def captions(instrument: str | None, articulation: str | None, labels: dict[str, str], n_variants: int = 3, seed: str = "") -> list[str]:
    """Return [canonical, variant1, ...]. Deterministic for a given seed (the clip key)."""
    inst = instrument or "instrument"
    art = articulation if articulation and articulation not in ("played", "sustained") else None
    if art and (art in inst or (art == "synthesized" and "synth" in inst)):
        art = None  # no "synthesized synth bass"

    def build(pick) -> str:
        adjs = []
        if "register" in labels:
            adjs.append(labels["register"])
        for axis in ("brightness", "texture"):
            if axis in labels:
                adjs.append(pick(SYNONYMS.get(labels[axis], [labels[axis]])))
        head = " ".join(adjs + ([art] if art else []) + [inst, "note"])
        clauses = []
        if "attack" in labels:
            clauses.append(pick(ATTACK_PHRASE.get(labels["attack"], [labels["attack"]])))
        tails = _tail_phrases(labels)
        if tails:
            clauses.append(pick(tails))
        if labels.get("space") == "reverberant":
            clauses.append(pick(["reverberant", "with room reverb"]))
        return ", ".join([head] + clauses)

    canonical = build(lambda options: options[0])
    out = [canonical]
    rng = random.Random(int(hashlib.sha1(seed.encode()).hexdigest()[:8], 16))
    for _ in range(n_variants * 3):
        if len(out) > n_variants:
            break
        c = build(lambda options: rng.choice(options))
        if c not in out:
            out.append(c)
    return out
