use crate::app::DAWApp;
use egui::Ui;

struct Section {
    title: &'static str,
    body: &'static str,
}

const SECTIONS: &[Section] = &[
    Section {
        title: "Welcome",
        body: "This guide walks through Rust Audio Composer one page at a time. Use Next and \
               Back to step through, or jump to a topic with the contents menu.\n\n\
               You can come back to it any time from Help → User guide in the menu bar.",
    },
    Section {
        title: "Getting started",
        body: "Rust Audio Composer is a desktop DAW. The timeline at the top shows all tracks; \
               the piano roll at the bottom edits the selected track.\n\n\
               1. Click a track row to select it.\n\
               2. Click the grid to move the playhead (where recording starts).\n\
               3. Open 🎹 Piano, enable ⏺ Record, and play notes.\n\
               4. Press ▶ Play to hear your work.",
    },
    Section {
        title: "Transport bar",
        body: "▶ Play / ⏸ Pause — start or pause playback.\n\
               ⏹ Stop — return playhead to the start.\n\
               ⏮ / ⏭ — jump to start (Home) or end (End).\n\
               ⏺ Record — capture piano input or drum sequencer hits onto the timeline. \
               Pressed while stopped, it counts in one bar first.\n\
               Loop — repeat a section (Ctrl+L); drag the strip at the top of the ruler to set it.\n\
               Metronome — click on every beat during playback (louder on beat 1).\n\n\
               Panel toggles: 🎹 Piano · 🎼 Compose · ✨ AI Instrument · Drums · DJ · ⚙ Options · 📖 Guide\n\n\
               💾 Save / 📂 Load — project files (.rac.json).\n\
               🎵 Export WAV — offline mix of all tracks.",
    },
    Section {
        title: "Timeline & clips",
        body: "Each row is a track. Colored bubbles are clips — groups of notes from a recording or edit.\n\n\
               · Drag a clip to move it in time.\n\
               · Drag clip edges to trim (hidden notes are kept and recoverable).\n\
               · Drag the loop handle on the right to repeat a clip.\n\
               · Click a clip to select it (Ctrl/Shift+click to select several); edit it in the \
               left track panel.\n\
               · Right-click a clip for copy, duplicate, length, split, quantize, speed and loop.\n\
               · Right-click a track's name or empty lane to delete the track.\n\
               · Click empty lane space to move the playhead there.\n\n\
               Timing: Quantize (Ctrl+U) snaps notes to the grid. Speed plays a clip faster or \
               slower, and Stretch to N bars fits it to an exact length. For a take played \
               without the metronome: trim it to the phrase, stretch it, then quantize.\n\n\
               Song sections (A, B, C…) define structure with bar counts. They appear as colored \
               regions and can be added from the collapsible panel on the timeline.\n\n\
               Zoom with − / + or Ctrl/⌘ + scroll over the timeline.",
    },
    Section {
        title: "Piano roll",
        body: "Detailed editor for the selected melodic or drum track.\n\n\
               · Click empty grid to add notes (melodic tracks).\n\
               · Drag notes to move; drag edges to change length.\n\
               · Delete removes the selected note.\n\
               · Scroll vertically on the piano keys to shift the visible pitch range.\n\
               · Ctrl/⌘ + scroll zooms the beat grid.\n\
               · The ruler shows bar numbers and beats 1–4.\n\
               · The caret at the left of its header hides the whole bottom panel so the \
               timeline fills the window; the caret on the slim bar brings it back.",
    },
    Section {
        title: "Virtual piano",
        body: "Open from 🎹 Piano in the transport bar.\n\n\
               · Click keys — lower on the key = louder.\n\
               · Computer keyboard: white keys Z X C V B N M , . / · black keys S D G H J.\n\
               · Hold keys longer for stronger attack and velocity when recording.\n\
               · Shift = accent · Alt = soft.\n\
               · Adjust octaves and base pitch at the top of the window.",
    },
    Section {
        title: "Drum sequencer",
        body: "Open Drums (or add a + Drum Track from the sidebar).\n\n\
               · 16-step grid — click to toggle hits, Shift+click for accent, right-click to clear.\n\
               · ▶ Run loop previews the pattern while you edit.\n\
               · Changes stay in memory until you press ⏺ Record in the transport bar, and each \
               drum track keeps its unsaved grid while you work on other tracks.\n\
               · ↺ Reload bar loads the pattern at the current playhead bar.\n\
               · Save patterns and insert them at the playhead. Saved patterns belong to the \
               project file; a new project starts with none.",
    },
    Section {
        title: "Track panel (left sidebar)",
        body: "· Volume and mute for the selected track.\n\
               · Selected clip — rename, enable loop, set loop end beat.\n\
               · Piano roll view — octaves and base octave for the editor.\n\
               · Instrument picker — melodic samples, drums, or custom AI instruments.\n\
               · + Melodic Track / + Drum Track to add tracks.\n\
               · Master volume and shortcut to DJ mode.",
    },
    Section {
        title: "Composition assistant",
        body: "Open 🎼 Compose for the right-side panel.\n\n\
               · Detects key from notes on all tracks.\n\
               · Suggests chord progressions — click to insert at the playhead.\n\
               · Interactive circle of fifths for key relationships.",
    },
    Section {
        title: "AI instrument designer",
        body: "Open ✨ AI Instrument.\n\n\
               1. Pick a base sample (piano, guitar, etc.).\n\
               2. Describe the sound you want.\n\
               3. Generate, preview, and save to your library.\n\
               4. Assign saved instruments on any track from the sidebar picker.\n\n\
               Uses local keyword mapping today; cloud AI is planned.",
    },
    Section {
        title: "DJ mode",
        body: "Click DJ in the transport bar. The bottom panel becomes two turntables and a \
               4-channel mixer; the timeline stays on top.\n\n\
               · Load a track onto each channel (menu at the top of the strip).\n\
               · HI / MID / LOW EQ (fully left = kill), FILTER (left muffled, right thin), \
               ECHO and VERB, channel fader, VU meter, mute, and A / THRU / B.\n\
               · Crossfader blends A and B. The ◀ A / B ▶ buttons write a crossfade over N bars.\n\
               · Grab a platter to hold and scrub the song.\n\
               · Drag knobs (Shift = fine), double-click to reset, right-click for automation.\n\n\
               Effects over time: arm WRITE and play, then move controls to record them. Open a \
               track's lane with the chart button in its header to add, drag or delete points.\n\n\
               REC MIX records what you hear to a WAV file, live.",
    },
    Section {
        title: "Options & appearance",
        body: "Open ⚙ Options to switch interface font between code (monospace) and sans serif.\n\n\
               Hover ⓘ icons throughout the UI for quick tips; click to pin a detail bubble.",
    },
    Section {
        title: "Keyboard shortcuts",
        body: "Space — play / pause (stops a take while recording)\n\
               Ctrl+Z / Ctrl+Y — undo / redo\n\
               Ctrl+C / Ctrl+V / Ctrl+D — copy / paste / duplicate clips\n\
               Ctrl+E — split at playhead · Ctrl+U — quantize · Ctrl+L — loop\n\
               Home — go to start\n\
               End — go to end\n\
               Delete — remove selected note in piano roll\n\n\
               Piano window (when focused):\n\
               Z–M, , . / — white keys · S D G H J — black keys\n\
               Shift — accent · Alt — soft",
    },
];

