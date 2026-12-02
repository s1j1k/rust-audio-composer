use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SampleKind {
    Piano,
    Guitar,
    Bass,
    Strings,
    Flute,
    Brass,
    Organ,
    Pad,
    Harp,
}

impl SampleKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Piano => "Piano",
            Self::Guitar => "Guitar",
            Self::Bass => "Bass",
            Self::Strings => "Strings",
            Self::Flute => "Flute",
            Self::Brass => "Brass",
            Self::Organ => "Organ",
            Self::Pad => "Pad",
            Self::Harp => "Concert Harp",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Piano => "🎹",
            Self::Guitar => "🎸",
            Self::Bass => "🎸",
            Self::Strings => "🎻",
            Self::Flute => "🪈",
            Self::Brass => "🎺",
            Self::Organ => "🎹",
            Self::Pad => "🌊",
            Self::Harp => "🪕",
        }
    }

    pub fn all() -> &'static [SampleKind] {
        &[
            Self::Piano,
            Self::Guitar,
            Self::Bass,
            Self::Strings,
            Self::Flute,
            Self::Brass,
            Self::Organ,
            Self::Pad,
            Self::Harp,
        ]
    }
}

/// Musical style used to group the beat-making presets in pickers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Genre {
    Trap,
    HipHop,
    DrumAndBass,
    Garage,
    /// House, techno, electro, synthwave, EDM.
    Electronic,
    Classical,
}

impl Genre {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Trap => "Trap",
            Self::HipHop => "Hip Hop",
            Self::DrumAndBass => "Drum & Bass",
            Self::Garage => "UK Garage",
            Self::Electronic => "Electronic",
            Self::Classical => "Classical",
        }
    }

    pub fn all() -> &'static [Genre] {
        &[
            Self::Trap,
            Self::HipHop,
            Self::DrumAndBass,
            Self::Garage,
            Self::Electronic,
            Self::Classical,
        ]
    }
}

/// Synthesized, velocity-sensitive instruments modelled on modern beat-pack staples.
/// Rendered in real time by `audio::genre_synth` (no downloads needed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GenrePreset {
    Bass808,
    TrapBell,
    DarkPluck,
    DustyRhodes,
    BoomBapBass,
    ReeseBass,
    SubBass,
    LiquidPad,
    GarageOrgan,
    TwoStepStab,
    GarageBass,
    ChamberStrings,
    Pizzicato,
    DrillBass808,
    ChoirPad,
    TrapLead,
    LofiKeys,
    JazzVibes,
    GFunkLead,
    BrassStab,
    NeuroBass,
    FmGrowl,
    HooverLead,
    RaveStab,
    SupersawLead,
    AcidBass,
    HouseStab,
    AnalogPad,
    ArpPluck,
    WobbleBass,
    DeepHouseBass,
}

