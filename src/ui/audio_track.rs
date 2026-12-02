//! Voice / audio tracks: the "Add track" menu (laid out like other DAWs' new-track
//! pickers) and the bottom-panel view for audio tracks and audio clips (record from the
//! microphone, import, clip gain and credits).

use crate::app::{AudioTarget, DAWApp};
use egui::{Color32, RichText, Ui};
use egui_phosphor::regular as ph;

fn menu_entry(ui: &mut Ui, icon: &str, color: Color32, title: &str, sub: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(format!("{icon}  {title}\n      {sub}")).color(Color32::WHITE),
        )
        .fill(color.gamma_multiply(0.25))
        .min_size(egui::vec2(270.0, 0.0)),
    )
}

/// The "+ Add track" menu: what kind of track to make.
pub fn add_track_menu(app: &mut DAWApp, ui: &mut Ui) {
    ui.set_min_width(280.0);
    ui.label(RichText::new("New track").strong());
    if menu_entry(ui, ph::MICROPHONE, Color32::from_rgb(235, 70, 70), "Voice / Audio", "Record with your mic, or drop in sound files")
        .clicked()
    {
        app.add_audio_track();
        ui.close_menu();
    }
    if menu_entry(ui, ph::PIANO_KEYS, Color32::from_rgb(60, 200, 120), "Virtual instrument", "Keys, synths, bass and more")
        .clicked()
    {
        app.add_new_track(false);
        ui.close_menu();
    }
    if menu_entry(ui, ph::METRONOME, Color32::from_rgb(240, 180, 40), "Drum machine", "Make beats with the step sequencer")
        .clicked()
    {
        app.add_new_track(true);
        ui.close_menu();
    }
    ui.menu_button(
        RichText::new(format!("{}  Sampler\n      Turn any sound into an instrument", ph::WAVEFORM)),
        |ui| {
            if ui
                .button(format!("{}  Keyboard — play a sound across the keys", ph::PIANO_KEYS))
                .on_hover_text("Opens the Instrument Library: build an instrument from notes on Freesound or sample files")
                .clicked()
            {
                app.add_new_track(false);
                app.show_library = true;
                ui.close_menu();
            }
            ui.add_enabled(false, egui::Button::new(format!("{}  Pads — trigger sounds on pads", ph::SQUARES_FOUR)))
                .on_disabled_hover_text("Coming later");
        },
    );
    ui.add_enabled(
        false,
        egui::Button::new(format!("{}  MIDI instrument (external keyboard)", ph::PLUGS)),
    )
    .on_disabled_hover_text("MIDI input isn't supported yet — it's on the to-do list. Meanwhile, play from the computer keyboard, the on-screen piano or a phone (Remote Keyboard).");
    ui.separator();
    if ui.button(format!("{}  Import audio file…", ph::FILE_AUDIO)).on_hover_text("Each file goes on a new audio track at the playhead").clicked() {
        app.import_audio_dialog(AudioTarget::NewTrack);
        ui.close_menu();
    }
    if ui.button(format!("{}  Browse sounds (Freesound)…", ph::MAGNIFYING_GLASS)).clicked() {
        app.show_sound_browser = true;
        ui.close_menu();
    }
    ui.label(RichText::new("Tip: drag sound files onto the timeline").small().color(Color32::GRAY));
}

/// The selected clip, if it's an audio clip.
pub fn selected_audio_clip(app: &DAWApp) -> Option<usize> {
    let ci = app.selected_clip?;
    app.project.tracks.get(app.current_track)?.clips.get(ci)?.audio.as_ref()?;
    Some(ci)
}

fn level_meter(ui: &mut Ui, level: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, Color32::from_rgb(30, 30, 36));
    let l = level.clamp(0.0, 1.0).sqrt();
    let color = if level > 0.9 { Color32::from_rgb(240, 70, 60) } else if level > 0.5 { Color32::from_rgb(240, 200, 60) } else { Color32::from_rgb(90, 210, 120) };
    p.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * l, rect.height())), 2.0, color);
}

