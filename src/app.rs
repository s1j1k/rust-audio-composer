use crate::audio::engine::VelocityCurve;
use crate::audio::export::export_project_wav;
use crate::audio::AudioEngine;
use crate::remote::protocol::InstrumentChoice;
use crate::remote::{RemoteEvent, RemoteServer};
use crate::model::drum::{beat_to_step, step_to_beat, DrumKind, SEQUENCER_STEPS};
use crate::model::instrument::{
    CustomInstrument, DrumKit, Genre, GenrePreset, InstrumentId, InstrumentProfile, SampleKind,
};
use crate::model::{Note, NoteClip, Project, SavedDrumPattern, SavedProject};
use crate::music::{resolve_chord, Key};

use crate::ui::theme::UiFontFamily;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::Stream;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// File actions that may need a "save changes?" prompt first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    New,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteDragMode {
    Move,
    Resize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipDragMode {
    Move,
    TrimStart,
    TrimEnd,
    ExtendLoop,
}

#[derive(Clone, Copy, Debug)]
pub struct NoteDragState {
    pub clip_index: usize,
    pub note_index: usize,
    pub mode: NoteDragMode,
    pub grab_beat: f64,
    pub grab_pitch: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct ClipDragState {
    pub track_index: usize,
    pub clip_index: usize,
    pub mode: ClipDragMode,
    pub grab_beat: f64,
    pub orig_start: f64,
    pub orig_trim_start: f64,
    pub orig_trim_end: f64,
    pub orig_loop_end: f64,
}

/// Copied clips. Serialized to the system clipboard as JSON so Ctrl+V works (egui only
/// reports a paste when the OS clipboard has text) and clips can move between windows.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipClipboard {
    /// Marks the JSON as ours, so pasting ordinary text does nothing.
    pub format: String,
    /// Copied from a drum track (drum hits only paste onto drum tracks, and vice versa).
    pub drum: bool,
    pub clips: Vec<NoteClip>,
}

const CLIP_CLIPBOARD_FORMAT: &str = "rust-audio-composer/clips@1";

/// Where imported / downloaded sounds go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioTarget {
    /// Onto this track (a drum track gets a new audio track instead).
    Track(usize),
    /// Onto a new audio track (one per sound).
    NewTrack,
}

/// Sounds decoded and stored on a background thread, waiting to become clips.
pub struct AudioImportJob {
    pub target: AudioTarget,
    pub at_beat: f64,
    pub results: Vec<Result<ImportedSound, String>>,
}

pub struct ImportedSound {
    pub name: String,
    pub stored: crate::library::audio_files::StoredAudio,
    pub credit: Option<crate::library::SampleCredit>,
}

#[derive(Clone, Copy, Debug)]
pub struct HeldNoteState {
    pub press_start: Instant,
    pub peak_velocity: f32,
    /// `(track_idx, clip_idx, note start within clip)` when recorded live.
    pub recording_anchor: Option<(usize, usize, f64)>,
}

pub struct DAWApp {
    pub project: Project,
    pub audio: AudioEngine,
    pub audio_stream: Option<Stream>,
    /// Name of the output device the stream is playing on ("" when none).
    audio_device_name: Arc<Mutex<String>>,
    /// Set when the device changes or the stream fails; the UI thread then reconnects.
    audio_restart: Arc<std::sync::atomic::AtomicBool>,
    pub audio_engine: Arc<Mutex<AudioEngine>>,

    pub playing: bool,
    pub recording: bool,
    pub current_track: usize,

    /// Virtual piano popped out into its own window.
    pub show_piano: bool,
    /// The bottom panel shows the virtual piano (instead of the piano roll / drum views).
    pub bottom_keyboard: bool,
    /// Notes started by the computer keyboard (so key-up only releases those, never a note
    /// held with the mouse on the same pitch).
    pub keyboard_held_notes: HashSet<u8>,
    pub show_composition: bool,
    pub show_instrument_designer: bool,
    /// True while the beat sequencer is on screen (docked or popped out). Kept in sync
    /// each frame by `sync_sequencer_visibility`.
    pub show_drum_sequencer: bool,
    /// On drum tracks the bottom panel shows the step sequencer (true) or the drum roll.
    pub drum_view_sequencer: bool,
    /// The sequencer is in its own floating window instead of the bottom panel.
    pub sequencer_popped_out: bool,
    /// DJ mode: the mixer replaces the piano roll in the bottom panel.
    pub show_dj_panel: bool,
    pub dj: crate::dj::DjState,
    pub show_options: bool,
    pub show_user_guide: bool,
    /// The bottom panel (piano roll / sequencer / keyboard / DJ) is folded down to a
    /// slim bar so the timeline gets the whole window.
    pub bottom_collapsed: bool,
    /// Page the step-through user guide is on.
    pub guide_page: usize,
    guide_marked_seen: bool,

    pub ui_font: UiFontFamily,
    pub ui_hints_expanded: bool,

    pub held_notes: HashSet<u8>,
    pub held_note_details: HashMap<u8, HeldNoteState>,
    /// Pitches sounding from playback as `(track, pitch)` (each track plays on its own
    /// bus), with the beat each should stop at. The end comes from the note *instance*
    /// that started it: checking each note's own end against "is this pitch sounding"
    /// cut off the next note of the same pitch, and every loop repeat, the moment it
    /// started.
    pub playback_notes_active: HashMap<(usize, u8), f64>,
    pub playback_events_done: HashSet<PlaybackEventKey>,
    /// Undo/redo snapshots. Created on the first frame (after start-up migration) and
    /// reset when a project is loaded, so neither shows up as an undoable edit.
    pub history: Option<crate::history::History>,
    /// Preview notes (clicked into the piano roll, chord buttons) and when to silence them.
    /// Previews used to be started and never stopped, so sustained sounds rang until Stop.
    pub preview_releases: Vec<(u8, Instant)>,
    /// Length of notes written with a click in the piano roll; follows the last resize.
    pub write_note_length: f64,
    /// Dragged clip edges stick to the playhead when close (hold Alt to drag freely).
    pub snap_clips_to_playhead: bool,
    /// The playhead lands on beat-grid lines when dragged or clicked (Alt = free).
    pub snap_playhead: bool,
    /// Quantize grid in beats (0.25 = 1/16 notes in 4/4) and strength (1 = all the way).
    pub quantize_grid: f64,
    pub quantize_strength: f32,
    /// Also quantize note ends (lengths), not just starts.
    pub quantize_ends: bool,
    /// Target length for "Stretch to N bars" on clips.
    pub stretch_bars: f64,
    /// Transport loop: playback jumps from the end back to the start while enabled.
    pub loop_region: Option<(f64, f64)>,
    pub loop_enabled: bool,
    /// Which recorded DJ move the timeline's DJ row shows and edits.
    pub dj_row_target: crate::dj::DjTarget,
    /// Instrument Library window (sample instruments from Freesound / folders).
    pub show_library: bool,
    pub library_ui: crate::ui::library_panel::LibraryUi,
    /// A clip edge is currently stuck to the playhead (drawn as a highlight).
    pub clip_snapped: bool,
    pub last_frame: Instant,
    pub playback_start: Instant,

    pub detected_key: Option<Key>,
    /// Key chosen by hand in the Composition Assistant (None = use the detected key).
    pub composition_key: Option<Key>,
    /// Genre whose tips are shown in the Composition Assistant.
    pub composition_genre: Option<crate::model::instrument::Genre>,
    pub composition_hint: Option<String>,

    pub instrument_name_input: String,
    pub instrument_description_input: String,
    pub instrument_gen_result: Option<String>,
    pub pending_custom_instrument: Option<CustomInstrument>,
    pub custom_instruments: Vec<CustomInstrument>,

    pub selected_instrument: String,
    pub ai_base_kind: SampleKind,
    pub status_message: Option<String>,
    pub status_error: Option<String>,
    pub project_file_path: Option<String>,
    /// The project as last saved / opened, to tell whether there are unsaved changes.
    pub saved_snapshot: Project,
    pub pending_file_action: Option<FileAction>,
    window_title: String,

    pub selected_note: Option<(usize, usize)>,
    pub selected_clip: Option<usize>,
    /// Extra clips (by id, on the current track) added with Ctrl/Shift+click, for merge,
    /// copy and duplicate. `selected_clip` is always part of the selection too.
    pub selected_clip_ids: HashSet<u64>,
    /// Last copied clips, also put on the system clipboard as JSON (see `ClipClipboard`).
    pub clip_clipboard: Option<ClipClipboard>,
    pub note_drag: Option<NoteDragState>,
    pub clip_drag: Option<ClipDragState>,
    pub next_clip_id: u64,
    pub recording_clip: Option<(usize, usize)>,
    /// Track waiting for the user to confirm deletion (it has clips, and there's no undo).
    pub pending_track_delete: Option<usize>,
    /// When the current take started (for the REC timer) and whether it is overdubbing
    /// into a bubble that already existed.
    pub recording_since: Option<Instant>,
    pub recording_overdub: bool,
    /// Recording started the transport, so stopping the take also stops playback.
    pub recording_started_transport: bool,
    /// Count-in before a take: the beat where recording will begin. The playhead pre-rolls
    /// one bar up to it with metronome clicks.
    pub count_in_target: Option<f64>,
    count_in_last_click: i64,
    /// The count-in runs on its own clock: the playhead can't go below beat 0 (and the
    /// transport's beat field clamps it), so when recording near the start the playhead
    /// waits at 0 until the virtual pre-roll position reaches it.
    count_in_started: Instant,
    /// Click on every beat while the transport plays (accent on the bar's first beat).
    pub metronome: bool,
    /// Last beat the metronome clicked on, so each beat clicks once.
    metronome_last_beat: Option<i64>,
    pub section_range: Option<(f64, f64)>,
    pub section_select_drag: Option<f64>,
    pub section_drag: Option<(f64, f64)>,
    pub section_note_indices: Option<Vec<usize>>,
    pub section_drag_origins: HashMap<usize, f64>,
    pub section_clip_index: Option<usize>,
    pub piano_roll_grid_rect: Option<egui::Rect>,
    pub timeline_grid_origin_x: Option<f32>,
    /// Highest pitch shown in the melodic piano roll; the roll shows
    /// `visible_pitch_count()` rows downward from here.
    pub piano_roll_top: u8,
    /// Leftover scroll (pixels) that hasn't added up to a whole semitone yet.
    pub piano_roll_scroll_accum: f32,
    pub piano_keyboard_octaves: u8,
    pub piano_keyboard_base: u8,
    pub keyboard_mapping_minimized: bool,
    pub keyboard_mapping_seen: bool,

    pub saved_drum_patterns: Vec<SavedDrumPattern>,
    pub drum_pattern_name_input: String,
    pub selected_pattern_index: usize,

    pub timeline_zoom: f32,
    pub next_section_id: u64,
    pub new_section_label: String,
    pub new_section_bars: u32,
    pub selected_song_section: Option<usize>,

    /// In-memory beat sequencer pattern (not written to clips unless recording).
    pub sequencer_draft: Vec<(DrumKind, u8, f32)>,
    pub sequencer_draft_bar_start: f64,
    pub sequencer_draft_track: Option<usize>,
    /// Unsaved step-sequencer drafts of drum tracks you switched away from, by track
    /// index (bar start, steps). Restored when you come back; never written to the file.
    sequencer_stash: HashMap<usize, (f64, Vec<(DrumKind, u8, f32)>)>,
    pub sequencer_running: bool,
    pub sequencer_loop_beat: f64,
    pub sequencer_preview_step: u8,
    pub sequencer_last_frame: Instant,

    /// Live touch -> velocity mapping for the on-screen piano and remote devices.
    pub velocity_curve: VelocityCurve,
    pub show_remote: bool,
    pub remote: Option<RemoteServer>,
    pub remote_error: Option<String>,
    /// Notes currently held on remote devices (kept apart from `held_notes`, which the
    /// on-screen piano releases whenever the mouse isn't on a key).
    pub remote_held: HashMap<u8, HeldNoteState>,
    pub remote_chain: bool,
    pub remote_chain_start: u8,
    pub designer: crate::ui::instrument_designer::DesignerState,

    // ---- Audio clips / voice recording ----
    /// Microphone, open while a voice take is armed or recording.
    pub mic: Option<crate::audio::input::MicInput>,
    /// Voice take in progress: `(track, start beat)`.
    pub audio_take: Option<(usize, f64)>,
    /// Audio clip passes already started this play-through: `(track, clip id, pass)`.
    audio_passes_started: HashSet<(usize, u64, u64)>,
    /// Tempo the audio clips' lengths currently match (they are rescaled when it changes).
    audio_bpm: f32,
    pub audio_import_tx: std::sync::mpsc::Sender<AudioImportJob>,
    audio_import_rx: std::sync::mpsc::Receiver<AudioImportJob>,
    pub audio_imports_pending: usize,
    /// Track rows on the timeline (screen rects) from the last frame, for dropping files.
    pub timeline_drop_rows: Vec<(usize, egui::Rect)>,
    pub show_sound_browser: bool,
    pub sound_browser: crate::ui::sound_browser::SoundBrowserUi,
}

impl Default for DAWApp {
    fn default() -> Self {
        Self::build(true)
    }
}

impl DAWApp {
    /// `open_audio = false` builds the app without touching the sound card (tests).
    pub(crate) fn build(open_audio: bool) -> Self {
        // Build the engine at the device's real sample rate from the start, so samples are
        // decoded once at the right rate (and pitch).
        // Tests (`open_audio = false`) never touch the sound card: CI machines have none,
        // and probing one there crashed the Windows test run.
        let sample_rate = if open_audio { probe_output_sample_rate() } else { None }.unwrap_or(44_100.0);
        let (audio_import_tx, audio_import_rx) = std::sync::mpsc::channel();
        let mut app = Self {
            project: Project::default(),
            audio: AudioEngine::new(sample_rate),
            audio_stream: None,
            audio_device_name: Arc::new(Mutex::new(String::new())),
            audio_restart: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            audio_engine: Arc::new(Mutex::new(AudioEngine::new(sample_rate))),

            playing: false,
            recording: false,
            current_track: 0,

            show_piano: false,
            bottom_keyboard: false,
            keyboard_held_notes: HashSet::new(),
            show_composition: true,
            show_instrument_designer: false,
            show_drum_sequencer: false,
            drum_view_sequencer: true,
            sequencer_popped_out: false,
            show_dj_panel: false,
            dj: Default::default(),
            show_options: false,
            // First launch: open the guide once, then remember it was shown.
            show_user_guide: !crate::library::guide_seen(),
            bottom_collapsed: false,
            guide_page: 0,
            guide_marked_seen: false,

            ui_font: UiFontFamily::default(),
            ui_hints_expanded: false,

            held_notes: HashSet::new(),
            held_note_details: HashMap::new(),
            playback_notes_active: HashMap::new(),
            playback_events_done: HashSet::new(),
            history: None,
            preview_releases: Vec::new(),
            write_note_length: 1.0,
            snap_clips_to_playhead: true,
            snap_playhead: true,
            quantize_grid: 0.25,
            quantize_strength: 1.0,
            quantize_ends: false,
            stretch_bars: 4.0,
            loop_region: None,
            loop_enabled: false,
            dj_row_target: crate::dj::DjTarget::Crossfader,
            show_library: false,
            library_ui: Default::default(),
            clip_snapped: false,
            last_frame: Instant::now(),
            playback_start: Instant::now(),

            detected_key: None,
            composition_key: None,
            composition_genre: None,
            composition_hint: None,

            instrument_name_input: String::new(),
            instrument_description_input: String::from(
                "warm mellow piano with gentle attack",
            ),
            instrument_gen_result: None,
            pending_custom_instrument: None,
            custom_instruments: Vec::new(),

            selected_instrument: "Piano".to_string(),
            ai_base_kind: SampleKind::Piano,
            status_message: None,
            status_error: None,
            project_file_path: None,
            saved_snapshot: Project::default(),
            pending_file_action: None,
            window_title: String::new(),

            selected_note: None,
            selected_clip: None,
            selected_clip_ids: HashSet::new(),
            clip_clipboard: None,
            note_drag: None,
            clip_drag: None,
            next_clip_id: 1,
            pending_track_delete: None,
            recording_clip: None,
            recording_since: None,
            recording_overdub: false,
            recording_started_transport: false,
            count_in_target: None,
            count_in_last_click: -1,
            count_in_started: Instant::now(),
            metronome: false,
            metronome_last_beat: None,
            section_range: None,
            section_select_drag: None,
            section_drag: None,
            section_note_indices: None,
            section_drag_origins: HashMap::new(),
            section_clip_index: None,
            piano_roll_grid_rect: None,
            timeline_grid_origin_x: None,
            piano_roll_top: 72, // C5: the view starts around middle C
            piano_roll_scroll_accum: 0.0,
            piano_keyboard_octaves: 2,
            piano_keyboard_base: 48,
            // Keys show their computer-key letters, so the big map starts hidden.
            keyboard_mapping_minimized: true,
            keyboard_mapping_seen: false,

            saved_drum_patterns: Vec::new(),
            drum_pattern_name_input: String::from("Pattern 1"),
            selected_pattern_index: 0,

            timeline_zoom: 1.0,
            next_section_id: 1,
            new_section_label: String::from("A"),
            new_section_bars: 8,
            selected_song_section: None,

            sequencer_draft: Vec::new(),
            sequencer_draft_bar_start: 0.0,
            sequencer_draft_track: None,
            sequencer_stash: HashMap::new(),
            sequencer_running: false,
            sequencer_loop_beat: 0.0,
            sequencer_preview_step: u8::MAX,
            sequencer_last_frame: Instant::now(),

            velocity_curve: VelocityCurve::Natural,
            show_remote: false,
            remote: None,
            remote_error: None,
            remote_held: HashMap::new(),
            remote_chain: false,
            remote_chain_start: 36,
            designer: Default::default(),

            mic: None,
            audio_take: None,
            audio_passes_started: HashSet::new(),
            audio_bpm: 120.0,
            audio_import_tx,
            audio_import_rx,
            audio_imports_pending: 0,
            timeline_drop_rows: Vec::new(),
            show_sound_browser: false,
            sound_browser: Default::default(),
        };

        if open_audio {
            match app.setup_audio_stream() {
                Ok(stream) => app.audio_stream = Some(stream),
                Err(e) => app.status_error = Some(format!("No sound output ({e}). Waiting for a device…")),
            }
            app.start_audio_device_watcher();
        }

        app.sync_instrument_to_track();
        app.migrate_tracks();
        app.audio_bpm = app.project.bpm;
        // `cargo run --release -- --remote` opens the phone keyboard server at launch.
        if open_audio && std::env::args().any(|a| a == "--remote") {
            app.show_remote = true;
            app.start_remote();
        }
        // `cargo run -- my-song.rac.json` opens a project; `--dj` starts in DJ mode.
        if open_audio {
            if let Some(path) = std::env::args().skip(1).find(|a| a.ends_with(".json")) {
                match SavedProject::load_from_path(std::path::Path::new(&path)) {
                    Ok(saved) => {
                        app.apply_saved_project(saved);
                        app.project_file_path = Some(path);
                    }
                    Err(e) => app.status_error = Some(e),
                }
            }
            if std::env::args().any(|a| a == "--dj") {
                app.open_dj_mode();
            }
        }
        app
    }
}

