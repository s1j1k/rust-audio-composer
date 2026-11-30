use crate::app::DAWApp;
use egui::Ui;

pub fn show_transport(app: &mut DAWApp, ui: &mut Ui) {
    // Wraps onto a second line on narrow windows instead of cutting buttons off.
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if app.playing { "⏸ Pause" } else { "▶ Play" })
            .clicked()
        {
            app.toggle_playback();
        }

        if ui.button("⏹ Stop").clicked() {
            app.stop_playback();
        }

        if ui.button("⏮").on_hover_text("Go to start (Home)").clicked() {
            app.go_to_start();
        }

        if ui.button("⏭").on_hover_text("Go to end (End)").clicked() {
            app.go_to_end();
        }

        ui.separator();
        if ui
            .add_enabled(app.can_undo(), egui::Button::new("Undo"))
            .on_hover_text("Undo the last edit (Ctrl+Z)")
            .clicked()
        {
            app.undo();
        }
        if ui
            .add_enabled(app.can_redo(), egui::Button::new("Redo"))
            .on_hover_text("Redo (Ctrl+Y or Ctrl+Shift+Z)")
            .clicked()
        {
            app.redo();
        }
        ui.separator();

        if ui
            .selectable_label(app.loop_enabled, format!("{} Loop", egui_phosphor::regular::REPEAT))
            .on_hover_text("Loop playback over a section (Ctrl+L). Drag in the strip at the top of the timeline ruler, or its ends, to choose it.")
            .clicked()
        {
            app.toggle_loop();
        }
        if ui
            .selectable_label(app.metronome, format!("{} Metronome", egui_phosphor::regular::METRONOME))
            .on_hover_text("Click on every beat during playback (louder on the first beat of each bar)")
            .clicked()
        {
            app.metronome = !app.metronome;
        }
        if let (true, Some((mut a, mut b))) = (app.loop_enabled, app.loop_region) {
            // Start / end as beat numbers (1 = the first beat), editable by dragging or typing.
            let total = app.project.total_beats;
            let (mut a1, mut b1) = (a + 1.0, b + 1.0);
            let ra = ui
                .add(egui::DragValue::new(&mut a1).speed(0.25).range(1.0..=total).max_decimals(2).prefix("from "))
                .on_hover_text("Loop start (beat)");
            let rb = ui
                .add(egui::DragValue::new(&mut b1).speed(0.25).range(1.25..=total + 1.0).max_decimals(2).prefix("to "))
                .on_hover_text("Loop end (beat)");
            if ra.changed() || rb.changed() {
                a = a1 - 1.0;
                b = b1 - 1.0;
                app.set_loop_region(a.min(b - 0.25), b.max(a + 0.25));
            }
        }

        if let Some(left) = app.count_in_beats_left() {
            let label = egui::RichText::new(format!("Count-in {left}…  (cancel)"))
                .color(egui::Color32::WHITE)
                .strong();
            if ui
                .add(egui::Button::new(label).fill(egui::Color32::from_rgb(200, 130, 20)))
                .on_hover_text("Recording starts when the count-in reaches the playhead. Click or Space to cancel.")
                .clicked()
            {
                app.finish_recording();
            }
        } else if app.recording {
            // Unmistakable while a take is running: a solid red Stop button with a timer.
            let secs = app.recording_since.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            let mode = if app.recording_overdub { "overdub" } else { "new take" };
            let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
            let label = egui::RichText::new(format!(
                "{} Stop recording  {}:{:02}",
                if blink { "⏹" } else { "■" },
                secs / 60,
                secs % 60
            ))
            .color(egui::Color32::WHITE)
            .strong();
            if ui
                .add(egui::Button::new(label).fill(egui::Color32::from_rgb(200, 40, 40)))
                .on_hover_text(format!("Recording ({mode}) — click or press Space to stop"))
                .clicked()
            {
                app.finish_recording();
            }
        } else if ui
            .button("⏺ Record")
            .on_hover_text(
                "Start recording at the playhead (the playhead rolls). Inside an existing \
                 bubble = overdub into it; on empty space = new bubble. Space stops.",
            )
            .clicked()
        {
            app.start_recording();
        }

        if ui
            .selectable_label(app.show_piano || app.bottom_keyboard, "🎹 Piano")
            .on_hover_text("Virtual piano in the bottom panel (Pop out there for a separate window)")
            .clicked()
        {
            app.toggle_piano();
        }

        if ui
            .selectable_label(app.show_remote, "📱 Remote")
            .on_hover_text("Play from your iPhone / iPad over Wi-Fi")
            .clicked()
        {
            app.toggle_remote();
        }

        if ui
            .selectable_label(app.show_composition, "🎼 Compose")
            .clicked()
        {
            app.show_composition = !app.show_composition;
        }

        if ui
            .selectable_label(app.show_instrument_designer, "✨ Sound Designer")
            .clicked()
        {
            app.show_instrument_designer = !app.show_instrument_designer;
        }

        if ui
            .selectable_label(app.show_drum_sequencer, "Drums")
            .on_hover_text("Step sequencer for the selected drum track (shown in the bottom panel)")
            .clicked()
        {
            if app.show_drum_sequencer {
                app.close_drum_sequencer();
            } else {
                app.open_drum_sequencer();
            }
        }

        if ui
            .selectable_label(app.show_dj_panel, format!("{} DJ", egui_phosphor::regular::VINYL_RECORD))
            .on_hover_text("DJ mode: mix tracks with knobs, faders, a crossfader and platters")
            .clicked()
        {
            app.toggle_dj_mode();
        }

        ui.separator();

        ui.label("BPM:");
        if ui
            .add(egui::Slider::new(&mut app.project.bpm, 40.0..=240.0).fixed_decimals(0))
            .changed()
        {
            app.project.bpm = app.project.bpm.round();
        }

        ui.separator();

        ui.label("Time Sig:");
        ui.add(egui::DragValue::new(&mut app.project.time_sig_numerator).range(1..=12));
        ui.label("/");
        let mut denom = app.project.time_sig_denominator as i32;
        egui::ComboBox::from_id_salt("time_sig_denom")
            .selected_text(format!("{}", app.project.time_sig_denominator))
            .show_ui(ui, |ui| {
                for d in [2, 4, 8, 16] {
                    ui.selectable_value(&mut denom, d, format!("{}", d));
                }
            });
        app.project.time_sig_denominator = denom as u8;

        ui.separator();

        ui.label(format!(
            "Beat: {:.1} / {:.0}",
            app.project.playhead_beat, app.project.total_beats
        ));

    });
}