/// Bottom panel for a voice / audio track (or an audio clip selected on any track).
pub fn show_audio_track_panel(app: &mut DAWApp, ui: &mut Ui) {
    let is_audio_track = app.current_track_is_audio();
    ui.horizontal_wrapped(|ui| {
        if is_audio_track {
            let recording = app.recording || app.count_in_target.is_some();
            let label = if recording {
                RichText::new(format!("{} Stop take", ph::STOP)).color(Color32::WHITE)
            } else {
                RichText::new(format!("{} Record", ph::RECORD)).color(Color32::from_rgb(255, 90, 90))
            };
            if ui
                .button(label)
                .on_hover_text("Record from the microphone. One bar of count-in first when stopped.")
                .clicked()
            {
                app.toggle_recording();
            }
            if let Some(mic) = &app.mic {
                ui.label(RichText::new(format!("{} {}", ph::MICROPHONE, mic.device_name)).small());
                level_meter(ui, mic.level());
                if mic.is_capturing() {
                    ui.colored_label(Color32::from_rgb(255, 80, 80), format!("● {:.1} s", mic.recorded_secs()));
                }
            }
            ui.separator();
        }
        if ui.button(format!("{} Import file…", ph::FILE_AUDIO)).clicked() {
            let target = app.audio_target_for_current();
            app.import_audio_dialog(target);
        }
        if ui.button(format!("{} Browse sounds…", ph::MAGNIFYING_GLASS)).clicked() {
            app.show_sound_browser = true;
        }
        if app.audio_imports_pending > 0 {
            ui.spinner();
            ui.label(RichText::new("Importing…").small());
        }
    });
    if is_audio_track {
        ui.label(
            RichText::new(
                "Press Record to record your voice or an instrument through the microphone. \
                 Wear headphones so the mic doesn't pick up the playback. Drag sound files onto \
                 the track, or paste a copied file path (Ctrl+V), to add them where you drop them.",
            )
            .small()
            .color(Color32::GRAY),
        );
    }
    ui.separator();

    let Some(ci) = selected_audio_clip(app) else {
        let clips: Vec<(usize, String)> = app
            .project
            .tracks
            .get(app.current_track)
            .map(|t| t.clips.iter().enumerate().filter(|(_, c)| c.is_audio()).map(|(i, c)| (i, c.name.clone())).collect())
            .unwrap_or_default();
        if clips.is_empty() {
            ui.label(RichText::new("No audio clips on this track yet.").color(Color32::GRAY));
        } else {
            ui.label(RichText::new("Click a clip on the timeline to edit it:").small());
            ui.horizontal_wrapped(|ui| {
                for (i, name) in clips {
                    if ui.small_button(name).clicked() {
                        app.select_single_clip(app.current_track, i);
                    }
                }
            });
        }
        return;
    };

    let t = app.current_track;
    let rate = app.audio.sample_rate();
    let bps = app.project.beats_per_second();
    let clip = &mut app.project.tracks[t].clips[ci];
    let Some(src) = clip.audio.clone() else { return };
    egui::Grid::new("audio_clip_props").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label("Clip");
        ui.add(egui::TextEdit::singleline(&mut clip.name).desired_width(220.0));
        ui.end_row();

        ui.label("Gain");
        let mut db = 20.0 * src.gain.max(1e-4).log10();
        if ui.add(egui::Slider::new(&mut db, -30.0..=12.0).suffix(" dB").fixed_decimals(1)).changed() {
            if let Some(a) = clip.audio.as_mut() {
                a.gain = 10f32.powf(db / 20.0);
            }
        }
        ui.end_row();

        ui.label("Length");
        ui.label(format!(
            "{:.2} s of {:.2} s ({:.2} beats shown)",
            clip.visible_length() / bps,
            src.duration_secs,
            clip.visible_length()
        ));
        ui.end_row();

        ui.label("Loop");
        ui.checkbox(&mut clip.loop_enabled, "Repeat (drag the clip's loop handle to extend)");
        if !clip.loop_enabled {
            clip.loop_end_beat = clip.start_beat + clip.visible_length();
        } else {
            clip.loop_end_beat = clip.loop_end_beat.max(clip.start_beat + clip.visible_length());
        }
        ui.end_row();

        ui.label("File");
        ui.label(RichText::new(&src.file).small().monospace());
        ui.end_row();

        if let Some(c) = &src.credit {
            ui.label("Credit");
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("\"{}\" by {} · {} · {}", c.title, c.author, c.license, c.source));
                if !c.url.is_empty() {
                    ui.hyperlink_to("page", &c.url);
                }
                if c.needs_attribution() {
                    ui.colored_label(Color32::from_rgb(240, 190, 90), "credit the author when you publish");
                }
            });
            ui.end_row();
        }
    });
    if let Some(e) = crate::library::audio_files::load_error(&src.file, rate) {
        ui.colored_label(Color32::LIGHT_RED, format!("Can't play this clip: {e}"));
    }
    ui.label(
        RichText::new(
            "Drag the clip's edges to trim, Ctrl+E to split at the playhead, Ctrl+C / Ctrl+V to copy. \
             Audio clips play at their recorded speed (changing the tempo resizes them).",
        )
        .small()
        .color(Color32::GRAY),
    );
}