/// The guide, one page at a time: Back / Next, or jump with the contents menu.
pub fn show_user_guide(app: &mut DAWApp, ui: &mut Ui) {
    let last = SECTIONS.len() - 1;
    let page = app.guide_page.min(last);
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("guide_contents")
            .selected_text(SECTIONS[page].title)
            .height(400.0)
            .show_ui(ui, |ui| {
                for (i, section) in SECTIONS.iter().enumerate() {
                    ui.selectable_value(&mut app.guide_page, i, format!("{}. {}", i + 1, section.title));
                }
            });
        ui.label(egui::RichText::new(format!("{} / {}", page + 1, SECTIONS.len())).color(egui::Color32::GRAY));
    });
    ui.separator();
    ui.heading(SECTIONS[page].title);
    ui.add_space(4.0);
    let footer = 36.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height((ui.available_height() - footer).max(80.0))
        .show(ui, |ui| {
            ui.label(SECTIONS[page].body);
        });
    ui.separator();
    ui.horizontal(|ui| {
        if ui.add_enabled(page > 0, egui::Button::new("◀ Back")).clicked() {
            app.guide_page = page - 1;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if page < last {
                if ui.button("Next ▶").clicked() {
                    app.guide_page = page + 1;
                }
            } else if ui.button("Done").clicked() {
                app.show_user_guide = false;
                app.guide_page = 0;
            }
        });
    });
}
