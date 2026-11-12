"""CPU smoke tests for the phase-2 model code (tiny shapes, a few steps): they prove
the plumbing -- shapes, license gate, resume, sampling, ONNX export -- not quality."""

import json

import numpy as np
import pytest

torch = pytest.importorskip("torch")

from chordaw_data.licenses import LicenseRejected  # noqa: E402
from chordaw_data.pipeline import process  # noqa: E402
from chordaw_model.config import NULL_PITCH, NULL_VELOCITY, micro, tiny, full, TrainConfig  # noqa: E402
from chordaw_model.dit import DiT  # noqa: E402
from chordaw_model.flow import sample  # noqa: E402
from chordaw_model.sample import Generator, parse_prompt, pitch_report  # noqa: E402
from chordaw_model.text import FakeTextEncoder  # noqa: E402
from chordaw_model.vae import AudioVAE, Discriminator, multires_stft_loss  # noqa: E402

from test_audio_segment import _write_raw  # noqa: E402


def test_configs_roundtrip_and_shapes():
    for cfg in (tiny(), full(), micro()):
        assert cfg.n_samples % cfg.vae.hop == 0
        assert TrainConfig.from_dict(json.loads(json.dumps(cfg.to_dict()))) == cfg
    assert tiny().vae.hop == 512 and full().n_frames == 345


def test_vae_shapes_and_losses():
    cfg = micro()
    vae, disc = AudioVAE(cfg.vae), Discriminator(cfg.disc)
    x = torch.randn(2, cfg.n_samples) * 0.1
    z, mean, logvar = vae.encode(x)
    assert z.shape == (2, cfg.vae.latent_dim, cfg.n_frames)
    y = vae.decode(z)
    assert y.shape == x.shape
    assert multires_stft_loss(y, x).item() > 0
    outs = disc(x)
    assert len(outs) == len(cfg.disc.n_ffts) and outs[0][0].dim() == 4


@pytest.mark.parametrize("patch", [1, 2])
def test_dit_shapes_and_null_conditions(patch):
    cfg = micro()
    cfg.dit.patch = patch
    dit = DiT(cfg.dit, cfg.vae.latent_dim, cfg.n_frames)
    torch.nn.init.normal_(dit.out.weight, std=0.1)  # zero-init output would make all outputs equal
    for blk in dit.blocks:
        torch.nn.init.normal_(blk.ada[-1].weight, std=0.1)
    b = 2
    x = torch.randn(b, cfg.vae.latent_dim, cfg.n_frames)
    emb, mask = FakeTextEncoder(16)(["bright plucked guzheng note", ""])
    t = torch.rand(b)
    pitch, vel = torch.tensor([60, NULL_PITCH]), torch.tensor([100, NULL_VELOCITY])
    v = dit(x, t, emb, mask, pitch, vel)
    assert v.shape == x.shape and torch.isfinite(v).all()
    v_drop = dit(x, t, emb, mask, pitch, vel, drop_text=torch.tensor([True, True]))
    assert not torch.allclose(v[0], v_drop[0])  # the caption matters
    out = sample(dit, x.shape, emb, mask, pitch, vel, steps=3, cfg_scale=2.0)
    assert out.shape == x.shape


def test_parse_prompt():
    assert parse_prompt("bright plucked guzheng note C4") == ("bright plucked guzheng note", 60)
    assert parse_prompt("dark gritty 808 C2") == ("dark gritty 808", 36)
    assert parse_prompt("soft felt piano A3") == ("soft felt piano", 57)
    assert parse_prompt("warm pad F#5") == ("warm pad", 78)
    assert parse_prompt("warm pad Bb1") == ("warm pad", 34)
    assert parse_prompt("no pitch here") == ("no pitch here", 60)


@pytest.fixture(scope="module")
def dataset(tmp_path_factory):
    tmp = tmp_path_factory.mktemp("ds")
    out = tmp / "dataset"
    process([_write_raw(tmp)], out)
    return out


def test_training_refuses_unlicensed_data(dataset, tmp_path):
    import shutil

    from chordaw_data import audio as A
    from chordaw_data.shards import ShardWriter
    from chordaw_model.train import train_vae

    bad = tmp_path / "bad"
    shutil.copytree(dataset, bad)
    with ShardWriter(bad / "shards", prefix="evil") as w:
        w.write("nc", A.encode_flac(np.zeros(1000, np.float32), 44100),
                {"source": "x", "original_url": "u", "author": "a", "attribution": "t", "license": "CC BY-NC 4.0"})
    with pytest.raises(LicenseRejected):
        train_vae(micro(), bad, tmp_path / "ckpt", device="cpu")
    assert not (tmp_path / "ckpt" / "vae.pt").exists()