impl DAWApp {
    /// Open the current default output device. The engine keeps its sample rate; if the
    /// device runs at another rate (headphones at 48 kHz, speakers at 44.1 kHz), the
    /// output is resampled on the fly, so switching devices never rebuilds the engine
    /// (instruments, the phone remote and DJ state all stay connected).
    fn setup_audio_stream(&mut self) -> Result<Stream, Box<dyn std::error::Error>> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("No sound output device found")?;
        let device_name = device.name().unwrap_or_else(|_| "output".to_string());
        let config = device.default_output_config()?;
        let device_rate = config.sample_rate().0 as f64;
        let channels = config.channels().max(1) as usize;
        let engine_rate = self
            .audio_engine
            .lock()
            .map(|e| e.sample_rate() as f64)
            .unwrap_or(device_rate);
        let engine = self.audio_engine.clone();

        // Engine samples per output frame; 1.0 = no resampling.
        let ratio = engine_rate / device_rate;
        let resample = (ratio - 1.0).abs() > 1e-6;
        let (mut pos, mut prev, mut next) = (1.0_f64, 0.0_f32, 0.0_f32);

        let failed = self.audio_restart.clone();
        let stream = device.build_output_stream(
            &config.config(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                match engine.lock() {
                    Ok(mut eng) => {
                        // One engine sample per *frame*, copied to every channel. Writing a
                        // new sample per channel would run the engine at 2x speed in stereo.
                        for frame in data.chunks_mut(channels) {
                            let s = if resample {
                                // Linear interpolation between engine samples.
                                while pos >= 1.0 {
                                    prev = next;
                                    next = eng.next_sample();
                                    pos -= 1.0;
                                }
                                let s = prev + (next - prev) * pos as f32;
                                pos += ratio;
                                s
                            } else {
                                eng.next_sample()
                            };
                            for out in frame.iter_mut() {
                                *out = s;
                            }
                        }
                    }
                    Err(_) => data.fill(0.0),
                }
            },
            move |err| {
                // E.g. the device was unplugged: reconnect on the next frame.
                eprintln!("Audio stream error: {err}");
                failed.store(true, std::sync::atomic::Ordering::Relaxed);
            },
            None,
        )?;

