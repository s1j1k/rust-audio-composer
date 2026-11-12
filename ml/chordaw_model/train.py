"""Training loops for stage A (VAE) and stage B (DiT), built for Colab:

* resumable: state goes to `<ckpt_dir>/last.pt` every `checkpoint_minutes`, and
  calling the same function again picks up where it stopped;
* time-boxed: `max_minutes` lets a notebook cell stop cleanly before Colab does;
* mixed precision: bf16 on GPUs that have it (L4, A100), fp16 + loss scaling on a T4,
  fp32 on CPU (tests).
"""

from __future__ import annotations

import copy
import math
import time
from pathlib import Path
from typing import Callable

import torch

from .checkpoint import Checkpointer
from .config import SAMPLE_RATE, TrainConfig
from .data import license_gate, loader
from .dit import DiT, drop_conditions
from .flow import flow_loss
from .vae import AudioVAE, Discriminator, d_hinge_loss, g_adv_and_feature_loss, kl_loss, multires_stft_loss


def precision(device: torch.device) -> tuple[torch.dtype | None, bool]:
    """-> (autocast dtype or None, needs GradScaler)."""
    if device.type != "cuda":
        return None, False
    if torch.cuda.is_bf16_supported():
        return torch.bfloat16, False
    return torch.float16, True


def _autocast(device, dtype):
    return torch.autocast(device_type=device.type, dtype=dtype, enabled=dtype is not None)


def _scaler(enabled: bool):
    try:
        return torch.amp.GradScaler("cuda", enabled=enabled)
    except (AttributeError, TypeError):  # older torch
        return torch.cuda.amp.GradScaler(enabled=enabled)


