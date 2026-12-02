//! Microphone (or any audio input) recording for voice / audio tracks.
//!
//! The input stream is opened when recording is armed (before the count-in), so the
//! device has settled by the time the take starts; samples are only kept between
//! [`MicInput::start`] and [`MicInput::stop`]. Input is mixed down to mono at the
//! device's own sample rate, and the take is saved at that rate.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub struct MicInput {
    _stream: Stream,
    pub device_name: String,
    pub sample_rate: f32,
    buffer: Arc<Mutex<Vec<f32>>>,
    capturing: Arc<AtomicBool>,
    /// Recent input peak (f32 bits), for a level meter.
    peak: Arc<AtomicU32>,
}

/// Longest take kept (memory guard): 30 minutes.
const MAX_TAKE_SECS: f32 = 30.0 * 60.0;

impl MicInput {
    /// Open the default input device.
    pub fn open() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or("No microphone or audio input found. Plug one in (and allow microphone access in your system's privacy settings).")?;
        let device_name = device.name().unwrap_or_else(|_| "input".to_string());
        let config = device
            .default_input_config()
            .map_err(|e| format!("Can't use the microphone ({e})"))?;
        let sample_rate = config.sample_rate().0 as f32;
        let channels = config.channels().max(1) as usize;
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let capturing = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(AtomicU32::new(0));
        let max_len = (MAX_TAKE_SECS * sample_rate) as usize;

        let sink = {
            let buffer = buffer.clone();
            let capturing = capturing.clone();
            let peak = peak.clone();
            move |frames: &mut dyn Iterator<Item = f32>| {
                let on = capturing.load(Ordering::Relaxed);
                let mut buf = if on { buffer.lock().ok() } else { None };
                let mut p = 0.0_f32;
                let mut acc = 0.0_f32;
                let mut n = 0;
                for s in frames {
                    acc += s;
                    n += 1;
                    if n == channels {
                        let m = acc / channels as f32;
                        p = p.max(m.abs());
                        if let Some(b) = buf.as_mut() {
                            if b.len() < max_len {
                                b.push(m);
                            }
                        }
                        acc = 0.0;
                        n = 0;
                    }
                }
                let old = f32::from_bits(peak.load(Ordering::Relaxed));
                peak.store((old * 0.8).max(p).to_bits(), Ordering::Relaxed);
            }
        };
        let err = |e| eprintln!("Microphone stream error: {e}");
        let cfg = config.config();
        let stream = match config.sample_format() {
            SampleFormat::F32 => {
                let mut sink = sink;
                device.build_input_stream(&cfg, move |d: &[f32], _: &_| sink(&mut d.iter().copied()), err, None)
            }
            SampleFormat::I16 => {
                let mut sink = sink;
                device.build_input_stream(
                    &cfg,
                    move |d: &[i16], _: &_| sink(&mut d.iter().map(|&v| v as f32 / 32_768.0)),
                    err,
                    None,
                )
            }
            SampleFormat::U16 => {
                let mut sink = sink;
                device.build_input_stream(
                    &cfg,
                    move |d: &[u16], _: &_| sink(&mut d.iter().map(|&v| (v as f32 - 32_768.0) / 32_768.0)),
                    err,
                    None,
                )
            }
            SampleFormat::I32 => {
                let mut sink = sink;
                device.build_input_stream(
                    &cfg,
                    move |d: &[i32], _: &_| sink(&mut d.iter().map(|&v| v as f32 / 2_147_483_648.0)),
                    err,
                    None,
                )
            }
            other => return Err(format!("Unsupported microphone sample format ({other:?})")),
        }
        .map_err(|e| format!("Can't open the microphone ({e})"))?;
        stream.play().map_err(|e| format!("Can't start the microphone ({e})"))?;
        Ok(Self { _stream: stream, device_name, sample_rate, buffer, capturing, peak })
    }

    /// Start keeping samples (the take begins now).
    pub fn start(&self) {
        if let Ok(mut b) = self.buffer.lock() {
            b.clear();
        }
        self.capturing.store(true, Ordering::Relaxed);
    }

    /// Stop and hand back the take (mono, at [`Self::sample_rate`]).
    pub fn stop(&self) -> Vec<f32> {
        self.capturing.store(false, Ordering::Relaxed);
        self.buffer.lock().map(|mut b| std::mem::take(&mut *b)).unwrap_or_default()
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    /// Seconds recorded so far in this take.
    pub fn recorded_secs(&self) -> f32 {
        self.buffer.lock().map(|b| b.len() as f32 / self.sample_rate).unwrap_or(0.0)
    }

    /// Input level (0..1) for a meter.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.peak.load(Ordering::Relaxed))
    }
}