        stream.play()?;
        if let Ok(mut n) = self.audio_device_name.lock() {
            *n = device_name;
        }
        Ok(stream)
    }

    /// Watch for the default output device changing (headphones plugged in or out, a
    /// Bluetooth speaker connecting) and ask the UI thread to reconnect.
    fn start_audio_device_watcher(&self) {
        let current = self.audio_device_name.clone();
        let restart = self.audio_restart.clone();
        std::thread::Builder::new()
            .name("audio-device-watch".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let now = cpal::default_host().default_output_device().and_then(|d| d.name().ok());
                let known = current.lock().map(|n| n.clone()).unwrap_or_default();
                if now.as_deref().unwrap_or("") != known {
                    restart.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            })
            .ok();
    }

    /// Reconnect sound output to the current default device, if asked to.
    fn check_audio_device(&mut self) {
        if !self.audio_restart.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        // Drop the old stream first (it may belong to a device that's gone).
        self.audio_stream = None;
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.stop_all();
        }
        match self.setup_audio_stream() {
            Ok(stream) => {
                self.audio_stream = Some(stream);
                let name = self.audio_device_name.lock().map(|n| n.clone()).unwrap_or_default();
                self.status_error = None;
                self.status_message = Some(format!("Sound output: {name}"));
            }
            Err(e) => {
                // No device right now; the watcher retries when one appears.
                if let Ok(mut n) = self.audio_device_name.lock() {
                    n.clear();
                }
                self.status_error = Some(format!("No sound output ({e}). Waiting for a device…"));
            }
        }
    }

    pub fn migrate_tracks(&mut self) {
        self.project.migrate_all_tracks(&mut self.next_clip_id);
    }

    /// Lowest pitch visible in the melodic piano roll.
    pub fn piano_roll_low(&self) -> u8 {
        let rows = crate::ui::piano_roll_visible_pitch_count() as i32;
        (self.piano_roll_high() as i32 - rows + 1).max(0) as u8
    }

    /// Highest pitch visible in the melodic piano roll.
    pub fn piano_roll_high(&self) -> u8 {
        self.piano_roll_top.min(127)
    }

    /// Scroll the piano roll view by `semitones` (negative = down toward the bass).
    /// The view can reach the whole MIDI range, 0 (C-1) to 127 (G9).
    pub fn adjust_piano_roll_pitch(&mut self, semitones: i32) {
        if semitones == 0 {
            return;
        }
        let rows = crate::ui::piano_roll_visible_pitch_count() as i32;
        let min_top = (rows - 1).clamp(0, 127);
        self.piano_roll_top = (self.piano_roll_top as i32 + semitones).clamp(min_top, 127) as u8;
    }

    pub fn piano_keyboard_end(&self) -> u8 {
        (self.piano_keyboard_base as u16 + self.piano_keyboard_octaves as u16 * 12 + 11)
            .min(127) as u8
    }

    pub fn beat_width(&self) -> f32 {
        crate::ui::grid::beat_width(self)
    }

    pub fn adjust_timeline_zoom(&mut self, delta: f32) {
        self.timeline_zoom = (self.timeline_zoom + delta).clamp(
            crate::ui::grid::MIN_ZOOM,
            crate::ui::grid::MAX_ZOOM,
        );
    }

    pub fn add_song_section(&mut self) {
        let label = if self.new_section_label.trim().is_empty() {
            let n = self.project.sections.len();
            ((b'A' + (n % 26) as u8) as char).to_string()
        } else {
            self.new_section_label.trim().to_string()
        };
        let start = self.project.section_after_last();
        let id = self.next_section_id;
        self.next_section_id += 1;
        self.project
            .add_section(id, label, start, self.new_section_bars.max(1));
        self.selected_song_section = Some(self.project.sections.len().saturating_sub(1));
        let next_letter = ((b'A' + (self.project.sections.len() % 26) as u8) as char).to_string();
        self.new_section_label = next_letter;
    }

    pub fn remove_selected_song_section(&mut self) {
        if let Some(idx) = self.selected_song_section {
            if let Some(section) = self.project.sections.get(idx) {
                let id = section.id;
                self.project.remove_section(id);
            }
            self.selected_song_section = None;
        }
    }

    pub fn jump_to_song_section(&mut self, index: usize) {
        if let Some(section) = self.project.sections.get(index) {
            self.set_playhead(section.start_beat);
            self.selected_song_section = Some(index);
        }
    }

    fn create_clip(&mut self, track_idx: usize, name: &str, at_beat: f64) -> usize {
        let id = self.next_clip_id;
        self.next_clip_id += 1;
        let clip = NoteClip::new(id, name.to_string(), at_beat);
        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            track.add_clip(clip);
            // `add_clip` keeps clips sorted by start time, so the new clip is not
            // necessarily last: look it up by id.
            track.clips.iter().position(|c| c.id == id).unwrap_or(0)
        } else {
            0
        }
    }

    /// The bubble on `track_idx` whose visible span contains `beat`, if any.
    fn clip_at_beat(&self, track_idx: usize, beat: f64) -> Option<usize> {
        self.project.tracks.get(track_idx)?.clips.iter().position(|c| {
            !c.is_audio() && beat >= c.start_beat - 0.001 && beat < c.start_beat + c.visible_length()
        })
    }

    // ---- Clip selection, copy / paste / duplicate / merge -------------------------

    /// Indices (on the current track) of every selected clip, in timeline order.
    pub fn selected_clip_indices(&self) -> Vec<usize> {
        let Some(track) = self.project.tracks.get(self.current_track) else {
            return Vec::new();
        };
        track
            .clips
            .iter()
            .enumerate()
            .filter(|(i, c)| self.selected_clip == Some(*i) || self.selected_clip_ids.contains(&c.id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Plain click on a bubble: select just that clip.
    pub fn select_single_clip(&mut self, track_idx: usize, clip_idx: usize) {
        self.select_track(track_idx);
        self.selected_clip_ids.clear();
        self.selected_clip = Some(clip_idx);
    }

    /// Ctrl/Shift+click on a bubble: add it to (or remove it from) the selection.
    /// Clicking a bubble on another track starts a new selection there.
    pub fn toggle_clip_selected(&mut self, track_idx: usize, clip_idx: usize) {
        if track_idx != self.current_track {
            self.select_single_clip(track_idx, clip_idx);
            return;
        }
        let ids: Vec<u64> = self.project.tracks[track_idx].clips.iter().map(|c| c.id).collect();
        let Some(&id) = ids.get(clip_idx) else { return };
        // Fold the primary selection into the set so the set holds everything.
        if let Some(primary) = self.selected_clip.and_then(|i| ids.get(i)) {
            self.selected_clip_ids.insert(*primary);
        }
        if !self.selected_clip_ids.remove(&id) {
            self.selected_clip_ids.insert(id);
        }
        self.selected_clip = ids.iter().position(|i| self.selected_clip_ids.contains(i));
    }

    /// Select every clip on the current track.
    pub fn select_all_clips(&mut self) {
        if let Some(track) = self.project.tracks.get(self.current_track) {
            self.selected_clip_ids = track.clips.iter().map(|c| c.id).collect();
            self.selected_clip = if track.clips.is_empty() { None } else { Some(0) };
        }
    }

    fn clip_ops_blocked(&mut self) -> bool {
        if self.recording || self.count_in_target.is_some() {
            self.status_error = Some("Stop recording first.".to_string());
            return true;
        }
        false
    }

    fn selection_payload(&self) -> Option<ClipClipboard> {
        let idxs = self.selected_clip_indices();
        let track = self.project.tracks.get(self.current_track)?;
        if idxs.is_empty() {
            return None;
        }
        Some(ClipClipboard {
            format: CLIP_CLIPBOARD_FORMAT.to_string(),
            drum: track.is_drum(),
            clips: idxs.iter().map(|&i| track.clips[i].clone()).collect(),
        })
    }

    /// Copy the selected clips. Returns the JSON for the system clipboard.
    pub fn copy_selected_clips(&mut self) -> Option<String> {
        let payload = self.selection_payload()?;
        let n = payload.clips.len();
        let json = serde_json::to_string(&payload).ok();
        self.clip_clipboard = Some(payload);
        self.status_error = None;
        self.status_message = Some(format!(
            "Copied {n} clip{} (Ctrl+V pastes at the playhead)",
            if n == 1 { "" } else { "s" }
        ));
        json
    }

    /// Paste text from the system clipboard, if it holds clips copied from this app.
    pub fn paste_clipboard_text(&mut self, text: &str) -> bool {
        match serde_json::from_str::<ClipClipboard>(text) {
            Ok(payload) if payload.format == CLIP_CLIPBOARD_FORMAT => {
                self.clip_clipboard = Some(payload);
                self.paste_clips_at_playhead();
                true
            }
            _ => {
                // A copied file path ("Copy as path" in Explorer, or a path typed out):
                // paste the sound onto the selected track at the playhead.
                let paths: Vec<std::path::PathBuf> = text
                    .lines()
                    .map(|l| l.trim().trim_matches('"').trim())
                    .filter(|l| !l.is_empty())
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_file())
                    .collect();
                if paths.is_empty() {
                    return false;
                }
                let target = self.audio_target_for_current();
                self.import_audio_paths(paths, target, self.project.playhead_beat);
                true
            }
        }
    }

    /// Paste the copied clips onto the selected track, starting at the playhead.
    pub fn paste_clips_at_playhead(&mut self) {
        let beat = self.project.playhead_beat;
        if let Some(payload) = self.clip_clipboard.clone() {
            self.paste_clips_at(&payload, beat);
        }
    }

    /// Paste `payload` so its earliest clip starts at `at_beat`, keeping the spacing
    /// between clips. The pasted clips become the selection.
    fn paste_clips_at(&mut self, payload: &ClipClipboard, at_beat: f64) {
        if self.clip_ops_blocked() || payload.clips.is_empty() {
            return;
        }
        let track_idx = self.current_track;
        let Some(track) = self.project.tracks.get(track_idx) else { return };
        let all_audio = payload.clips.iter().all(|c| c.is_audio());
        if all_audio && track.is_drum() {
            self.status_message = None;
            self.status_error =
                Some("Audio clips go on a melodic or audio track, not a drum track.".to_string());
            return;
        }
        if !all_audio && track.is_drum() != payload.drum {
            self.status_message = None;
            self.status_error = Some(if payload.drum {
                "Those are drum clips: select a drum track to paste them.".to_string()
            } else {
                "Those are melodic clips: select a melodic track to paste them.".to_string()
            });
            return;
        }
        let first = payload.clips.iter().map(|c| c.start_beat).fold(f64::MAX, f64::min);
        let delta = at_beat.max(0.0) - first;
        let mut new_ids = HashSet::new();
        let mut end = 0.0_f64;
        for clip in &payload.clips {
            let mut c = clip.clone();
            c.id = self.next_clip_id;
            self.next_clip_id += 1;
            c.start_beat = (c.start_beat + delta).max(0.0);
            c.loop_end_beat = (c.loop_end_beat + delta).max(c.start_beat + c.visible_length());
            end = end.max(c.timeline_end());
            new_ids.insert(c.id);
            self.project.tracks[track_idx].add_clip(c);
        }
        self.extend_project_to(end);
        let clips = &self.project.tracks[track_idx].clips;
        self.selected_clip = clips.iter().position(|c| new_ids.contains(&c.id));
        self.selected_clip_ids = new_ids;
        self.selected_note = None;
        self.status_error = None;
        let n = payload.clips.len();
        self.status_message = Some(format!(
            "Pasted {n} clip{} at bar {}",
            if n == 1 { "" } else { "s" },
            (at_beat / self.project.beats_per_bar().max(1.0)).floor() as i64 + 1
        ));
    }

    /// Copy the selected clips and paste them straight after the selection (Ctrl+D).
    pub fn duplicate_selected_clips(&mut self) {
        let Some(payload) = self.selection_payload() else { return };
        let start = payload.clips.iter().map(|c| c.start_beat).fold(f64::MAX, f64::min);
        let end = payload.clips.iter().map(|c| c.timeline_end()).fold(0.0, f64::max);
        // Land on a bar line so a duplicated phrase stays in time.
        let bar = self.project.beats_per_bar().max(1.0);
        let at = start + ((end - start) / bar).ceil() * bar;
        self.paste_clips_at(&payload, at);
    }

    /// Combine the selected clips into one clip that plays exactly what they played
    /// (loop repeats included), so the whole phrase can be looped or moved as one.
    pub fn merge_selected_clips(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let idxs = self.selected_clip_indices();
        if idxs.len() < 2 {
            self.status_message = None;
            self.status_error =
                Some("Select two or more clips to merge (Ctrl+click or Shift+click them).".to_string());
            return;
        }
        let track_idx = self.current_track;
        let bar = self.project.beats_per_bar().max(1.0);
        let clips: Vec<NoteClip> =
            idxs.iter().map(|&i| self.project.tracks[track_idx].clips[i].clone()).collect();
        if clips.iter().any(|c| c.is_audio()) {
            self.status_message = None;
            self.status_error = Some("Audio clips can't be merged (only note clips).".to_string());
            return;
        }
        let merged = merge_clips(self.next_clip_id, &clips, bar);
        self.next_clip_id += 1;
        let id = merged.id;
        let n = clips.len();

        let track = &mut self.project.tracks[track_idx];
        for &i in idxs.iter().rev() {
            track.remove_clip(i);
        }
        track.add_clip(merged);
        self.selected_clip = track.clips.iter().position(|c| c.id == id);
        self.selected_clip_ids.clear();
        self.selected_note = None;
        self.clip_drag = None;
        self.stop_playback_notes();
        self.status_error = None;
        self.status_message = Some(format!(
            "Merged {n} clips into one. Turn on \"Loop clip\" to repeat the whole phrase."
        ));
    }

    /// Delete every selected clip on the current track.
    pub fn delete_selected_clips(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let idxs = self.selected_clip_indices();
        if idxs.is_empty() {
            return;
        }
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            for &i in idxs.iter().rev() {
                track.remove_clip(i);
            }
        }
        self.status_error = None;
        self.status_message = Some(format!(
            "Deleted {} clip{} (Ctrl+Z to undo)",
            idxs.len(),
            if idxs.len() == 1 { "" } else { "s" }
        ));
        self.selected_clip = None;
        self.selected_clip_ids.clear();
        self.selected_note = None;
        self.clip_drag = None;
        self.stop_playback_notes();
    }

    // ---- Undo / redo ------------------------------------------------------------

    /// Once per frame: record an undo step if the project changed, but only between
    /// gestures (not mid-drag, while typing, or while recording), so a whole drag or a
    /// whole take undoes as one step.
    fn history_tick(&mut self, ctx: &egui::Context) {
        let busy = self.recording
            || self.count_in_target.is_some()
            || self.clip_drag.is_some()
            || self.note_drag.is_some()
            || ctx.wants_keyboard_input()
            || ctx.input(|i| i.pointer.any_down());
        match &mut self.history {
            None => self.history = Some(crate::history::History::new(&self.project)),
            Some(h) if !busy => {
                h.commit(&self.project);
            }
            Some(_) => {}
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.as_ref().map(|h| h.can_undo(&self.project)).unwrap_or(false)
    }

    pub fn can_redo(&self) -> bool {
        self.history.as_ref().map(|h| h.can_redo()).unwrap_or(false)
    }

    pub fn undo(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let previous = self.history.as_mut().and_then(|h| h.undo(&self.project));
        match previous {
            Some(p) => self.restore_project(p, "Undone"),
            None => self.status_message = Some("Nothing to undo".to_string()),
        }
    }

    pub fn redo(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let next = self.history.as_mut().and_then(|h| h.redo(&self.project));
        match next {
            Some(p) => self.restore_project(p, "Redone"),
            None => self.status_message = Some("Nothing to redo".to_string()),
        }
    }

    /// Swap in a project from the undo history, keeping the playhead where it is and
    /// dropping any selection or drag that pointed into the old state.
    fn restore_project(&mut self, project: Project, what: &str) {
        let playhead = self.project.playhead_beat;
        self.stop_playback_notes();
        self.project = project;
        self.audio_bpm = self.project.bpm;
        self.project.playhead_beat = playhead.clamp(0.0, self.project.total_beats);
        self.selected_clip = None;
        self.selected_clip_ids.clear();
        self.selected_note = None;
        self.note_drag = None;
        self.clip_drag = None;
        self.pending_track_delete = None;
        self.section_note_indices = None;
        self.section_drag_origins.clear();
        self.section_clip_index = None;
        if self.sequencer_draft_track.map_or(false, |t| t >= self.project.tracks.len()) {
            self.sequencer_draft_track = None;
            self.sequencer_draft.clear();
        }
        let len = self.project.tracks.len();
        self.sequencer_stash.retain(|&t, _| t < len);
        if self.current_track >= self.project.tracks.len() {
            self.current_track = self.project.tracks.len().saturating_sub(1);
        }
        self.sync_instrument_to_track();
        self.sync_sequencer_visibility();
        self.status_error = None;
        self.status_message = Some(format!("{what} (Ctrl+Z undo, Ctrl+Y redo)"));
    }

    // ---- Chord names ------------------------------------------------------------

    /// Every note that plays on the melodic, unmuted tracks, as (start, end, pitch) in
    /// song beats with loop repeats included. Chord names are read from these.
    pub fn harmony_spans(&self) -> Vec<(f64, f64, u8)> {
        let total = self.project.total_beats;
        let mut out = Vec::new();
        for track in self.project.tracks.iter().filter(|t| !t.is_drum() && !t.muted) {
            for clip in &track.clips {
                clip_spans(clip, total, &mut out);
            }
        }
        out
    }

    /// Move the selected clips so the first one starts at the playhead (spacing kept).
    pub fn move_selected_clips_to_playhead(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let idxs = self.selected_clip_indices();
        let Some(track) = self.project.tracks.get_mut(self.current_track) else { return };
        let Some(first) = idxs.iter().map(|&i| track.clips[i].start_beat).reduce(f64::min) else {
            return;
        };
        let delta = self.project.playhead_beat - first;
        let ids: Vec<u64> = idxs.iter().map(|&i| track.clips[i].id).collect();
        let mut end = 0.0_f64;
        for &i in &idxs {
            track.clips[i].offset_on_timeline(delta);
            end = end.max(track.clips[i].timeline_end());
        }
        // Keep the clip list in timeline order, and the selection on the same clips.
        track.clips.sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat));
        self.selected_clip = track.clips.iter().position(|c| ids.contains(&c.id));
        self.selected_clip_ids = ids.into_iter().collect();
        self.extend_project_to(end);
        self.stop_playback_notes();
        self.status_error = None;
        self.status_message = Some("Moved to the playhead".to_string());
    }

    /// Split the selected clips (or the clip under the playhead on the selected track) at
    /// the playhead (Ctrl+E). Loop repeats are written out first.
    pub fn split_clips_at_playhead(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let at = self.project.playhead_beat;
        let track_idx = self.current_track;
        let mut idxs = self.selected_clip_indices();
        if idxs.is_empty() {
            idxs = self.clip_at_beat(track_idx, at).into_iter().collect();
        }
        let Some(track) = self.project.tracks.get(track_idx) else { return };
        let targets: Vec<usize> = idxs
            .into_iter()
            .filter(|&i| {
                let c = &track.clips[i];
                at > c.start_beat + 1e-6 && at < c.timeline_end() - 1e-6
            })
            .collect();
        if targets.is_empty() {
            self.status_message = None;
            self.status_error = Some("Put the playhead inside a clip to split it.".to_string());
            return;
        }
        let mut right_ids = HashSet::new();
        for &i in targets.iter().rev() {
            let clip = self.project.tracks[track_idx].clips[i].clone();
            let (left_id, right_id) = (clip.id, self.next_clip_id);
            self.next_clip_id += 1;
            if let Some((left, right)) = split_clip(&clip, at, left_id, right_id) {
                let track = &mut self.project.tracks[track_idx];
                track.clips[i] = left;
                track.add_clip(right);
                right_ids.insert(right_id);
            }
        }
        let clips = &self.project.tracks[track_idx].clips;
        self.selected_clip = clips.iter().position(|c| right_ids.contains(&c.id));
        self.selected_clip_ids = right_ids;
        self.selected_note = None;
        self.clip_drag = None;
        self.stop_playback_notes();
        self.status_error = None;
        self.status_message = Some(format!(
            "Split {} clip{} at the playhead",
            targets.len(),
            if targets.len() == 1 { "" } else { "s" }
        ));
    }

    /// Make the selected clips `bars` bars long: pads with empty space past the last note,
    /// or trims (hides) what's beyond. With Loop on, the whole length repeats.
    pub fn set_selected_clip_length_bars(&mut self, bars: f64) {
        if self.clip_ops_blocked() {
            return;
        }
        let bar = self.project.beats_per_bar().max(1.0);
        let idxs = self.selected_clip_indices();
        let mut end = 0.0_f64;
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            for &i in &idxs {
                let c = &mut track.clips[i];
                let target = c.start_beat + bars * bar;
                c.drag_right_edge(target);
                end = end.max(c.timeline_end());
            }
        }
        self.extend_project_to(end);
        self.stop_playback_notes();
        self.status_error = None;
        self.status_message = Some(format!(
            "Clip length: {} bar{}",
            bars,
            if (bars - 1.0).abs() < 1e-9 { "" } else { "s" }
        ));
    }

    /// Play the selected clips `speed` times as fast (2.0 = double speed, 0.5 = half).
    pub fn set_selected_clips_speed(&mut self, speed: f64) {
        if self.clip_ops_blocked() || speed <= 0.0 {
            return;
        }
        if self.scale_selected_clips(|_| 1.0 / speed) {
            self.status_message = Some(format!("Clip speed ×{}", (speed * 100.0).round() / 100.0));
        }
    }

    /// Stretch or squeeze the selected clips so each one's visible window is exactly
    /// `bars` long, e.g. to line a take played without the metronome up with the song.
    pub fn stretch_selected_clips_to_bars(&mut self, bars: f64) {
        if self.clip_ops_blocked() || bars <= 0.0 {
            return;
        }
        let target = bars * self.project.beats_per_bar().max(1.0);
        if self.scale_selected_clips(|c| target / c.visible_length()) {
            self.status_message = Some(format!(
                "Stretched to {bars} bar{}",
                if (bars - 1.0).abs() < 1e-9 { "" } else { "s" }
            ));
        }
    }

    /// Time-scale each selected clip by `factor(clip)`. False if nothing is selected.
    fn scale_selected_clips(&mut self, factor: impl Fn(&NoteClip) -> f64) -> bool {
        let idxs = self.selected_clip_indices();
        if idxs.is_empty() {
            self.status_message = None;
            self.status_error = Some("Select a clip first.".to_string());
            return false;
        }
        let mut end = 0.0_f64;
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            for &i in &idxs {
                let c = &mut track.clips[i];
                if c.is_audio() {
                    continue; // audio plays at its recorded speed
                }
                let f = factor(c);
                c.scale_time(f);
                end = end.max(c.timeline_end());
            }
        }
        self.extend_project_to(end);
        self.selected_note = None;
        self.stop_playback_notes();
        self.status_error = None;
        true
    }

    /// Snap note starts (and optionally ends) in the selected clips to the quantize grid.
    pub fn quantize_selected_clips(&mut self) {
        if self.clip_ops_blocked() {
            return;
        }
        let idxs = self.selected_clip_indices();
        if idxs.is_empty() {
            self.status_message = None;
            self.status_error = Some("Select a clip to quantize.".to_string());
            return;
        }
        let (grid, strength, ends) = (self.quantize_grid, self.quantize_strength as f64, self.quantize_ends);
        let mut moved = 0;
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            for &i in &idxs {
                moved += quantize_clip(&mut track.clips[i], grid, strength, ends);
            }
        }
        self.selected_note = None;
        self.stop_playback_notes();
        self.status_error = None;
        self.status_message = Some(format!(
            "Quantized to {} ({moved} notes moved)",
            quantize_label(grid)
        ));
    }

    /// Turn the transport loop on or off (Ctrl+L). With no loop set yet, loops the
    /// selected clips, or else the bar under the playhead and the three after it.
    pub fn toggle_loop(&mut self) {
        if self.loop_enabled {
            self.loop_enabled = false;
            self.status_message = Some("Loop off".to_string());
            return;
        }
        if self.loop_region.is_none() {
            let idxs = self.selected_clip_indices();
            let region = self.project.tracks.get(self.current_track).and_then(|t| {
                let start = idxs.iter().map(|&i| t.clips[i].start_beat).reduce(f64::min)?;
                let end = idxs.iter().map(|&i| t.clips[i].timeline_end()).reduce(f64::max)?;
                Some((start, end))
            });
            let bar = self.project.beats_per_bar().max(1.0);
            let region = region.unwrap_or_else(|| {
                let start = (self.project.playhead_beat / bar).floor() * bar;
                (start, (start + 4.0 * bar).min(self.project.total_beats))
            });
            self.loop_region = Some(region);
        }
        self.loop_enabled = true;
        if let Some((a, b)) = self.loop_region {
            self.status_message = Some(format!("Looping beats {:.1}–{:.1}", a + 1.0, b + 1.0));
        }
    }

    /// Set the loop to `a..b` (either order) and switch it on.
    pub fn set_loop_region(&mut self, a: f64, b: f64) {
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let start = start.max(0.0);
        let end = end.min(self.project.total_beats);
        if end - start >= 0.25 {
            self.loop_region = Some((start, end));
            self.loop_enabled = true;
        }
    }

    /// The step sequencer for phones: the selected drum track's pattern for the current
    /// bar (the same draft the desktop sequencer shows).
    pub fn seq_remote_snapshot(&mut self) -> crate::remote::SeqSnapshot {
        let track_idx = self.current_track;
        let Some(track) = self.project.tracks.get(track_idx) else {
            return Default::default();
        };
        if !track.is_drum() {
            return Default::default();
        }
        let name = track.name.clone();
        if self.sequencer_draft_track != Some(track_idx) {
            self.refresh_sequencer_draft();
        }
        let steps = SEQUENCER_STEPS;
        let bpb = self.project.beats_per_bar().max(1.0);
        let drums = DrumKind::all();
        let mut cells = Vec::with_capacity(drums.len() * steps as usize);
        for &d in drums {
            for s in 0..steps {
                let v = self.sequencer_draft_hit(d, s).unwrap_or(0.0);
                cells.push(if v > 0.0 { ((v * 100.0).round() as u8).max(1) } else { 0 });
            }
        }
        let step = if self.sequencer_running {
            ((self.sequencer_loop_beat / bpb) * steps as f64).floor().clamp(0.0, (steps - 1) as f64) as i16
        } else if self.playing {
            (((self.project.playhead_beat / bpb) * steps as f64).floor() as i64 % steps as i64) as i16
        } else {
            -1
        };
        crate::remote::SeqSnapshot {
            on: true,
            track: name,
            rows: drums.iter().map(|d| d.label().to_string()).collect(),
            steps,
            cells,
            step,
            running: self.sequencer_running,
            recording: self.recording,
        }
    }

    /// Make sure the song is at least `end_beat` long (rounded up to a whole bar).
    fn extend_project_to(&mut self, end_beat: f64) {
        if end_beat > self.project.total_beats {
            let bar = self.project.beats_per_bar().max(1.0);
            self.project.total_beats = (end_beat / bar).ceil() * bar;
        }
    }

    /// Recording target: overdub into the bubble under the playhead, or start a new one.
    fn ensure_recording_clip(&mut self) -> Option<(usize, usize)> {
        if self.audio_take.is_some() {
            return None; // a voice take records sound, not notes
        }
        let track_idx = self.current_track;
        if self.recording_clip.is_none() {
            let beat = self.project.playhead_beat;
            let (clip_idx, overdub) = match self.clip_at_beat(track_idx, beat) {
                Some(idx) => (idx, true),
                None => (self.create_clip(track_idx, "Recording…", beat), false),
            };
            self.recording_clip = Some((track_idx, clip_idx));
            self.recording_overdub = overdub;
            self.selected_clip = Some(clip_idx);
        }
        self.recording_clip
    }

    pub fn toggle_recording(&mut self) {
        if self.recording || self.count_in_target.is_some() {
            self.finish_recording();
        } else {
            self.start_recording();
        }
    }

    /// Press Record while stopped: one bar of count-in. The playhead jumps back a bar and
    /// rolls (with clicks) up to where you were; recording starts exactly there.
    /// While already playing, recording punches in immediately.
    pub fn start_recording(&mut self) {
        if self.recording || self.count_in_target.is_some() {
            return;
        }
        if self.current_track_is_audio() && self.mic.is_none() {
            match crate::audio::input::MicInput::open() {
                Ok(mic) => self.mic = Some(mic),
                Err(e) => {
                    self.status_message = None;
                    self.status_error = Some(e);
                    return;
                }
            }
        }
        if self.playing || self.sequencer_context_active() {
            self.begin_take();
            return;
        }
        let target = self.project.playhead_beat;
        let bar = self.project.beats_per_bar();
        self.count_in_target = Some(target);
        self.count_in_last_click = -1;
        self.count_in_started = Instant::now();
        self.recording_started_transport = true;
        self.stop_playback_notes();
        self.project.playhead_beat = (target - bar).max(0.0);
        // Roll right away if there's a full bar before the target; otherwise wait at 0.
        self.playing = target - bar >= 0.0;
        self.playback_start = Instant::now();
        self.last_frame = Instant::now();
    }

    /// Clicks during the count-in and starts the take when the playhead arrives.
    fn update_count_in(&mut self) {
        let Some(target) = self.count_in_target else { return };
        let bar = self.project.beats_per_bar();
        let elapsed = self.count_in_started.elapsed().as_secs_f64() * self.project.beats_per_second();
        let virtual_beat = target - bar + elapsed;
        if virtual_beat < 0.0 {
            // Pre-roll before the song start: hold the playhead at 0.
            self.playing = false;
            self.project.playhead_beat = 0.0;
        } else if !self.playing {
            self.project.playhead_beat = virtual_beat;
            self.playing = true;
            self.last_frame = Instant::now();
        }
        let beat_idx = elapsed.floor() as i64;
        if beat_idx > self.count_in_last_click && (beat_idx as f64) < bar {
            self.count_in_last_click = beat_idx;
            let accent = beat_idx == 0;
            if let Ok(mut eng) = self.audio_engine.lock() {
                eng.synth.drum_hit(
                    crate::model::drum::DrumKind::ClosedHat,
                    if accent { 1.0 } else { 0.55 },
                );
            }
        }
        if virtual_beat >= target - 0.001 {
            self.count_in_target = None;
            // Anchor the take exactly on the target beat, not a frame late.
            let now = self.project.playhead_beat;
            self.project.playhead_beat = target;
            let started_transport = self.recording_started_transport;
            self.begin_take();
            self.recording_started_transport = started_transport;
            self.project.playhead_beat = now;
        }
    }

    /// Metronome: one click per beat the playhead enters while playing. The count-in
    /// clicks on its own, so stay quiet during it.
    fn update_metronome(&mut self) {
        if !self.metronome || !self.playing || self.count_in_target.is_some() || self.dj.scrubbing {
            self.metronome_last_beat = None;
            return;
        }
        let pos = self.project.playhead_beat;
        let beat = (pos + 1e-6).floor() as i64;
        let click = match self.metronome_last_beat {
            Some(last) => beat != last,
            // Just started: click only if we're (nearly) on a beat, not mid-beat.
            None => pos - (beat as f64) < 0.05,
        };
        self.metronome_last_beat = Some(beat);
        if click {
            let bar = self.project.time_sig_numerator.max(1) as i64;
            let accent = beat.rem_euclid(bar) == 0;
            if let Ok(mut eng) = self.audio_engine.lock() {
                eng.synth.drum_hit(
                    crate::model::drum::DrumKind::ClosedHat,
                    if accent { 1.0 } else { 0.55 },
                );
            }
        }
    }

    /// Count-in beats left (for the transport display).
    pub fn count_in_beats_left(&self) -> Option<u32> {
        self.count_in_target.map(|_| {
            let elapsed =
                self.count_in_started.elapsed().as_secs_f64() * self.project.beats_per_second();
            (self.project.beats_per_bar() - elapsed).ceil().max(1.0) as u32
        })
    }

    /// Start writing notes now: overdub the bubble under the playhead or make a new one.
    fn begin_take(&mut self) {
        self.recording = true;
        self.recording_clip = None;
        self.recording_since = Some(Instant::now());
        if self.current_track_is_audio() && self.mic.is_some() {
            if let Some(mic) = &self.mic {
                mic.start();
            }
            self.audio_take = Some((self.current_track, self.project.playhead_beat));
        } else if self.sequencer_context_active() {
            self.ensure_sequencer_recording_clip();
        } else {
            self.ensure_recording_clip();
        }
        self.recording_started_transport = !self.playing;
        if !self.playing {
            self.toggle_playback();
        }
    }

    pub fn finish_recording(&mut self) {
        if let Some(target) = self.count_in_target.take() {
            // Cancelled during the count-in: nothing was recorded; go back to where we were.
            self.playing = false;
            self.recording_started_transport = false;
            self.stop_playback_notes();
            self.project.playhead_beat = target;
            self.mic = None;
            return;
        }
        if !self.recording {
            self.mic = None;
            return;
        }
        self.finish_audio_take();
        // Notes still held: give them their final length now, and detach them from the
        // take so releasing the key later doesn't edit the finished bubble.
        let mut closing: Vec<(u8, HeldNoteState)> = Vec::new();
        for (&pitch, state) in self
            .held_note_details
            .iter_mut()
            .chain(self.remote_held.iter_mut())
        {
            if state.recording_anchor.is_some() {
                closing.push((pitch, *state));
                state.recording_anchor = None;
            }
        }
        for (pitch, state) in closing {
            self.finish_recorded_note(pitch, state);
        }
        if let Some((track_idx, clip_idx)) = self.recording_clip.take() {
            if let Some(clip) = self
                .project
                .tracks
                .get_mut(track_idx)
                .and_then(|t| t.clips.get_mut(clip_idx))
            {
                clip.finalize_recording();
            }
        }
        self.recording = false;
        self.recording_since = None;
        self.recording_overdub = false;
        if self.recording_started_transport && self.playing {
            self.toggle_playback();
        }
        self.recording_started_transport = false;
    }

    /// While recording: stretch the bubble to the playhead and grow held notes, so the
    /// take is visible as it is played.
    fn update_recording_live(&mut self) {
        if !self.recording {
            return;
        }
        if self.audio_take.is_some() {
            let end = self.project.playhead_beat + self.project.beats_per_bar();
            self.extend_project_to(end);
            return;
        }
        let beat = self.project.playhead_beat;
        let Some((track_idx, clip_idx)) = self.recording_clip else { return };
        let held: Vec<(u8, (usize, usize, f64))> = self
            .held_note_details
            .iter()
            .chain(self.remote_held.iter())
            .filter_map(|(&p, s)| s.recording_anchor.map(|a| (p, a)))
            .collect();
        let Some(clip) = self
            .project
            .tracks
            .get_mut(track_idx)
            .and_then(|t| t.clips.get_mut(clip_idx))
        else {
            return;
        };
        let rel_now = clip.rel(beat);
        if rel_now > clip.visible_content_end() {
            // Grow (a bar at a time) so the take stays visible as it's recorded.
            let bar = 4.0_f64;
            let needed = (rel_now / bar).ceil() * bar;
            clip.reveal(clip.trim_start, needed);
        }
        for (pitch, (ti, ci, rel_start)) in held {
            if ti != track_idx || ci != clip_idx {
                continue;
            }
            if let Some(note) = clip
                .notes
                .iter_mut()
                .find(|n| n.pitch == pitch && (n.start_beat - rel_start).abs() < 0.001)
            {
                note.duration_beats = (rel_now - rel_start).max(0.125);
            }
        }
    }

    /// Scroll the piano roll's pitch window so `pitch` is on screen (the roll draws
    /// `visible_pitch_count()` rows downward from `piano_roll_high()`).
    pub fn reveal_pitch_in_roll(&mut self, pitch: u8) {
        let high = self.piano_roll_high() as i32;
        let low = high - crate::ui::piano_roll_visible_pitch_count() as i32 + 1;
        let p = pitch as i32;
        if p > high {
            self.adjust_piano_roll_pitch(p - high + 1);
        } else if p < low {
            self.adjust_piano_roll_pitch(p - low - 1);
        }
    }

    fn add_note_to_clip_relative(
        &mut self,
        track_idx: usize,
        clip_idx: usize,
        pitch: u8,
        rel_beat: f64,
        duration: f64,
        velocity: f32,
    ) {
        let mut note = Note::new(pitch, rel_beat.max(0.0), duration);
        note.velocity = velocity.clamp(0.05, 1.0);
        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            track.add_note_to_clip(clip_idx, note);
        }
    }

    pub fn add_note_batch_clip(&mut self, notes: Vec<(u8, f64, f64, f32)>) {
        if notes.is_empty() {
            return;
        }
        let track_idx = self.current_track;
        let beat = self.project.playhead_beat;
        let clip_idx = self.create_clip(track_idx, "Clip", beat);
        self.selected_clip_ids.clear();
        self.selected_clip = Some(clip_idx);
        for (pitch, rel, dur, vel) in notes {
            self.add_note_to_clip_relative(track_idx, clip_idx, pitch, rel, dur, vel);
        }
    }

    pub fn sync_instrument_to_track(&mut self) {
        if let Some(track) = self.project.tracks.get(self.current_track) {
            let name = track.instrument.label();
            self.selected_instrument = name.clone();
            if let Ok(mut eng) = self.audio_engine.lock() {
                eng.set_profile(&name);
            }
            self.audio.set_profile(&name);
        }
    }

    pub fn current_instrument_name(&self) -> String {
        self.selected_instrument.clone()
    }

    pub fn play_note(&mut self, pitch: u8) {
        self.play_note_with_velocity(pitch, 0.75);
    }

    pub fn play_note_with_velocity(&mut self, pitch: u8, velocity: f32) {
        if !self.held_notes.contains(&pitch) {
            self.held_notes.insert(pitch);
            let vel = velocity.clamp(0.05, 1.0);
            let (instrument, track_filter) = self.current_track_playback_info();
            if let Ok(mut eng) = self.audio_engine.lock() {
                eng.play_note_for_instrument(pitch, vel, &instrument, track_filter);
            }
            let state = self.start_recorded_note(pitch, vel, Instant::now());
            self.held_note_details.insert(pitch, state);
        }
    }

    /// Bookkeeping for a note that has started sounding: records it at the playhead when
    /// recording. `at` is when the note actually started (remote notes arrive a frame late).
    fn start_recorded_note(&mut self, pitch: u8, vel: f32, at: Instant) -> HeldNoteState {
        let melodic = self
            .project
            .tracks
            .get(self.current_track)
            .map(|t| !t.is_drum())
            .unwrap_or(false);
        if melodic {
            self.reveal_pitch_in_roll(pitch);
        }
        let mut recording_anchor = None;
        if self.recording {
            let lag = at.elapsed().as_secs_f64() * self.project.beats_per_second();
            let beat = (self.project.playhead_beat - if self.playing { lag } else { 0.0 }).max(0.0);
            if let Some((track_idx, clip_idx)) = self.ensure_recording_clip() {
                if track_idx == self.current_track {
                    if let Some(clip) = self
                        .project
                        .tracks
                        .get(track_idx)
                        .and_then(|t| t.clips.get(clip_idx))
                    {
                        let rel = clip.rel(beat).max(0.0);
                        let abs = clip.origin() + rel;
                        self.add_note_to_clip_relative(track_idx, clip_idx, pitch, rel, 0.125, vel);
                        // It is already sounding live; playback must not fire it again.
                        self.playback_events_done
                            .insert(playback_event_key(track_idx, clip_idx, abs, pitch));
                        recording_anchor = Some((track_idx, clip_idx, rel));
                    }
                }
            }
        }
        HeldNoteState {
            press_start: at,
            peak_velocity: vel,
            recording_anchor,
        }
    }

    fn finish_recorded_note(&mut self, pitch: u8, state: HeldNoteState) {
        if let Some((track_idx, clip_idx, rel_start)) = state.recording_anchor {
            let hold_secs = state.press_start.elapsed().as_secs_f64();
            let mut duration = (hold_secs * self.project.beats_per_second()).clamp(0.125, 16.0);
            // While the transport rolls, the playhead is the truth (matches the live view).
            if self.playing {
                if let Some(clip) = self.project.tracks.get(track_idx).and_then(|t| t.clips.get(clip_idx)) {
                    let by_playhead = self.project.playhead_beat - (clip.origin() + rel_start);
                    if by_playhead > 0.0 {
                        duration = by_playhead.clamp(0.125, 64.0);
                    }
                }
            }
            if let Some(track) = self.project.tracks.get_mut(track_idx) {
                if let Some(clip) = track.clips.get_mut(clip_idx) {
                    for note in &mut clip.notes {
                        if note.pitch == pitch && (note.start_beat - rel_start).abs() < 0.001 {
                            note.duration_beats = duration;
                            note.velocity = state.peak_velocity;
                            break;
                        }
                    }
                    clip.recompute_bounds();
                }
            }
        }
    }

    pub fn update_held_note_velocity(&mut self, pitch: u8, velocity: f32) {
        if !self.held_notes.contains(&pitch) {
            return;
        }
        let vel = velocity.clamp(0.05, 1.0);
        if let Some(state) = self.held_note_details.get_mut(&pitch) {
            state.peak_velocity = state.peak_velocity.max(vel);
        }
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.set_note_velocity(pitch, vel);
        }
    }

    fn current_track_playback_info(&self) -> (InstrumentId, f32) {
        self.project
            .tracks
            .get(self.current_track)
            .map(|t| (t.instrument.clone(), t.effects.effective_lowpass()))
            .unwrap_or((InstrumentId::Piano, 1.0))
    }

    pub fn release_note(&mut self, pitch: u8) {
        if let Some(state) = self.held_note_details.remove(&pitch) {
            self.finish_recorded_note(pitch, state);
        }
        self.held_notes.remove(&pitch);
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.stop_note(pitch);
        }
    }

    pub fn add_note_at(&mut self, pitch: u8, start_beat: f64, duration: f64) {
        self.add_note_at_with_velocity(pitch, start_beat, duration, 0.8);
    }

    pub fn add_note_at_with_velocity(
        &mut self,
        pitch: u8,
        start_beat: f64,
        duration: f64,
        velocity: f32,
    ) {
        let track_idx = self.current_track;
        let clip_idx = self.clip_for_written_note(track_idx, start_beat, "Clip");
        self.selected_clip = Some(clip_idx);
        if let Some(clip) = self
            .project
            .tracks
            .get(track_idx)
            .and_then(|t| t.clips.get(clip_idx))
        {
            let rel = clip.rel(start_beat);
            self.add_note_to_clip_relative(track_idx, clip_idx, pitch, rel, duration, velocity);
            if let Some(clip) = self.project.tracks[track_idx].clips.get_mut(clip_idx) {
                // Make sure the new note is inside the visible window.
                clip.reveal(rel, rel + duration);
            }
            self.extend_project_to(start_beat + duration);
        }
        self.play_note_at_preview(pitch, velocity);
    }

    /// Which clip a note written at `beat` (with the mouse, not recorded) goes into:
    /// the clip under it, else the clip that ends within a bar before it (so writing a
    /// line bar by bar grows one clip), else a new clip starting on that bar.
    pub fn clip_for_written_note(&mut self, track_idx: usize, beat: f64, name: &str) -> usize {
        let bar = self.project.beats_per_bar().max(1.0);
        if let Some(track) = self.project.tracks.get(track_idx) {
            if let Some(i) = track
                .clips
                .iter()
                .position(|c| !c.is_audio() && beat >= c.start_beat - 1e-6 && beat < c.timeline_end() - 1e-6)
            {
                return i;
            }
            let near = track
                .clips
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    !c.is_audio() && !c.loop_enabled && c.start_beat <= beat && c.timeline_end() >= beat - bar
                })
                .max_by(|a, b| a.1.start_beat.total_cmp(&b.1.start_beat))
                .map(|(i, _)| i);
            if let Some(i) = near {
                return i;
            }
        }
        let start = (beat / bar).floor() * bar;
        self.create_clip(track_idx, name, start.max(0.0))
    }

    /// Silence preview notes whose time is up (unless something else is holding them).
    fn release_due_previews(&mut self) {
        if self.preview_releases.is_empty() {
            return;
        }
        let now = Instant::now();
        let (due, keep): (Vec<_>, Vec<_>) =
            self.preview_releases.drain(..).partition(|&(_, at)| at <= now);
        self.preview_releases = keep;
        if let Ok(mut eng) = self.audio_engine.lock() {
            for (pitch, _) in due {
                let in_use = self.held_notes.contains(&pitch)
                    || self.remote_held.contains_key(&pitch)
                    || self.preview_releases.iter().any(|&(p, _)| p == pitch);
                if !in_use {
                    eng.stop_note(pitch);
                }
            }
        }
    }

    /// Delete a track straight away if it's empty, otherwise ask for confirmation first.
    pub fn request_delete_track(&mut self, index: usize) {
        let Some(track) = self.project.tracks.get(index) else { return };
        if track.is_empty() {
            self.delete_track(index);
        } else {
            self.pending_track_delete = Some(index);
        }
    }

    /// Remove a track and fix up everything that refers to tracks by index.
    /// The last remaining track can't be deleted (the editors assume one exists).
    pub fn delete_track(&mut self, index: usize) {
        self.pending_track_delete = None;
        if index >= self.project.tracks.len() {
            return;
        }
        if self.project.tracks.len() <= 1 {
            self.status_error = Some("Can't delete the only track.".to_string());
            return;
        }
        // Close any take and silence playback first: held notes, the recording clip and
        // the played-events set all hold track indices.
        self.finish_recording();
        self.stop_playback_notes();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.stop_all();
        }

        let name = self.project.tracks.remove(index).name;

        self.selected_clip = None;
        self.selected_clip_ids.clear();
        self.selected_note = None;
        self.note_drag = None;
        self.clip_drag = None;
        self.section_note_indices = None;
        self.section_drag_origins.clear();
        self.section_clip_index = None;
        match self.sequencer_draft_track {
            Some(t) if t == index => {
                self.sequencer_draft_track = None;
                self.sequencer_draft.clear();
            }
            Some(t) if t > index => self.sequencer_draft_track = Some(t - 1),
            _ => {}
        }
        self.sequencer_stash = std::mem::take(&mut self.sequencer_stash)
            .into_iter()
            .filter(|&(t, _)| t != index)
            .map(|(t, d)| (if t > index { t - 1 } else { t }, d))
            .collect();
        if self.current_track > index || self.current_track >= self.project.tracks.len() {
            self.current_track = self.current_track.saturating_sub(1);
        }
        self.sync_instrument_to_track();
        self.sync_sequencer_visibility();
        self.status_error = None;
        self.status_message = Some(format!("Deleted track \"{name}\""));
    }

    /// Add a track at the bottom and select it. A new drum track opens the step
    /// sequencer; a new melodic track shows the piano roll.
    pub fn add_new_track(&mut self, drum: bool) {
        if drum {
            self.project.add_drum_track();
        } else {
            self.project.add_track();
        }
        self.select_track(self.project.tracks.len() - 1);
        self.selected_clip = None;
        if drum {
            self.open_drum_sequencer();
        }
        self.sync_sequencer_visibility();
    }

    pub fn select_track(&mut self, index: usize) {
        if index < self.project.tracks.len() {
            if index != self.current_track {
                // Clip/note indices belong to the old track; keeping them made new notes
                // go into a clip that doesn't exist on this track.
                self.selected_clip_ids.clear();
                self.selected_clip = None;
                self.selected_note = None;
            }
            self.current_track = index;
            self.sync_instrument_to_track();
        }
    }

    pub fn set_playhead(&mut self, beat: f64) {
        let beat = beat.clamp(0.0, self.project.total_beats);
        if (beat - self.project.playhead_beat).abs() > 1e-6 {
            // Moving the playhead: silence notes from the old spot and let notes at the
            // new spot trigger again.
            self.stop_playback_notes();
        }
        self.project.playhead_beat = beat;
    }

    pub fn go_to_start(&mut self) {
        self.project.playhead_beat = 0.0;
        self.stop_playback_notes();
    }

    pub fn go_to_end(&mut self) {
        let content_end = self.project_end_beat();
        self.project.playhead_beat = content_end.max(0.0);
        self.stop_playback_notes();
    }

    fn project_end_beat(&self) -> f64 {
        let last_note = self
            .project
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| c.timeline_end())
            .fold(0.0_f64, f64::max);
        if last_note > 0.0 {
            last_note.min(self.project.total_beats)
        } else {
            self.project.total_beats
        }
    }

    pub fn handle_transport_shortcuts(&mut self, ctx: &egui::Context) {
        // Read keys first, act after: never call back into egui (or do real work) while
        // `ctx.input` holds the context lock.
        let typing = ctx.wants_keyboard_input();
        let (home, end) = ctx.input(|i| (i.key_pressed(egui::Key::Home), i.key_pressed(egui::Key::End)));
        // Consume Space (this runs before any panel) so a focused button can't also
        // "click" on it — otherwise one press would stop *and* restart a take.
        let space = !typing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        if home {
            self.go_to_start();
        }
        if end {
            self.go_to_end();
        }
        // Undo / redo (text fields keep their own Ctrl+Z while focused) and Delete.
        if !typing {
            let (undo, redo, delete) = ctx.input(|i| {
                let cmd = i.modifiers.command;
                let z = i.key_pressed(egui::Key::Z);
                (
                    cmd && z && !i.modifiers.shift,
                    cmd && ((z && i.modifiers.shift) || i.key_pressed(egui::Key::Y)),
                    i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                )
            });
            let (split, quantize, loop_toggle) = ctx.input_mut(|i| {
                (
                    i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::E)),
                    i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::U)),
                    i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::L)),
                )
            });
            if split {
                self.split_clips_at_playhead();
            }
            if quantize {
                self.quantize_selected_clips();
            }
            if loop_toggle {
                self.toggle_loop();
            }
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }
            if delete {
                // A selected note goes first; otherwise the selected clip(s).
                if self.selected_note.is_some() {
                    self.delete_selected_note();
                } else if !self.selected_clip_indices().is_empty() {
                    self.delete_selected_clips();
                }
            }
        }
        // Clip shortcuts. egui turns Ctrl+C / Ctrl+V into Copy / Paste events (a paste
        // only when the OS clipboard has text, which copying clips guarantees).
        if !typing {
            let (copy, paste, dup) = ctx.input(|i| {
                let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
                let paste = i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                });
                (copy, paste, i.modifiers.command && i.key_pressed(egui::Key::D))
            });
            if copy {
                if let Some(json) = self.copy_selected_clips() {
                    ctx.copy_text(json);
                }
            }
            if let Some(text) = paste {
                self.paste_clipboard_text(&text);
            }
            if dup {
                self.duplicate_selected_clips();
            }
        }
        if space {
            // Space = stop the take if recording, otherwise play/pause.
            if self.recording {
                self.finish_recording();
            } else {
                self.toggle_playback();
            }
        }
    }

    pub fn toggle_playback(&mut self) {
        if self.count_in_target.is_some() {
            self.finish_recording(); // cancels the count-in
            return;
        }
        if self.playing && self.recording {
            // Pausing ends the take (and then pauses, via finish_recording).
            self.recording_started_transport = true;
            self.finish_recording();
            return;
        }
        self.playing = !self.playing;
        if self.playing {
            self.playback_start = Instant::now();
            self.last_frame = Instant::now();
        } else {
            self.stop_playback_notes();
        }
    }

    pub fn stop_playback(&mut self) {
        self.finish_recording();
        self.playing = false;
        self.go_to_start();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.stop_all();
        }
    }

    fn stop_playback_notes(&mut self) {
        if let Ok(mut eng) = self.audio_engine.lock() {
            for ((track, pitch), _) in self.playback_notes_active.drain() {
                eng.stop_track_note(track, pitch);
            }
            eng.stop_track_audio();
        }
        self.playback_events_done.clear();
        self.audio_passes_started.clear();
    }

    pub fn update_playback(&mut self) {
        if !self.playing {
            return;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;

        if self.dj.scrubbing {
            // A hand is on the platter: the playhead goes where it's pushed.
            return;
        }
        let before = self.project.playhead_beat;
        self.project.playhead_beat += dt * self.project.beats_per_second();
        // Transport loop: crossing the loop end jumps back to its start (keeping the
        // overshoot, so timing stays even). Not while recording a take.
        if let (true, false, Some((start, end))) = (self.loop_enabled, self.recording, self.loop_region) {
            if before < end && self.project.playhead_beat >= end && end - start > 1e-3 {
                self.project.playhead_beat = start + (self.project.playhead_beat - end) % (end - start);
                self.stop_playback_notes();
            }
        }
        if self.project.playhead_beat >= self.project.total_beats {
            self.project.playhead_beat = 0.0;
            self.stop_playback_notes();
        }

        let beat = self.project.playhead_beat;
        // Notes being played live right now are already sounding: don't let playback
        // re-trigger them as the playhead passes their (just recorded) start.
        let live: Vec<(usize, usize, f64, u8)> = self
            .held_note_details
            .iter()
            .chain(self.remote_held.iter())
            .filter_map(|(&p, s)| s.recording_anchor.map(|(t, c, r)| (t, c, r, p)))
            .collect();
        for (track_idx, track) in self.project.tracks.iter().enumerate() {
            if track.muted {
                continue;
            }
            let is_drum = track.is_drum();
            for (clip_idx, clip) in track.clips.iter().enumerate() {
                for (note_idx, note) in clip.notes.iter().enumerate() {
                    if live.iter().any(|&(t, c, r, p)| {
                        t == track_idx && c == clip_idx && p == note.pitch && (r - note.start_beat).abs() < 0.001
                    }) {
                        continue;
                    }
                    let note_end = clip.note_absolute_end(note);
                    let tolerance = 0.05;

                    for trigger_beat in track.note_trigger_times(clip, note, self.project.total_beats) {
                        let event_key = playback_event_key(track_idx, clip_idx, trigger_beat, note.pitch);

                        if (beat - trigger_beat).abs() < tolerance
                            && !self.playback_events_done.contains(&event_key)
                        {
                            if let Ok(mut eng) = self.audio_engine.lock() {
                                let inst = track.instrument.clone();
                                let filter = track.effects.effective_lowpass();
                                // Fader, crossfader and effects are on the track's bus.
                                eng.play_track_note(
                                    track_idx,
                                    note.pitch,
                                    note.velocity,
                                    &inst,
                                    filter,
                                );
                            }
                            self.playback_events_done.insert(event_key);
                            if !is_drum {
                                let end = trigger_beat + clip.note_play_length(note, trigger_beat);
                                let slot = self
                                    .playback_notes_active
                                    .entry((track_idx, note.pitch))
                                    .or_insert(end);
                                // If the same pitch is already sounding on this track
                                // (overlapping notes), stop when the last of them ends.
                                *slot = slot.max(end);
                            }
                        }
                    }
                    let _ = (note_idx, note_end);
                }
            }
        }

        self.play_audio_clips(beat);

        // Note-offs: each sounding pitch stops at the end of the note that started it.
        let ended: Vec<(usize, u8)> = self
            .playback_notes_active
            .iter()
            .filter(|&(_, &end)| beat >= end)
            .map(|(&k, _)| k)
            .collect();
        if !ended.is_empty() {
            if let Ok(mut eng) = self.audio_engine.lock() {
                for &(track, pitch) in &ended {
                    eng.stop_track_note(track, pitch);
                }
            }
            for p in ended {
                self.playback_notes_active.remove(&p);
            }
        }
    }

    pub fn save_custom_instrument(&mut self, custom: CustomInstrument) {
        let profile = InstrumentProfile::from_custom(&custom);
        let name = custom.name.clone();
        self.custom_instruments.push(custom);
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.add_profile(profile.clone());
        }
        self.audio.add_profile(profile);
        self.select_custom_instrument(&name);
        self.pending_custom_instrument = None;
        self.instrument_name_input.clear();
        self.status_message = Some(format!("Added \"{}\" to instrument library", name));
        self.status_error = None;
    }

    pub fn preview_custom_instrument(&mut self) {
        if let Some(custom) = &self.pending_custom_instrument {
            let profile = InstrumentProfile::from_custom(custom);
            if let Ok(mut eng) = self.audio_engine.lock() {
                eng.add_profile(profile.clone());
                eng.set_profile(&custom.name);
                eng.play_note(60, 0.8);
            }
        }
    }

    pub fn preview_base_instrument(&mut self) {
        let name = self.ai_base_kind.label();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.set_profile(name);
            eng.play_note(60, 0.8);
        }
    }

    pub fn preview_builtin(&mut self, kind: SampleKind) {
        let name = kind.label();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.set_profile(name);
            eng.play_note(60, 0.8);
        }
    }

    pub fn select_builtin_instrument(&mut self, kind: SampleKind) {
        let id = InstrumentId::from_sample_kind(kind);
        if !self.instrument_fits_current_track(&id) {
            return;
        }
        let name = kind.label();
        self.selected_instrument = name.to_string();
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            track.instrument = id;
        }
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.set_profile(name);
        }
        self.audio.set_profile(name);
    }

    pub fn select_custom_instrument(&mut self, name: &str) {
        if !self.instrument_fits_current_track(&InstrumentId::Custom(name.to_string())) {
            return;
        }
        self.selected_instrument = name.to_string();
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            track.instrument = InstrumentId::Custom(name.to_string());
        }
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.set_profile(name);
        }
        self.audio.set_profile(name);
    }

    // ---- Files --------------------------------------------------------------------

    /// Save to the current file (Ctrl+S); asks for a file name the first time.
    pub fn save_project(&mut self) {
        match self.project_file_path.clone() {
            Some(path) => self.write_project(std::path::PathBuf::from(path)),
            None => self.save_project_as(),
        }
    }

    /// Save under a new name (Ctrl+Shift+S).
    pub fn save_project_as(&mut self) {
        self.status_error = None;
        let file_name = format!("{}.rac.json", self.project_display_name());
        let path = rfd::FileDialog::new()
            .add_filter("ChorDAW project", &["rac.json", "json"])
            .set_file_name(file_name)
            .save_file();
        if let Some(path) = path {
            self.write_project(path);
        }
    }

    fn write_project(&mut self, path: std::path::PathBuf) {
        let saved = SavedProject::from_app(
            self.project.clone(),
            self.custom_instruments.clone(),
            self.saved_drum_patterns.clone(),
            self.audio.master_volume,
            self.audio.master_effects,
        );
        match saved.save_to_path(&path) {
            Ok(()) => {
                self.project_file_path = Some(path.display().to_string());
                self.saved_snapshot = self.project.clone();
                self.status_error = None;
                self.status_message = Some(format!("Saved {}", path.display()));
            }
            Err(e) => self.status_error = Some(e),
        }
    }

    pub fn load_project_dialog(&mut self) {
        self.status_error = None;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("ChorDAW project", &["rac.json", "json"])
            .pick_file()
        {
            match SavedProject::load_from_path(&path) {
                Ok(saved) => {
                    self.finish_recording();
                    self.stop_playback();
                    self.apply_saved_project(saved);
                    self.project_file_path = Some(path.display().to_string());
                    self.saved_snapshot = self.project.clone();
                    self.status_message = Some(format!("Opened {}", path.display()));
                }
                Err(e) => self.status_error = Some(e),
            }
        }
    }

    /// Start an empty project (two tracks, like at start-up).
    pub fn new_project(&mut self) {
        self.finish_recording();
        self.stop_playback();
        self.project = Project::default();
        self.audio_bpm = self.project.bpm;
        self.migrate_tracks();
        self.project_file_path = None;
        self.saved_snapshot = self.project.clone();
        self.history = None;
        self.current_track = 0;
        self.selected_clip = None;
        self.selected_clip_ids.clear();
        self.selected_note = None;
        self.note_drag = None;
        self.clip_drag = None;
        self.pending_track_delete = None;
        self.section_range = None;
        self.section_note_indices = None;
        self.section_drag_origins.clear();
        self.section_clip_index = None;
        self.clear_sequencer_drafts();
        // Saved patterns belong to the project file: a new project starts with none.
        self.saved_drum_patterns.clear();
        self.selected_pattern_index = 0;
        self.drum_pattern_name_input.clear();
        self.sync_instrument_to_track();
        self.sync_sequencer_visibility();
        self.status_error = None;
        self.status_message = Some("New project".to_string());
    }

    /// New / Open, asking first if there are unsaved changes.
    pub fn request_file_action(&mut self, action: FileAction) {
        if self.is_dirty() {
            self.pending_file_action = Some(action);
        } else {
            self.perform_file_action(action);
        }
    }

    pub fn perform_file_action(&mut self, action: FileAction) {
        match action {
            FileAction::New => self.new_project(),
            FileAction::Open => self.load_project_dialog(),
        }
    }

    /// Changed since the last save / open / new (the playhead doesn't count).
    pub fn is_dirty(&self) -> bool {
        !crate::history::same_content(&self.project, &self.saved_snapshot)
    }

    /// File name without folders or the `.rac.json` extension, or "Untitled".
    pub fn project_display_name(&self) -> String {
        self.project_file_path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .map(|n| {
                let n = n.to_string_lossy();
                n.trim_end_matches(".json").trim_end_matches(".rac").to_string()
            })
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// Keep the window title as "name* - ChorDAW".
    fn update_window_title(&mut self, ctx: &egui::Context) {
        let title = format!(
            "{}{} - ChorDAW",
            self.project_display_name(),
            if self.is_dirty() { "*" } else { "" }
        );
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// The 🎹 Piano toggle: docked in the bottom panel, or close the pop-out.
    pub fn toggle_piano(&mut self) {
        if self.show_piano {
            self.show_piano = false; // close the pop-out
        } else {
            self.bottom_keyboard = !self.bottom_keyboard;
        }
        self.sync_sequencer_visibility();
    }

    pub fn toggle_remote(&mut self) {
        self.show_remote = !self.show_remote;
        if self.show_remote {
            self.start_remote();
        }
    }

    pub fn export_wav_dialog(&mut self) {
        self.status_error = None;
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("WAV Audio", &["wav"])
            .set_file_name("export.wav")
            .save_file()
        {
            let sr = self.audio.sample_rate();
            match export_project_wav(
                &self.project,
                &self.custom_instruments,
                &path,
                sr,
                self.audio.master_volume,
                &self.audio.master_effects,
            ) {
                Ok(()) => {
                    self.status_message = Some(format!("Exported audio to {}", path.display()))
                }
                Err(e) => self.status_error = Some(e),
            }
        }
    }

    fn apply_saved_project(&mut self, saved: SavedProject) {
        self.project = saved.project;
        self.audio_bpm = self.project.bpm;
        self.history = None; // a freshly loaded project starts a new undo history
        self.custom_instruments = saved.custom_instruments;
        self.saved_drum_patterns = saved.drum_patterns;
        self.selected_pattern_index = 0;
        self.clear_sequencer_drafts();
        self.audio.master_volume = saved.master_volume;
        let master_fx = saved.master_effects;
        self.audio.master_effects = master_fx;
        self.current_track = 0;
        if self.current_track >= self.project.tracks.len() && !self.project.tracks.is_empty() {
            self.current_track = self.project.tracks.len() - 1;
        }

        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.master_volume = saved.master_volume;
            eng.master_effects = master_fx;
            for profile in crate::model::instrument::default_profiles() {
                eng.add_profile(profile);
            }
            for custom in &self.custom_instruments {
                eng.add_profile(InstrumentProfile::from_custom(custom));
            }
        }
        for profile in crate::model::instrument::default_profiles() {
            self.audio.add_profile(profile);
        }
        for custom in &self.custom_instruments.clone() {
            self.audio.add_profile(InstrumentProfile::from_custom(custom));
        }
        self.sync_instrument_to_track();
        self.migrate_tracks();
        self.stop_playback();
    }

    /// Chords go on melodic tracks only; explain otherwise.
    fn composition_target_ok(&mut self) -> bool {
        let melodic = self
            .project
            .tracks
            .get(self.current_track)
            .map(|t| !t.is_drum())
            .unwrap_or(false);
        if !melodic {
            self.status_message = None;
            self.status_error = Some("Select a melodic track to add chords.".to_string());
        }
        melodic && !self.clip_ops_blocked()
    }

    /// Add one chord, a whole bar long, at the playhead and move the playhead to the next
    /// bar, so clicking chords one after another builds a progression in order.
    pub fn insert_chord_from_roman(&mut self, symbol: &str, key: &Key) {
        let Some(chord) = resolve_chord(symbol, key) else { return };
        if !self.composition_target_ok() {
            return;
        }
        let bar = self.project.beats_per_bar().max(1.0);
        let at = self.project.playhead_beat;
        let voicing = chord.voicing();
        self.add_note_batch_clip(voicing.iter().map(|&p| (p, 0.0, bar, 0.8)).collect());
        self.name_selected_clip(chord.name());
        self.extend_project_to(at + bar);
        for &p in &voicing {
            self.play_note_at_preview(p, 0.7);
        }
        self.set_playhead(at + bar);
        self.status_error = None;
        self.status_message = Some(format!("Added {} ({symbol}) in {}", chord.name(), key.name()));
    }

    /// Add a whole progression (one bar per chord) as a single clip at the playhead,
    /// ready to loop.
    pub fn insert_progression(&mut self, name: &str, symbols: &[String], key: &Key) {
        let chords: Vec<_> = symbols.iter().filter_map(|s| resolve_chord(s, key)).collect();
        if chords.is_empty() || !self.composition_target_ok() {
            return;
        }
        let bar = self.project.beats_per_bar().max(1.0);
        let at = self.project.playhead_beat;
        let mut batch = Vec::new();
        for (i, chord) in chords.iter().enumerate() {
            for p in chord.voicing() {
                batch.push((p, i as f64 * bar, bar, 0.8));
            }
        }
        self.add_note_batch_clip(batch);
        self.name_selected_clip(format!("{name} in {}", key.name()));
        self.extend_project_to(at + chords.len() as f64 * bar);
        self.status_error = None;
        self.status_message = Some(format!(
            "Added {name} ({} bars). Turn on \"Loop clip\" in Track Controls to repeat it.",
            chords.len()
        ));
    }

    fn name_selected_clip(&mut self, name: String) {
        if let Some(ci) = self.selected_clip {
            if let Some(clip) = self.project.tracks.get_mut(self.current_track).and_then(|t| t.clips.get_mut(ci)) {
                clip.name = name;
            }
        }
    }

    /// Play a short preview of `pitch`; it stops by itself after about half a second.
    fn play_note_at_preview(&mut self, pitch: u8, velocity: f32) {
        let (instrument, track_filter) = self.current_track_playback_info();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.play_note_for_instrument(pitch, velocity, &instrument, track_filter);
        }
        self.preview_releases.retain(|&(p, _)| p != pitch);
        self.preview_releases
            .push((pitch, Instant::now() + std::time::Duration::from_millis(500)));
    }

    fn drum_clip_idx(&mut self, track_idx: usize, at_beat: f64) -> usize {
        let ci = self.clip_for_written_note(track_idx, at_beat, "Drums");
        if track_idx == self.current_track {
            self.selected_clip = Some(ci);
        }
        ci
    }

    fn find_drum_in_clip(
        track: &crate::model::Track,
        clip_idx: usize,
        pitch: u8,
        rel_beat: f64,
    ) -> Option<usize> {
        track.clips.get(clip_idx).and_then(|clip| {
            clip.notes.iter().position(|n| {
                n.pitch == pitch && (n.start_beat - rel_beat).abs() < 0.001
            })
        })
    }

    pub fn preview_drum(&mut self, kind: crate::model::DrumKind) {
        self.preview_drum_with_velocity(kind, 0.85);
    }

    pub fn preview_drum_with_velocity(&mut self, kind: crate::model::DrumKind, velocity: f32) {
        let pitch = kind.midi_pitch();
        let kit = self.drum_instrument_for(self.current_track);
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.play_note_for_instrument(pitch, velocity, &kit, 1.0);
        }
    }

    /// The drum kit a track plays (genre kit or the FreePats kit).
    fn drum_instrument_for(&self, track_idx: usize) -> InstrumentId {
        self.project
            .tracks
            .get(track_idx)
            .map(|t| t.instrument.clone())
            .filter(|i| i.is_drum_track())
            .unwrap_or(InstrumentId::Drums)
    }

    pub fn sequencer_context_active(&self) -> bool {
        self.show_drum_sequencer
            && self
                .project
                .tracks
                .get(self.current_track)
                .map(|t| t.is_drum())
                .unwrap_or(false)
    }

    pub fn sequencer_bar_start(&self) -> f64 {
        let bar = self.project.beats_per_bar();
        (self.project.playhead_beat / bar).floor() * bar
    }

    /// Load the sequencer grid for the current track: its unsaved draft if you left one
    /// there, otherwise the bar under the playhead as recorded on the track.
    pub fn refresh_sequencer_draft(&mut self) {
        self.stash_sequencer_draft();
        let track_idx = self.current_track;

        let (bar_start, draft) = match self.sequencer_stash.remove(&track_idx) {
            Some(stashed) => stashed,
            None => {
                let bar_start = self.sequencer_bar_start();
                (bar_start, self.sequencer_steps_on_track(track_idx, bar_start))
            }
        };
        self.sequencer_draft = draft;
        self.sequencer_draft_bar_start = bar_start;
        self.sequencer_draft_track = Some(track_idx);
        self.sequencer_loop_beat = 0.0;
        self.sequencer_preview_step = u8::MAX;
        self.sequencer_last_frame = Instant::now();
    }

    /// Throw away the current track's draft and load the playhead's bar from the track
    /// ("Reload bar", or after inserting a pattern).
    pub fn reload_sequencer_draft_from_track(&mut self) {
        self.sequencer_stash.remove(&self.current_track);
        if self.sequencer_draft_track == Some(self.current_track) {
            self.sequencer_draft_track = None;
        }
        self.refresh_sequencer_draft();
    }

    /// The steps already recorded on a track in the bar starting at `bar_start`.
    fn sequencer_steps_on_track(&self, track_idx: usize, bar_start: f64) -> Vec<(DrumKind, u8, f32)> {
        let beats_per_bar = self.project.beats_per_bar();
        let mut steps = Vec::new();
        if let Some(track) = self.project.tracks.get(track_idx) {
            for note in track.flat_notes() {
                let rel = note.start_beat - bar_start;
                if rel >= 0.0 && rel < beats_per_bar - 0.001 {
                    if let Some(drum) = DrumKind::from_midi_pitch(note.pitch) {
                        let step = beat_to_step(rel, beats_per_bar, SEQUENCER_STEPS);
                        steps.push((drum, step, note.velocity));
                    }
                }
            }
        }
        steps
    }

    /// Keep the draft of the track the sequencer is leaving if it differs from what's
    /// recorded there (typed in but not recorded or saved as a pattern yet).
    fn stash_sequencer_draft(&mut self) {
        let Some(track_idx) = self.sequencer_draft_track else { return };
        if track_idx >= self.project.tracks.len() {
            return;
        }
        let bar_start = self.sequencer_draft_bar_start;
        let key = |v: &[(DrumKind, u8, f32)]| {
            let mut k: Vec<(u8, u8, u32)> =
                v.iter().map(|&(d, s, vel)| (d as u8, s, vel.to_bits())).collect();
            k.sort_unstable();
            k
        };
        let recorded = self.sequencer_steps_on_track(track_idx, bar_start);
        if key(&self.sequencer_draft) == key(&recorded) {
            self.sequencer_stash.remove(&track_idx);
        } else {
            self.sequencer_stash
                .insert(track_idx, (bar_start, std::mem::take(&mut self.sequencer_draft)));
        }
    }

    fn clear_sequencer_drafts(&mut self) {
        self.sequencer_draft_track = None;
        self.sequencer_draft.clear();
        self.sequencer_stash.clear();
    }

    /// Show the step sequencer for drums: selects a drum track (adding one if there is
    /// none) and switches the bottom panel to the sequencer view.
    pub fn open_drum_sequencer(&mut self) {
        let on_drums = self
            .project
            .tracks
            .get(self.current_track)
            .map(|t| t.is_drum())
            .unwrap_or(false);
        if !on_drums {
            match self.project.tracks.iter().position(|t| t.is_drum()) {
                Some(i) => self.select_track(i),
                None => {
                    self.project.add_drum_track();
                    self.current_track = self.project.tracks.len() - 1;
                    self.sync_instrument_to_track();
                }
            }
        }
        self.drum_view_sequencer = true;
        self.sync_sequencer_visibility();
    }

    pub fn close_drum_sequencer(&mut self) {
        self.sequencer_popped_out = false;
        self.drum_view_sequencer = false;
        self.sync_sequencer_visibility();
    }

    /// The sequencer is visible when a drum track is selected and its view is the
    /// sequencer (docked) or it's popped out. Entering/leaving refreshes or stops it.
    pub fn sync_sequencer_visibility(&mut self) {
        let on_drums = self
            .project
            .tracks
            .get(self.current_track)
            .map(|t| t.is_drum())
            .unwrap_or(false);
        let docked = self.drum_view_sequencer
            && !self.bottom_keyboard
            && !self.dj_docked()
            && !self.bottom_collapsed;
        let visible = on_drums && (docked || self.sequencer_popped_out);
        if visible && !self.show_drum_sequencer {
            self.show_drum_sequencer = true;
            // Don't start looping on its own just because a drum track was selected.
            self.sequencer_running = false;
            self.refresh_sequencer_draft();
        } else if !visible && self.show_drum_sequencer {
            self.show_drum_sequencer = false;
            self.sequencer_running = false;
        }
    }

    pub fn toggle_sequencer_run(&mut self) {
        self.sequencer_running = !self.sequencer_running;
        if self.sequencer_running {
            self.sequencer_last_frame = Instant::now();
            self.sequencer_preview_step = u8::MAX;
        }
    }

    pub fn sequencer_draft_hit(&self, drum: DrumKind, step: u8) -> Option<f32> {
        self.sequencer_draft
            .iter()
            .find(|(d, s, _)| *d == drum && *s == step)
            .map(|(_, _, v)| *v)
    }

    fn ensure_sequencer_recording_clip(&mut self) -> Option<(usize, usize)> {
        let track_idx = self.current_track;
        let bar_start = self.sequencer_draft_bar_start;
        let beats_per_bar = self.project.beats_per_bar();

        if self.recording_clip.is_none() {
            let clip_idx = self.create_clip(track_idx, "Recording…", bar_start);
            if let Some(clip) = self
                .project
                .tracks
                .get_mut(track_idx)
                .and_then(|t| t.clips.get_mut(clip_idx))
            {
                clip.content_length = beats_per_bar;
                clip.source_length = beats_per_bar;
            }
            self.recording_clip = Some((track_idx, clip_idx));
            self.selected_clip = Some(clip_idx);
        }

        self.flush_sequencer_draft_to_recording_clip();
        self.recording_clip
    }

    fn flush_sequencer_draft_to_recording_clip(&mut self) {
        let Some((track_idx, clip_idx)) = self.recording_clip else {
            return;
        };
        let beats_per_bar = self.project.beats_per_bar();
        let steps = SEQUENCER_STEPS;
        let draft = self.sequencer_draft.clone();

        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            if let Some(clip) = track.clips.get_mut(clip_idx) {
                clip.notes.clear();
                for (drum, step, velocity) in draft {
                    let rel = step_to_beat(step, beats_per_bar, steps);
                    let mut note = Note::new(drum.midi_pitch(), rel, 0.25);
                    note.velocity = velocity;
                    clip.notes.push(note);
                }
                clip.recompute_bounds();
            }
        }
    }

    fn sync_sequencer_step_to_recording_clip(
        &mut self,
        drum: DrumKind,
        step: u8,
        beats_per_bar: f64,
        steps: u8,
        velocity: Option<f32>,
    ) {
        let Some((track_idx, clip_idx)) = self.recording_clip else {
            return;
        };
        let rel = step_to_beat(step, beats_per_bar, steps);
        let pitch = drum.midi_pitch();

        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            let pos = track.clips.get(clip_idx).and_then(|clip| {
                clip.notes
                    .iter()
                    .position(|n| n.pitch == pitch && (n.start_beat - rel).abs() < 0.001)
            });
            if let Some(clip) = track.clips.get_mut(clip_idx) {
                if let Some(pos) = pos {
                    clip.notes.remove(pos);
                } else if let Some(vel) = velocity {
                    let mut note = Note::new(pitch, rel, 0.25);
                    note.velocity = vel;
                    clip.notes.push(note);
                }
                clip.recompute_bounds();
            }
        }
    }

    pub fn update_sequencer_preview(&mut self) {
        if !self.sequencer_running || !self.show_drum_sequencer {
            return;
        }
        let track_idx = self.current_track;
        let Some(track) = self.project.tracks.get(track_idx) else {
            return;
        };
        if !track.is_drum() || track.muted {
            return;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.sequencer_last_frame).as_secs_f64();
        self.sequencer_last_frame = now;

        let beats_per_bar = self.project.beats_per_bar();
        let steps = SEQUENCER_STEPS;
        let step_duration = beats_per_bar / steps as f64;

        let prev_beat = self.sequencer_loop_beat;
        self.sequencer_loop_beat += dt * self.project.beats_per_second();
        if self.sequencer_loop_beat >= beats_per_bar {
            self.sequencer_loop_beat -= beats_per_bar;
            self.sequencer_preview_step = u8::MAX;
        }

        let prev_step = (prev_beat / step_duration).floor() as u8 % steps;
        let curr_step = (self.sequencer_loop_beat / step_duration).floor() as u8 % steps;

        if curr_step != prev_step || self.sequencer_loop_beat < prev_beat {
            self.trigger_sequencer_step(curr_step);
        }
    }

    fn trigger_sequencer_step(&mut self, step: u8) {
        if step == self.sequencer_preview_step {
            return;
        }
        self.sequencer_preview_step = step;

        let hits: Vec<(DrumKind, f32)> = self
            .sequencer_draft
            .iter()
            .filter(|(_, s, _)| *s == step)
            .map(|(d, _, v)| (*d, *v))
            .collect();

        for (drum, velocity) in hits {
            self.preview_drum_with_velocity(drum, velocity);
        }
    }

    pub fn toggle_drum_step(
        &mut self,
        track_idx: usize,
        drum: crate::model::DrumKind,
        step: u8,
        beats_per_bar: f64,
        steps: u8,
        accent: bool,
    ) {
        let existing = self.sequencer_draft_hit(drum, step);
        let velocity = if accent { 1.0 } else { 0.72 };

        if existing.is_some() {
            self.sequencer_draft
                .retain(|(d, s, _)| !(*d == drum && *s == step));
            if self.recording {
                self.sync_sequencer_step_to_recording_clip(drum, step, beats_per_bar, steps, None);
            }
        } else {
            self.sequencer_draft.push((drum, step, velocity));
            self.preview_drum_with_velocity(drum, velocity);
            if self.recording {
                self.sync_sequencer_step_to_recording_clip(
                    drum,
                    step,
                    beats_per_bar,
                    steps,
                    Some(velocity),
                );
            }
        }

        let _ = track_idx;
    }

    pub fn clear_drum_step(
        &mut self,
        track_idx: usize,
        drum: crate::model::DrumKind,
        step: u8,
        beats_per_bar: f64,
        steps: u8,
    ) {
        self.sequencer_draft
            .retain(|(d, s, _)| !(*d == drum && *s == step));
        if self.recording {
            self.sync_sequencer_step_to_recording_clip(drum, step, beats_per_bar, steps, None);
        }
        let _ = track_idx;
    }

    pub fn clear_drum_pattern(&mut self, track_idx: usize) {
        self.sequencer_draft.clear();
        if self.recording {
            if let Some((ti, clip_idx)) = self.recording_clip {
                if ti == track_idx {
                    if let Some(clip) = self
                        .project
                        .tracks
                        .get_mut(track_idx)
                        .and_then(|t| t.clips.get_mut(clip_idx))
                    {
                        clip.notes.clear();
                        clip.recompute_bounds();
                    }
                }
            }
        }
    }

    pub fn toggle_drum_hit_at_beat(
        &mut self,
        track_idx: usize,
        drum: crate::model::DrumKind,
        beat: f64,
        accent: bool,
    ) {
        let beat = (beat * 4.0).round() / 4.0;
        let pitch = drum.midi_pitch();
        let kit = self.drum_instrument_for(track_idx);
        let clip_idx = self.drum_clip_idx(track_idx, beat);
        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            let rel = beat
                - track
                    .clips
                    .get(clip_idx)
                    .map(|c| c.origin())
                    .unwrap_or(beat);
            if let Some(pos) = Self::find_drum_in_clip(track, clip_idx, pitch, rel) {
                if let Some(clip) = track.clips.get_mut(clip_idx) {
                    clip.notes.remove(pos);
                    clip.recompute_bounds();
                }
            } else {
                let velocity = if accent { 1.0 } else { 0.72 };
                let mut note = Note::new(pitch, rel.max(0.0), 0.25);
                note.velocity = velocity;
                track.add_note_to_clip(clip_idx, note);
                if let Ok(mut eng) = self.audio_engine.lock() {
                    eng.play_note_for_instrument(pitch, velocity, &kit, 1.0);
                }
            }
        }
    }

    pub fn delete_selected_note(&mut self) {
        if let Some((clip_idx, note_idx)) = self.selected_note {
            if let Some(track) = self.project.tracks.get_mut(self.current_track) {
                if let Some(clip) = track.clips.get_mut(clip_idx) {
                    if note_idx < clip.notes.len() {
                        clip.notes.remove(note_idx);
                        clip.recompute_bounds();
                        self.selected_note = None;
                    }
                }
            }
        }
    }

    pub fn section_select_click(&mut self, beat: f64) {
        if let Some(start) = self.section_select_drag {
            let (s, e) = if beat >= start {
                (start, beat)
            } else {
                (beat, start)
            };
            self.section_range = Some((s, e));
            self.section_select_drag = None;
        } else {
            self.section_select_drag = Some(beat);
        }
    }

    pub fn apply_section_range_drag(&mut self, start_beat: f64, end_beat: f64) {
        let (s, e) = if end_beat >= start_beat {
            (start_beat, end_beat)
        } else {
            (end_beat, start_beat)
        };
        if (e - s).abs() > 0.01 {
            self.section_range = Some((s.max(0.0), e));
        }
    }

    pub fn set_clip_loop_from_section(&mut self, track_idx: usize, clip_idx: usize) {
        if let Some((s, e)) = self.section_range {
            if let Some(clip) = self
                .project
                .tracks
                .get_mut(track_idx)
                .and_then(|t| t.clips.get_mut(clip_idx))
            {
                let origin = clip.origin();
                let rel_start = (s - origin).max(0.0);
                let rel_end = (e - origin).max(rel_start + 0.25);
                clip.trim_start = rel_start;
                clip.start_beat = origin + rel_start;
                clip.trim_end = (clip.source_length - rel_end).max(0.0);
                clip.content_length = clip.source_length;
                clip.loop_enabled = true;
                clip.loop_end_beat = clip.start_beat + clip.visible_length() * 2.0;
            }
        }
    }

    pub fn toggle_selected_clip_loop(&mut self) {
        if let (Some(track), Some(clip_idx)) = (
            self.project.tracks.get_mut(self.current_track),
            self.selected_clip,
        ) {
            if let Some(clip) = track.clips.get_mut(clip_idx) {
                clip.loop_enabled = !clip.loop_enabled;
                if clip.loop_enabled {
                    clip.loop_end_beat = clip.start_beat + clip.visible_length() * 2.0;
                }
            }
        }
    }

    pub fn set_track_loop_from_section(&mut self, track_idx: usize) {
        if let Some(clip_idx) = self.selected_clip {
            self.set_clip_loop_from_section(track_idx, clip_idx);
        }
    }

    pub fn save_drum_pattern(&mut self, track_idx: usize) {
        let beats_per_bar = self.project.beats_per_bar();
        let steps = SEQUENCER_STEPS;
        let name = if self.drum_pattern_name_input.trim().is_empty() {
            format!("Pattern {}", self.saved_drum_patterns.len() + 1)
        } else {
            self.drum_pattern_name_input.trim().to_string()
        };
        let notes: Vec<Note> = self
            .sequencer_draft
            .iter()
            .map(|(drum, step, velocity)| {
                let mut note = Note::new(
                    drum.midi_pitch(),
                    step_to_beat(*step, beats_per_bar, steps),
                    0.25,
                );
                note.velocity = *velocity;
                note
            })
            .collect();
        let pattern = SavedDrumPattern { name: name.clone(), notes };
        self.saved_drum_patterns.push(pattern);
        self.selected_pattern_index = self.saved_drum_patterns.len().saturating_sub(1);
        self.status_message = Some(format!("Saved drum pattern \"{}\"", name));
        self.drum_pattern_name_input =
            format!("Pattern {}", self.saved_drum_patterns.len() + 1);
        let _ = track_idx;
    }

    pub fn insert_drum_pattern(&mut self, track_idx: usize, pattern_idx: usize, at_beat: f64) {
        let Some(pattern) = self.saved_drum_patterns.get(pattern_idx).cloned() else {
            return;
        };
        let clip_idx = self.create_clip(track_idx, &pattern.name, at_beat);
        if let Some(track) = self.project.tracks.get_mut(track_idx) {
            for note in pattern.notes {
                track.add_note_to_clip(clip_idx, note);
            }
            self.status_message = Some(format!(
                "Inserted \"{}\" at beat {:.1}",
                pattern.name, at_beat
            ));
        }
    }
}

