"""Frozen text encoder: captions -> a sequence of token embeddings.

Why a frozen T5 encoder (flan-t5-base): it already understands English (that
"crisp" ~ "bright", that "not" matters), costs nothing to train, and its weights are
Apache-2.0 and trained on text only -- no audio, so the commercial-use rule is not
at risk. We use only the encoder half (~110M params).

Captions in this dataset come from templates, so there are only a few thousand
distinct strings: embeddings are cached per caption and T5 runs once per string,
not once per training step.
"""

from __future__ import annotations

import hashlib

import torch
import torch.nn as nn


class TextEncoder(nn.Module):
    def __init__(self, model_name: str = "google/flan-t5-base", max_tokens: int = 48, device: str | torch.device = "cpu"):
        super().__init__()
        from transformers import AutoTokenizer, T5EncoderModel

        self.model_name = model_name
        self.tokenizer = AutoTokenizer.from_pretrained(model_name)
        self.model = T5EncoderModel.from_pretrained(model_name).eval().to(device)
        for p in self.model.parameters():
            p.requires_grad_(False)
        self.max_tokens = max_tokens
        self.dim = self.model.config.d_model
        self.device_ = torch.device(device)
        self.cache: dict[str, tuple[torch.Tensor, torch.Tensor]] = {}

    @torch.no_grad()
    def _encode_new(self, texts: list[str]) -> None:
        tok = self.tokenizer(texts, padding="max_length", truncation=True, max_length=self.max_tokens, return_tensors="pt")
        ids, mask = tok.input_ids.to(self.device_), tok.attention_mask.to(self.device_)
        emb = self.model(input_ids=ids, attention_mask=mask).last_hidden_state.float()
        for t, e, m in zip(texts, emb, mask):
            self.cache[t] = (e.cpu(), m.bool().cpu())

    @torch.no_grad()
    def forward(self, texts: list[str]) -> tuple[torch.Tensor, torch.Tensor]:
        """-> (emb [B, N, dim], mask [B, N] True = real token)."""
        new = sorted({t for t in texts if t not in self.cache})
        for i in range(0, len(new), 64):
            self._encode_new(new[i : i + 64])
        emb = torch.stack([self.cache[t][0] for t in texts])
        mask = torch.stack([self.cache[t][1] for t in texts])
        return emb, mask


class FakeTextEncoder(nn.Module):
    """Deterministic hash-based stand-in for tests (no model download)."""

    def __init__(self, dim: int = 16, max_tokens: int = 8):
        super().__init__()
        self.dim, self.max_tokens, self.model_name = dim, max_tokens, "fake"

    @torch.no_grad()
    def forward(self, texts: list[str]):
        embs, masks = [], []
        for t in texts:
            words = t.split()[: self.max_tokens]
            e = torch.zeros(self.max_tokens, self.dim)
            for i, w in enumerate(words):
                g = torch.Generator().manual_seed(int(hashlib.sha1(w.encode()).hexdigest()[:8], 16))
                e[i] = torch.randn(self.dim, generator=g)
            m = torch.zeros(self.max_tokens, dtype=torch.bool)
            m[: max(1, len(words))] = True
            embs.append(e)
            masks.append(m)
        return torch.stack(embs), torch.stack(masks)


def make_text_encoder(model_name: str, max_tokens: int, device, dim_for_fake: int = 16):
    if model_name == "fake":
        return FakeTextEncoder(dim_for_fake, 8)
    return TextEncoder(model_name, max_tokens, device)
