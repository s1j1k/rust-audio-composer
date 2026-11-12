# ChorDAW text-to-sound: dataset pipeline and training

This folder builds the training data for ChorDAW's generative Sound Designer: a model
that turns a description like *"bright plucked guzheng note, fast attack, long ringing
decay"* plus a pitch into **one note of audio** — the same "one mono note at a known
pitch" that a custom instrument's `NoteSample` holds in the app.

There are two phases:
* Phase 1 (`chordaw_data/`) builds the data: download → license check → slice into
  single notes → auto-label → caption → shard.
* Phase 2 (`chordaw_model/` and `notebooks/train_colab.ipynb`) trains the model on
  Colab and exports it to ONNX; see
  [Training](#training-phase-2-colab-notebook).

Audio is never committed; only code and manifests are.

```
ml/
  chordaw_data/
    licenses.py      the license gate (allowlist, default deny)
    manifest.py      JSONL manifests + ATTRIBUTION.md generator (gate on every read/write)
    sources/
      nsynth.py      NSynth (CC BY 4.0) streaming downloader/converter
      freesound.py   Freesound API harvester (CC0 + Attribution only)
    audio.py         load / resample to 44.1 kHz mono / loudness-normalise / FLAC
    segment.py       onset slicing + "is this one stable pitched note?" checks
    labels.py        pYIN pitch + DSP descriptors -> timbre words
    vocab.py         instrument names (incl. guzheng, koto, erhu, sitar, kora...)
    captions.py      template captions + paraphrases
    shards.py        WebDataset tar writer/reader
    stats.py         stats.json / stats.md
    pipeline.py      `process` and `verify`
  chordaw_model/     phase 2: VAE, DiT, flow matching, training, ONNX export
  notebooks/         train_colab.ipynb (Colab training)
  tests/             license gate, labelers on synthetic signals, end-to-end offline run,
                     model smoke tests (when torch is installed)
  manifests/sample/  manifest + attribution + stats from the sample run below
```

## The one rule: commercially usable data only

Songs made with ChorDAW must be sellable, and a generative model can reproduce what it
was trained on. So the dataset only ever contains clips licensed:

| allowed | canonical id | notes |
|---|---|---|
| CC0 1.0 | `CC0-1.0` | public domain dedication |
| Public Domain Mark | `PDM-1.0` | |
| CC BY 3.0 / 4.0 | `CC-BY-3.0`, `CC-BY-4.0` | credit recorded per clip, listed in `ATTRIBUTION.md` |

Everything else is rejected: **NonCommercial (any variant), Sampling+, "personal /
educational use", ShareAlike, NoDerivatives, "royalty free", unknown or missing
licenses**. ShareAlike and NoDerivatives do allow commercial use, but their conditions
(license derivatives alike / don't modify) can't sensibly be honoured by a model's
output, so they're out too.

How it's enforced (belt and braces, on purpose):

1. **Query time** – the Freesound search filter only asks for `"Creative Commons 0" OR
   "Attribution"` (same filter as the app's Rust client, `src/library/freesound.rs`),
   and each returned result is re-checked before its audio is downloaded.
2. **Write time** – `ManifestWriter.add()` refuses any row that fails the gate, and
   every row must carry `source`, `original_url`, `author`, `license` and `attribution`.
   Missing provenance is treated exactly like a bad license.
3. **Ingest** – `process` re-reads raw manifests through the gate and logs any bad row
   to `rejected.jsonl` instead of processing it (so a hand-edited manifest can't sneak
   an NC clip in).
4. **Verify** – `python -m chordaw_data verify` re-checks every manifest row *and* the
   JSON stored next to every FLAC inside the shards, and fails if a shard holds an
   example with no manifest row.

The gate is an **allowlist**: strings it doesn't recognise are rejected, never guessed,
and red-flag words (`nc`, `noncommercial`, `sampling+`, `personal use`, `sa`, `nd`, ...)
reject a string even if it also contains an allowed name — that's what stops
"Attribution NonCommercial" matching "Attribution". `tests/test_licenses.py` covers
~30 rejected spellings, including CC URLs.

### Things to know before a big harvest

* **Freesound API terms.** The sounds we keep are CC0/CC BY, which allow commercial
  use. But Freesound's *API* terms of use are written for non-commercial use of the API
  itself (the app's Rust client notes this too). Before harvesting at scale for a
  commercial product, ask the Freesound team (MTG, Universitat Pompeu Fabra) whether a
  commercial API agreement is needed. Nothing in this pipeline depends on Freesound —
  NSynth alone is a usable starting dataset.
* **CC BY and model training.** Whether a trained model or its output is a "derivative"
  of the training clips isn't settled law. We record per-clip attribution anyway and
  generate `ATTRIBUTION.md`, so credit can be shipped with the model/app.
* **NSynth's band-limit.** NSynth is 16 kHz audio (nothing above 8 kHz). We upsample it
  to 44.1 kHz so every clip has one sample rate, and keep `source_sample_rate` in the
  manifest so training can weight or condition on it (otherwise the model may learn that
  "piano" means "dull above 8 kHz").
* **Freesound previews are lossy** (~192 kbps OGG). Originals need OAuth2 login; previews
  are fine for single notes and need only an API key.

## Setup

Python 3.10+ (tested on 3.12). On a rented Linux GPU box:

```bash
cd ml
python3 -m venv .venv
. .venv/bin/activate
pip install -r requirements.txt
```

On the Windows dev PC (C: is nearly full, so the venv and pip cache live on D:):

```powershell
python -m venv D:\Dev\venvs\chordaw-ml
$env:PIP_CACHE_DIR = "D:\rust\tmp\pip-cache"; $env:TMP = "D:\rust\tmp"
D:\Dev\venvs\chordaw-ml\Scripts\python -m pip install -r requirements.txt
```

Run everything from the `ml/` folder. Tests:

```bash
python -m pytest
```

## Usage

```bash
# 1. NSynth: stream notes from the official archive (stops after --limit, so a sample
#    run downloads a few MB; omit --limit for a whole split).
python -m chordaw_data nsynth --split test --limit 200

# 2. Freesound (optional): needs your own API key from https://freesound.org/apiv2/apply,
#    read from the environment only -- never put it in a file in this repo.
export FREESOUND_API_KEY=...            # PowerShell: $env:FREESOUND_API_KEY = "..."
python -m chordaw_data freesound --per-query 20                  # built-in instrument list
python -m chordaw_data freesound --queries guzheng koto erhu --per-query 50

# 3. Slice, label, caption, shard  (-> data/dataset/)
python -m chordaw_data process --raw data/raw/nsynth data/raw/freesound --shard-size 1000

# 4. Prove nothing non-commercial got in
python -m chordaw_data verify data/dataset

# Regenerate credits / stats from any manifest
python -m chordaw_data attribution data/dataset/manifest.jsonl
python -m chordaw_data stats data/dataset/manifest.jsonl
```

`data/` is git-ignored. Downloaders resume: re-running skips `source_id`s already in
the raw manifest.

## What `process` does

**1. Single-note extraction** (`segment.py`). Many "single note" uploads hold several
notes, so each clip is resampled to 44.1 kHz mono, then:

* onsets are found with spectral-flux onset detection, *backtracked* to the quiet point
  before each attack so the slice doesn't chop the transient (NSynth files are already
  one note, so they skip this);
* each slice runs to the next onset, capped at **4 s**, with trailing silence (< −60 dB
  from its peak) trimmed;
* a slice is kept only if it's a **monophonic pitched note**: pYIN must call ≥ 60% of
  its active frames voiced, and the f0's median deviation must be ≤ 40 cents. That drops
  drums, noise, chords (pYIN's voicing collapses on polyphony), glides and wobbly
  vibrato. For NSynth, pYIN must also agree with the labelled pitch (octave errors
  allowed — pYIN sometimes locks onto 2×f0);
* 2 ms fade-in / 10 ms fade-out (no clicks, attack intact), then **loudness
  normalisation** to −20 LUFS-ish with a −1 dBFS peak ceiling. It's pure gain, so the
  envelope (and the attack/decay labels) is unchanged. We use K-weighting from
  ITU-R BS.1770 but measure over the note's active region rather than 400 ms gated
  blocks, because a 150 ms pluck has no complete 400 ms block.

**2. Auto-labels** (`labels.py`) — weak supervision. Each is an explainable
measurement, mapped to words the app's Sound Designer already understands
(`src/ai/instrument_gen.rs`):

| measurement | how | words |
|---|---|---|
| pitch | pYIN median f0 over voiced, non-attack frames → MIDI + cents | `pitch_midi` (NSynth: dataset label) |
| brightness | spectral centroid ÷ f0 (so high notes aren't automatically "bright"). Skipped when fewer than 4 harmonics fit in the *source's* bandwidth (a C7 from 16 kHz NSynth would always look "dark") | `bright` (≥ 6 and ≥ 1.5 kHz) / `dark` (≤ 2.5) |
| attack | 10% → 90% rise time of a 1 ms RMS envelope | `punchy` (≤ 15 ms) / `soft attack` (≥ 80 ms) / `slow swell` (≥ 300 ms) |
| tail | T60 from a line fit to the dB envelope between −5 and −35 dB (the T30 method). NSynth notes are held 3 s then released, so only the held part is measured | `long tail` (≥ 1.5 s) / `short tail` (≤ 0.4 s) |
| sustain | level at 75% of the note vs peak | `sustained` (≥ 0.5) |
| texture | one 0.19 s FFT after the attack. Noise fraction: a median filter one harmonic-spacing wide traces the noise floor between partials. Inharmonicity: amplitude-weighted distance of the strongest peaks (within 30 dB of the loudest) from the nearest multiple of f0, in units of f0 (free bars and bells have partials at 2.76×, 5.4× ...). Skipped when fewer than 3 overtones are found | `gritty` (noise ≥ 0.35) / `metallic` (inharm ≥ 0.1) / `clean` (noise ≤ 0.12, inharm ≤ 0.03) |
| register | MIDI pitch | `low` (< C3) / `high` (> E5) |
| instrument | Freesound tags + name + search query matched against `vocab.py`; NSynth family + source | e.g. `guzheng` / `plucked`, `electric guitar` |

NSynth ships note qualities (bright, dark, percussive, fast_decay, long_release,
distortion, reverb, ...); where present they override the DSP guess on the same axis.
Raw descriptor values are saved in every row (`descriptors`), so thresholds can be
re-tuned later without re-processing audio. Raw Freesound tags are kept (`tags`).

Why weak labels are OK: the model will be trained with condition dropout
(classifier-free guidance), so a wrong adjective costs a little and an unlabelled clip
still teaches the model what instruments sound like.

**3. Captions** (`captions.py`): `"{register} {brightness} {texture} {articulation}
{instrument} note, {attack}, {tail}"`, e.g. *"bright plucked guzheng note, fast attack,
long ringing decay"*, plus 2–3 paraphrases using synonyms the app also understands
(crisp/brilliant, warm/mellow, ...). Pitch is not in the caption: it's a separate
conditioning input, and putting it in the text too would let them disagree.

**4. Output** (`data/dataset/`):

```
shards/shard-000000.tar   <key>.flac (44.1 kHz mono, 24-bit) + <key>.json (full row)
manifest.jsonl            one row per note: provenance, license, labels, captions, shard
ATTRIBUTION.md            credits generated from the manifest
stats.json / stats.md     counts per license / source / instrument / octave / label
rejected.jsonl            every clip or slice dropped, and why
```

The shards are [WebDataset](https://github.com/webdataset/webdataset) format: plain
tars that stream sequentially from local disk or object storage on the GPU box. Read
them with `webdataset` or with `chordaw_data.shards.read_shard`.

A manifest row (abridged):

```json
{"key": "freesound_123456-00", "shard": "shard-000000.tar",
 "source": "freesound", "source_id": "freesound/123456",
 "original_url": "https://freesound.org/people/.../sounds/123456/", "author": "...",
 "license": "CC-BY-4.0", "license_url": "https://creativecommons.org/licenses/by/4.0/",
 "attribution": "\"Guzheng D4\" by ... (https://freesound.org/...)",
 "instrument": "guzheng", "family": "zither", "articulation": "plucked",
 "pitch_midi": 62, "pitch_source": "pyin", "duration_s": 3.1,
 "labels": {"brightness": "bright", "attack": "punchy", "tail": "long tail"},
 "caption": "bright plucked guzheng note, fast attack, long ringing decay",
 "captions": ["...", "..."], "tags": ["guzheng", "pluck", "chinese"],
 "descriptors": {"centroid_hz": 2210.4, "attack_s": 0.004, "t60_s": 2.3, ...}}
```

## Sample run

Run on 2026-11-12 on the Windows dev PC (Python 3.12, librosa 1.0), NSynth only
(no Freesound key was available, so the Freesound path is covered by the offline
tests in `tests/` instead of a live run):

```bash
python -m chordaw_data nsynth --split test --limit 200      # ~8 s, 26 MB streamed
python -m chordaw_data process --raw data/raw/nsynth --out data/dataset --shard-size 100 --workers 2   # ~45 s
python -m chordaw_data verify data/dataset
# OK: 186 examples, all CC0 / public domain / CC BY with provenance
python -m pytest            # 82 passed
```

Result (`manifests/sample/` has the full manifest, `ATTRIBUTION.md`, `stats.md` and
`rejected.jsonl`; the 32 MB of shards stay local):

* **200 clips in → 186 notes kept**, 14 rejected (11 "unpitched", 3 "unstable f0"):
  8 are synth/electric basses, mostly at pitches no bass plays (MIDI 18–22, 104–107),
  where pYIN finds no stable f0; the rest are single acoustic notes pYIN couldn't hold.
* **License: 186 × CC-BY-4.0, 0 anything else.** `grep -iE "by-nc|noncommercial|sampling"`
  on the manifest finds nothing.
* Pitch range G0 – C8 (MIDI 19–108); 16 instrument types (synth bass, electric piano,
  strings, acoustic guitar, electric organ, reed, brass, mallet, piano, ...).
* Labels: long tail 157, clean 77, punchy 77, dark 68, sustained 50, soft attack 33,
  slow swell 28, bright 12, metallic 9, short tail 6, gritty 3.
* Example captions: *"clean bowed strings note, slow swelling attack, long sustained
  tone"*, *"clean struck electric piano note, fast attack, long ringing decay"*,
  *"low dark electric organ note, soft attack, long sustained tone"*.

What the sample taught us (and what was changed because of it):

* NSynth's 16 kHz band-limit made every high note look "dark" and gave its 2–3 stray
  peaks a "metallic" score → brightness/texture are now skipped when fewer than 4
  harmonics fit in the source's band.
* A 0.37 s analysis window let string vibrato smear upper partials, so ~25% of string
  notes were "metallic" → 0.19 s window, peaks within 30 dB, amplitude-weighted.
* Speed: ~1 s/note single-core with a full-range pYIN → narrowing pYIN to ±14
  semitones when the pitch is known (NSynth) plus `--workers` brought it to ~0.25 s/note
  per 2 cores. A full NSynth pass (~305k notes) is a few hours on a 32-core box.
* NSynth's `examples.json` sits at the end of each archive, so a `--limit` run never
  sees it and the dataset's own quality labels (bright, percussive, ...) aren't used;
  a full-split download picks them up automatically.
* "long tail" is very common (157/186) because NSynth holds every note for 3 s; expect
  the Freesound data to be more balanced. Revisit the threshold once both are in.

## Label thresholds

All thresholds are constants at the top of `labels.py`. They were chosen from what the
measures give on textbook signals (a sine has centroid/f0 = 1, a sawtooth ≈ 10+; a
plucked string's attack is a few ms, a bowed swell hundreds) and are meant to be
re-tuned once a few thousand real notes are in: look at the descriptor distributions
per instrument in the manifest and pick percentiles.

## Training (phase 2): Colab notebook

[`notebooks/train_colab.ipynb`](notebooks/train_colab.ipynb) trains the model on a
Colab GPU. All model code is in `chordaw_model/` (importable `.py` files); the notebook
only calls it, so the same code runs on a rented GPU box from a plain script.

```
chordaw_model/
  config.py       tiny (free T4, ~1 h) / full (L4, A100) / micro (CPU tests) configs
  data.py         streams the WebDataset shards; license gate before training
  vae.py          stage A: audio VAE + multi-resolution STFT loss + STFT discriminator
  text.py         frozen flan-t5-base encoder with a per-caption cache
  dit.py          stage B: diffusion transformer (cross-attention to text, adaLN for pitch/velocity)
  flow.py         flow-matching loss, classifier-free guidance, Euler/Heun samplers
  train.py        resumable, time-boxed, mixed-precision training loops
  checkpoint.py   atomic checkpoints to Drive every N minutes
  sample.py       prompts -> notes, pitch accuracy via the dataset's pYIN estimator
  export_onnx.py  text_encoder / dit / decoder .onnx + chordaw_model.json for the Rust app
notebooks/train_colab.ipynb
```

### How to run it

1. Push the branch that has `ml/` to GitHub. The notebook clones the public repo; set
   `BRANCH` in cell 2 if `ml/` isn't merged into `master` yet.
2. Open the notebook in Colab (*File → Open notebook → GitHub*, or upload it), then
   *Runtime → Change runtime type → GPU*.
3. Run the cells top to bottom. Cell 1 picks `tiny` on a T4, and `full` on a GPU with
   bf16 and more than 20 GB. Cell 3 builds the dataset from NSynth into your Drive
   (`MyDrive/chordaw/dataset`) unless one is already there.
4. **When Colab disconnects** (it will), reconnect and re-run cells 1–4, then the stage
   you were in. Each stage resumes from
   `MyDrive/chordaw/checkpoints/<config>/{vae,dit}/last.pt`, which is written every
   `checkpoint_minutes`.

| | tiny (free T4) | full (L4 / A100) |
|---|---|---|
| data | 4,000 NSynth valid notes (built in Colab once, ~15 min) | whole NSynth train split (+ Freesound); build it on a many-core box |
| note length | 2 s (173 latent frames) | 4 s (345 frames) |
| VAE | 32→512 channels, 32-dim latent, ~25 min | 64→768 channels, 64-dim latent, 200k steps |
| DiT | 256 wide × 6 layers, ~30 min | 768 wide × 16 layers, 300k steps |
| precision | fp16 + loss scaling (T4 has no bf16) | bf16 |

The tiny run demonstrates the pipeline end to end: pitched notes that roughly follow the
prompt. Real quality needs the full config, more data and many GPU hours.

### What each stage does, and why

**0. License gate.** `license_gate()` re-runs `verify` on the dataset: every manifest row
*and* the JSON inside every shard. It refuses to train on anything that isn't CC0 /
public domain / CC BY with provenance. Both training functions call it themselves, so
jumping to a later cell can't skip it. It writes `ATTRIBUTION.md` next to the
checkpoints, and the export copies it next to the ONNX files.

**A. Audio VAE** (`vae.py`). A 4 s note is 176,400 samples. Running diffusion on that
directly would be slow and wasteful. So an encoder first compresses every 512 samples
into one latent frame (32–64 numbers), and a decoder learns to turn latents back into
audio. It's trained with three losses:
* a *multi-resolution STFT loss*: spectrogram distance at FFT sizes 128–2048, so sharp
  attacks and exact harmonics both count (a sample-by-sample loss sounds muffled);
* an *adversarial loss* from a multi-scale complex-STFT discriminator (EnCodec-style),
  switched on after `disc_start` steps. It removes the metallic, phasey character that
  spectral losses alone leave;
* a small *KL term* that keeps the latent space smooth and near-Gaussian, which is what
  the diffusion model needs.

The VAE trains on short random crops, since it's fully convolutional and works on any
length. Half of the crops start at the onset, because attacks are the hardest part to
get right. Afterwards the training code measures the latents' standard deviation and
stores `latent_scale`, so the diffusion model sees unit-variance data.

**B. Diffusion transformer + flow matching** (`dit.py`, `flow.py`). The DiT learns to
turn Gaussian noise into VAE latents.
* *Flow matching (rectified flow)*: mix a clean latent and noise along a straight line,
  `x_t = (1−t)·x0 + t·noise`, and train the network to predict the direction
  `noise − x0` with a plain MSE loss. To generate, start from noise and step back
  along the predicted direction. Straight paths need few steps (8–32), which matters
  for running inside the app. `t` is drawn from a logit-normal distribution, so the
  informative mid-noise levels get the most training.
* *Text*: captions go through a frozen **flan-t5-base** encoder. Its weights are
  Apache-2.0 and trained on text only, so no third-party audio weights are involved.
  Each DiT block reads the tokens through **cross-attention**. Captions are templated,
  so embeddings are cached and T5 runs once per distinct caption.
* *Pitch and velocity* (MIDI 0–127) plus the noise level form one vector that sets each
  block's scale, shift and gates (**adaLN-zero**). Pitch is a global property that has
  to steer every frame, and this is the cheapest strong way to do that.
* *Condition dropout → classifier-free guidance*: the caption (10% of the time), the
  pitch (10%) and the velocity (20%) are swapped for learned "null" values. The model
  therefore also learns to generate unconditionally. At sampling time,
  `v = v_uncond + w·(v_cond − v_uncond)` with `w ≈ 2–5` makes it follow the prompt
  more closely. Dropout is also why weakly labelled clips (generic captions, no
  velocity) still help instead of confusing the model.
* An EMA copy of the weights is what gets sampled and exported, because it gives
  smoother results.

**Monitoring.** Every `sample_every` steps, the notebook generates a fixed prompt set
(`sample.DEFAULT_PROMPTS`, e.g. *"bright plucked guzheng note C4"*, *"dark gritty 808
C2"*, *"soft felt piano A3"*). It plays them inline, saves WAVs to Drive and prints
**pitch accuracy**: the share of notes within 50 cents of the requested MIDI pitch,
measured with the same pYIN estimator the dataset uses.
* A trailing note name in a prompt becomes the pitch condition and the rest is the
  caption. That mirrors the app, where the pitch comes from the key you press.
* Prompts with words the dataset doesn't contain (e.g. "808" or "felt" when training on
  NSynth only) rely on T5's general knowledge. They will be weak until the data covers
  them.

**C. Export** (`export_onnx.py`) writes:
* `text_encoder.onnx`, with a fixed 48-token input, padded. T5's mask code is traced as
  length-specific, so a variable length would export a wrong graph;
* `dit.onnx`, one velocity evaluation;
* `decoder.onnx`, latent → audio;
* the tokenizer as `tokenizer.json`, which the Rust `tokenizers` crate can load;
* `ATTRIBUTION.md`;
* `chordaw_model.json`, with the shapes, `latent_scale`, null ids and the exact
  Euler/Heun + guidance recipe.

The ~10-line sampling loop runs in Rust via `ort`, so the step count and guidance can
change without re-exporting. Every graph is checked against PyTorch in onnxruntime on
fresh inputs. The output is one mono f32 note at 44.1 kHz at the requested MIDI pitch,
which is the app's `NoteSample` contract.

### Tests

`python -m pytest` also runs the phase-2 smoke tests when PyTorch is installed (CPU is
fine). To set that up locally, run
`pip install torch --index-url https://download.pytorch.org/whl/cpu`, then
`pip install -r requirements-train.txt`. The tests check:
* tensor shapes;
* that training refuses a dataset containing an NC clip;
* VAE → DiT training with resume;
* sampling and the pitch report;
* ONNX export, including a tiny random T5;
* that the DiT actually learns and follows its conditions on a toy problem.

## Next phases

* Few-step distillation, so 2–4 sampling steps sound like 16–32.
* A larger, more diverse dataset: full NSynth, Freesound and other CC0/CC BY sources.
* The Rust side: load the three ONNX graphs with `ort`, run the sampler, and write the
  result into a custom instrument's `NoteSample`.