// ---- Audio clips: import, recording, playback ----------------------------------------

impl DAWApp {
    pub fn current_track_is_audio(&self) -> bool {
        self.project.tracks.get(self.current_track).map(|t| t.is_audio_track()).unwrap_or(false)
    }

    /// Where a sound added "here" goes: the selected track unless it's a drum track.
    pub fn audio_target_for_current(&self) -> AudioTarget {
        match self.project.tracks.get(self.current_track) {
            Some(t) if !t.is_drum() => AudioTarget::Track(self.current_track),
            _ => AudioTarget::NewTrack,
        }
    }

    /// Add a voice / audio track at the bottom and select it.
    pub fn add_audio_track(&mut self) -> usize {
        self.project.add_audio_track();
        let idx = self.project.tracks.len() - 1;
        self.select_track(idx);
        self.selected_clip = None;
        self.bottom_keyboard = false;
        self.sync_sequencer_visibility();
        idx
    }

    /// Pick sound files and import them (onto `target`, at the playhead).
    pub fn import_audio_dialog(&mut self, target: AudioTarget) {
        let picked = rfd::FileDialog::new()
            .set_title("Import audio")
            .add_filter("Audio", crate::library::audio_files::AUDIO_EXTENSIONS)
            .pick_files();
        if let Some(paths) = picked {
            self.import_audio_paths(paths, target, self.project.playhead_beat);
        }
    }

