"""Stage B: the diffusion transformer (DiT) that generates VAE latents.

Input: a noisy latent sequence x_t [B, D, T], the noise level t, and the conditions.
Output: the velocity v = (noise - clean) that flow matching asks for (see flow.py).

How conditions get in, and why each way:
* text (T5 token embeddings) -> **cross-attention** in every block: each latent frame
  can look at the words that matter to it ("attack" for the first frames, "long
  tail" for the last);
* pitch, velocity, timestep -> one vector that sets per-block scale/shift/gates
  (**adaLN-zero**, from the DiT paper): global properties of the whole note, cheap,
  and very effective -- pitch has to steer every frame;
* each condition has a learned "null" value (pitch 128, velocity 128, an empty text
  token) used when it's dropped during training. That's what lets classifier-free
  guidance compare "with condition" vs "without" at sampling time, and it lets
  clips with missing labels (no pitch, generic caption) still train the model.
"""

from __future__ import annotations

import math

import torch
import torch.nn as nn
import torch.nn.functional as F

from .config import NULL_PITCH, NULL_VELOCITY, DiTConfig


def timestep_embedding(t: torch.Tensor, dim: int, max_period: float = 10_000.0) -> torch.Tensor:
    """Sinusoidal embedding of t in [0, 1] (scaled x1000 like diffusion step indices)."""
    half = dim // 2
    freqs = torch.exp(-math.log(max_period) * torch.arange(half, device=t.device, dtype=torch.float32) / half)
    args = (t.float() * 1000.0)[:, None] * freqs[None]
    return torch.cat([torch.cos(args), torch.sin(args)], dim=-1)


def modulate(x, shift, scale):
    return x * (1 + scale[:, None]) + shift[:, None]


