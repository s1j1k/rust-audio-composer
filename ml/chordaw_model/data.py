"""Training data: stream the WebDataset shards built by `chordaw_data`, and refuse
to train on anything that isn't license-clean.

Why an IterableDataset over tars: reading shards front-to-back is the fastest way
to get audio off Google Drive / local disk, and each DataLoader worker simply takes
every k-th shard. A shuffle buffer mixes examples across shards.
"""

from __future__ import annotations

import io
import random
from pathlib import Path

import numpy as np
import torch
from torch.utils.data import IterableDataset, get_worker_info

from chordaw_data.manifest import read_manifest, write_attribution
from chordaw_data.pipeline import verify
from chordaw_data.shards import read_shard

from .config import NULL_PITCH, NULL_VELOCITY, SAMPLE_RATE


def license_gate(dataset_dir: Path, attribution_out: Path | None = None) -> int:
    """Refuse to train unless every manifest row and every shard example passes the
    license gate (CC0 / public domain / CC BY with provenance). Raises
    `LicenseRejected` otherwise. Writes ATTRIBUTION.md next to the checkpoints, so
    the credits always travel with the model. Returns the number of examples."""
    dataset_dir = Path(dataset_dir)
    n = verify(dataset_dir)
    if attribution_out is not None:
        Path(attribution_out).parent.mkdir(parents=True, exist_ok=True)
        write_attribution(read_manifest(dataset_dir / "manifest.jsonl"), attribution_out)
    return n


def decode_flac(data: bytes) -> np.ndarray:
    import soundfile as sf

    y, sr = sf.read(io.BytesIO(data), dtype="float32", always_2d=True)
    if sr != SAMPLE_RATE:
        raise ValueError(f"expected {SAMPLE_RATE} Hz shards, got {sr}")
    return y.mean(axis=1)


def fit_length(y: np.ndarray, n: int) -> np.ndarray:
    """Pad with silence or crop the tail so every note is exactly n samples, with a
    short fade if we cut (notes start at their onset, so we never crop the front)."""
    if len(y) >= n:
        y = y[:n].copy()
        f = min(n, int(0.02 * SAMPLE_RATE))
        y[-f:] *= np.linspace(1, 0, f, dtype=np.float32)
        return y
    return np.pad(y, (0, n - len(y)))


class NoteShards(IterableDataset):
    """Yields dicts: audio [n] float32, pitch, velocity (ints, NULL_* if unknown),
    caption (one of the caption variants, picked at random each epoch).

    mode="note": whole notes fit to `n_samples` (DiT training).
    mode="crop": random `n_samples` crops, half of them starting at the onset
                 (VAE training: attacks are the hardest part to reconstruct).
    """

    def __init__(self, dataset_dir: Path, n_samples: int, mode: str = "note", shuffle_buffer: int = 512, seed: int = 0, loop: bool = True):
        self.shards = sorted((Path(dataset_dir) / "shards").glob("*.tar"))
        if not self.shards:
            raise FileNotFoundError(f"no shards in {dataset_dir}/shards")
        self.n = n_samples
        self.mode = mode
        self.buf = shuffle_buffer
        self.seed = seed
        self.loop = loop

    def _examples(self, rng: random.Random):
        info = get_worker_info()
        shards = self.shards
        if info is not None and len(shards) >= info.num_workers:
            shards = shards[info.id :: info.num_workers]
        while True:
            order = list(shards)
            rng.shuffle(order)
            for s in order:
                for _, flac, meta in read_shard(s):
                    yield flac, meta
            if not self.loop:
                return

    def _make(self, flac: bytes, meta: dict, rng: random.Random) -> dict:
        y = decode_flac(flac)
        if self.mode == "crop":
            if len(y) > self.n and rng.random() > 0.5:
                start = rng.randrange(0, len(y) - self.n)
                y = y[start:]
            y = np.pad(y[: self.n], (0, max(0, self.n - len(y))))
        else:
            y = fit_length(y, self.n)
        pitch = meta.get("pitch_midi")
        vel = meta.get("velocity")
        caps = meta.get("captions") or [meta.get("caption") or ""]
        return {
            "audio": torch.from_numpy(y.astype(np.float32)),
            "pitch": torch.tensor(int(pitch) if pitch is not None else NULL_PITCH),
            "velocity": torch.tensor(int(vel) if vel is not None else NULL_VELOCITY),
            "caption": rng.choice(caps),
        }

    def __iter__(self):
        info = get_worker_info()
        rng = random.Random(self.seed + (info.id if info else 0) * 1009 + random.randrange(1 << 30))
        buf: list = []
        for flac, meta in self._examples(rng):
            buf.append((flac, meta))
            if len(buf) >= self.buf:
                i = rng.randrange(len(buf))
                buf[i], buf[-1] = buf[-1], buf[i]
                yield self._make(*buf.pop(), rng)
        rng.shuffle(buf)
        for item in buf:
            yield self._make(*item, rng)


def collate(items: list[dict]) -> dict:
    return {
        "audio": torch.stack([i["audio"] for i in items]),
        "pitch": torch.stack([i["pitch"] for i in items]),
        "velocity": torch.stack([i["velocity"] for i in items]),
        "caption": [i["caption"] for i in items],
    }


def loader(dataset_dir: Path, n_samples: int, batch: int, mode: str, num_workers: int = 2, seed: int = 0):
    ds = NoteShards(dataset_dir, n_samples, mode=mode, seed=seed)
    return torch.utils.data.DataLoader(
        ds, batch_size=batch, collate_fn=collate, num_workers=num_workers,
        pin_memory=torch.cuda.is_available(), drop_last=True, persistent_workers=num_workers > 0,
    )
