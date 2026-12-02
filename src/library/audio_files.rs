//! Sound files used by audio clips: imported files, microphone takes and Freesound
//! sounds. Unlike instrument samples these play as they are (no repitching), so loops,
//! vocals, effects and other unpitched sounds can go straight onto the timeline.
//!
//! Every clip's sound is copied into `~/rust-audio-composer/audio/` as a mono WAV, so
//! a project keeps working if the original file is moved or deleted. Decoded audio is
//! cached in memory per file and sample rate; the first request loads it on a
//! background thread so the UI never stalls on a long file.

use crate::audio::samples::{home_dir, resample, save_wav_f32};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

/// Longest sound accepted (decoding is all in memory).
pub const MAX_AUDIO_SECS: f32 = 20.0 * 60.0;

/// File extensions that can be imported as audio clips.
pub const AUDIO_EXTENSIONS: &[&str] = &["wav", "flac", "ogg", "mp3", "aif", "aiff"];

pub fn audio_dir() -> PathBuf {
    home_dir().join("rust-audio-composer").join("audio")
}

pub fn is_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// A file in the audio folder named after `name_hint`, not yet used.
fn fresh_path(name_hint: &str) -> PathBuf {
    let dir = audio_dir();
    let stem = super::slug(name_hint);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut path = dir.join(format!("{stem}-{stamp}.wav"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem}-{stamp}-{n}.wav"));
        n += 1;
    }
    path
}

/// A sound stored for use in clips, already loaded for playback.
pub struct StoredAudio {
    pub path: PathBuf,
    pub duration_secs: f64,
}

/// Save mono `data` (at `rate`) into the audio folder and put it in the playback cache
/// at `engine_rate`.
pub fn store(name_hint: &str, data: &[f32], rate: f32, engine_rate: f32) -> Result<StoredAudio, String> {
    if data.is_empty() || rate <= 0.0 {
        return Err("The sound is empty".to_string());
    }
    fs::create_dir_all(audio_dir()).map_err(|e| e.to_string())?;
    let path = fresh_path(name_hint);
    save_wav_f32(&path, data, rate.round() as u32)?;
    let at_engine = if (rate - engine_rate).abs() < 0.5 { data.to_vec() } else { resample(data, rate, engine_rate) };
    insert(&path.to_string_lossy(), engine_rate, at_engine);
    Ok(StoredAudio { path, duration_secs: data.len() as f64 / rate as f64 })
}

/// Decode any supported audio file and store a copy for clips.
pub fn import_file(path: &Path, engine_rate: f32) -> Result<StoredAudio, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    let (data, rate) = super::decode_to_mono_max(bytes, ext.as_deref(), MAX_AUDIO_SECS)?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
    store(name, &data, rate, engine_rate)
}

/// Decode downloaded bytes (e.g. a Freesound preview) and store them for clips.
pub fn import_bytes(bytes: Vec<u8>, ext: Option<&str>, name: &str, engine_rate: f32) -> Result<StoredAudio, String> {
    let (data, rate) = super::decode_to_mono_max(bytes, ext, MAX_AUDIO_SECS)?;
    store(name, &data, rate, engine_rate)
}