    /// Decode and store sound files on a background thread; they become clips (one
    /// after another from `at_beat`) when ready.
    pub fn import_audio_paths(&mut self, paths: Vec<std::path::PathBuf>, target: AudioTarget, at_beat: f64) {
        use crate::library::audio_files;
        let (audio, other): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| audio_files::is_audio_path(p));
        if let Some(p) = other.first() {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            self.status_message = None;
            self.status_error = Some(if ext == "mid" || ext == "midi" {
                "MIDI files can't be imported yet (it's on the to-do list).".to_string()
            } else {
                format!(
                    "Can't import {} — supported audio: {}",
                    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    audio_files::AUDIO_EXTENSIONS.join(", ")
                )
            });
        }
        if audio.is_empty() {
            return;
        }
        let rate = self.audio.sample_rate();
        let tx = self.audio_import_tx.clone();
        self.audio_imports_pending += 1;
        self.status_error = None;
        self.status_message = Some(format!(
            "Importing {} sound file{}…",
            audio.len(),
            if audio.len() == 1 { "" } else { "s" }
        ));
        std::thread::spawn(move || {
            let results = audio
                .iter()
                .map(|p| {
                    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Audio".into());
                    audio_files::import_file(p, rate)
                        .map(|stored| ImportedSound { name: name.clone(), stored, credit: None })
                        .map_err(|e| format!("{name}: {e}"))
                })
                .collect();
            let _ = tx.send(AudioImportJob { target, at_beat, results });
        });
    }

    fn poll_audio_imports(&mut self) {
        while let Ok(job) = self.audio_import_rx.try_recv() {
            self.audio_imports_pending = self.audio_imports_pending.saturating_sub(1);
            let mut at = job.at_beat;
            let mut target = job.target;
            let mut added = 0;
            let mut errors = Vec::new();
            for r in job.results {
                match r {
                    Ok(sound) => {
                        if let Some(track) = self.add_audio_clip(sound, target, at) {
                            added += 1;
                            if job.target != AudioTarget::NewTrack {
                                // More files on the same track follow each other.
                                target = AudioTarget::Track(track);
                                if let Some(end) = self.project.tracks[track]
                                    .clips
                                    .iter()
                                    .filter(|c| c.is_audio())
                                    .map(|c| c.timeline_end())
                                    .filter(|&e| e > at)
                                    .reduce(f64::max)
                                {
                                    at = end;
                                }
                            }
                        }
                    }
                    Err(e) => errors.push(e),
                }
            }
            if errors.is_empty() {
                self.status_error = None;
                self.status_message = Some(format!("Added {added} audio clip{}", if added == 1 { "" } else { "s" }));
            } else {
                self.status_message = None;
                self.status_error = Some(format!("Couldn't import: {}", errors.join("; ")));
            }
        }
    }

    /// Put a stored sound on the timeline as a clip. Returns the track it went on.
    pub fn add_audio_clip(&mut self, sound: ImportedSound, target: AudioTarget, at_beat: f64) -> Option<usize> {
        if self.recording || self.count_in_target.is_some() {
            self.status_error = Some("Stop recording first.".to_string());
            return None;
        }
        let track_idx = match target {
            AudioTarget::Track(i) if self.project.tracks.get(i).map(|t| !t.is_drum()).unwrap_or(false) => i,
            _ => self.add_audio_track(),
        };
        let source = crate::model::AudioSource {
            file: sound.stored.path.to_string_lossy().to_string(),
            duration_secs: sound.stored.duration_secs,
            gain: 1.0,
            credit: sound.credit,
        };
        let id = self.next_clip_id;
        self.next_clip_id += 1;
        let clip = NoteClip::new_audio(id, sound.name, at_beat.max(0.0), source, self.project.beats_per_second());
        let end = clip.timeline_end();
        self.project.tracks[track_idx].add_clip(clip);
        self.extend_project_to(end);
        self.select_track(track_idx);
        self.selected_clip_ids.clear();
        self.selected_clip = self.project.tracks[track_idx].clips.iter().position(|c| c.id == id);
        self.stop_playback_notes(); // lets the new clip start if the playhead is inside it
        Some(track_idx)
    }

    /// Stop the voice take: save what the microphone heard and add it as a clip.
    fn finish_audio_take(&mut self) {
        let Some((track, start)) = self.audio_take.take() else { return };
        let Some(mic) = self.mic.take() else { return };
        let data = mic.stop();
        let rate = mic.sample_rate;
        drop(mic);
        if (data.len() as f32) < rate * 0.05 {
            self.status_error = Some("The take was empty (no sound from the microphone).".to_string());
            return;
        }
        let n = self.project.tracks.get(track).map(|t| t.clips.len() + 1).unwrap_or(1);
        let name = format!("Take {n}");
        match crate::library::audio_files::store(&name, &data, rate, self.audio.sample_rate()) {
            Ok(stored) => {
                // `recording` is still set while the take closes; add the clip directly.
                let source = crate::model::AudioSource {
                    file: stored.path.to_string_lossy().to_string(),
                    duration_secs: stored.duration_secs,
                    gain: 1.0,
                    credit: None,
                };
                let id = self.next_clip_id;
                self.next_clip_id += 1;
                let clip = NoteClip::new_audio(id, name, start, source, self.project.beats_per_second());
                let end = clip.timeline_end();
                if let Some(t) = self.project.tracks.get_mut(track) {
                    t.add_clip(clip);
                    if track == self.current_track {
                        self.selected_clip_ids.clear();
                        self.selected_clip = t.clips.iter().position(|c| c.id == id);
                    }
                }
                self.extend_project_to(end);
                // Don't replay the take on top of itself straight away.
                let k = (track, id, 0);
                self.audio_passes_started.insert(k);
                self.status_message = Some(format!("Recorded {:.1} s", stored.duration_secs));
            }
            Err(e) => self.status_error = Some(format!("Couldn't save the recording: {e}")),
        }
    }

    /// Start audio clips the playhead has entered (from where it is in them, so
    /// starting playback mid-clip works).
    fn play_audio_clips(&mut self, beat: f64) {
        let rate = self.audio.sample_rate();
        let bps = self.project.beats_per_second();
        let Ok(mut eng) = self.audio_engine.lock() else { return };
        for (ti, track) in self.project.tracks.iter().enumerate() {
            if track.muted {
                continue;
            }
            for clip in &track.clips {
                let Some(src) = &clip.audio else { continue };
                let Some((pass, from, to)) = clip.audio_position(beat, bps) else { continue };
                let key = (ti, clip.id, pass);
                if self.audio_passes_started.contains(&key) {
                    continue;
                }
                // Still loading: try again next frame (it then starts mid-clip).
                let Some(loaded) = crate::library::audio_files::get(&src.file, rate) else { continue };
                let start = (from * rate as f64) as usize;
                let end = (to * rate as f64).ceil() as usize;
                if eng.play_track_audio(ti, loaded.data.clone(), start, end, src.gain) {
                    self.audio_passes_started.insert(key);
                }
            }
        }
    }

    /// Files dropped on the window: onto the track row under the pointer (at that beat,
    /// on the grid), else onto new audio tracks at the playhead.
    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let (dropped, pos) = ctx.input(|i| {
            (
                i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        if dropped.is_empty() {
            return;
        }
        let row = pos.and_then(|p| self.timeline_drop_rows.iter().find(|(_, r)| r.contains(p)).copied());
        match (row, self.timeline_grid_origin_x, pos) {
            (Some((track, _)), Some(origin), Some(p)) => {
                let raw = crate::ui::grid::beat_from_x(self, p.x, origin).max(0.0);
                let g = crate::ui::grid::grid_subdivision_beats(self.timeline_zoom);
                let beat = (raw / g).round() * g;
                self.import_audio_paths(dropped, AudioTarget::Track(track), beat);
            }
            _ => self.import_audio_paths(dropped, AudioTarget::NewTrack, self.project.playhead_beat),
        }
    }
}

impl eframe::App for DAWApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.window_title.is_empty() {
            // First frame: whatever start-up migration did isn't an unsaved change.
            self.saved_snapshot = self.project.clone();
        }
        self.check_audio_device();
        self.history_tick(ctx);
        self.release_due_previews();
        crate::ui::menu_bar::handle_file_shortcuts(self, ctx);
        self.update_window_title(ctx);
        self.sync_sequencer_visibility();
        self.preload_track_library_instruments();
        if (self.project.bpm - self.audio_bpm).abs() > 1e-6 {
            self.project.refit_audio_clips(self.audio_bpm);
            self.audio_bpm = self.project.bpm;
        }
        self.poll_audio_imports();
        self.handle_dropped_files(ctx);
        self.update_playback();
        self.update_count_in();
        self.update_metronome();
        self.update_recording_live();
        self.update_sequencer_preview();
        self.dj_frame();
        let (live_instrument, live_filter) = self.current_track_playback_info();
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.master_volume = self.audio.master_volume;
            eng.master_effects = self.audio.master_effects.clone();
            eng.live_instrument = live_instrument;
            eng.live_filter = live_filter;
            eng.velocity_curve = self.velocity_curve;
        }
        self.process_remote_events();
        crate::ui::instrument_designer::tick_preview(self);
        self.handle_transport_shortcuts(ctx);
        if self.bottom_keyboard || self.show_piano {
            crate::ui::piano_keyboard_input(self, ctx);
        } else if !self.keyboard_held_notes.is_empty() {
            // Piano hidden mid-press: don't leave notes hanging.
            for pitch in std::mem::take(&mut self.keyboard_held_notes) {
                self.release_note(pitch);
            }
        }
        ctx.request_repaint();

        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            crate::ui::menu_bar::show_menu_bar(self, ui);
        });
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            crate::ui::show_transport(self, ui);
        });
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            crate::ui::menu_bar::show_status_bar(self, ui);
        });

        egui::SidePanel::left("track_panel")
            .resizable(true)
            .min_width(220.0)
            .show(ctx, |ui| {
                crate::ui::show_track_panel(self, ui);
            });

        if self.show_composition {
            egui::SidePanel::right("composition_panel")
                .resizable(true)
                .min_width(280.0)
                .default_width(320.0)
                .show(ctx, |ui| {
                    crate::ui::show_composition_panel(self, ui);
                });
        }

        if self.show_instrument_designer {
            let mut show = self.show_instrument_designer;
            egui::Window::new("AI Instrument Designer")
                .open(&mut show)
                .default_size([680.0, 720.0])
                .show(ctx, |ui| {
                    crate::ui::show_instrument_designer(self, ui);
                });
            self.show_instrument_designer = show;
        }

        self.show_piano_window(ctx);
        crate::ui::show_delete_track_confirm(self, ctx);
        crate::ui::menu_bar::show_unsaved_prompt(self, ctx);
        crate::ui::library_panel::show_library_window(self, ctx);
        crate::ui::sound_browser::show_sound_browser_window(self, ctx);

        if self.show_remote {
            let mut show = self.show_remote;
            egui::Window::new("📱 Remote Keyboard")
                .open(&mut show)
                .default_size([460.0, 560.0])
                .show(ctx, |ui| {
                    crate::ui::show_remote_panel(self, ui);
                });
            self.show_remote = show;
        }

        // Only when popped out; normally the sequencer is docked in the bottom panel.
        if self.sequencer_popped_out && self.show_drum_sequencer {
            let mut show = true;
            egui::Window::new("Beat Sequencer")
                .open(&mut show)
                .default_size([620.0, 420.0])
                .show(ctx, |ui| {
                    crate::ui::show_drum_sequencer(self, ui);
                });
            if !show {
                // Closing the window docks it back into the bottom panel.
                self.sequencer_popped_out = false;
                self.drum_view_sequencer = true;
            }
        }


        if self.show_options {
            let mut show = self.show_options;
            egui::Window::new("Options")
                .open(&mut show)
                .default_size([320.0, 180.0])
                .show(ctx, |ui| {
                    crate::ui::show_options(self, ui, ctx);
                });
            self.show_options = show;
        }

        if self.show_user_guide {
            if !self.guide_marked_seen {
                self.guide_marked_seen = true;
                let _ = crate::library::mark_guide_seen();
            }
            let mut show = self.show_user_guide;
            egui::Window::new("User Guide")
                .open(&mut show)
                .default_size([420.0, 520.0])
                .show(ctx, |ui| {
                    crate::ui::show_user_guide(self, ui);
                });
            self.show_user_guide = show;
        }

        if self.show_dj_panel && self.dj.popped_out {
            let mut open = true;
            egui::Window::new("DJ Mode")
                .open(&mut open)
                .default_size([1100.0, 420.0])
                .show(ctx, |ui| {
                    crate::ui::show_dj_mode(self, ui);
                });
            if !open {
                // Closing the window docks DJ mode back into the bottom panel.
                self.dj.popped_out = false;
                self.bottom_keyboard = false;
                self.sync_sequencer_visibility();
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical(|ui| {
                show_timeline_section(self, ui);
                ui.separator();
                crate::ui::show_piano_roll_detail(self, ui);
            });
        });
    }
}

