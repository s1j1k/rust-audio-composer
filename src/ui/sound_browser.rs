//! Sound Browser: find sounds to use as audio clips (played as they are, not as notes).
//! Search Freesound for loops, one-shots, vocals and effects, re-use sounds you already
//! imported or recorded, or import a file. Like a DAW's loop / sound library panel.

use crate::app::{AudioTarget, DAWApp, ImportedSound};
use crate::library::freesound::{self, FsSound, LicenseFilter, LoopFilter, SearchOptions, SearchPage, SearchScope};
use crate::library::{self, audio_files, SampleCredit};
use crate::ui::library_panel::{ext_of, license_badge};
use egui::{Color32, RichText, Ui};
use egui_phosphor::regular as ph;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Freesound,
    Mine,
}

enum Job {
    Search(Result<SearchPage, String>),
    Preview(u64, Result<Vec<f32>, String>),
    /// A Freesound sound downloaded and stored, ready to become a clip.
    Added(Result<ImportedSound, String>, AudioTarget, f64),
}

pub struct SoundBrowserUi {
    tab: Tab,
    api_key: String,
    key_loaded: bool,
    query: String,
    license: LicenseFilter,
    loops: LoopFilter,
    max_secs: f32,
    page: u32,
    results: Vec<FsSound>,
    total: u64,
    busy: Option<String>,
    message: Option<Result<String, String>>,
    previews: HashMap<u64, Arc<Vec<f32>>>,
    stored: Option<Vec<PathBuf>>,
    tx: Sender<Job>,
    rx: Receiver<Job>,
}

impl Default for SoundBrowserUi {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            tab: Tab::Freesound,
            api_key: String::new(),
            key_loaded: false,
            query: String::new(),
            license: LicenseFilter::CommercialOk,
            loops: LoopFilter::Any,
            max_secs: 60.0,
            page: 1,
            results: Vec::new(),
            total: 0,
            busy: None,
            message: None,
            previews: HashMap::new(),
            stored: None,
            tx,
            rx,
        }
    }
}

pub fn show_sound_browser_window(app: &mut DAWApp, ctx: &egui::Context) {
    if !app.show_sound_browser {
        return;
    }
    let mut open = true;
    egui::Window::new(format!("{} Sound Browser", ph::WAVEFORM))
        .open(&mut open)
        .default_size([600.0, 540.0])
        .show(ctx, |ui| show(app, ui));
    if !open {
        if let Ok(mut eng) = app.audio_engine.lock() {
            eng.stop_audition();
        }
    }
    app.show_sound_browser = open;
}

/// Where "Add" puts a sound, described for the user.
fn target_label(app: &DAWApp) -> String {
    match app.audio_target_for_current() {
        AudioTarget::Track(i) => format!("\"{}\" at the playhead", app.project.tracks[i].name),
        AudioTarget::NewTrack => "a new audio track at the playhead".to_string(),
    }
}

fn show(app: &mut DAWApp, ui: &mut Ui) {
    poll(app);
    let sb = &mut app.sound_browser;
    if !sb.key_loaded {
        sb.api_key = library::load_api_key();
        sb.key_loaded = true;
    }
    if sb.busy.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    ui.label(
        RichText::new(
            "Sounds here become audio clips: they play exactly as recorded (loops, vocals, \
             effects, one-shots). To play a sound across the keyboard instead, use the \
             Instrument Library (Sampler).",
        )
        .small()
        .color(Color32::GRAY),
    );
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.sound_browser.tab, Tab::Freesound, "Freesound");
        if ui
            .selectable_value(&mut app.sound_browser.tab, Tab::Mine, "My sounds")
            .on_hover_text("Sounds you imported, recorded or downloaded before")
            .clicked()
        {
            app.sound_browser.stored = None; // re-list
        }
        ui.separator();
        if ui
            .button(format!("{} Import file…", ph::FILE_AUDIO))
            .on_hover_text("WAV, FLAC, OGG, MP3 or AIFF. You can also drag files onto the timeline.")
            .clicked()
        {
            let target = app.audio_target_for_current();
            app.import_audio_dialog(target);
        }
        if ui.button(format!("{} Stop preview", ph::STOP)).clicked() {
            if let Ok(mut eng) = app.audio_engine.lock() {
                eng.stop_audition();
            }
        }
    });
    ui.label(RichText::new(format!("Add puts the sound on {}.", target_label(app))).small());
    let sb = &app.sound_browser;
    if let Some(msg) = &sb.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(msg);
        });
    } else if let Some(m) = &sb.message {
        match m {
            Ok(t) => ui.label(RichText::new(t).color(Color32::LIGHT_GREEN)),
            Err(t) => ui.label(RichText::new(t).color(Color32::LIGHT_RED)),
        };
    }
    ui.separator();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.sound_browser.tab {
        Tab::Freesound => freesound_tab(app, ui),
        Tab::Mine => mine_tab(app, ui),
    });
}