def _round_to_hop(seconds: float, hop: int) -> int:
    return -(-int(seconds * SAMPLE_RATE) // hop) * hop


# ------------------------------------------------------------------ stage A: VAE
def train_vae(
    cfg: TrainConfig,
    dataset_dir: Path,
    ckpt_dir: Path,
    device: str | torch.device = "cuda",
    max_minutes: float | None = None,
    log_every: int = 50,
    log: Callable[[str], None] = print,
) -> AudioVAE:
    device = torch.device(device)
    ckpt_dir = Path(ckpt_dir)
    license_gate(dataset_dir, ckpt_dir / "ATTRIBUTION.md")  # refuse non-commercial data
    torch.manual_seed(cfg.seed)
    vae = AudioVAE(cfg.vae).to(device)
    disc = Discriminator(cfg.disc).to(device)
    opt_g = torch.optim.AdamW(vae.parameters(), lr=cfg.vae_lr, betas=(0.8, 0.99))
    opt_d = torch.optim.AdamW(disc.parameters(), lr=cfg.vae_lr, betas=(0.8, 0.99))
    dtype, use_scaler = precision(device)
    sc_g, sc_d = _scaler(use_scaler), _scaler(use_scaler)
    ck = Checkpointer(ckpt_dir / "vae", cfg.checkpoint_minutes)
    step = 0
    state = ck.load(device)
    if state:
        vae.load_state_dict(state["vae"])
        disc.load_state_dict(state["disc"])
        opt_g.load_state_dict(state["opt_g"])
        opt_d.load_state_dict(state["opt_d"])
        sc_g.load_state_dict(state["sc_g"])
        sc_d.load_state_dict(state["sc_d"])
        step = state["step"]
        log(f"[vae] resumed at step {step}")

    def snapshot():
        return {"stage": "vae", "step": step, "config": cfg.to_dict(), "vae": vae.state_dict(), "disc": disc.state_dict(),
                "opt_g": opt_g.state_dict(), "opt_d": opt_d.state_dict(), "sc_g": sc_g.state_dict(), "sc_d": sc_d.state_dict()}

    n_crop = _round_to_hop(cfg.vae_crop_s, cfg.vae.hop)
    dl = loader(dataset_dir, n_crop, cfg.vae_batch, "crop", cfg.num_workers, cfg.seed + step)
    t0 = time.monotonic()
    vae.train()
    disc.train()
    for batch in dl:
        if step >= cfg.vae_steps or (max_minutes and time.monotonic() - t0 > max_minutes * 60):
            break
        x = batch["audio"].to(device, non_blocking=True)
        use_gan = step >= cfg.disc_start
        with _autocast(device, dtype):
            rec, mean, logvar = vae(x)
            rec = rec[:, : x.shape[1]]
        if use_gan:  # discriminator step: real vs reconstructed
            with _autocast(device, dtype):
                d_loss = d_hinge_loss(disc(x), disc(rec.detach()))
            opt_d.zero_grad(set_to_none=True)
            sc_d.scale(d_loss).backward()
            sc_d.unscale_(opt_d)
            torch.nn.utils.clip_grad_norm_(disc.parameters(), 1.0)
            sc_d.step(opt_d)
            sc_d.update()
        with _autocast(device, dtype):
            rec_loss = multires_stft_loss(rec, x)
            kl = kl_loss(mean.float(), logvar.float())
            loss = rec_loss + cfg.kl_weight * kl
            adv = feat = torch.zeros((), device=device)
            if use_gan:
                adv, feat = g_adv_and_feature_loss(disc(x), disc(rec))
                loss = loss + cfg.adv_weight * adv + cfg.feat_weight * feat
        opt_g.zero_grad(set_to_none=True)
        sc_g.scale(loss).backward()
        sc_g.unscale_(opt_g)
        torch.nn.utils.clip_grad_norm_(vae.parameters(), 1.0)
        sc_g.step(opt_g)
        sc_g.update()
        step += 1
        if step % log_every == 0:
            log(f"[vae] step {step} stft {rec_loss.item():.3f} kl {kl.item():.3f} adv {adv.item():.3f} feat {float(feat.detach()):.3f}"
                + (f" disc {d_loss.item():.3f}" if use_gan else ""))
        if ck.due():
            ck.save(snapshot())
            log(f"[vae] checkpoint at step {step}")
    ck.save(snapshot())
    scale = latent_scale(vae, dataset_dir, cfg, device)
    torch.save({"config": cfg.to_dict(), "vae": vae.state_dict(), "latent_scale": scale, "step": step}, ckpt_dir / "vae.pt")
    log(f"[vae] stopped at step {step}; latent scale {scale:.3f}; saved {ckpt_dir / 'vae.pt'}")
    return vae


@torch.no_grad()
def latent_scale(vae: AudioVAE, dataset_dir: Path, cfg: TrainConfig, device, batches: int = 8) -> float:
    """1/std of the latents, so the diffusion model sees unit-variance data (the noise
    it mixes in has std 1; mismatched scales waste most of the noise schedule)."""
    vae.eval()
    dl = loader(dataset_dir, cfg.n_samples, max(2, cfg.vae_batch // 2), "note", 0, cfg.seed)
    vals = []
    for i, b in enumerate(dl):
        if i >= batches:
            break
        _, mean, _ = vae.encode(b["audio"].to(device), sample=False)
        vals.append(mean.float().flatten())
    vae.train()
    std = torch.cat(vals).std().item()
    return 1.0 / max(std, 1e-6)


def load_vae(path: Path, device="cpu") -> tuple[AudioVAE, float, TrainConfig]:
    st = torch.load(path, map_location=device, weights_only=False)
    cfg = TrainConfig.from_dict(st["config"])
    vae = AudioVAE(cfg.vae).to(device)
    vae.load_state_dict(st["vae"])
    return vae.eval(), float(st["latent_scale"]), cfg


# ------------------------------------------------------------------ stage B: DiT
def _lr(step: int, cfg: TrainConfig) -> float:
    if step < cfg.warmup:
        return cfg.dit_lr * (step + 1) / cfg.warmup
    prog = min(1.0, (step - cfg.warmup) / max(1, cfg.dit_steps - cfg.warmup))
    return cfg.dit_lr * (0.1 + 0.9 * 0.5 * (1 + math.cos(math.pi * prog)))  # cosine to 10%


def train_dit(
    cfg: TrainConfig,
    dataset_dir: Path,
    ckpt_dir: Path,
    text_encoder,
    device: str | torch.device = "cuda",
    max_minutes: float | None = None,
    log_every: int = 50,
    on_sample: Callable[[int, DiT], None] | None = None,
    log: Callable[[str], None] = print,
) -> DiT:
    """Train the DiT on latents of the frozen VAE (`<ckpt_dir>/vae.pt`).
    `on_sample(step, ema_model)` is called every `cfg.sample_every` steps (the
    notebook uses it to play generated notes and report pitch accuracy)."""
    device = torch.device(device)
    ckpt_dir = Path(ckpt_dir)
    license_gate(dataset_dir, ckpt_dir / "ATTRIBUTION.md")
    torch.manual_seed(cfg.seed)
    vae, scale, _ = load_vae(ckpt_dir / "vae.pt", device)
    for p in vae.parameters():
        p.requires_grad_(False)
    dit = DiT(cfg.dit, cfg.vae.latent_dim, cfg.n_frames).to(device)
    ema = copy.deepcopy(dit).eval()
    for p in ema.parameters():
        p.requires_grad_(False)
    opt = torch.optim.AdamW(dit.parameters(), lr=cfg.dit_lr, weight_decay=0.01, betas=(0.9, 0.99))
    dtype, use_scaler = precision(device)
    scaler = _scaler(use_scaler)
    ck = Checkpointer(ckpt_dir / "dit", cfg.checkpoint_minutes)
    step = 0
    state = ck.load(device)
    if state:
        dit.load_state_dict(state["dit"])
        ema.load_state_dict(state["ema"])
        opt.load_state_dict(state["opt"])
        scaler.load_state_dict(state["scaler"])
        step = state["step"]
        log(f"[dit] resumed at step {step}")

    def snapshot():
        return {"stage": "dit", "step": step, "config": cfg.to_dict(), "dit": dit.state_dict(), "ema": ema.state_dict(),
                "opt": opt.state_dict(), "scaler": scaler.state_dict(), "latent_scale": scale,
                "text_model": getattr(text_encoder, "model_name", "?")}

    dl = loader(dataset_dir, cfg.n_samples, cfg.dit_batch, "note", cfg.num_workers, cfg.seed + step)
    t0 = time.monotonic()
    dit.train()
    for batch in dl:
        if step >= cfg.dit_steps or (max_minutes and time.monotonic() - t0 > max_minutes * 60):
            break
        x = batch["audio"].to(device, non_blocking=True)
        with torch.no_grad():
            z, _, _ = vae.encode(x, sample=True)
            x0 = z.float() * scale
        emb, mask = text_encoder(batch["caption"])
        emb, mask = emb.to(device, non_blocking=True), mask.to(device, non_blocking=True)
        pitch, vel = batch["pitch"].to(device), batch["velocity"].to(device)
        drop_text, pitch, vel = drop_conditions(pitch, vel, x.shape[0], cfg.p_drop_text, cfg.p_drop_pitch, cfg.p_drop_velocity, device)
        for g in opt.param_groups:
            g["lr"] = _lr(step, cfg)
        with _autocast(device, dtype):
            loss = flow_loss(dit, x0, emb, mask, pitch, vel, drop_text)
        opt.zero_grad(set_to_none=True)
        scaler.scale(loss).backward()
        scaler.unscale_(opt)
        torch.nn.utils.clip_grad_norm_(dit.parameters(), 1.0)
        scaler.step(opt)
        scaler.update()
        with torch.no_grad():  # EMA weights sample noticeably cleaner than the raw ones
            d = min(cfg.ema, (1 + step) / (10 + step))
            for pe, pm in zip(ema.parameters(), dit.parameters()):
                pe.lerp_(pm, 1 - d)
        step += 1
        if step % log_every == 0:
            log(f"[dit] step {step} loss {loss.item():.4f} lr {_lr(step, cfg):.2e}")
        if on_sample and step % cfg.sample_every == 0:
            on_sample(step, ema)
        if ck.due():
            ck.save(snapshot())
            log(f"[dit] checkpoint at step {step}")
    ck.save(snapshot())
    torch.save({"config": cfg.to_dict(), "ema": ema.state_dict(), "latent_scale": scale, "step": step,
                "text_model": getattr(text_encoder, "model_name", "?")}, ckpt_dir / "dit.pt")
    log(f"[dit] stopped at step {step}; saved {ckpt_dir / 'dit.pt'}")
    return ema


def load_dit(path: Path, device="cpu") -> tuple[DiT, TrainConfig, str]:
    st = torch.load(path, map_location=device, weights_only=False)
    cfg = TrainConfig.from_dict(st["config"])
    dit = DiT(cfg.dit, cfg.vae.latent_dim, cfg.n_frames).to(device)
    dit.load_state_dict(st["ema"])
    return dit.eval(), cfg, st.get("text_model", cfg.text_model)