fn show_timeline_section(app: &mut DAWApp, ui: &mut egui::Ui) {
    // Reserve the whole bottom panel: its header rows (title, zoom, hint ≈ 100 px) plus the
    // roll itself, so the lowest piano-roll rows don't run off the bottom of the window.
    let bottom = if app.bottom_collapsed {
        crate::ui::COLLAPSED_BAR_HEIGHT
    } else if app.dj_docked() {
        crate::ui::DJ_PANEL_HEIGHT + 34.0
    } else {
        crate::ui::constants::PIANO_ROLL_PANEL_HEIGHT + 100.0
    };
    let available = ui.available_height() - bottom;
    egui::ScrollArea::vertical()
        .max_height(available.max(120.0))
        .show(ui, |ui| {
            crate::ui::show_multi_track_timeline(app, ui);
        });
}

impl DAWApp {
    pub fn show_piano_window(&mut self, ctx: &egui::Context) {
        crate::ui::show_piano_window(self, ctx);
    }
}


/// Identifies one scheduled note-on during playback: (track, clip, trigger time in
/// thousandths of a beat, pitch).
pub type PlaybackEventKey = (usize, usize, i64, u8);

/// A plain tuple, so every (track, clip, time, pitch) is distinct. This used to be packed
/// into a u32 with overlapping bit fields (the pitch landed on top of the time bits), so
/// a later loop repeat could collide with a note that had already played and be skipped.
fn playback_event_key(track_idx: usize, clip_idx: usize, trigger_beat: f64, pitch: u8) -> PlaybackEventKey {
    (track_idx, clip_idx, (trigger_beat * 1000.0).round() as i64, pitch)
}