fn poll(app: &mut DAWApp) {
    while let Ok(job) = app.sound_browser.rx.try_recv() {
        let sb = &mut app.sound_browser;
        match job {
            Job::Search(Ok(page)) => {
                sb.busy = None;
                sb.total = page.total;
                sb.results = page.sounds;
                sb.message = Some(Ok(format!("{} sounds found", sb.total)));
            }
            Job::Search(Err(e)) | Job::Preview(_, Err(e)) => {
                sb.busy = None;
                sb.message = Some(Err(e));
            }
            Job::Preview(id, Ok(data)) => {
                sb.busy = None;
                let data = Arc::new(data);
                sb.previews.insert(id, data.clone());
                if let Ok(mut eng) = app.audio_engine.lock() {
                    eng.stop_audition();
                    eng.audition(data);
                }
            }
            Job::Added(Ok(sound), target, at) => {
                sb.busy = None;
                sb.stored = None;
                let name = sound.name.clone();
                if app.add_audio_clip(sound, target, at).is_some() {
                    app.sound_browser.message = Some(Ok(format!("Added \"{name}\" to the timeline")));
                }
            }
            Job::Added(Err(e), _, _) => {
                sb.busy = None;
                sb.message = Some(Err(e));
            }
        }
    }
}

fn freesound_tab(app: &mut DAWApp, ui: &mut Ui) {
    let sb = &mut app.sound_browser;
    if sb.api_key.trim().is_empty() {
        ui.label(
            RichText::new("Searching Freesound needs your free API key. Add it in the Instrument Library's Freesound tab (it's shared).")
                .color(Color32::from_rgb(240, 190, 90)),
        );
        ui.horizontal(|ui| {
            ui.hyperlink_to("Get an API key", "https://freesound.org/apiv2/apply");
            ui.add(egui::TextEdit::singleline(&mut sb.api_key).password(true).desired_width(220.0));
            if ui.button("Save key").clicked() {
                sb.message = Some(library::save_api_key(&sb.api_key).map(|_| "API key saved".to_string()));
            }
        });
    }
    let mut do_search = false;
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut sb.query)
                .hint_text("e.g. amen break, vinyl crackle, vocal chop, riser, 808")
                .desired_width(300.0),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_search = true;
        }
        if ui.button("Search").clicked() {
            do_search = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut sb.loops, LoopFilter::Any, "All sounds");
        ui.selectable_value(&mut sb.loops, LoopFilter::Loops, "Loops");
        ui.selectable_value(&mut sb.loops, LoopFilter::OneShots, "One-shots");
        ui.separator();
        ui.label(RichText::new("Max length").small());
        ui.add(egui::Slider::new(&mut sb.max_secs, 1.0..=300.0).suffix(" s").logarithmic(true));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Licence:").small());
        ui.selectable_value(&mut sb.license, LicenseFilter::CommercialOk, "OK in songs you sell")
            .on_hover_text("Creative Commons 0 or Attribution (credit the author)");
        ui.selectable_value(&mut sb.license, LicenseFilter::Cc0, "CC0 only")
            .on_hover_text("Public domain: no credit needed");
    });
    if do_search && !sb.query.trim().is_empty() {
        sb.page = 1;
        start_search(sb);
    }
    if sb.results.is_empty() {
        return;
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} results · page {}", sb.total, sb.page)).small());
        if ui.add_enabled(sb.page > 1, egui::Button::new("◀").small()).clicked() {
            sb.page -= 1;
            start_search(sb);
        }
        if ui.add_enabled((sb.page as u64) * 40 < sb.total, egui::Button::new("▶").small()).clicked() {
            sb.page += 1;
            start_search(sb);
        }
    });
    let results = sb.results.clone();
    let busy = sb.busy.is_some();
    egui::Grid::new("sb_results").striped(true).num_columns(5).show(ui, |ui| {
        for s in &results {
            if ui.small_button(ph::PLAY).on_hover_text("Preview").clicked() {
                preview(app, s);
            }
            if ui
                .add_enabled(!busy, egui::Button::new(format!("{} Add", ph::PLUS)).small())
                .on_hover_text(format!("Download and put it on {}", target_label(app)))
                .clicked()
            {
                add_freesound(app, s);
            }
            ui.label(&s.name).on_hover_text(format!("by {}", s.username));
            ui.label(RichText::new(format!("{:.1} s", s.duration)).small().monospace());
            ui.horizontal(|ui| {
                license_badge(ui, &s.license);
                if !s.url.is_empty() {
                    ui.hyperlink_to(RichText::new("page").small(), &s.url);
                }
            });
            ui.end_row();
        }
    });
}

