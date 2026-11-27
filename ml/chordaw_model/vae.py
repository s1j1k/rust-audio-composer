"""Stage A: the audio VAE (autoencoder that turns a note into a short latent sequence).

Why a VAE first: diffusion on raw 44.1 kHz audio would mean denoising 176,400
numbers per note. The encoder squeezes every 512 samples into one frame of 32-64
latent channels (~86 frames/s), and the diffusion model works there instead -- far
cheaper, and the latent space keeps what matters (pitch, timbre, envelope) while the
decoder handles waveform detail.

Why these losses:
* multi-resolution STFT loss -- compares spectrograms at several FFT sizes, so both
  sharp attacks (small FFTs) and exact pitch/harmonics (large FFTs) are rewarded;
  a plain sample-wise L1 would blur phase and sound muffled;
* adversarial discriminator (multi-scale complex-STFT, as in EnCodec) -- spectral
  losses alone leave a metallic, "phasey" sound; the discriminator pushes the
  decoder towards outputs that are indistinguishable from real recordings;
* KL term (small weight) -- keeps the latent space smooth and roughly Gaussian, which
  is what the diffusion model needs to generate in it.

Architecture: 1-D conv encoder/decoder with dilated residual units and Snake
activations (a periodic activation that suits audio, from BigVGAN/DAC). Trained
from scratch, so no third-party audio weights are involved.
"""

from __future__ import annotations

import torch
import torch.nn as nn
import torch.nn.functional as F

from .config import DiscConfig, VAEConfig


class Snake(nn.Module):
    """x + sin^2(a*x)/a with a learnable per-channel frequency a."""

    def __init__(self, channels: int):
        super().__init__()
        self.alpha = nn.Parameter(torch.ones(1, channels, 1))

    def forward(self, x):
        a = self.alpha
        return x + (torch.sin(a * x) ** 2) / (a + 1e-9)


class ResUnit(nn.Module):
    def __init__(self, c: int, dilation: int):
        super().__init__()
        self.block = nn.Sequential(
            Snake(c), nn.Conv1d(c, c, 7, dilation=dilation, padding=3 * dilation), Snake(c), nn.Conv1d(c, c, 1)
        )

    def forward(self, x):
        return x + self.block(x)


def _widths(cfg: VAEConfig) -> list[int]:
    w = [cfg.channels]
    for _ in cfg.strides:
        w.append(min(w[-1] * 2, cfg.max_channels))
    return w