/// Ask the default output device for its sample rate without opening a stream.
fn probe_output_sample_rate() -> Option<f32> {
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    Some(config.sample_rate().0 as f32)
}

impl DAWApp {
    /// Every instrument the user can pick, grouped for menus (desktop and phone).
    pub fn instrument_choices(&self) -> Vec<(String, InstrumentId)> {
        let mut out = Vec::new();
        for &genre in Genre::all() {
            for &p in GenrePreset::all().iter().filter(|p| p.genre() == genre) {
                out.push((genre.label().to_string(), InstrumentId::Preset(p)));
            }
            for &k in DrumKit::all().iter().filter(|k| k.genre() == genre) {
                out.push((genre.label().to_string(), InstrumentId::Kit(k)));
            }
            if genre == Genre::Classical {
                out.push((genre.label().to_string(), InstrumentId::Piano));
                out.push((genre.label().to_string(), InstrumentId::Harp));
            }
        }
        for &kind in SampleKind::all() {
            if matches!(kind, SampleKind::Piano | SampleKind::Harp) {
                continue;
            }
            out.push(("Sampled".to_string(), InstrumentId::from_sample_kind(kind)));
        }
        out.push(("Sampled".to_string(), InstrumentId::Drums));
        for c in &self.custom_instruments {
            out.push(("My Instruments".to_string(), InstrumentId::Custom(c.name.clone())));
        }
        // Library instruments: pack instruments grouped by pack, the rest together.
        let mut library = crate::library::list();
        library.sort_by_key(|i| i.pack.is_some());
        for inst in library {
            let group = match &inst.pack {
                Some(p) => format!("Pack: {p}"),
                None => "Sample library".to_string(),
            };
            let id = if inst.is_kit() { InstrumentId::SampleKit(inst.name) } else { InstrumentId::Sampled(inst.name) };
            out.push((group, id));
        }
        out
    }

    /// Instruments that can go on track `idx`: drum tracks take only drum kits and melodic
    /// tracks only melodic instruments. Swapping across would reinterpret the notes (a drum
    /// pattern becomes random pitches) and swap the step sequencer for the piano roll.
    pub fn instrument_fits_track(&self, idx: usize, instrument: &InstrumentId) -> bool {
        self.project
            .tracks
            .get(idx)
            .map(|t| t.is_drum() == instrument.is_drum_track())
            .unwrap_or(false)
    }

    /// Like [`Self::instrument_fits_track`] for the selected track; explains a refusal in the
    /// status bar.
    fn instrument_fits_current_track(&mut self, instrument: &InstrumentId) -> bool {
        if self.instrument_fits_track(self.current_track, instrument) {
            return true;
        }
        let drum = self
            .project
            .tracks
            .get(self.current_track)
            .map(|t| t.is_drum())
            .unwrap_or(false);
        self.status_message = None;
        self.status_error = Some(if drum {
            format!(
                "Drum tracks can only use drum kits. Add a melodic track for {}.",
                instrument.label()
            )
        } else {
            format!(
                "{} is a drum kit. Add a drum track to use it.",
                instrument.label()
            )
        });
        false
    }