impl GenrePreset {
    pub fn all() -> &'static [GenrePreset] {
        &[
            Self::Bass808,
            Self::TrapBell,
            Self::DarkPluck,
            Self::DustyRhodes,
            Self::BoomBapBass,
            Self::ReeseBass,
            Self::SubBass,
            Self::LiquidPad,
            Self::GarageOrgan,
            Self::TwoStepStab,
            Self::GarageBass,
            Self::ChamberStrings,
            Self::Pizzicato,
            Self::DrillBass808,
            Self::ChoirPad,
            Self::TrapLead,
            Self::LofiKeys,
            Self::JazzVibes,
            Self::GFunkLead,
            Self::BrassStab,
            Self::NeuroBass,
            Self::FmGrowl,
            Self::HooverLead,
            Self::RaveStab,
            Self::SupersawLead,
            Self::AcidBass,
            Self::HouseStab,
            Self::AnalogPad,
            Self::ArpPluck,
            Self::WobbleBass,
            Self::DeepHouseBass,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Bass808 => "808 Bass",
            Self::TrapBell => "Trap Bell",
            Self::DarkPluck => "Dark Pluck",
            Self::DustyRhodes => "Dusty Rhodes",
            Self::BoomBapBass => "Boom Bap Bass",
            Self::ReeseBass => "Reese Bass",
            Self::SubBass => "Sub Bass",
            Self::LiquidPad => "Liquid Pad",
            Self::GarageOrgan => "Garage Organ",
            Self::TwoStepStab => "2-Step Chord Stab",
            Self::GarageBass => "Garage Bass",
            Self::ChamberStrings => "Chamber Strings",
            Self::Pizzicato => "Pizzicato",
            Self::DrillBass808 => "Drill 808 (gritty)",
            Self::ChoirPad => "Dark Choir Pad",
            Self::TrapLead => "Trap Synth Lead",
            Self::LofiKeys => "Lo-fi Keys",
            Self::JazzVibes => "Jazz Vibes",
            Self::GFunkLead => "G-Funk Whistle Lead",
            Self::BrassStab => "Soul Brass Stab",
            Self::NeuroBass => "Neuro Bass",
            Self::FmGrowl => "FM Growl Bass",
            Self::HooverLead => "Rave Hoover",
            Self::RaveStab => "Rave Stab",
            Self::SupersawLead => "Supersaw Lead",
            Self::AcidBass => "Acid 303 Bass",
            Self::HouseStab => "House Chord Stab",
            Self::AnalogPad => "Warm Analog Pad",
            Self::ArpPluck => "Arp Pluck",
            Self::WobbleBass => "Wobble Bass",
            Self::DeepHouseBass => "Deep House Bass",
        }
    }

    pub fn genre(&self) -> Genre {
        match self {
            Self::Bass808 | Self::TrapBell | Self::DarkPluck => Genre::Trap,
            Self::DustyRhodes | Self::BoomBapBass => Genre::HipHop,
            Self::ReeseBass | Self::SubBass | Self::LiquidPad => Genre::DrumAndBass,
            Self::GarageOrgan | Self::TwoStepStab | Self::GarageBass => Genre::Garage,
            Self::ChamberStrings | Self::Pizzicato => Genre::Classical,
            Self::DrillBass808 => Genre::Trap,
            Self::ChoirPad => Genre::Trap,
            Self::TrapLead => Genre::Trap,
            Self::LofiKeys => Genre::HipHop,
            Self::JazzVibes => Genre::HipHop,
            Self::GFunkLead => Genre::HipHop,
            Self::BrassStab => Genre::HipHop,
            Self::NeuroBass => Genre::DrumAndBass,
            Self::FmGrowl => Genre::DrumAndBass,
            Self::HooverLead => Genre::DrumAndBass,
            Self::RaveStab => Genre::DrumAndBass,
            Self::SupersawLead => Genre::Electronic,
            Self::AcidBass => Genre::Electronic,
            Self::HouseStab => Genre::Electronic,
            Self::AnalogPad => Genre::Electronic,
            Self::ArpPluck => Genre::Electronic,
            Self::WobbleBass => Genre::Electronic,
            Self::DeepHouseBass => Genre::Electronic,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Bass808
            | Self::BoomBapBass
            | Self::ReeseBass
            | Self::SubBass
            | Self::GarageBass => "🔊",
            Self::TrapBell => "🔔",
            Self::DarkPluck | Self::TwoStepStab => "⚡",
            Self::DustyRhodes | Self::GarageOrgan => "🎹",
            Self::LiquidPad => "🌊",
            Self::ChamberStrings | Self::Pizzicato => "🎻",
            Self::DrillBass808 => "🔊",
            Self::ChoirPad => "🌊",
            Self::TrapLead => "⚡",
            Self::LofiKeys => "🎹",
            Self::JazzVibes => "🔔",
            Self::GFunkLead => "🎶",
            Self::BrassStab => "🎺",
            Self::NeuroBass => "🔊",
            Self::FmGrowl => "🔊",
            Self::HooverLead => "⚡",
            Self::RaveStab => "⚡",
            Self::SupersawLead => "⚡",
            Self::AcidBass => "🔊",
            Self::HouseStab => "🎹",
            Self::AnalogPad => "🌊",
            Self::ArpPluck => "⚡",
            Self::WobbleBass => "🔊",
            Self::DeepHouseBass => "🔊",
        }
    }

    /// Is this mainly a bass instrument? (Used to pick preview notes.)
    pub fn is_bass(&self) -> bool {
        matches!(
            self,
            Self::Bass808
                | Self::BoomBapBass
                | Self::ReeseBass
                | Self::SubBass
                | Self::GarageBass
                | Self::DrillBass808 | Self::NeuroBass | Self::FmGrowl | Self::AcidBass | Self::WobbleBass | Self::DeepHouseBass
        )
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::all().iter().copied().find(|p| p.label() == label)
    }
}