class Encoder(nn.Module):
    def __init__(self, cfg: VAEConfig):
        super().__init__()
        w = _widths(cfg)
        layers: list[nn.Module] = [nn.Conv1d(1, w[0], 7, padding=3)]
        for i, s in enumerate(cfg.strides):
            layers += [ResUnit(w[i], d) for d in cfg.res_dilations]
            # kernel 2s, stride s, padding s/2: length goes exactly L -> L/s
            layers += [Snake(w[i]), nn.Conv1d(w[i], w[i + 1], 2 * s, stride=s, padding=s // 2)]
        layers += [Snake(w[-1]), nn.Conv1d(w[-1], 2 * cfg.latent_dim, 3, padding=1)]
        self.net = nn.Sequential(*layers)

    def forward(self, x):  # [B, 1, L] -> mean, logvar [B, D, L/hop]
        mean, logvar = self.net(x).chunk(2, dim=1)
        return mean, logvar.clamp(-30.0, 20.0)


class Decoder(nn.Module):
    def __init__(self, cfg: VAEConfig):
        super().__init__()
        w = _widths(cfg)
        layers: list[nn.Module] = [nn.Conv1d(cfg.latent_dim, w[-1], 7, padding=3)]
        for i, s in reversed(list(enumerate(cfg.strides))):
            layers += [Snake(w[i + 1]), nn.ConvTranspose1d(w[i + 1], w[i], 2 * s, stride=s, padding=s // 2)]
            layers += [ResUnit(w[i], d) for d in cfg.res_dilations]
        layers += [Snake(w[0]), nn.Conv1d(w[0], 1, 7, padding=3)]
        self.net = nn.Sequential(*layers)

    def forward(self, z):  # [B, D, T] -> [B, 1, T*hop]
        return self.net(z)


class AudioVAE(nn.Module):
    def __init__(self, cfg: VAEConfig):
        super().__init__()
        self.cfg = cfg
        self.encoder = Encoder(cfg)
        self.decoder = Decoder(cfg)

    def encode(self, audio, sample: bool = True):
        """audio [B, L] or [B, 1, L] (L a multiple of hop) -> latent [B, D, L/hop]."""
        if audio.dim() == 2:
            audio = audio.unsqueeze(1)
        mean, logvar = self.encoder(audio)
        if not sample:
            return mean, mean, logvar
        z = mean + torch.randn_like(mean) * torch.exp(0.5 * logvar)
        return z, mean, logvar

    def decode(self, z):
        return self.decoder(z).squeeze(1)

    def forward(self, audio):
        z, mean, logvar = self.encode(audio)
        return self.decode(z), mean, logvar


def kl_loss(mean, logvar):
    return 0.5 * torch.mean(mean.pow(2) + logvar.exp() - 1.0 - logvar)


def _stft_mag(x, n_fft):
    win = torch.hann_window(n_fft, device=x.device)
    s = torch.stft(x.float(), n_fft, hop_length=n_fft // 4, win_length=n_fft, window=win, return_complex=True)
    return s.abs().clamp_min(1e-7)


def multires_stft_loss(pred, target, n_ffts=(2048, 1024, 512, 256, 128)):
    """Spectral convergence + log-magnitude L1, averaged over FFT sizes (fp32 inside:
    STFTs in half precision lose the quiet tails of notes)."""
    with torch.autocast(device_type=pred.device.type, enabled=False):
        pred, target = pred.float(), target.float()
        total = 0.0
        for n in n_ffts:
            p, t = _stft_mag(pred, n), _stft_mag(target, n)
            sc = torch.linalg.norm(t - p, dim=(-2, -1)) / torch.linalg.norm(t, dim=(-2, -1)).clamp_min(1e-7)
            total = total + sc.mean() + F.l1_loss(torch.log(p), torch.log(t))
        return total / len(n_ffts)


class STFTDisc(nn.Module):
    """One scale of the multi-scale STFT discriminator: 2-D convs over the real and
    imaginary parts of a complex spectrogram (so it can judge phase, not just level)."""

    def __init__(self, n_fft: int, c: int):
        super().__init__()
        self.n_fft = n_fft
        wn = nn.utils.parametrizations.weight_norm
        self.convs = nn.ModuleList([
            wn(nn.Conv2d(2, c, (3, 9), padding=(1, 4))),
            wn(nn.Conv2d(c, c, (3, 9), stride=(1, 2), padding=(1, 4))),
            wn(nn.Conv2d(c, c, (3, 9), stride=(1, 2), dilation=(2, 1), padding=(2, 4))),
            wn(nn.Conv2d(c, c, (3, 9), stride=(1, 2), dilation=(4, 1), padding=(4, 4))),
            wn(nn.Conv2d(c, c, (3, 3), padding=(1, 1))),
        ])
        self.out = wn(nn.Conv2d(c, 1, (3, 3), padding=(1, 1)))

    def forward(self, x):
        with torch.autocast(device_type=x.device.type, enabled=False):
            win = torch.hann_window(self.n_fft, device=x.device)
            s = torch.stft(x.float(), self.n_fft, hop_length=self.n_fft // 4, window=win, return_complex=True)
            h = torch.stack([s.real, s.imag], dim=1).transpose(2, 3)  # [B, 2, T, F]
        feats = []
        for conv in self.convs:
            h = F.leaky_relu(conv(h), 0.2)
            feats.append(h)
        return self.out(h), feats


class Discriminator(nn.Module):
    def __init__(self, cfg: DiscConfig):
        super().__init__()
        self.discs = nn.ModuleList([STFTDisc(n, cfg.channels) for n in cfg.n_ffts])

    def forward(self, x):
        return [d(x) for d in self.discs]


def d_hinge_loss(real_outs, fake_outs):
    loss = 0.0
    for (r, _), (f, _) in zip(real_outs, fake_outs):
        loss = loss + F.relu(1 - r).mean() + F.relu(1 + f).mean()
    return loss / len(real_outs)


def g_adv_and_feature_loss(real_outs, fake_outs):
    adv, feat = 0.0, 0.0
    for (_, rf), (f, ff) in zip(real_outs, fake_outs):
        adv = adv + F.relu(1 - f).mean()
        feat = feat + sum(F.l1_loss(b, a.detach()) / (a.detach().abs().mean() + 1e-5) for a, b in zip(rf, ff)) / len(rf)
    n = len(real_outs)
    return adv / n, feat / n