    /// Put an instrument on the selected track (from any picker, or a remote device).
    /// Returns false (and leaves the track alone) if the instrument is the wrong kind.
    pub fn set_track_instrument(&mut self, instrument: InstrumentId) -> bool {
        if !self.instrument_fits_current_track(&instrument) {
            return false;
        }
        // Load a library instrument's samples now, so the first notes after switching
        // don't play on the fallback piano while they load in the background.
        if let InstrumentId::Sampled(name) = &instrument {
            self.ensure_library_loaded(name);
        }
        if let InstrumentId::SampleKit(name) = &instrument {
            if let Ok(rate) = self.audio_engine.lock().map(|e| e.sample_rate()) {
                crate::library::load_kit_blocking(name, rate);
            }
        }
        if let Some(track) = self.project.tracks.get_mut(self.current_track) {
            track.instrument = instrument;
        }
        self.status_error = None;
        self.sync_instrument_to_track();
        true
    }

    /// Load a library instrument's samples right away (blocking, outside the audio lock).
    pub fn ensure_library_loaded(&self, name: &str) {
        let rate = self.audio_engine.lock().map(|e| e.sample_rate()).ok();
        if let Some(rate) = rate {
            crate::library::load_blocking(name, rate);
        }
    }

    /// Start loading every library instrument the tracks use (no-op once cached), so
    /// opened projects and undo/redo don't play their first notes on the fallback piano.
    fn preload_track_library_instruments(&self) {
        let rate = match self.audio_engine.lock() {
            Ok(e) => e.sample_rate(),
            Err(_) => return,
        };
        for track in &self.project.tracks {
            match &track.instrument {
                InstrumentId::Sampled(name) => {
                    let _ = crate::library::zones(name, rate);
                }
                InstrumentId::SampleKit(name) => {
                    let _ = crate::library::kit_sounds(name, rate);
                }
                _ => {}
            }
        }
    }

    pub fn start_remote(&mut self) {
        if self.remote.is_some() {
            return;
        }
        match RemoteServer::start(
            self.audio_engine.clone(),
            crate::remote::DEFAULT_HTTP_PORT,
            crate::remote::DEFAULT_HTTPS_PORT,
        ) {
            Ok(server) => {
                server.set_curve(self.velocity_curve);
                server.set_chain(self.remote_chain, self.remote_chain_start);
                self.remote = Some(server);
                self.remote_error = None;
            }
            Err(e) => self.remote_error = Some(e),
        }
    }

    pub fn stop_remote(&mut self) {
        if let Some(server) = self.remote.take() {
            server.stop();
        }
        let held: Vec<u8> = self.remote_held.keys().copied().collect();
        for pitch in held {
            self.remote_note_off(pitch);
        }
    }

    fn remote_note_off(&mut self, pitch: u8) {
        if let Some(state) = self.remote_held.remove(&pitch) {
            self.finish_recorded_note(pitch, state);
        }
    }

    /// Notes from phones were already played by the network thread; here we only record
    /// them, light up keys, and keep menus in sync.
    fn process_remote_events(&mut self) {
        let Some(server) = &self.remote else { return };
        let events = server.poll_events();
        let choices: Vec<(String, InstrumentId)> = self
            .instrument_choices()
            .into_iter()
            .filter(|(_, id)| self.instrument_fits_track(self.current_track, id))
            .collect();
        let current = self.current_instrument_name();
        let seq_snapshot = self.seq_remote_snapshot();
        if let Some(server) = &self.remote {
            server.set_instruments(
                choices
                    .iter()
                    .map(|(group, id)| InstrumentChoice {
                        group: group.clone(),
                        name: id.label(),
                    })
                    .collect(),
                &current,
            );
            server.set_curve(self.velocity_curve);
            let (state, beats) = match self.count_in_beats_left() {
                Some(b) => ("count", b),
                None if self.recording => ("rec", 0),
                None => ("off", 0),
            };
            server.set_record_state(state, beats);
            server.set_dj_state(self.dj_remote_snapshot());
            server.set_seq_state(seq_snapshot);
            let levels: Vec<f32> = (0..crate::model::DJ_CHANNELS)
                .map(|ch| {
                    self.project
                        .track_on_channel(ch)
                        .and_then(|i| self.dj.levels.get(i).copied())
                        .unwrap_or(0.0)
                })
                .collect();
            server.set_meters(levels, self.dj.master_level);
        }
        for event in events {
            match event {
                RemoteEvent::NoteOn { pitch, velocity, at, .. } => {
                    if let Some(old) = self.remote_held.remove(&pitch) {
                        self.finish_recorded_note(pitch, old);
                    }
                    let state = self.start_recorded_note(pitch, velocity, at);
                    self.remote_held.insert(pitch, state);
                }
                RemoteEvent::NoteOff { pitch, .. } => self.remote_note_off(pitch),
                RemoteEvent::SelectInstrument(label) => {
                    let id = InstrumentId::from_label(&label);
                    let known = choices.iter().any(|(_, c)| *c == id);
                    if known && self.set_track_instrument(id) {
                        self.status_message = Some(format!("Remote: switched to {}", label));
                    }
                }
                RemoteEvent::SetCurve(curve) => self.velocity_curve = curve,
                RemoteEvent::Record(on) => {
                    if on {
                        self.start_recording();
                        self.status_message = Some("Remote: recording (1-bar count-in)".into());
                    } else {
                        self.finish_recording();
                        self.status_message = Some("Remote: recording stopped".into());
                    }
                }
                RemoteEvent::DjParam { ch, param, v } => {
                    if let Some(i) = self.project.track_on_channel(ch as usize) {
                        self.dj_set_remote(crate::dj::DjTarget::Track(i, param), v);
                    }
                }
                RemoteEvent::Crossfader(v) => {
                    self.dj_set_remote(crate::dj::DjTarget::Crossfader, v);
                }
                RemoteEvent::DjSide { ch, side } => {
                    if let Some(i) = self.project.track_on_channel(ch as usize) {
                        self.project.tracks[i].dj.side = side;
                    }
                }
                RemoteEvent::DjLoad { ch, track } => {
                    if (ch as usize) < crate::model::DJ_CHANNELS
                        && track.map(|t| t < self.project.tracks.len()).unwrap_or(true)
                    {
                        self.project.assign_channel(ch as usize, track);
                    }
                }
                RemoteEvent::DjMute { ch, on } => {
                    if let Some(i) = self.project.track_on_channel(ch as usize) {
                        self.project.tracks[i].muted = on;
                    }
                }
                RemoteEvent::DjWrite(on) => self.dj.write = on,
                RemoteEvent::Play(on) => {
                    if on != self.playing {
                        self.toggle_playback();
                    }
                }
                RemoteEvent::SeqToggle { row, step } => {
                    let track_idx = self.current_track;
                    let on_drums = self.project.tracks.get(track_idx).map(|t| t.is_drum()).unwrap_or(false);
                    if let (true, Some(&drum)) = (on_drums, DrumKind::all().get(row as usize)) {
                        if step < SEQUENCER_STEPS {
                            if self.sequencer_draft_track != Some(track_idx) {
                                self.refresh_sequencer_draft();
                            }
                            let bpb = self.project.beats_per_bar();
                            self.toggle_drum_step(track_idx, drum, step, bpb, SEQUENCER_STEPS, false);
                        }
                    }
                }
                RemoteEvent::SeqRun(on) => {
                    if on != self.sequencer_running {
                        self.toggle_sequencer_run();
                    }
                }
                RemoteEvent::MixRecord(on) => {
                    if on {
                        self.start_mix_recording();
                    } else {
                        self.stop_mix_recording();
                    }
                }
                RemoteEvent::DevicesChanged => {}
            }
        }
    }
}

/// Push `(start, end, pitch)` for every note `clip` plays (loop repeats included).
pub fn clip_spans(clip: &NoteClip, total_beats: f64, out: &mut Vec<(f64, f64, u8)>) {
    for note in &clip.notes {
        for t in clip.note_trigger_times(note, total_beats) {
            out.push((t, t + clip.note_play_length(note, t), note.pitch));
        }
    }
}

/// Cut `clip` at song beat `at` into two clips. Nothing is deleted: both halves keep
/// all the notes and the cut is just where each one's visible window ends / starts, so
/// dragging an edge back out recovers the other part. A looping clip has its repeats
/// written out first. None if `at` isn't inside the clip.
pub fn split_clip(clip: &NoteClip, at: f64, left_id: u64, right_id: u64) -> Option<(NoteClip, NoteClip)> {
    if at <= clip.start_beat + 1e-6 || at >= clip.timeline_end() - 1e-6 {
        return None;
    }
    let flat = if clip.is_audio() {
        // Audio can't be "written out" like notes: split inside the first pass only.
        if clip.loop_enabled && at > clip.start_beat + clip.visible_length() - 1e-6 {
            return None;
        }
        let mut c = clip.clone();
        c.loop_enabled = false;
        c.loop_end_beat = c.start_beat + c.visible_length();
        c
    } else if clip.loop_enabled {
        // Same notes at the same times, without the loop.
        let mut m = merge_clips(clip.id, std::slice::from_ref(clip), 1.0);
        m.name = clip.name.clone();
        m
    } else {
        clip.clone()
    };
    let origin = flat.origin();
    let cut = at - origin;
    let mut left = flat.clone();
    left.id = left_id;
    left.drag_right_edge(at);
    let mut right = flat;
    right.id = right_id;
    right.drag_left_edge(origin, at);
    debug_assert!((right.trim_start - cut).abs() < 1e-6 || cut < 0.0);
    Some((left, right))
}

/// Move note starts toward the nearest multiple of `grid` (song beats) by `strength`
/// (0..1), and optionally note ends too. Returns how many notes moved.
pub fn quantize_clip(clip: &mut NoteClip, grid: f64, strength: f64, ends: bool) -> usize {
    if grid <= 0.0 {
        return 0;
    }
    let s = strength.clamp(0.0, 1.0);
    let origin = clip.origin();
    let snap = |abs: f64| abs + ((abs / grid).round() * grid - abs) * s;
    let mut moved = 0;
    for n in &mut clip.notes {
        let abs_start = origin + n.start_beat;
        let abs_end = abs_start + n.duration_beats;
        let new_start = snap(abs_start).max(origin);
        let new_end = if ends { snap(abs_end) } else { new_start + n.duration_beats };
        if (new_start - abs_start).abs() > 1e-6 || (new_end - abs_end).abs() > 1e-6 {
            moved += 1;
        }
        n.start_beat = new_start - origin;
        n.duration_beats = (new_end - new_start).max(if ends { grid * 0.5 } else { 0.03 });
    }
    clip.notes.sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat).then(a.pitch.cmp(&b.pitch)));
    clip.recompute_bounds();
    moved
}

/// Musical name of a quantize grid size in beats (4/4: 1 beat = a quarter note).
pub fn quantize_label(grid: f64) -> String {
    QUANTIZE_GRIDS
        .iter()
        .find(|(g, _)| (g - grid).abs() < 1e-6)
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| format!("{grid} beats"))
}

/// Quantize choices: (grid in beats, label).
pub const QUANTIZE_GRIDS: &[(f64, &str)] = &[
    (1.0, "1/4"),
    (0.5, "1/8"),
    (1.0 / 3.0, "1/8 triplet"),
    (0.25, "1/16"),
    (1.0 / 6.0, "1/16 triplet"),
    (0.125, "1/32"),
];

/// One clip holding every note `clips` would play, at the same times. Loop repeats are
/// written out as notes and gaps between clips are kept as rests. The clip runs from the
/// first clip's start to the last clip's end, rounded up to whole bars of `bar` beats.
pub fn merge_clips(id: u64, clips: &[NoteClip], bar: f64) -> NoteClip {
    let start = clips.iter().map(|c| c.start_beat).fold(f64::MAX, f64::min).max(0.0);
    let end = clips.iter().map(|c| c.timeline_end()).fold(start, f64::max);
    let name = match clips.first() {
        Some(c) if clips.len() > 1 => format!("{} +{}", c.name, clips.len() - 1),
        Some(c) => c.name.clone(),
        None => "Merged".to_string(),
    };
    let mut merged = NoteClip::new(id, name, start);
    for clip in clips {
        for note in &clip.notes {
            for t in clip.note_trigger_times(note, f64::INFINITY) {
                let mut n = note.clone();
                n.start_beat = t - start;
                n.duration_beats = clip.note_play_length(note, t);
                merged.notes.push(n);
            }
        }
    }
    merged.notes.sort_by(|a, b| {
        a.start_beat
            .partial_cmp(&b.start_beat)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.pitch.cmp(&b.pitch))
    });
    let bar = bar.max(1.0);
    merged.source_length = (((end - start) / bar).ceil() * bar).max(bar);
    merged.content_length = merged.source_length;
    merged.recompute_bounds();
    merged.loop_end_beat = merged.start_beat + merged.visible_length();
    merged
}

#[cfg(test)]
mod clip_merge_tests {
    use super::{merge_clips, playback_event_key};
    use crate::model::{Note, NoteClip};

    fn clip(id: u64, start: f64, notes: &[(u8, f64)]) -> NoteClip {
        let mut c = NoteClip::new(id, format!("C{id}"), start);
        for &(p, b) in notes {
            c.add_note(Note::new(p, b, 1.0));
        }
        c
    }

    #[test]
    fn merge_keeps_absolute_times_and_gaps() {
        // Chord in bar 1, chord in bar 3 (bar 2 empty).
        let a = clip(1, 0.0, &[(60, 0.0), (64, 0.0)]);
        let b = clip(2, 8.0, &[(65, 0.0), (69, 0.0)]);
        let m = merge_clips(10, &[a, b], 4.0);
        assert_eq!(m.start_beat, 0.0);
        let got: Vec<(u8, f64)> = m.notes.iter().map(|n| (n.pitch, n.start_beat)).collect();
        assert_eq!(got, vec![(60, 0.0), (64, 0.0), (65, 8.0), (69, 8.0)]);
        assert_eq!(m.visible_length(), 12.0);
    }

    #[test]
    fn merge_writes_out_loop_repeats() {
        let mut a = clip(1, 4.0, &[(60, 0.0)]);
        a.loop_enabled = true;
        a.loop_end_beat = 12.0; // a 4-beat clip played twice
        let b = clip(2, 12.0, &[(67, 1.0)]);
        let m = merge_clips(10, &[a, b], 4.0);
        assert_eq!(m.start_beat, 4.0);
        let got: Vec<f64> = m.notes.iter().map(|n| n.start_beat).collect();
        assert_eq!(got, vec![0.0, 4.0, 9.0]);
        assert_eq!(m.visible_length(), 12.0);
    }

    /// (pitch, beat, length actually played) for everything a clip plays.
    fn plays(c: &NoteClip) -> Vec<(u8, f64, f64)> {
        let mut v: Vec<(u8, f64, f64)> = c
            .notes
            .iter()
            .flat_map(|n| {
                c.note_trigger_times(n, 1000.0)
                    .into_iter()
                    .map(move |t| (n.pitch, t, c.note_play_length(n, t)))
            })
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }

    #[test]
    fn split_hides_rather_than_deletes() {
        let mut c = clip(1, 4.0, &[(60, 0.0), (62, 1.5), (64, 3.0)]);
        c.notes[1].duration_beats = 2.0; // 62 runs from beat 5.5 to 7.5
        let (l, mut r) = super::split_clip(&c, 6.0, 1, 2).unwrap();
        assert_eq!((l.start_beat, l.visible_length()), (4.0, 2.0));
        assert_eq!((r.start_beat, r.visible_length()), (6.0, 2.0));
        // Left plays 60 and 62 (cut off at the split); right plays 64 at its real time.
        assert_eq!(plays(&l), vec![(60, 4.0, 1.0), (62, 5.5, 0.5)]);
        assert_eq!(plays(&r), vec![(64, 7.0, 1.0)]);
        // Every note is still in both halves: drag the right half's left edge back out.
        assert_eq!(r.notes.len(), 3);
        let origin = r.origin();
        r.drag_left_edge(origin, 4.0);
        assert_eq!(plays(&r).len(), 3);
        assert!(super::split_clip(&c, 4.0, 1, 2).is_none());
    }

    #[test]
    fn split_writes_out_loops() {
        let mut c = clip(1, 0.0, &[(60, 0.0)]);
        c.loop_enabled = true;
        c.loop_end_beat = 12.0; // three passes of a 4-beat clip
        let (l, r) = super::split_clip(&c, 6.0, 1, 2).unwrap();
        assert_eq!(plays(&l).iter().map(|p| p.1).collect::<Vec<_>>(), vec![0.0, 4.0]);
        assert_eq!(plays(&r).iter().map(|p| p.1).collect::<Vec<_>>(), vec![8.0]);
        assert!(!l.loop_enabled && !r.loop_enabled);
    }

    #[test]
    fn quantize_moves_starts_to_the_grid_by_strength() {
        let mut c = clip(1, 4.0, &[(60, 0.1), (62, 0.9)]);
        let moved = super::quantize_clip(&mut c, 0.5, 1.0, false);
        assert_eq!(moved, 2);
        assert_eq!(c.notes.iter().map(|n| n.start_beat).collect::<Vec<_>>(), vec![0.0, 1.0]);
        let mut h = clip(1, 0.0, &[(60, 0.2)]);
        super::quantize_clip(&mut h, 1.0, 0.5, false);
        assert!((h.notes[0].start_beat - 0.1).abs() < 1e-9);
    }

    #[test]
    fn every_loop_repeat_gets_its_own_playback_key() {
        // A 4-bar clip looped across 64 bars, with notes on every pitch a song might use:
        // no two scheduled note-ons may share a key, or the later one is skipped.
        let mut seen = std::collections::HashSet::new();
        let mut c = NoteClip::new(1, "Loop".into(), 0.0);
        for p in 24..=96u8 {
            c.add_note(Note::new(p, (p % 16) as f64 * 0.25, 0.25));
        }
        c.loop_enabled = true;
        c.loop_end_beat = 256.0;
        for n in &c.notes {
            for t in c.note_trigger_times(n, 256.0) {
                assert!(seen.insert(playback_event_key(0, 0, t, n.pitch)), "collision at {t} pitch {}", n.pitch);
            }
        }
    }
}