class Block(nn.Module):
    def __init__(self, dim: int, heads: int, mlp_ratio: float, dropout: float):
        super().__init__()
        self.heads = heads
        self.norm1 = nn.LayerNorm(dim, elementwise_affine=False, eps=1e-6)
        self.qkv = nn.Linear(dim, 3 * dim)
        self.proj = nn.Linear(dim, dim)
        self.norm_x = nn.LayerNorm(dim, eps=1e-6)
        self.q_x = nn.Linear(dim, dim)
        self.kv_x = nn.Linear(dim, 2 * dim)
        self.proj_x = nn.Linear(dim, dim)
        self.norm2 = nn.LayerNorm(dim, elementwise_affine=False, eps=1e-6)
        hidden = int(dim * mlp_ratio)
        self.mlp = nn.Sequential(nn.Linear(dim, hidden), nn.GELU(approximate="tanh"), nn.Dropout(dropout), nn.Linear(hidden, dim))
        # adaLN-zero: 6 modulation vectors (shift/scale/gate for attention and MLP)
        self.ada = nn.Sequential(nn.SiLU(), nn.Linear(dim, 6 * dim))
        nn.init.zeros_(self.ada[-1].weight)
        nn.init.zeros_(self.ada[-1].bias)

    def _heads(self, x):
        b, n, d = x.shape
        return x.view(b, n, self.heads, d // self.heads).transpose(1, 2)

    def forward(self, x, c, ctx, ctx_mask):
        b, n, d = x.shape
        sh1, sc1, g1, sh2, sc2, g2 = self.ada(c).chunk(6, dim=-1)
        # self-attention over latent frames
        q, k, v = self.qkv(modulate(self.norm1(x), sh1, sc1)).chunk(3, dim=-1)
        a = F.scaled_dot_product_attention(self._heads(q), self._heads(k), self._heads(v))
        x = x + g1[:, None] * self.proj(a.transpose(1, 2).reshape(b, n, d))
        # cross-attention to text tokens (masked: padding tokens are ignored)
        q = self._heads(self.q_x(self.norm_x(x)))
        k, v = self.kv_x(ctx).chunk(2, dim=-1)
        attn_mask = ctx_mask[:, None, None, :]  # [B, 1, 1, N] True = attend
        a = F.scaled_dot_product_attention(q, self._heads(k), self._heads(v), attn_mask=attn_mask)
        x = x + self.proj_x(a.transpose(1, 2).reshape(b, n, d))
        # MLP
        x = x + g2[:, None] * self.mlp(modulate(self.norm2(x), sh2, sc2))
        return x


class DiT(nn.Module):
    def __init__(self, cfg: DiTConfig, latent_dim: int, n_frames: int):
        super().__init__()
        self.cfg = cfg
        self.latent_dim = latent_dim
        self.n_frames = n_frames
        d, p = cfg.dim, cfg.patch
        assert n_frames % p == 0, "n_frames must be a multiple of the patch size"
        self.n_tokens = n_frames // p
        self.patch_in = nn.Linear(latent_dim * p, d)
        self.pos = nn.Parameter(torch.randn(1, self.n_tokens, d) * 0.02)
        self.t_mlp = nn.Sequential(nn.Linear(256, d), nn.SiLU(), nn.Linear(d, d))
        self.pitch_emb = nn.Embedding(129, d)  # 0..127 + NULL_PITCH
        self.vel_emb = nn.Embedding(129, d)  # 0..127 + NULL_VELOCITY
        self.text_proj = nn.Sequential(nn.LayerNorm(cfg.text_dim), nn.Linear(cfg.text_dim, d))
        self.null_text = nn.Parameter(torch.randn(1, 1, d) * 0.02)
        self.blocks = nn.ModuleList([Block(d, cfg.heads, cfg.mlp_ratio, cfg.dropout) for _ in range(cfg.depth)])
        self.final_norm = nn.LayerNorm(d, elementwise_affine=False, eps=1e-6)
        self.final_ada = nn.Sequential(nn.SiLU(), nn.Linear(d, 2 * d))
        self.out = nn.Linear(d, latent_dim * p)
        for m in (self.final_ada[-1], self.out):
            nn.init.zeros_(m.weight)
            nn.init.zeros_(m.bias)

    def text_context(self, text_emb, text_mask, drop_text):
        """Project T5 tokens; dropped/empty captions become the learned null token.
        The null token is always appended so no row ever has zero attendable keys."""
        b = text_emb.shape[0]
        ctx = self.text_proj(text_emb)
        mask = text_mask.bool() & ~drop_text[:, None]
        null = self.null_text.expand(b, 1, -1)
        ctx = torch.cat([ctx, null], dim=1)
        mask = torch.cat([mask, torch.ones(b, 1, dtype=torch.bool, device=mask.device)], dim=1)
        return ctx, mask

    def forward(self, x, t, text_emb, text_mask, pitch, velocity, drop_text=None):
        """x [B, D, T] noisy latents, t [B] in [0,1], text_emb [B, N, text_dim],
        text_mask [B, N] bool, pitch/velocity [B] long (128 = null),
        drop_text [B] bool (True = ignore the caption). Returns v [B, D, T]."""
        b, D, T = x.shape
        p = self.cfg.patch
        if drop_text is None:
            drop_text = torch.zeros(b, dtype=torch.bool, device=x.device)
        h = x.transpose(1, 2).reshape(b, T // p, D * p)
        h = self.patch_in(h) + self.pos
        c = self.t_mlp(timestep_embedding(t, 256)) + self.pitch_emb(pitch) + self.vel_emb(velocity)
        ctx, ctx_mask = self.text_context(text_emb, text_mask, drop_text)
        for blk in self.blocks:
            h = blk(h, c, ctx, ctx_mask)
        shift, scale = self.final_ada(c).chunk(2, dim=-1)
        h = self.out(modulate(self.final_norm(h), shift, scale))
        # [B, T/p, p*D] -> [B, T, D] (each token's p frames are contiguous) -> [B, D, T]
        return h.reshape(b, T, D).transpose(1, 2)


def drop_conditions(pitch, velocity, b, p_text, p_pitch, p_vel, device):
    """Randomly replace conditions with their null values (classifier-free guidance)."""
    drop_text = torch.rand(b, device=device) < p_text
    pitch = torch.where(torch.rand(b, device=device) < p_pitch, torch.full_like(pitch, NULL_PITCH), pitch)
    velocity = torch.where(torch.rand(b, device=device) < p_vel, torch.full_like(velocity, NULL_VELOCITY), velocity)
    return drop_text, pitch, velocity