/// Synthesized genre drum kits (the FreePats kit stays available as `InstrumentId::Drums`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrumKit {
    Trap808,
    BoomBap,
    Jungle,
    TwoStep,
    House909,
    Techno,
    Electro80s,
    LofiDusty,
    UkDrill,
    Halftime,
}

impl DrumKit {
    pub fn all() -> &'static [DrumKit] {
        &[
            Self::Trap808,
            Self::BoomBap,
            Self::Jungle,
            Self::TwoStep,
            Self::House909,
            Self::Techno,
            Self::Electro80s,
            Self::LofiDusty,
            Self::UkDrill,
            Self::Halftime,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Trap808 => "Trap 808 Kit",
            Self::BoomBap => "Boom Bap Kit",
            Self::Jungle => "D&B / Jungle Kit",
            Self::TwoStep => "UK Garage Kit",
            Self::House909 => "House 909 Kit",
            Self::Techno => "Techno Warehouse Kit",
            Self::Electro80s => "Electro / 80s Kit",
            Self::LofiDusty => "Lo-fi Dusty Kit",
            Self::UkDrill => "UK Drill Kit",
            Self::Halftime => "Neuro / Halftime DnB Kit",
        }
    }

    pub fn genre(&self) -> Genre {
        match self {
            Self::Trap808 => Genre::Trap,
            Self::BoomBap => Genre::HipHop,
            Self::Jungle => Genre::DrumAndBass,
            Self::TwoStep => Genre::Garage,
            Self::House909 => Genre::Electronic,
            Self::Techno => Genre::Electronic,
            Self::Electro80s => Genre::Electronic,
            Self::LofiDusty => Genre::HipHop,
            Self::UkDrill => Genre::Trap,
            Self::Halftime => Genre::DrumAndBass,
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::all().iter().copied().find(|k| k.label() == label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InstrumentId {
    Piano,
    Guitar,
    Bass,
    Strings,
    Flute,
    Brass,
    Organ,
    Pad,
    Drums,
    Custom(String),
    Harp,
    Preset(GenrePreset),
    Kit(DrumKit),
    /// A sample instrument from the user's library (imported note samples).
    Sampled(String),
    /// A sampled drum kit from the user's library (e.g. installed from a sound pack).
    SampleKit(String),
}

impl InstrumentId {
    pub fn label(&self) -> String {
        match self {
            Self::Piano => "Piano".to_string(),
            Self::Guitar => "Guitar".to_string(),
            Self::Bass => "Bass".to_string(),
            Self::Strings => "Strings".to_string(),
            Self::Flute => "Flute".to_string(),
            Self::Brass => "Brass".to_string(),
            Self::Organ => "Organ".to_string(),
            Self::Pad => "Pad".to_string(),
            Self::Drums => "Drums".to_string(),
            Self::Custom(name) => name.clone(),
            Self::Harp => "Concert Harp".to_string(),
            Self::Preset(p) => p.label().to_string(),
            Self::Kit(k) => k.label().to_string(),
            Self::Sampled(name) => name.clone(),
            Self::SampleKit(name) => name.clone(),
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Piano => "🎹",
            Self::Guitar => "🎸",
            Self::Bass => "🎸",
            Self::Strings => "🎻",
            Self::Flute => "🪈",
            Self::Brass => "🎺",
            Self::Organ => "🎹",
            Self::Pad => "🌊",
            Self::Drums => "♪",
            Self::Custom(_) => "✨",
            Self::Harp => "🪕",
            Self::Preset(p) => p.icon(),
            Self::Kit(_) => "♪",
            Self::Sampled(_) => "♫",
            Self::SampleKit(_) => "♪",
        }
    }

    pub fn is_drum_track(&self) -> bool {
        matches!(self, Self::Drums | Self::Kit(_) | Self::SampleKit(_))
    }

    /// Resolve a picker label back to an instrument (unknown names become `Custom`).
    pub fn from_label(label: &str) -> Self {
        if label == "Drums" {
            return Self::Drums;
        }
        if let Some(kind) = SampleKind::all().iter().find(|k| k.label() == label) {
            return Self::from_sample_kind(*kind);
        }
        if let Some(p) = GenrePreset::from_label(label) {
            return Self::Preset(p);
        }
        if let Some(k) = DrumKit::from_label(label) {
            return Self::Kit(k);
        }
        if crate::library::names().iter().any(|n| n == label) {
            return Self::Sampled(label.to_string());
        }
        if crate::library::kit_names().iter().any(|n| n == label) {
            return Self::SampleKit(label.to_string());
        }
        Self::Custom(label.to_string())
    }

    pub fn sample_kind(&self) -> Option<SampleKind> {
        match self {
            Self::Piano => Some(SampleKind::Piano),
            Self::Guitar => Some(SampleKind::Guitar),
            Self::Bass => Some(SampleKind::Bass),
            Self::Strings => Some(SampleKind::Strings),
            Self::Flute => Some(SampleKind::Flute),
            Self::Brass => Some(SampleKind::Brass),
            Self::Organ => Some(SampleKind::Organ),
            Self::Pad => Some(SampleKind::Pad),
            Self::Harp => Some(SampleKind::Harp),
            Self::Drums
            | Self::Custom(_)
            | Self::Preset(_)
            | Self::Kit(_)
            | Self::Sampled(_)
            | Self::SampleKit(_) => None,
        }
    }

    pub fn from_sample_kind(kind: SampleKind) -> Self {
        match kind {
            SampleKind::Piano => Self::Piano,
            SampleKind::Guitar => Self::Guitar,
            SampleKind::Bass => Self::Bass,
            SampleKind::Strings => Self::Strings,
            SampleKind::Flute => Self::Flute,
            SampleKind::Brass => Self::Brass,
            SampleKind::Organ => Self::Organ,
            SampleKind::Pad => Self::Pad,
            SampleKind::Harp => Self::Harp,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SynthParams {
    pub sample_kind: SampleKind,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub brightness: f32,
    pub detune: f32,
    pub filter_cutoff: f32,
    /// Saturation amount 0..1 (grit / warmth). Older project files default to 0.
    #[serde(default)]
    pub drive: f32,
    /// When set, the instrument is rendered by the genre synth engine instead of a sample.
    #[serde(default)]
    pub preset: Option<GenrePreset>,
    /// When set, notes play from this sample instrument in the user's library.
    #[serde(default)]
    pub library: Option<String>,
}

impl Default for SynthParams {
    fn default() -> Self {
        Self {
            sample_kind: SampleKind::Piano,
            attack: 0.01,
            decay: 0.1,
            sustain: 0.7,
            release: 0.2,
            brightness: 0.5,
            detune: 0.0,
            filter_cutoff: 1.0,
            drive: 0.0,
            preset: None,
            library: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomInstrument {
    pub name: String,
    pub description: String,
    pub base_kind: SampleKind,
    pub params: SynthParams,
    /// The one rendered (or imported, or hand-drawn) note this instrument plays back,
    /// pitch-shifted to every other key. `None` for instruments saved before this existed:
    /// they are still synthesized live from `params`.
    #[serde(default)]
    pub sample: Option<NoteSample>,
}

/// A single-note sample: the actual audio a custom instrument plays.
///
/// Every key is this one recording played faster or slower (like a classic sampler), so
/// what you see in the waveform editor is exactly what you hear at `root_pitch`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NoteSample {
    /// MIDI pitch the audio was rendered/recorded at (60 = middle C).
    pub root_pitch: u8,
    pub sample_rate: u32,
    /// Mono audio, -1..1. Saved as base64 16-bit PCM: ~4x smaller than a JSON float list.
    #[serde(with = "pcm16_base64")]
    pub data: Vec<f32>,
    /// True once the waveform was hand-edited or imported, i.e. it no longer matches what
    /// the synth settings would render.
    #[serde(default)]
    pub edited: bool,
}

impl NoteSample {
    pub fn duration_secs(&self) -> f32 {
        self.data.len() as f32 / self.sample_rate.max(1) as f32
    }
}

/// Serde helper: store `Vec<f32>` audio as base64-encoded little-endian i16.
/// Hand-rolled (about 40 lines) rather than pulling in a crate for it.
mod pcm16_base64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn serialize<S: Serializer>(data: &[f32], s: S) -> Result<S::Ok, S::Error> {
        let mut bytes = Vec::with_capacity(data.len() * 2);
        for &v in data {
            let i = (v.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            bytes.extend_from_slice(&i.to_le_bytes());
        }
        s.serialize_str(&encode(&bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f32>, D::Error> {
        let text = String::deserialize(d)?;
        let bytes = decode(&text).map_err(serde::de::Error::custom)?;
        Ok(bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / i16::MAX as f32)
            .collect())
    }

    pub(super) fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
        }
        out
    }

    pub(super) fn decode(text: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(text.len() / 4 * 3);
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in text.bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => break,
                b'\r' | b'\n' | b' ' => continue,
                _ => return Err(format!("invalid base64 byte {c}")),
            };
            acc = (acc << 6) | v as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
                acc &= (1 << bits) - 1;
            }
        }
        Ok(out)
    }
}

impl CustomInstrument {
    /// Human-readable name of whatever this instrument is built on.
    pub fn base_label(&self) -> String {
        match self.params.preset {
            Some(p) => p.label().to_string(),
            None => self.base_kind.label().to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstrumentProfile {
    pub name: String,
    pub params: SynthParams,
    /// Audio to play instead of synthesizing from `params` (custom instruments only).
    #[serde(skip)]
    pub sample: Option<ProfileSample>,
}

/// The playback-side view of a [`NoteSample`]. The audio sits behind an `Arc` so every
/// voice that plays it shares one buffer: cloning an `Arc` is a counter bump, not a copy.
#[derive(Clone, Debug)]
pub struct ProfileSample {
    pub data: Arc<Vec<f32>>,
    pub root_pitch: u8,
    pub sample_rate: f32,
}

impl ProfileSample {
    pub fn from_note(note: &NoteSample) -> Self {
        Self {
            data: Arc::new(note.data.clone()),
            root_pitch: note.root_pitch,
            sample_rate: note.sample_rate as f32,
        }
    }
}

impl InstrumentProfile {
    pub fn builtin(kind: SampleKind) -> Self {
        Self {
            name: kind.label().to_string(),
            params: default_params_for_kind(kind),
            sample: None,
        }
    }

    pub fn from_custom(custom: &CustomInstrument) -> Self {
        Self {
            name: custom.name.clone(),
            params: custom.params.clone(),
            sample: custom.sample.as_ref().map(ProfileSample::from_note),
        }
    }
}

pub fn default_params_for_kind(kind: SampleKind) -> SynthParams {
    let (attack, decay, sustain, release, brightness, detune, filter_cutoff) = match kind {
        SampleKind::Piano => (0.002, 0.35, 0.15, 0.45, 0.65, 0.0, 0.85),
        SampleKind::Guitar => (0.001, 0.55, 0.02, 0.35, 0.75, 0.003, 0.7),
        SampleKind::Bass => (0.008, 0.25, 0.55, 0.18, 0.25, 0.0, 0.45),
        SampleKind::Strings => (0.12, 0.15, 0.85, 0.55, 0.5, 0.004, 0.6),
        SampleKind::Flute => (0.04, 0.1, 0.75, 0.25, 0.35, 0.001, 0.55),
        SampleKind::Brass => (0.025, 0.08, 0.8, 0.2, 0.7, 0.002, 0.65),
        SampleKind::Organ => (0.01, 0.05, 0.9, 0.08, 0.55, 0.001, 0.75),
        SampleKind::Pad => (0.25, 0.3, 0.85, 0.9, 0.4, 0.005, 0.5),
        SampleKind::Harp => (0.001, 1.6, 0.0, 0.9, 0.55, 0.0, 0.9),
    };
    SynthParams {
        sample_kind: kind,
        attack,
        decay,
        sustain,
        release,
        brightness,
        detune,
        filter_cutoff,
        drive: 0.0,
        preset: None,
        library: None,
    }
}

pub fn default_profiles() -> Vec<InstrumentProfile> {
    let mut profiles: Vec<InstrumentProfile> = SampleKind::all()
        .iter()
        .map(|&k| InstrumentProfile::builtin(k))
        .collect();
    for &p in GenrePreset::all() {
        profiles.push(InstrumentProfile {
            name: p.label().to_string(),
            params: preset_nominal_params(p),
            sample: None,
        });
    }
    profiles
}

/// The "neutral" macro settings of a genre preset, expressed in the same terms the
/// timbre designer edits (attack/decay/sustain/release/brightness/cutoff/detune/drive).
/// A custom instrument built on a preset stores absolute values; the synth applies them
/// relative to these nominal values, so the nominal params reproduce the preset exactly.
pub fn preset_nominal_params(preset: GenrePreset) -> SynthParams {
    let (attack, decay, sustain, release, detune, drive) = match preset {
        GenrePreset::Bass808 => (0.002, 2.2, 0.0, 0.35, 0.0, 0.35),
        GenrePreset::TrapBell => (0.001, 1.4, 0.0, 0.9, 0.0, 0.0),
        GenrePreset::DarkPluck => (0.002, 0.45, 0.0, 0.3, 0.012, 0.1),
        GenrePreset::DustyRhodes => (0.002, 2.0, 0.0, 0.45, 0.0, 0.12),
        GenrePreset::BoomBapBass => (0.004, 0.9, 0.35, 0.15, 0.0, 0.25),
        GenrePreset::ReeseBass => (0.01, 0.4, 0.9, 0.2, 0.014, 0.3),
        GenrePreset::SubBass => (0.006, 0.2, 1.0, 0.1, 0.0, 0.05),
        GenrePreset::LiquidPad => (0.7, 1.2, 0.8, 1.6, 0.012, 0.0),
        GenrePreset::GarageOrgan => (0.002, 0.28, 0.22, 0.12, 0.003, 0.1),
        GenrePreset::TwoStepStab => (0.002, 0.35, 0.08, 0.18, 0.01, 0.05),
        GenrePreset::GarageBass => (0.003, 0.3, 0.75, 0.1, 0.004, 0.35),
        GenrePreset::ChamberStrings => (0.28, 0.6, 0.85, 0.7, 0.009, 0.0),
        GenrePreset::Pizzicato => (0.001, 0.38, 0.0, 0.18, 0.003, 0.0),
        GenrePreset::DrillBass808 => (0.002, 2.6, 0.0, 0.4, 0.0, 0.75),
        GenrePreset::ChoirPad => (0.45, 1.0, 0.85, 1.4, 0.008, 0.0),
        GenrePreset::TrapLead => (0.004, 0.5, 0.6, 0.25, 0.006, 0.15),
        GenrePreset::LofiKeys => (0.004, 1.6, 0.15, 0.5, 0.004, 0.18),
        GenrePreset::JazzVibes => (0.001, 2.2, 0.0, 1.0, 0.0, 0.0),
        GenrePreset::GFunkLead => (0.03, 0.3, 0.9, 0.25, 0.0, 0.0),
        GenrePreset::BrassStab => (0.012, 0.4, 0.5, 0.15, 0.008, 0.2),
        GenrePreset::NeuroBass => (0.004, 0.4, 0.85, 0.12, 0.02, 0.6),
        GenrePreset::FmGrowl => (0.003, 0.35, 0.8, 0.1, 0.0, 0.5),
        GenrePreset::HooverLead => (0.02, 0.5, 0.8, 0.35, 0.025, 0.25),
        GenrePreset::RaveStab => (0.001, 0.25, 0.0, 0.15, 0.01, 0.2),
        GenrePreset::SupersawLead => (0.006, 0.6, 0.8, 0.35, 0.022, 0.05),
        GenrePreset::AcidBass => (0.002, 0.3, 0.4, 0.08, 0.0, 0.4),
        GenrePreset::HouseStab => (0.002, 0.3, 0.05, 0.2, 0.006, 0.05),
        GenrePreset::AnalogPad => (0.6, 1.5, 0.8, 1.8, 0.014, 0.0),
        GenrePreset::ArpPluck => (0.001, 0.28, 0.0, 0.2, 0.008, 0.05),
        GenrePreset::WobbleBass => (0.005, 0.3, 0.9, 0.12, 0.012, 0.45),
        GenrePreset::DeepHouseBass => (0.003, 0.4, 0.5, 0.1, 0.0, 0.15),
    };
    SynthParams {
        sample_kind: SampleKind::Piano,
        attack,
        decay,
        sustain,
        release,
        brightness: 0.5,
        detune,
        filter_cutoff: 0.7,
        drive,
        preset: Some(preset),
        library: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip() {
        for &p in GenrePreset::all() {
            assert_eq!(InstrumentId::from_label(p.label()), InstrumentId::Preset(p));
        }
        for &k in DrumKit::all() {
            assert_eq!(InstrumentId::from_label(k.label()), InstrumentId::Kit(k));
        }
        for &s in SampleKind::all() {
            assert_eq!(
                InstrumentId::from_label(s.label()),
                InstrumentId::from_sample_kind(s)
            );
        }
        assert_eq!(InstrumentId::from_label("Drums"), InstrumentId::Drums);
        assert_eq!(
            InstrumentId::from_label("My Thing"),
            InstrumentId::Custom("My Thing".into())
        );
    }

    #[test]
    fn old_synth_params_still_deserialize() {
        let json = r#"{"sample_kind":"Piano","attack":0.1,"decay":0.1,"sustain":0.5,
            "release":0.2,"brightness":0.5,"detune":0.0,"filter_cutoff":1.0}"#;
        let p: SynthParams = serde_json::from_str(json).unwrap();
        assert_eq!(p.drive, 0.0);
        assert!(p.preset.is_none());
    }

    #[test]
    fn base64_round_trips() {
        for len in 0..10 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(pcm16_base64::decode(&pcm16_base64::encode(&bytes)).unwrap(), bytes);
        }
        assert_eq!(pcm16_base64::encode(b"Man"), "TWFu");
        assert_eq!(pcm16_base64::encode(b"Ma"), "TWE=");
    }

    #[test]
    fn note_sample_survives_save_and_load() {
        let custom = CustomInstrument {
            name: "Test".into(),
            description: String::new(),
            base_kind: SampleKind::Piano,
            params: SynthParams::default(),
            sample: Some(NoteSample {
                root_pitch: 57,
                sample_rate: 44100,
                data: vec![0.0, 0.5, -0.5, 1.0, -1.0, 0.25],
                edited: true,
            }),
        };
        let json = serde_json::to_string(&custom).unwrap();
        let back: CustomInstrument = serde_json::from_str(&json).unwrap();
        let s = back.sample.unwrap();
        assert_eq!(s.root_pitch, 57);
        assert!(s.edited);
        for (a, b) in s.data.iter().zip([0.0, 0.5, -0.5, 1.0, -1.0, 0.25]) {
            assert!((a - b).abs() < 1e-4);
        }
        // Instruments saved before samples existed still load.
        let old = r#"{"name":"Old","description":"","base_kind":"Piano","params":{"sample_kind":"Piano",
            "attack":0.1,"decay":0.1,"sustain":0.5,"release":0.2,"brightness":0.5,"detune":0.0,"filter_cutoff":1.0}}"#;
        assert!(serde_json::from_str::<CustomInstrument>(old).unwrap().sample.is_none());
    }
}