fn mine_tab(app: &mut DAWApp, ui: &mut Ui) {
    let files = app.sound_browser.stored.get_or_insert_with(audio_files::list_stored).clone();
    if files.is_empty() {
        ui.label("No sounds yet. Import a file, record on a Voice / Audio track, or add one from Freesound.");
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Stored in {}", audio_files::audio_dir().display())).small().color(Color32::GRAY));
    });
    let rate = app.audio.sample_rate();
    egui::Grid::new("sb_mine").striped(true).num_columns(3).show(ui, |ui| {
        for path in files.iter().take(300) {
            let file = path.to_string_lossy().to_string();
            if ui.small_button(ph::PLAY).on_hover_text("Preview").clicked() {
                match audio_files::load_blocking(&file, rate) {
                    Some(a) => {
                        if let Ok(mut eng) = app.audio_engine.lock() {
                            eng.stop_audition();
                            eng.audition(a.data.clone());
                        }
                    }
                    None => app.sound_browser.message = Some(Err("Couldn't read that file".to_string())),
                }
            }
            if ui.button(format!("{} Add", ph::PLUS)).clicked() {
                match audio_files::load_blocking(&file, rate) {
                    Some(a) => {
                        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        // Drop the "-<timestamp>" the store added.
                        let name = name.rsplit_once('-').map(|(n, _)| n.to_string()).unwrap_or(name);
                        let sound = ImportedSound {
                            name,
                            stored: audio_files::StoredAudio {
                                path: path.clone(),
                                duration_secs: a.data.len() as f64 / rate as f64,
                            },
                            credit: None,
                        };
                        let target = app.audio_target_for_current();
                        let at = app.project.playhead_beat;
                        app.add_audio_clip(sound, target, at);
                    }
                    None => app.sound_browser.message = Some(Err("Couldn't read that file".to_string())),
                }
            }
            ui.label(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            ui.end_row();
        }
    });
}

fn start_search(sb: &mut SoundBrowserUi) {
    let key = sb.api_key.clone();
    let opts = SearchOptions {
        query: sb.query.clone(),
        license: sb.license,
        detected_note_only: false,
        page: sb.page,
        scope: SearchScope::Sounds { loops: sb.loops, max_secs: sb.max_secs },
    };
    sb.busy = Some("Searching Freesound…".to_string());
    let tx = sb.tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Job::Search(freesound::search(&key, &opts)));
    });
}

fn preview(app: &mut DAWApp, s: &FsSound) {
    if let Some(data) = app.sound_browser.previews.get(&s.id).cloned() {
        if let Ok(mut eng) = app.audio_engine.lock() {
            eng.stop_audition();
            eng.audition(data);
        }
        return;
    }
    let key = app.sound_browser.api_key.clone();
    let url = s.preview_url.clone();
    let id = s.id;
    let rate = app.audio.sample_rate();
    app.sound_browser.busy = Some(format!("Loading preview of {}…", s.name));
    let tx = app.sound_browser.tx.clone();
    std::thread::spawn(move || {
        let r = freesound::download_preview(&key, &url)
            .and_then(|b| library::decode_to_mono_max(b, ext_of(&url), audio_files::MAX_AUDIO_SECS))
            .map(|(d, r)| crate::audio::samples::resample(&d, r, rate));
        let _ = tx.send(Job::Preview(id, r));
    });
}

fn add_freesound(app: &mut DAWApp, s: &FsSound) {
    let key = app.sound_browser.api_key.clone();
    let s = s.clone();
    let rate = app.audio.sample_rate();
    let target = app.audio_target_for_current();
    let at = app.project.playhead_beat;
    app.sound_browser.busy = Some(format!("Downloading {}…", s.name));
    let tx = app.sound_browser.tx.clone();
    std::thread::spawn(move || {
        let name = s.name.rsplit_once('.').map(|(n, _)| n.to_string()).unwrap_or_else(|| s.name.clone());
        let r = freesound::download_preview(&key, &s.preview_url)
            .and_then(|b| audio_files::import_bytes(b, ext_of(&s.preview_url), &name, rate))
            .map(|stored| ImportedSound {
                name: name.clone(),
                stored,
                credit: Some(SampleCredit {
                    title: s.name.clone(),
                    author: s.username.clone(),
                    license: s.license.clone(),
                    url: s.url.clone(),
                    source: "Freesound".to_string(),
                }),
            });
        let _ = tx.send(Job::Added(r, target, at));
    });
}
