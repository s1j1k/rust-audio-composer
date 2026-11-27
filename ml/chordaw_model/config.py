"""Model + training configs. `tiny` shows progress on a free Colab T4 in ~1 hour;
`full` is for L4 / A100 runs over many hours.

Numbers that must agree between training and the Rust app (sample rate, hop, note
length, latent size) live here and are written into every checkpoint and into the
ONNX export's `chordaw_model.json`.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass, field

SAMPLE_RATE = 44_100
NULL_PITCH = 128  # index used when pitch is dropped (classifier-free guidance) or unknown
NULL_VELOCITY = 128


@dataclass
class VAEConfig:
    # Encoder downsamples by prod(strides) = hop samples per latent frame.
    # 512 at 44.1 kHz = ~86 latent frames per second, so a 4 s note is 345 frames.
    strides: tuple[int, ...] = (2, 4, 8, 8)
    channels: int = 32  # first conv width; doubles at each downsampling stage
    max_channels: int = 512
    latent_dim: int = 32  # latent channels per frame (compression = hop / latent_dim)
    res_dilations: tuple[int, ...] = (1, 3, 9)

    @property
    def hop(self) -> int:
        h = 1
        for s in self.strides:
            h *= s
        return h


@dataclass
class DiscConfig:
    n_ffts: tuple[int, ...] = (2048, 1024, 512)
    channels: int = 32


@dataclass
class DiTConfig:
    dim: int = 256
    depth: int = 6
    heads: int = 4
    mlp_ratio: float = 4.0
    text_dim: int = 768  # flan-t5-base hidden size
    patch: int = 1  # latent frames per token
    dropout: float = 0.0


@dataclass
class TrainConfig:
    name: str = "tiny"
    seconds: float = 2.0  # note length the DiT generates (notes are padded/cropped)
    # --- VAE stage
    vae_batch: int = 16
    vae_crop_s: float = 0.75  # VAE is fully convolutional: train on short crops
    vae_lr: float = 2e-4
    vae_steps: int = 6000
    kl_weight: float = 1e-4
    adv_weight: float = 0.1
    feat_weight: float = 2.0
    disc_start: int = 2000  # let the reconstruction settle before the GAN joins
    # --- DiT stage
    dit_batch: int = 32
    dit_lr: float = 3e-4
    dit_steps: int = 8000
    warmup: int = 500
    ema: float = 0.999
    p_drop_text: float = 0.1  # condition dropout = what makes classifier-free guidance work
    p_drop_pitch: float = 0.1
    p_drop_velocity: float = 0.2
    # --- housekeeping
    text_model: str = "google/flan-t5-base"  # Apache-2.0, text-only weights
    text_max_tokens: int = 48
    checkpoint_minutes: float = 10.0
    sample_every: int = 1000  # steps between listening tests
    num_workers: int = 2
    seed: int = 0
    vae: VAEConfig = field(default_factory=VAEConfig)
    disc: DiscConfig = field(default_factory=DiscConfig)
    dit: DiTConfig = field(default_factory=DiTConfig)

    @property
    def n_samples(self) -> int:
        """Note length in samples, rounded up to a whole number of latent frames."""
        hop = self.vae.hop
        return -(-int(self.seconds * SAMPLE_RATE) // hop) * hop

    @property
    def n_frames(self) -> int:
        return self.n_samples // self.vae.hop

    def to_dict(self) -> dict:
        return asdict(self)

    @staticmethod
    def from_dict(d: dict) -> "TrainConfig":
        d = dict(d)
        vae = VAEConfig(**{k: tuple(v) if isinstance(v, list) else v for k, v in d.pop("vae").items()})
        disc = DiscConfig(**{k: tuple(v) if isinstance(v, list) else v for k, v in d.pop("disc").items()})
        dit = DiTConfig(**d.pop("dit"))
        return TrainConfig(**d, vae=vae, disc=disc, dit=dit)


def tiny() -> TrainConfig:
    """~1 hour on a free T4: 2 s notes, small VAE (32-ch latent), 6-layer DiT."""
    return TrainConfig()


def full() -> TrainConfig:
    """L4 / A100: 4 s notes, wider VAE (64-ch latent), 16-layer 768-wide DiT."""
    return TrainConfig(
        name="full",
        seconds=4.0,
        vae_batch=32,
        vae_crop_s=1.0,
        vae_steps=200_000,
        disc_start=20_000,
        dit_batch=64,
        dit_lr=2e-4,
        dit_steps=300_000,
        warmup=2000,
        ema=0.9999,
        checkpoint_minutes=15.0,
        sample_every=5000,
        num_workers=4,
        vae=VAEConfig(channels=64, max_channels=768, latent_dim=64),
        disc=DiscConfig(channels=64),
        dit=DiTConfig(dim=768, depth=16, heads=12),
    )


def micro() -> TrainConfig:
    """For CPU unit tests only: seconds of compute, proves the plumbing."""
    return TrainConfig(
        name="micro",
        seconds=0.5,
        vae_batch=2,
        vae_crop_s=0.25,
        vae_steps=4,
        disc_start=2,
        dit_batch=2,
        dit_steps=4,
        warmup=1,
        sample_every=10_000,
        num_workers=0,
        text_model="fake",
        vae=VAEConfig(strides=(2, 4, 8, 8), channels=4, max_channels=16, latent_dim=8, res_dilations=(1,)),
        disc=DiscConfig(n_ffts=(256,), channels=4),
        dit=DiTConfig(dim=32, depth=2, heads=2, text_dim=16),
    )


CONFIGS = {"tiny": tiny, "full": full, "micro": micro}
