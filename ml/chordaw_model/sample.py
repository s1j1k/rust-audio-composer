"""Generate notes from prompts, and measure whether they come out at the right pitch.

Prompts may end with a note name ("bright plucked guzheng note C4"): it's split off
and fed to the model as the MIDI pitch condition, the rest is the caption. That
mirrors the app, where the pitch comes from the key you press, not from the text.
"""

from __future__ import annotations

import re

import numpy as np
import torch

from .config import NULL_PITCH, SAMPLE_RATE
from .flow import sample as flow_sample

DEFAULT_PROMPTS = [
    "bright plucked guzheng note C4",
    "dark gritty 808 C2",
    "soft felt piano A3",
    "clean bowed strings note, slow swelling attack, long sustained tone G3",
    "punchy electric bass note, short decay E2",
    "metallic struck mallet note, long ringing decay C5",
    "warm blown flute note, soft attack D5",
    "bright synth lead note, fast attack A4",
]

_NOTE = re.compile(r"\s*\b([A-Ga-g])([#b]?)(-?\d)\s*$")
_SEMI = {"c": 0, "d": 2, "e": 4, "f": 5, "g": 7, "a": 9, "b": 11}


def parse_prompt(prompt: str, default_midi: int = 60) -> tuple[str, int]:
    """'soft felt piano A3' -> ('soft felt piano', 57)."""
    m = _NOTE.search(prompt)
    if not m:
        return prompt.strip(), default_midi
    letter, acc, octave = m.groups()
    midi = 12 * (int(octave) + 1) + _SEMI[letter.lower()] + (1 if acc == "#" else -1 if acc == "b" else 0)
    return prompt[: m.start()].strip().rstrip(","), max(0, min(127, midi))


class Generator:
    """Bundles the frozen VAE decoder, the (EMA) DiT and the text encoder."""

    def __init__(self, vae, dit, text_encoder, latent_scale: float, n_frames: int, device="cpu"):
        self.vae, self.dit, self.text = vae.eval(), dit.eval(), text_encoder
        self.scale, self.n_frames = latent_scale, n_frames
        self.device = torch.device(device)

    @torch.no_grad()
    def generate(self, prompts: list[str], velocity: int = 100, steps: int = 16, cfg_scale: float = 3.0,
                 solver: str = "heun", seed: int | None = 0) -> list[tuple[str, int, np.ndarray]]:
        """-> [(caption, midi, mono float32 audio at 44.1 kHz)]."""
        parsed = [parse_prompt(p) for p in prompts]
        caps = [c for c, _ in parsed]
        midis = torch.tensor([m for _, m in parsed], device=self.device)
        vel = torch.full_like(midis, velocity)
        emb, mask = self.text(caps)
        emb, mask = emb.to(self.device), mask.to(self.device)
        g = torch.Generator(device=self.device).manual_seed(seed) if seed is not None else None
        shape = (len(prompts), self.vae.cfg.latent_dim, self.n_frames)
        z = flow_sample(self.dit, shape, emb, mask, midis, vel, steps, cfg_scale, solver, generator=g)
        audio = self.vae.decode(z / self.scale).float().clamp(-1, 1).cpu().numpy()
        return [(c, int(m), a) for (c, m), a in zip(parsed, audio)]


def pitch_report(results: list[tuple[str, int, np.ndarray]]) -> dict:
    """Run the dataset's pYIN estimator on generated notes: how often is the note
    within 50 cents of the requested pitch, and how far off on average?"""
    from chordaw_data.labels import estimate_pitch, hz_to_midi

    rows = []
    for cap, midi, audio in results:
        if midi == NULL_PITCH:
            continue
        p = estimate_pitch(audio, SAMPLE_RATE)
        err = None if p.f0_hz is None else 100 * (hz_to_midi(p.f0_hz) - midi)
        rows.append({"caption": cap, "midi": midi, "estimated_midi": p.midi, "cents_error": err, "voiced": p.voiced_fraction})
    errs = [abs(r["cents_error"]) for r in rows if r["cents_error"] is not None]
    return {
        "within_50_cents": sum(e <= 50 for e in errs) / max(1, len(rows)),
        "octave_or_better": sum(min(e % 1200, 1200 - e % 1200) <= 50 for e in errs) / max(1, len(rows)),
        "mean_abs_cents": float(np.mean(errs)) if errs else None,
        "unvoiced": sum(r["cents_error"] is None for r in rows),
        "rows": rows,
    }
