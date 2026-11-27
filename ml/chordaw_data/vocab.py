"""Instrument vocabulary: map free-text tags/names/NSynth families to an instrument,
a family, and how it's played (articulation).

The timbre words (bright, punchy, long tail, gritty, ...) mirror the stems the app's
Sound Designer already understands (`src/ai/instrument_gen.rs`), so captions written
here read like the prompts users will type.
"""

from __future__ import annotations

import re

# instrument -> (family, articulation). Articulation words appear in captions.
INSTRUMENTS: dict[str, tuple[str, str]] = {
    # --- East Asian ---
    "guzheng": ("zither", "plucked"),
    "koto": ("zither", "plucked"),
    "gayageum": ("zither", "plucked"),
    "yangqin": ("hammered dulcimer", "struck"),
    "pipa": ("lute", "plucked"),
    "shamisen": ("lute", "plucked"),
    "sanxian": ("lute", "plucked"),
    "biwa": ("lute", "plucked"),
    "erhu": ("bowed string", "bowed"),
    "haegeum": ("bowed string", "bowed"),
    "dizi": ("flute", "blown"),
    "shakuhachi": ("flute", "blown"),
    "hulusi": ("reed", "blown"),
    "sheng": ("reed", "blown"),
    "suona": ("reed", "blown"),
    "guqin": ("zither", "plucked"),
    # --- South / Central / West Asian ---
    "sitar": ("lute", "plucked"),
    "tanpura": ("lute", "plucked"),
    "veena": ("lute", "plucked"),
    "sarod": ("lute", "plucked"),
    "santoor": ("hammered dulcimer", "struck"),
    "santur": ("hammered dulcimer", "struck"),
    "bansuri": ("flute", "blown"),
    "oud": ("lute", "plucked"),
    "saz": ("lute", "plucked"),
    "baglama": ("lute", "plucked"),
    "qanun": ("zither", "plucked"),
    "kanun": ("zither", "plucked"),
    "ney": ("flute", "blown"),
    "duduk": ("reed", "blown"),
    "kamancheh": ("bowed string", "bowed"),
    "tabla": ("drum", "struck"),
    # --- African ---
    "kalimba": ("lamellophone", "plucked"),
    "mbira": ("lamellophone", "plucked"),
    "kora": ("harp", "plucked"),
    "ngoni": ("lute", "plucked"),
    "balafon": ("mallet", "struck"),
    "djembe": ("drum", "struck"),
    "talking drum": ("drum", "struck"),
    # --- Southeast Asian / Oceanian / Americas ---
    "gamelan": ("metallophone", "struck"),
    "gong": ("metallophone", "struck"),
    "bonang": ("metallophone", "struck"),
    "angklung": ("idiophone", "shaken"),
    "didgeridoo": ("aerophone", "blown"),
    "charango": ("lute", "plucked"),
    "pan flute": ("flute", "blown"),
    "panpipe": ("flute", "blown"),
    "quena": ("flute", "blown"),
    "steelpan": ("metallophone", "struck"),
    "steel drum": ("metallophone", "struck"),
    "hang drum": ("metallophone", "struck"),
    "handpan": ("metallophone", "struck"),
    "ukulele": ("lute", "plucked"),
    "banjo": ("lute", "plucked"),
    "mandolin": ("lute", "plucked"),
    "bouzouki": ("lute", "plucked"),
    "balalaika": ("lute", "plucked"),
    "accordion": ("free reed", "blown"),
    "harmonica": ("free reed", "blown"),
    "bagpipe": ("reed", "blown"),
    # --- Western orchestral / band ---
    "piano": ("keyboard", "struck"),
    "rhodes": ("keyboard", "struck"),
    "electric piano": ("keyboard", "struck"),
    "harpsichord": ("keyboard", "plucked"),
    "celesta": ("keyboard", "struck"),
    "organ": ("organ", "sustained"),
    "harp": ("harp", "plucked"),
    "acoustic guitar": ("guitar", "plucked"),
    "electric guitar": ("guitar", "plucked"),
    "guitar": ("guitar", "plucked"),
    "bass guitar": ("bass", "plucked"),
    "double bass": ("bowed string", "bowed"),
    "contrabass": ("bowed string", "bowed"),
    "cello": ("bowed string", "bowed"),
    "viola": ("bowed string", "bowed"),
    "violin": ("bowed string", "bowed"),
    "fiddle": ("bowed string", "bowed"),
    "flute": ("flute", "blown"),
    "piccolo": ("flute", "blown"),
    "recorder": ("flute", "blown"),
    "ocarina": ("flute", "blown"),
    "clarinet": ("reed", "blown"),
    "oboe": ("reed", "blown"),
    "bassoon": ("reed", "blown"),
    "saxophone": ("reed", "blown"),
    "sax": ("reed", "blown"),
    "trumpet": ("brass", "blown"),
    "trombone": ("brass", "blown"),
    "french horn": ("brass", "blown"),
    "horn": ("brass", "blown"),
    "tuba": ("brass", "blown"),
    "flugelhorn": ("brass", "blown"),
    "marimba": ("mallet", "struck"),
    "xylophone": ("mallet", "struck"),
    "vibraphone": ("mallet", "struck"),
    "glockenspiel": ("mallet", "struck"),
    "tubular bell": ("metallophone", "struck"),
    "bell": ("metallophone", "struck"),
    "music box": ("idiophone", "plucked"),
    "timpani": ("drum", "struck"),
    "voice": ("vocal", "sung"),
    "vocal": ("vocal", "sung"),
    "choir": ("vocal", "sung"),
    "synth": ("synth", "synthesized"),
    "synthesizer": ("synth", "synthesized"),
    "bass": ("bass", "plucked"),
}