/// Sounds already in the audio folder, newest first.
pub fn list_stored() -> Vec<PathBuf> {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(audio_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| is_audio_path(p))
                .map(|p| {
                    let t = fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                    (t, p)
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

// ---- Playback cache ---------------------------------------------------------------------

/// Decoded audio at the engine's sample rate, plus a coarse peak envelope for drawing
/// the waveform.
pub struct LoadedAudio {
    pub data: Arc<Vec<f32>>,
    /// Peak level of each block of `PEAK_BLOCK_SECS`.
    pub peaks: Vec<f32>,
}

/// Time covered by one waveform peak.
pub const PEAK_BLOCK_SECS: f64 = 0.01;

impl LoadedAudio {
    fn new(data: Vec<f32>, rate: f32) -> Self {
        let block = ((rate as f64 * PEAK_BLOCK_SECS) as usize).max(1);
        let peaks = data
            .chunks(block)
            .map(|c| c.iter().fold(0.0_f32, |m, v| m.max(v.abs())))
            .collect();
        Self { data: Arc::new(data), peaks }
    }

    /// Highest peak between two times (seconds into the file), for one pixel column.
    pub fn peak_between(&self, from_secs: f64, to_secs: f64) -> f32 {
        let a = (from_secs / PEAK_BLOCK_SECS).floor().max(0.0) as usize;
        let b = ((to_secs / PEAK_BLOCK_SECS).ceil() as usize).max(a + 1).min(self.peaks.len());
        self.peaks.get(a..b).map(|s| s.iter().fold(0.0_f32, |m, v| m.max(*v))).unwrap_or(0.0)
    }
}

#[derive(Clone)]
enum Entry {
    Loading,
    Ready(Arc<LoadedAudio>),
    Failed(String),
}

type Key = (String, u32);

fn cache() -> &'static RwLock<HashMap<Key, Entry>> {
    static CACHE: OnceLock<RwLock<HashMap<Key, Entry>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn key(file: &str, rate: f32) -> Key {
    (file.to_string(), rate.round() as u32)
}

/// Put already-decoded audio (at `rate`) into the cache.
pub fn insert(file: &str, rate: f32, data: Vec<f32>) {
    let loaded = Arc::new(LoadedAudio::new(data, rate));
    if let Ok(mut c) = cache().write() {
        c.insert(key(file, rate), Entry::Ready(loaded));
    }
}

fn decode_for(file: &str, rate: f32) -> Result<Vec<f32>, String> {
    // Not `decode_file`: that stops at 30 s, and clips need the whole file.
    let bytes = fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let ext = Path::new(file).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    let (data, file_rate) = super::decode_to_mono_max(bytes, ext.as_deref(), MAX_AUDIO_SECS)?;
    Ok(if (file_rate - rate).abs() < 0.5 { data } else { resample(&data, file_rate, rate) })
}

/// The audio for `file` at `rate`, if loaded. The first call starts loading it in the
/// background and returns `None`; ask again on a later frame.
pub fn get(file: &str, rate: f32) -> Option<Arc<LoadedAudio>> {
    let k = key(file, rate);
    if let Ok(c) = cache().read() {
        match c.get(&k) {
            Some(Entry::Ready(a)) => return Some(a.clone()),
            Some(Entry::Loading) | Some(Entry::Failed(_)) => return None,
            None => {}
        }
    }
    if let Ok(mut c) = cache().write() {
        if c.contains_key(&k) {
            return None;
        }
        c.insert(k.clone(), Entry::Loading);
    }
    let file = file.to_string();
    std::thread::Builder::new()
        .name("audio-clip-load".into())
        .spawn(move || {
            let entry = match decode_for(&file, rate) {
                Ok(data) => Entry::Ready(Arc::new(LoadedAudio::new(data, rate))),
                Err(e) => Entry::Failed(e),
            };
            if let Ok(mut c) = cache().write() {
                c.insert(k, entry);
            }
        })
        .ok();
    None
}

/// Why `file` couldn't be loaded, if it failed.
pub fn load_error(file: &str, rate: f32) -> Option<String> {
    match cache().read().ok()?.get(&key(file, rate)) {
        Some(Entry::Failed(e)) => Some(e.clone()),
        _ => None,
    }
}

/// Load right now (offline export can't wait for the background loader).
pub fn load_blocking(file: &str, rate: f32) -> Option<Arc<LoadedAudio>> {
    if let Some(Entry::Ready(a)) = cache().read().ok()?.get(&key(file, rate)) {
        return Some(a.clone());
    }
    let data = decode_for(file, rate).ok()?;
    insert(file, rate, data);
    match cache().read().ok()?.get(&key(file, rate)) {
        Some(Entry::Ready(a)) => Some(a.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_cover_the_file() {
        let rate = 1000.0;
        let mut data = vec![0.0_f32; 1000];
        data[505] = 0.8;
        let a = LoadedAudio::new(data, rate);
        assert_eq!(a.peaks.len(), 100);
        assert!((a.peak_between(0.5, 0.51) - 0.8).abs() < 1e-6);
        assert_eq!(a.peak_between(0.0, 0.4), 0.0);
        assert_eq!(a.peak_between(5.0, 6.0), 0.0); // past the end
    }

    #[test]
    fn cache_insert_and_get() {
        let f = "test://cache-insert.wav";
        insert(f, 1000.0, vec![0.1; 50]);
        assert_eq!(get(f, 1000.0).unwrap().data.len(), 50);
    }

    #[test]
    fn audio_extensions() {
        assert!(is_audio_path(Path::new("x/Loop.WAV")));
        assert!(is_audio_path(Path::new("a.mp3")));
        assert!(!is_audio_path(Path::new("song.mid")));
    }
}