def test_end_to_end_micro(dataset, tmp_path):
    from chordaw_model.export_onnx import export
    from chordaw_model.train import load_dit, load_vae, train_dit, train_vae

    cfg = micro()
    ckpt = tmp_path / "ckpt"
    logs = []
    train_vae(cfg, dataset, ckpt, device="cpu", log_every=1, log=logs.append)
    assert (ckpt / "vae.pt").exists() and (ckpt / "ATTRIBUTION.md").exists()
    assert any("disc" in line for line in logs)  # the GAN kicked in after disc_start

    text = FakeTextEncoder(16)
    sampled = []
    train_dit(cfg, dataset, ckpt, text, device="cpu", log_every=1, log=logs.append,
              on_sample=lambda step, m: sampled.append(step))
    assert (ckpt / "dit.pt").exists()
    # resume: same call with more steps continues from the checkpoint
    cfg.dit_steps = 6
    logs.clear()
    train_dit(cfg, dataset, ckpt, text, device="cpu", log_every=1, log=logs.append)
    assert any("resumed at step 4" in line for line in logs)
    assert any("step 6" in line for line in logs)

    vae, scale, _ = load_vae(ckpt / "vae.pt")
    dit, cfg2, _ = load_dit(ckpt / "dit.pt")
    gen = Generator(vae, dit, text, scale, cfg2.n_frames)
    res = gen.generate(["bright plucked guzheng note C4", "soft felt piano A3"], steps=2)
    assert [m for _, m, _ in res] == [60, 57]
    assert all(a.shape == (cfg2.n_samples,) and np.isfinite(a).all() for _, _, a in res)
    rep = pitch_report(res)
    assert set(rep) >= {"within_50_cents", "mean_abs_cents", "rows"}

    meta = export(vae, dit, text, scale, cfg2, tmp_path / "onnx", attribution=ckpt / "ATTRIBUTION.md")
    assert (tmp_path / "onnx" / "dit.onnx").exists() and (tmp_path / "onnx" / "decoder.onnx").exists()
    assert (tmp_path / "onnx" / "ATTRIBUTION.md").exists()
    diff = meta["verify_max_abs_diff"]
    if "skipped" not in diff:
        assert diff["dit"] < 1e-3 and diff["decoder"] < 1e-3


def test_onnx_export_with_t5_text_encoder(tmp_path):
    """Export path with a (tiny, random) T5 encoder: graphs must match PyTorch on
    fresh inputs, and the live text encoder must be left in eval mode."""
    transformers = pytest.importorskip("transformers")
    from chordaw_model.export_onnx import export

    class StubTokenizer:
        def __call__(self, texts, padding, max_length, truncation, return_tensors):
            class T:
                input_ids = torch.randint(0, 100, (len(texts), max_length))
                attention_mask = torch.ones(len(texts), max_length, dtype=torch.long)
            return T()

        def save_pretrained(self, d):
            import os

            os.makedirs(d, exist_ok=True)
            open(os.path.join(d, "tokenizer.json"), "w").write("{}")

    class TinyT5Text:
        model_name, max_tokens = "tiny-random-t5", 12
        tokenizer = StubTokenizer()
        model = transformers.T5EncoderModel(transformers.T5Config(
            vocab_size=100, d_model=16, d_kv=8, d_ff=32, num_layers=2, num_heads=2)).eval()

    cfg = micro()
    vae = AudioVAE(cfg.vae)
    dit = DiT(cfg.dit, cfg.vae.latent_dim, cfg.n_frames)
    text = TinyT5Text()
    meta = export(vae, dit, text, 1.0, cfg, tmp_path)
    assert (tmp_path / "text_encoder.onnx").exists() and (tmp_path / "tokenizer" / "tokenizer.json").exists()
    diff = meta["verify_max_abs_diff"]
    assert diff["text_encoder"] < 1e-4 and diff["dit"] < 1e-3 and diff["decoder"] < 1e-3
    assert not text.model.training
    assert meta["text_max_tokens"] == 12 and meta["n_frames"] == cfg.n_frames


def test_dit_learns_and_follows_conditions():
    """Overfit two 'notes' (different latent patterns, captions and pitches): flow
    matching must drive the loss down, and sampling must return the note whose
    conditions were given, not the other one."""
    from chordaw_model.flow import flow_loss

    torch.manual_seed(0)
    cfg = micro()
    cfg.dit.dim = 64
    dit = DiT(cfg.dit, cfg.vae.latent_dim, cfg.n_frames)
    opt = torch.optim.AdamW(dit.parameters(), lr=1e-3)
    D, T = cfg.vae.latent_dim, cfg.n_frames
    tt = torch.linspace(0, 1, T)
    x0 = torch.stack([torch.sin(2 * 3.14159 * (k + 1) * 3 * tt)[None].repeat(D, 1) for k in range(2)])
    emb, mask = FakeTextEncoder(16)(["bright note", "dark note"])
    pitch, vel = torch.tensor([60, 72]), torch.tensor([100, 100])
    nodrop = torch.zeros(2, dtype=torch.bool)
    losses = []
    for _ in range(400):
        loss = flow_loss(dit, x0, emb, mask, pitch, vel, nodrop)
        opt.zero_grad()
        loss.backward()
        opt.step()
        losses.append(loss.item())
    assert np.mean(losses[-20:]) < 0.4 * np.mean(losses[:20])
    out = sample(dit, x0.shape, emb, mask, pitch, vel, steps=16, cfg_scale=1.0)
    own = ((out - x0) ** 2).mean().item()
    other = ((out - x0.flip(0)) ** 2).mean().item()
    assert own < 0.5 * other
