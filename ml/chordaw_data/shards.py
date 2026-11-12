"""WebDataset-style tar shards: `shard-000000.tar` holding `<key>.flac` + `<key>.json`.

Why WebDataset: training reads shards sequentially (fast on any disk or straight
from object storage on the rented GPU box), shards can be shuffled/split across
workers, and a tar of FLAC+JSON is readable with nothing but the standard library.
The `webdataset` pip package reads these directly, but we don't need it to write.
"""

from __future__ import annotations

import io
import json
import re
import tarfile
import time
from pathlib import Path
from typing import Iterator


def safe_key(s: str) -> str:
    """WebDataset splits on the first '.', so keys can't contain dots or slashes."""
    return re.sub(r"[^A-Za-z0-9_-]+", "_", s).strip("_")


class ShardWriter:
    def __init__(self, out_dir: Path, max_per_shard: int = 1000, prefix: str = "shard"):
        self.out_dir = Path(out_dir)
        self.out_dir.mkdir(parents=True, exist_ok=True)
        self.max = max_per_shard
        self.prefix = prefix
        self.index = -1
        self.count_in_shard = 0
        self.tar: tarfile.TarFile | None = None
        self.shard_name = ""
        self.keys: set[str] = set()

    def _next(self) -> None:
        if self.tar:
            self.tar.close()
        self.index += 1
        self.count_in_shard = 0
        self.shard_name = f"{self.prefix}-{self.index:06d}.tar"
        self.tar = tarfile.open(self.out_dir / self.shard_name, "w")

    def _add(self, name: str, data: bytes) -> None:
        info = tarfile.TarInfo(name)
        info.size = len(data)
        info.mtime = int(time.time())
        assert self.tar is not None
        self.tar.addfile(info, io.BytesIO(data))

    def write(self, key: str, flac: bytes, meta: dict) -> str:
        """Add one example; returns the shard file name it went into."""
        if key in self.keys:
            raise ValueError(f"duplicate key {key}")
        if self.tar is None or self.count_in_shard >= self.max:
            self._next()
        self._add(f"{key}.flac", flac)
        self._add(f"{key}.json", json.dumps(meta, ensure_ascii=False, sort_keys=True).encode())
        self.keys.add(key)
        self.count_in_shard += 1
        return self.shard_name

    def close(self) -> None:
        if self.tar:
            self.tar.close()
            self.tar = None

    def __enter__(self) -> "ShardWriter":
        return self

    def __exit__(self, *exc) -> None:
        self.close()


def read_shard(path: Path) -> Iterator[tuple[str, bytes, dict]]:
    """Yield (key, flac_bytes, meta) from one shard (for tests and spot checks)."""
    pending: dict[str, dict] = {}
    with tarfile.open(path, "r") as tar:
        for m in tar:
            if not m.isfile():
                continue
            key, _, ext = m.name.partition(".")
            data = tar.extractfile(m).read()
            pending.setdefault(key, {})[ext] = data
            if "flac" in pending[key] and "json" in pending[key]:
                ex = pending.pop(key)
                yield key, ex["flac"], json.loads(ex["json"])
