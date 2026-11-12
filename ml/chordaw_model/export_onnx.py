"""Export to ONNX for local inference in the Rust app (via the `ort` crate).

Three graphs plus a JSON contract:
  text_encoder.onnx  input_ids, attention_mask           -> text_emb
  dit.onnx           x, t, text_emb, text_mask, pitch,
                     velocity, drop_text                  -> v (velocity)
  decoder.onnx       latent (already divided by scale)    -> audio [B, n_samples]
  tokenizer/         tokenizer.json (load with the `tokenizers` crate)
  chordaw_model.json sample rate, latent shape, scale, null ids, sampler defaults

The sampling loop itself (Euler/Heun over t from 1 to 0, with classifier-free
guidance) is a dozen lines and stays in Rust, so step count and guidance can be
changed in the app without re-exporting. The JSON spells out the exact recipe.

Output contract (matches the app's `NoteSample`): one mono f32 note at 44.1 kHz,
at the requested MIDI pitch (`root_pitch`).
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import torch
import torch.nn as nn

from .config import NULL_PITCH, NULL_VELOCITY, SAMPLE_RATE, TrainConfig


class _Decoder(nn.Module):
    def __init__(self, vae, scale):
        super().__init__()
        self.vae, self.scale = vae, scale

    def forward(self, latent):  # scaled latent -> audio
        return self.vae.decode(latent / self.scale).clamp(-1, 1)


class _T5(nn.Module):
    def __init__(self, model):
        super().__init__()
        self.model = model

    def forward(self, input_ids, attention_mask):
        return self.model(input_ids=input_ids, attention_mask=attention_mask).last_hidden_state


def _export(module, args, path, input_names, output_names, dynamic_axes, opset=17):
    """TorchScript exporter first (handles all three graphs today, verified below).
    It's deprecated since torch 2.9; if a future torch drops it we fall back to the
    torch.export-based exporter (the DiT and decoder already export cleanly with it).

    The wrapper is put in eval mode *before* export: export restores the module's
    train/eval flag afterwards, and a wrapper left in train mode would switch the
    wrapped model (e.g. T5, which has dropout) back into training."""
    module.eval()
    kw = dict(input_names=input_names, output_names=output_names, dynamic_axes=dynamic_axes)
    try:
        torch.onnx.export(module, args, str(path), dynamo=False, opset_version=opset, **kw)
    except TypeError:  # torch old enough to have no dynamo switch
        torch.onnx.export(module, args, str(path), opset_version=opset, **kw)
    except Exception as e:  # legacy exporter removed/broken: use the new one
        print(f"[export] TorchScript exporter failed ({e}); trying torch.export-based exporter")
        torch.onnx.export(module, args, str(path), dynamo=True, opset_version=max(opset, 18), **kw)


@torch.no_grad()
def export(vae, dit, text_encoder, latent_scale: float, cfg: TrainConfig, out_dir: Path, attribution: Path | None = None,
           verify: bool = True) -> dict:
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    vae, dit = vae.cpu().eval(), dit.cpu().eval()
    D, T, n_tok, tdim = cfg.vae.latent_dim, cfg.n_frames, text_encoder.max_tokens, cfg.dit.text_dim

    x = torch.randn(1, D, T)
    t = torch.tensor([0.5])
    emb = torch.randn(1, n_tok, tdim)
    mask = torch.ones(1, n_tok, dtype=torch.bool)
    pitch = torch.tensor([60])
    vel = torch.tensor([100])
    drop = torch.tensor([False])
    _export(dit, (x, t, emb, mask, pitch, vel, drop), out / "dit.onnx",
            ["x", "t", "text_emb", "text_mask", "pitch", "velocity", "drop_text"], ["v"],
            {"x": {0: "b"}, "t": {0: "b"}, "text_emb": {0: "b", 1: "n"}, "text_mask": {0: "b", 1: "n"},
             "pitch": {0: "b"}, "velocity": {0: "b"}, "drop_text": {0: "b"}, "v": {0: "b"}})
    dec = _Decoder(vae, latent_scale)
    _export(dec, (x,), out / "decoder.onnx", ["latent"], ["audio"], {"latent": {0: "b"}, "audio": {0: "b"}})

    t5 = None
    if hasattr(text_encoder, "tokenizer"):
        # Fixed token length (always pad to text_max_tokens): T5's mask/position code
        # is traced as length-specific, so a dynamic length would export wrong graphs.
        ids = text_encoder.tokenizer(["bright plucked guzheng note"], padding="max_length", max_length=n_tok,
                                     truncation=True, return_tensors="pt")
        device = next(text_encoder.model.parameters()).device
        t5 = _T5(text_encoder.model.cpu().float())
        _export(t5, (ids.input_ids, ids.attention_mask), out / "text_encoder.onnx", ["input_ids", "attention_mask"],
                ["text_emb"], {"input_ids": {0: "b"}, "attention_mask": {0: "b"}, "text_emb": {0: "b"}})
        text_encoder.tokenizer.save_pretrained(out / "tokenizer")

    meta = {
        "format": "chordaw-note-model/1",
        "sample_rate": SAMPLE_RATE,
        "channels": 1,
        "n_samples": cfg.n_samples,
        "latent_dim": D,
        "n_frames": T,
        "hop": cfg.vae.hop,
        "latent_scale": latent_scale,
        "null_pitch": NULL_PITCH,
        "null_velocity": NULL_VELOCITY,
        "text_model": getattr(text_encoder, "model_name", cfg.text_model),
        "text_max_tokens": n_tok,
        "text_dim": tdim,
        "sampler": {
            "default_steps": 16,
            "default_cfg_scale": 3.0,
            "recipe": [
                "x ~ N(0, 1) with shape [1, latent_dim, n_frames]; ts = linspace(1, 0, steps + 1)",
                "v_c = dit(x, t, emb, mask, pitch, velocity, drop_text=false)",
                "v_u = dit(x, t, emb, mask, null_pitch, null_velocity, drop_text=true)",
                "v = v_u + cfg_scale * (v_c - v_u)",
                "euler: x += (t_next - t) * v   (heun: average v at x and at the euler guess, except on the last step)",
                "audio = decoder(x)   -> NoteSample { root_pitch: pitch, sample_rate, mono f32 }",
            ],
        },
        "files": ["dit.onnx", "decoder.onnx"] + (["text_encoder.onnx", "tokenizer/"] if hasattr(text_encoder, "tokenizer") else []),
        "license_note": "Weights trained only on CC0 / public-domain / CC BY audio (see ATTRIBUTION.md) and the Apache-2.0 text encoder.",
    }
    (out / "chordaw_model.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")
    if attribution and Path(attribution).exists():
        shutil.copy(attribution, out / "ATTRIBUTION.md")

    if verify:
        meta["verify_max_abs_diff"] = _verify(out, dit, dec, (x, t, emb, mask, pitch, vel, drop), t5, n_tok)
        (out / "chordaw_model.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")
    if t5 is not None:
        text_encoder.model.to(device).eval()
    return meta


def _verify(out: Path, dit, dec, args, t5=None, n_tok: int = 0) -> dict:
    """Run the graphs in onnxruntime on *fresh* inputs (not the ones used for tracing,
    so baked-in constants would show up) and compare with PyTorch."""
    try:
        import onnxruntime as ort
    except ImportError:
        return {"skipped": "onnxruntime not installed"}
    b = 2
    D, T = args[0].shape[1:]
    x = torch.randn(b, D, T)
    t = torch.rand(b)
    emb = torch.randn(b, *args[2].shape[1:])
    mask = torch.ones(b, args[3].shape[1], dtype=torch.bool)
    mask[1, args[3].shape[1] // 2 :] = False
    pitch, vel, drop = torch.tensor([60, 128]), torch.tensor([100, 128]), torch.tensor([False, True])
    args = (x, t, emb, mask, pitch, vel, drop)
    sess = ort.InferenceSession(str(out / "dit.onnx"), providers=["CPUExecutionProvider"])
    feeds = {"x": x.numpy(), "t": t.numpy(), "text_emb": emb.numpy(), "text_mask": mask.numpy(),
             "pitch": pitch.numpy(), "velocity": vel.numpy(), "drop_text": drop.numpy()}
    feeds = {k: v for k, v in feeds.items() if k in {i.name for i in sess.get_inputs()}}
    v_onnx = sess.run(None, feeds)[0]
    v_torch = dit(*args).numpy()
    sess2 = ort.InferenceSession(str(out / "decoder.onnx"), providers=["CPUExecutionProvider"])
    a_onnx = sess2.run(None, {"latent": x.numpy()})[0]
    a_torch = dec(x).numpy()
    res = {"dit": float(abs(v_onnx - v_torch).max()), "decoder": float(abs(a_onnx - a_torch).max())}
    if t5 is not None:
        ids = torch.randint(0, t5.model.config.vocab_size, (b, n_tok))
        am = torch.ones(b, n_tok, dtype=torch.long)
        am[0, 5:] = 0
        sess3 = ort.InferenceSession(str(out / "text_encoder.onnx"), providers=["CPUExecutionProvider"])
        e_onnx = sess3.run(None, {"input_ids": ids.numpy(), "attention_mask": am.numpy()})[0]
        e_torch = t5(ids, am).numpy()
        res["text_encoder"] = float(abs(e_onnx - e_torch).max())
    return res