# Words that change *how* it's played, regardless of the instrument default.
ARTICULATION_OVERRIDES = {
    "pizzicato": "plucked",
    "pizz": "plucked",
    "plucked": "plucked",
    "pluck": "plucked",
    "bowed": "bowed",
    "arco": "bowed",
    "staccato": None,  # a duration word, handled by the tail label instead
    "mallet": "struck",
    "struck": "struck",
    "hammered": "struck",
    "strummed": "plucked",
}

# Multi-word names first so "electric guitar" beats "guitar", "bass guitar" beats "bass".
_SORTED = sorted(INSTRUMENTS, key=lambda s: (-len(s.split()), -len(s)))
_ALIASES = {
    "zheng": "guzheng",
    "chinese zither": "guzheng",
    "japanese zither": "koto",
    "kayagum": "gayageum",
    "thumb piano": "kalimba",
    "steelpans": "steelpan",
    "steel-pan": "steelpan",
    "hangdrum": "hang drum",
    "grand piano": "piano",
    "upright piano": "piano",
    "violoncello": "cello",
    "saxophones": "saxophone",
    "glock": "glockenspiel",
    "vibes": "vibraphone",
}


def _tokens(text: str) -> str:
    return " " + re.sub(r"[^a-z0-9]+", " ", text.lower()).strip() + " "


def instrument_from_text(*texts: str) -> tuple[str | None, str | None, str | None]:
    """Find the most specific instrument named in tags/name/description.

    Returns (instrument, family, articulation) or (None, None, None).
    """
    blob = _tokens(" ".join(t for t in texts if t))
    for alias, canon in _ALIASES.items():
        if f" {alias} " in blob:
            blob += f" {canon} "
    found = None
    for name in _SORTED:
        if f" {name} " in blob or f" {name}s " in blob:
            found = name
            break
    if found is None:
        return None, None, None
    family, art = INSTRUMENTS[found]
    for word, override in ARTICULATION_OVERRIDES.items():
        if override and f" {word} " in blob:
            art = override
            break
    return found, family, art


# NSynth: family + source -> instrument phrase and articulation.
NSYNTH_FAMILY = {
    "bass": ("bass", "plucked"),
    "brass": ("brass", "blown"),
    "flute": ("flute", "blown"),
    "guitar": ("guitar", "plucked"),
    "keyboard": ("keyboard", "struck"),
    "mallet": ("mallet", "struck"),
    "organ": ("organ", "sustained"),
    "reed": ("reed", "blown"),
    "string": ("strings", "bowed"),
    "synth_lead": ("synth lead", "synthesized"),
    "vocal": ("voice", "sung"),
}
# Natural names where "acoustic/electric/synth + family" reads oddly.
NSYNTH_NAMES = {
    ("keyboard", "acoustic"): "piano",
    ("keyboard", "electronic"): "electric piano",
    ("keyboard", "synthetic"): "synth keys",
    ("bass", "acoustic"): "acoustic bass",
    ("guitar", "acoustic"): "acoustic guitar",
}
NSYNTH_SOURCE_PREFIX = {"acoustic": "", "electronic": "electric", "synthetic": "synth"}


def nsynth_instrument(family: str, source: str) -> tuple[str, str, str]:
    """('guitar', 'electronic') -> ('electric guitar', 'guitar', 'plucked')."""
    base, art = NSYNTH_FAMILY.get(family, (family.replace("_", " "), "played"))
    prefix = NSYNTH_SOURCE_PREFIX.get(source, "")
    if (family, source) in NSYNTH_NAMES:
        name = NSYNTH_NAMES[(family, source)]
    elif base.startswith("synth") or not prefix:
        name = base
    else:
        name = f"{prefix} {base}"
    if source == "synthetic" and family != "organ":
        art = "synthesized"
    return name, family, art


# NSynth note qualities -> our label axes (these are human/heuristic annotations
# shipped with the dataset, so they override our DSP guess on the same axis).
NSYNTH_QUALITY_LABELS = {
    "bright": ("brightness", "bright"),
    "dark": ("brightness", "dark"),
    "distortion": ("texture", "gritty"),
    "fast_decay": ("tail", "short tail"),
    "long_release": ("tail", "long tail"),
    "percussive": ("attack", "punchy"),
    "reverb": ("space", "reverberant"),
    "multiphonic": ("texture", "multiphonic"),
    "nonlinear_env": ("envelope", "evolving"),
    "tempo-synced": ("envelope", "rhythmic"),
}
