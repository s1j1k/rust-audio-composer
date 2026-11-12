"""Resumable checkpoints, saved every N minutes (Colab sessions die without warning).

Each save writes to a temp file then renames it over `last.pt`, so a session dying
mid-write never corrupts the checkpoint; the previous one is kept as `prev.pt`.
"""

from __future__ import annotations

import os
import time
from pathlib import Path

import torch


class Checkpointer:
    def __init__(self, directory: Path, every_minutes: float):
        self.dir = Path(directory)
        self.dir.mkdir(parents=True, exist_ok=True)
        self.every = every_minutes * 60
        self.last_save = time.monotonic()

    @property
    def path(self) -> Path:
        return self.dir / "last.pt"

    def due(self) -> bool:
        return time.monotonic() - self.last_save >= self.every

    def save(self, state: dict) -> Path:
        tmp = self.dir / "last.pt.tmp"
        torch.save(state, tmp)
        if self.path.exists():
            os.replace(self.path, self.dir / "prev.pt")
        os.replace(tmp, self.path)
        self.last_save = time.monotonic()
        return self.path

    def load(self, map_location="cpu") -> dict | None:
        for p in (self.path, self.dir / "prev.pt"):
            if p.exists():
                try:
                    return torch.load(p, map_location=map_location, weights_only=False)
                except Exception as e:  # truncated by a dying session: fall back
                    print(f"[checkpoint] couldn't read {p}: {e}")
        return None
