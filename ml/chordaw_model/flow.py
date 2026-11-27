"""Flow matching (rectified flow): the training objective and the samplers.

The idea in three lines:
* pick a clean latent x0 and Gaussian noise e; for a random time t in [0, 1] form
  the straight-line mix x_t = (1 - t) * x0 + t * e;
* train the DiT to predict the velocity v = e - x0 (the direction of that line);
* to generate, start from pure noise at t = 1 and walk back to t = 0 along the
  predicted velocity with a few ODE steps (Euler or Heun).

Why flow matching instead of classic DDPM diffusion: straight paths mean far fewer
sampling steps are needed (8-32 instead of hundreds), the loss is a plain MSE, and
there's no noise schedule to tune. It's what recent audio/image models (Stable
Audio, SD3, F5-TTS) use, and few steps matters for running in the Rust app.

t is drawn from a logit-normal distribution: mid-range noise levels, where the model
learns the most, get sampled more often than the trivial ends (from SD3).
"""

from __future__ import annotations

import torch
import torch.nn.functional as F

from .config import NULL_PITCH, NULL_VELOCITY


def sample_t(b: int, device) -> torch.Tensor:
    return torch.sigmoid(torch.randn(b, device=device))


def flow_loss(model, x0, text_emb, text_mask, pitch, velocity, drop_text):
    b = x0.shape[0]
    t = sample_t(b, x0.device)
    e = torch.randn_like(x0)
    tt = t[:, None, None]
    x_t = (1 - tt) * x0 + tt * e
    v = model(x_t, t, text_emb, text_mask, pitch, velocity, drop_text)
    return F.mse_loss(v.float(), (e - x0).float())


@torch.no_grad()
def guided_velocity(model, x, t, text_emb, text_mask, pitch, velocity, cfg_scale: float):
    """Classifier-free guidance: v = v_uncond + w * (v_cond - v_uncond).
    w > 1 exaggerates what the conditions add (sharper prompt-following, at some
    cost in variety). Both passes run as one batch."""
    b = x.shape[0]
    if cfg_scale == 1.0:
        return model(x, t, text_emb, text_mask, pitch, velocity)
    x2 = torch.cat([x, x])
    t2 = torch.cat([t, t])
    te2 = torch.cat([text_emb, text_emb])
    tm2 = torch.cat([text_mask, text_mask])
    p2 = torch.cat([pitch, torch.full_like(pitch, NULL_PITCH)])
    v2 = torch.cat([velocity, torch.full_like(velocity, NULL_VELOCITY)])
    drop = torch.cat([torch.zeros(b, dtype=torch.bool, device=x.device), torch.ones(b, dtype=torch.bool, device=x.device)])
    out = model(x2, t2, te2, tm2, p2, v2, drop)
    v_c, v_u = out[:b], out[b:]
    return v_u + cfg_scale * (v_c - v_u)


@torch.no_grad()
def sample(model, shape, text_emb, text_mask, pitch, velocity, steps: int = 16, cfg_scale: float = 3.0, solver: str = "heun", generator=None):
    """Integrate dx/dt = v from t=1 (noise) to t=0 (clean latent)."""
    device = text_emb.device
    x = torch.randn(shape, device=device, generator=generator)
    ts = torch.linspace(1.0, 0.0, steps + 1, device=device)
    b = shape[0]
    for i in range(steps):
        t, t_next = ts[i], ts[i + 1]
        dt = t_next - t  # negative
        v = guided_velocity(model, x, t.expand(b), text_emb, text_mask, pitch, velocity, cfg_scale)
        if solver == "heun" and i < steps - 1:
            x_pred = x + dt * v
            v2 = guided_velocity(model, x_pred, t_next.expand(b), text_emb, text_mask, pitch, velocity, cfg_scale)
            x = x + dt * 0.5 * (v + v2)
        else:
            x = x + dt * v
    return x
