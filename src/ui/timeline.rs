use crate::app::{ClipDragMode, ClipDragState, DAWApp};
use crate::dj::DjTarget;
use crate::ui::constants::{TRACK_HEADER_WIDTH, TRACK_ROW_HEIGHT};
use crate::ui::grid::{
    beat_from_x, beat_width, draw_beat_grid_lines, draw_song_sections, draw_time_ruler,
    handle_zoom_scroll, playhead_scrubber, section_color, show_zoom_controls, x_from_beat,
    RULER_HEIGHT,
};
use crate::model::automation::FxParam;
use crate::ui::dj_widgets;
use crate::ui::theme;
use egui::{Color32, CursorIcon, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as ph;

const CLIP_HANDLE_WIDTH: f32 = 8.0;
/// Height of an open automation lane under a track.
const LANE_HEIGHT: f32 = 66.0;
/// Height of the DJ mix row (recorded DJ moves) under the tracks.
const DJ_ROW_HEIGHT: f32 = 72.0;
/// Lane points snap to this fraction of a beat.
const LANE_SNAP: f64 = 1.0 / 16.0;

/// Top offset (from the first row) and height of each track row, lane included.
fn row_layout(app: &DAWApp) -> Vec<(f32, bool)> {
    let mut y = 0.0;
    app.project
        .tracks
        .iter()
        .map(|t| {
            let top = y;
            let lane = t.lane_view.is_some();
            y += TRACK_ROW_HEIGHT + if lane { LANE_HEIGHT } else { 0.0 };
            (top, lane)
        })
        .collect()
}

pub fn show_multi_track_timeline(app: &mut DAWApp, ui: &mut Ui) {
    ui.heading("Timeline");
    ui.horizontal(|ui| {
        show_zoom_controls(app, ui, "timeline_zoom");
        ui.checkbox(&mut app.snap_playhead, "Snap playhead to beats")
            .on_hover_text("Clicking or dragging the playhead lands on the nearest grid line. Hold Alt for free placement.");
        ui.checkbox(&mut app.snap_clips_to_playhead, "Snap clips to playhead")
            .on_hover_text("Dragged clip edges stick to the playhead when close. Hold Alt to drag freely.");
        ui.separator();
        if ui
            .button(format!("{} Split at playhead", ph::SCISSORS))
            .on_hover_text("Cut the selected clip (or the clip under the playhead) in two (Ctrl+E). Nothing is lost: drag either half's edge back out to recover the rest.")
            .clicked()
        {
            app.split_clips_at_playhead();
        }
    });
    show_song_sections_panel(app, ui);
    ui.add_space(4.0);

    let total_beats = app.project.total_beats as f32;
    let bw = beat_width(app);
    let grid_width = total_beats * bw;
    let track_count = app.project.tracks.len();
    let rows = row_layout(app);
    let tracks_height = rows
        .last()
        .map(|&(top, lane)| top + TRACK_ROW_HEIGHT + if lane { LANE_HEIGHT } else { 0.0 })
        .unwrap_or(0.0);
    // Recorded DJ moves get a row of their own under the tracks.
    let dj_row = show_dj_row(app);
    let total_height = tracks_height + if dj_row { DJ_ROW_HEIGHT } else { 0.0 };
    let body_height = RULER_HEIGHT + total_height;

    let view_top = ui.clip_rect().min.y;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        let (left_rect, _) = ui.allocate_exact_size(
            Vec2::new(TRACK_HEADER_WIDTH, body_height),
            Sense::hover(),
        );
        // The ruler row sticks to the top of the view when the timeline is scrolled down,
        // so the bar numbers are always visible.
        let stick = (view_top - left_rect.min.y).clamp(0.0, total_height.max(0.0));
        {
            for i in 0..track_count {
                let (top, lane) = rows[i];
                let row_rect = Rect::from_min_size(
                    egui::pos2(left_rect.min.x, left_rect.min.y + RULER_HEIGHT + top),
                    Vec2::new(TRACK_HEADER_WIDTH, TRACK_ROW_HEIGHT),
                );
                draw_track_header_in_rect(app, ui, row_rect, i);
                if lane {
                    let lane_rect = Rect::from_min_size(
                        row_rect.left_bottom(),
                        Vec2::new(TRACK_HEADER_WIDTH, LANE_HEIGHT),
                    );
                    draw_lane_header(app, ui, lane_rect, i);
                }
            }
            if dj_row {
                let r = Rect::from_min_size(
                    egui::pos2(left_rect.min.x, left_rect.min.y + RULER_HEIGHT + tracks_height),
                    Vec2::new(TRACK_HEADER_WIDTH, DJ_ROW_HEIGHT),
                );
                draw_dj_row_header(app, ui, r);
            }
            // Drawn after the headers so it stays on top of them when pinned.
            let corner = Rect::from_min_size(left_rect.min + Vec2::new(0.0, stick), Vec2::new(TRACK_HEADER_WIDTH, RULER_HEIGHT));
            ui.interact(corner, ui.id().with("timeline_corner"), Sense::click());
            ui.painter_at(left_rect).rect_filled(
                corner,
                0.0,
                Color32::from_rgb(28, 28, 34),
            );
            // Always-visible "+" for adding tracks, in the corner above the track names.
            let plus_rect = Rect::from_min_size(corner.min + Vec2::new(4.0, 1.0), Vec2::new(TRACK_HEADER_WIDTH - 8.0, RULER_HEIGHT - 2.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(plus_rect), |ui| {
                ui.menu_button(egui::RichText::new("+ Add track").small(), |ui| {
                    crate::ui::audio_track::add_track_menu(app, ui);
                })
                .response
                .on_hover_text("Add a voice/audio, instrument or drum track, or import sounds");
            });
        }

        egui::ScrollArea::horizontal()
            .auto_shrink([false, false])
            .id_salt("timeline_grid_scroll")
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_min_height(body_height);

                let content_width = grid_width.max(ui.available_width());
                let (area_rect, area_response) = ui.allocate_exact_size(
                    Vec2::new(content_width, body_height),
                    Sense::click(),
                );
                handle_zoom_scroll(app, ui, area_response.hovered());

                let ruler_rect = Rect::from_min_size(
                    area_rect.min + Vec2::new(0.0, stick),
                    Vec2::new(content_width, RULER_HEIGHT),
                );

                let grid_rect = Rect::from_min_size(
                    egui::pos2(area_rect.min.x, area_rect.min.y + RULER_HEIGHT),
                    Vec2::new(content_width, total_height),
                );
                app.timeline_grid_origin_x = Some(grid_rect.min.x);

                let painter = ui.painter_at(grid_rect);
                app.timeline_drop_rows.clear();
                draw_song_sections(app, &painter, grid_rect, true);
                draw_beat_grid_lines(app, &painter, grid_rect, total_beats);

                for i in 0..track_count {
                    let (top, lane) = rows[i];
                    let row_rect = Rect::from_min_size(
                        egui::pos2(grid_rect.min.x, grid_rect.min.y + top),
                        Vec2::new(content_width, TRACK_ROW_HEIGHT),
                    );
                    if lane {
                        let lane_rect = Rect::from_min_size(
                            row_rect.left_bottom(),
                            Vec2::new(content_width, LANE_HEIGHT),
                        );
                        draw_lane(app, ui, &painter, lane_rect, i, grid_rect.min.x);
                    }

                    let selected = app.current_track == i;
                    // Opaque colours only: a translucent tint lets the light theme's white
                    // window background show through and washes out clips and loops.
                    let bg = if selected {
                        blend(Color32::from_rgb(38, 38, 44), app.project.tracks[i].color, 0.18)
                    } else if i % 2 == 0 {
                        Color32::from_rgb(35, 35, 40)
                    } else {
                        Color32::from_rgb(40, 40, 46)
                    };
                    painter.rect_filled(row_rect, 0.0, bg);

                    if selected {
                        painter.rect_stroke(
                            row_rect,
                            0.0,
                            egui::Stroke::new(
                                2.0_f32,
                                Color32::from_rgb(
                                    app.project.tracks[i].color[0],
                                    app.project.tracks[i].color[1],
                                    app.project.tracks[i].color[2],
                                ),
                            ),
                        );
                    }

                    // Registered before the clips so the clip bubbles sit on top and get
                    // their own clicks and right-clicks; the row only gets empty space.
                    app.timeline_drop_rows.push((i, row_rect.intersect(ui.clip_rect())));
                    let row_response =
                        ui.interact(row_rect, ui.id().with(("track_row", i)), Sense::click());
                    draw_track_clips(app, ui, &painter, row_rect, i, grid_rect.min.x);

                    row_response.context_menu(|ui| track_context_menu(app, ui, i));
                    if row_response.clicked() {
                        if let Some(pos) = row_response.interact_pointer_pos() {
                            app.select_track(i);
                            let beat = crate::ui::grid::playhead_target(app, ui, beat_from_x(app, pos.x, grid_rect.min.x));
                            app.set_playhead(beat);
                        }
                    }

                    if i > 0 {
                        painter.line_segment(
                            [
                                egui::pos2(row_rect.min.x, row_rect.min.y),
                                egui::pos2(row_rect.max.x, row_rect.min.y),
                            ],
                            egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 25)),
                        );
                    }
                }

                if dj_row {
                    let r = Rect::from_min_size(
                        egui::pos2(grid_rect.min.x, grid_rect.min.y + tracks_height),
                        Vec2::new(content_width, DJ_ROW_HEIGHT),
                    );
                    draw_dj_row(app, ui, &painter, r, grid_rect.min.x);
                }

                draw_file_drop_hint(ui, grid_rect.intersect(ui.clip_rect()));

                // After the rows, so a pinned ruler covers the track scrolled under it.
                draw_time_ruler(app, &ui.painter_at(ruler_rect), ruler_rect, total_beats);
                playhead_scrubber(app, ui, ruler_rect, grid_rect, "timeline_playhead");
                if app.clip_snapped && app.clip_drag.is_some() {
                    let x = x_from_beat(app, app.project.playhead_beat, grid_rect.min.x);
                    ui.painter_at(grid_rect).line_segment(
                        [egui::pos2(x, grid_rect.min.y), egui::pos2(x, grid_rect.max.y)],
                        egui::Stroke::new(3.0_f32, Color32::from_rgb(255, 210, 90)),
                    );
                }

                // Row dividers on the header column (same Y as grid rows).
                let header_painter = ui.painter_at(left_rect);
                for &(top, _) in rows.iter().skip(1) {
                    let y = left_rect.min.y + RULER_HEIGHT + top;
                    if y < left_rect.min.y + stick + RULER_HEIGHT {
                        continue; // under the pinned corner
                    }
                    header_painter.line_segment(
                        [
                            egui::pos2(left_rect.min.x, y),
                            egui::pos2(left_rect.max.x, y),
                        ],
                        egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 25)),
                    );
                }
            });
    });

    // Add tracks right under the last one, where a new row will appear.
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.menu_button(format!("{} Add track", ph::PLUS), |ui| crate::ui::audio_track::add_track_menu(app, ui))
            .response
            .on_hover_text("Voice/audio, virtual instrument, drum machine or sampler");
        if ui
            .button(format!("{} Import audio…", ph::FILE_AUDIO))
            .on_hover_text("Add sound files as clips on new audio tracks (or drag them onto a track)")
            .clicked()
        {
            app.import_audio_dialog(crate::app::AudioTarget::NewTrack);
        }
        if ui.button(format!("{} Browse sounds", ph::MAGNIFYING_GLASS)).on_hover_text("Freesound loops, one-shots and effects, and your own sounds").clicked() {
            app.show_sound_browser = true;
        }
        if app.audio_imports_pending > 0 {
            ui.spinner();
        }
    });

    if let Some(origin) = app.timeline_grid_origin_x {
        handle_clip_drag(app, ui, origin);
    }
}

fn show_song_sections_panel(app: &mut DAWApp, ui: &mut Ui) {
    ui.collapsing("Song sections (A, B, C…)", |ui| {
        ui.label(
            egui::RichText::new(
                "Define structural sections with a label and bar count. Sections are placed \
                 end-to-end and shown as colored regions on the timeline.",
            )
            .small()
            .color(Color32::GRAY),
        );
        ui.horizontal(|ui| {
            ui.label("Label:");
            ui.text_edit_singleline(&mut app.new_section_label);
            ui.label("Bars:");
            ui.add(egui::DragValue::new(&mut app.new_section_bars).range(1..=256));
            if ui.button("+ Add section").clicked() {
                app.add_song_section();
            }
            if app.selected_song_section.is_some() && ui.button("Remove selected").clicked() {
                app.remove_selected_song_section();
            }
        });

        if app.project.sections.is_empty() {
            ui.label(
                egui::RichText::new("No sections yet — add A (8 bars), B (18 bars), etc.")
                    .small()
                    .color(Color32::GRAY),
            );
        } else {
            let beats_per_bar = app.project.beats_per_bar();
            let section_labels: Vec<(usize, String, Color32)> = app
                .project
                .sections
                .iter()
                .enumerate()
                .map(|(idx, section)| {
                    (
                        idx,
                        format!(
                            "{} · {} bars (beat {:.0}–{:.0})",
                            section.label,
                            section.bar_count,
                            section.start_beat,
                            section.end_beat(beats_per_bar),
                        ),
                        section_color(idx),
                    )
                })
                .collect();
            let mut jump_to = None;
            ui.horizontal_wrapped(|ui| {
                for (idx, label, color) in section_labels {
                    let selected = app.selected_song_section == Some(idx);
                    if ui
                        .selectable_label(selected, label)
                        .on_hover_text("Click to jump playhead to this section")
                        .clicked()
                    {
                        jump_to = Some(idx);
                    }
                    ui.colored_label(color, "■");
                }
            });
            if let Some(idx) = jump_to {
                app.jump_to_song_section(idx);
            }
        }
    });
}

fn draw_track_header_in_rect(app: &mut DAWApp, ui: &mut Ui, rect: Rect, index: usize) {
    let selected = app.current_track == index;
    let track_name = app.project.tracks[index].name.clone();
    let track_color = app.project.tracks[index].color;
    let instrument_label = app.project.tracks[index].instrument.label();
    let mut muted = app.project.tracks[index].muted;
    let recording = app.recording && selected;
    let color = Color32::from_rgb(track_color[0], track_color[1], track_color[2]);
    let clip_count = app.project.tracks[index].clips.len();

    let bg = if selected {
        blend(Color32::from_rgb(34, 34, 40), track_color, 0.28)
    } else if index % 2 == 0 {
        Color32::from_rgb(32, 32, 38)
    } else {
        Color32::from_rgb(36, 36, 42)
    };
    ui.painter_at(rect).rect_filled(rect, 0.0, bg);

    if selected {
        ui.painter_at(rect)
            .rect_stroke(rect, 0.0, egui::Stroke::new(2.0_f32, color));
    }

    let response = ui.interact(rect, ui.id().with(("track_header", index)), Sense::click());

    // Two lines: [● name ⏺ ..... M] then "instrument · n clips". Clipped to the row so a
    // long name can never spill into the next track.
    let inner = rect.shrink2(Vec2::new(8.0, 7.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
            ui.horizontal(|ui| {
                let icon = app.project.tracks[index].icon();
                let icon_resp = dj_widgets::icon_button(ui, icon, color, 18.0)
                    .on_hover_text("Track icon — click to change");
                let popup_id = ui.id().with(("icon_popup", index));
                if icon_resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup_id));
                }
                egui::popup::popup_below_widget(
                    ui,
                    popup_id,
                    &icon_resp,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(240.0);
                        if let Some(picked) = dj_widgets::icon_grid(ui, icon, color) {
                            app.project.tracks[index].icon = Some(picked);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    },
                );
                let name = ui.selectable_label(selected, egui::RichText::new(&track_name).strong());
                if name.clicked() {
                    app.select_track(index);
                }
                name.context_menu(|ui| track_context_menu(app, ui, index));
                if recording {
                    ui.colored_label(Color32::from_rgb(255, 60, 60), "⏺");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = egui::RichText::new("M").small().strong();
                    let mute = egui::Button::new(if muted {
                        label.color(Color32::BLACK)
                    } else {
                        label
                    })
                    .fill(if muted {
                        Color32::from_rgb(240, 190, 60)
                    } else {
                        Color32::from_rgb(55, 55, 64)
                    })
                    .min_size(Vec2::new(20.0, 16.0));
                    if ui.add(mute).on_hover_text("Mute track").clicked() {
                        muted = !muted;
                        app.project.tracks[index].muted = muted;
                    }
                    let open = app.project.tracks[index].lane_view.is_some();
                    let automated = app.project.tracks[index].has_automation();
                    let lane_btn = egui::Button::new(egui::RichText::new(ph::CHART_LINE).small().color(
                        if open {
                            Color32::BLACK
                        } else if automated {
                            dj_widgets::AUTOMATED
                        } else {
                            Color32::WHITE
                        },
                    ))
                    .fill(if open { dj_widgets::AUTOMATED } else { Color32::from_rgb(55, 55, 64) })
                    .min_size(Vec2::new(20.0, 16.0));
                    if ui
                        .add(lane_btn)
                        .on_hover_text("Effects over time: show / hide this track's automation lane")
                        .clicked()
                    {
                        let t = &mut app.project.tracks[index];
                        t.lane_view = if open {
                            None
                        } else {
                            // Open the first automated lane, else the filter.
                            Some(t.automation.iter().find(|l| !l.lane.is_empty()).map(|l| l.param).unwrap_or(FxParam::Filter))
                        };
                    }
                });
            });
            let clips = if clip_count == 1 { "1 clip".to_string() } else { format!("{clip_count} clips") };
            // Not selectable, so a right-click here still opens the track menu.
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{instrument_label} · {clips}"))
                        .small()
                        .color(Color32::GRAY),
                )
                .selectable(false),
            );
        });
    });

    if response.clicked() {
        app.select_track(index);
    }
    response.context_menu(|ui| track_context_menu(app, ui, index));
}

/// Right-click menu on a track header.
fn track_context_menu(app: &mut DAWApp, ui: &mut Ui, index: usize) {
    if ui
        .add_enabled(app.project.tracks.len() > 1, egui::Button::new("Delete track"))
        .on_disabled_hover_text("Can't delete the only track")
        .clicked()
    {
        app.request_delete_track(index);
        ui.close_menu();
    }
}

fn draw_track_clips(
    app: &mut DAWApp,
    ui: &mut Ui,
    painter: &egui::Painter,
    row_rect: Rect,
    track_index: usize,
    grid_origin_x: f32,
) {
    let track_color = app.project.tracks[track_index].color;
    let clips: Vec<crate::model::NoteClip> = app.project.tracks[track_index].clips.clone();
    let inner = row_rect.shrink2(Vec2::new(2.0, 6.0));
    let bw = beat_width(app);

    draw_audio_take(app, painter, inner, track_index);
    if clips.is_empty() {
        let audio = app.project.tracks[track_index].is_audio_track();
        if app.audio_take.map(|(t, _)| t) == Some(track_index) {
            return;
        }
        painter.text(
            inner.center(),
            egui::Align2::CENTER_CENTER,
            if audio {
                "empty — press Record to use the mic, or drop a sound file here"
            } else {
                "empty — record or draw notes to create a clip (or drop a sound file)"
            },
            theme::font(theme::FONT_MD),
            Color32::from_rgba_unmultiplied(180, 180, 180, 80),
        );
        return;
    }

    let color = Color32::from_rgb(track_color[0], track_color[1], track_color[2]);

    for (clip_idx, clip) in clips.iter().enumerate() {
        let is_selected = app.current_track == track_index
            && (app.selected_clip == Some(clip_idx) || app.selected_clip_ids.contains(&clip.id));

        let vis_len = clip.visible_length();
        let x0 = x_from_beat(app, clip.start_beat, inner.min.x);
        let x1 = x_from_beat(app, clip.start_beat + vis_len, inner.min.x);
        let clip_rect = Rect::from_min_max(
            egui::pos2(x0, inner.min.y),
            egui::pos2(x1.max(x0 + 12.0), inner.max.y),
        );

        let is_recording = app.recording && app.recording_clip == Some((track_index, clip_idx));
        let fill = if is_selected {
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 200)
        } else {
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 140)
        };
        painter.rect_filled(clip_rect, 6.0, fill);
        painter.rect_stroke(
            clip_rect,
            6.0,
            if is_recording {
                egui::Stroke::new(2.5_f32, Color32::from_rgb(255, 70, 70))
            } else {
                egui::Stroke::new(
                    if is_selected { 2.0_f32 } else { 1.0_f32 },
                    if is_selected {
                        Color32::WHITE
                    } else if clip.loop_enabled {
                        Color32::from_rgb(120, 230, 160)
                    } else {
                        color.gamma_multiply(1.3)
                    },
                )
            },
        );

        let label = if is_recording {
            format!("● REC {}", if app.recording_overdub { "overdub" } else { "" })
        } else if clip.is_audio() && clip.loop_enabled {
            format!("↻ {} {}", ph::WAVEFORM, clip.name)
        } else if clip.is_audio() {
            format!("{} {}", ph::WAVEFORM, clip.name)
        } else if clip.loop_enabled {
            format!("↻ {}", clip.name)
        } else {
            clip.name.clone()
        };
        painter.text(
            clip_rect.left_top() + Vec2::new(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            label,
            theme::font(theme::FONT_MD),
            Color32::WHITE,
        );

        if clip.is_audio() {
            draw_clip_waveform(app, painter, clip, clip_rect);
        } else {
            draw_clip_note_preview(painter, &clip, clip_rect, color);
        }

        if clip.loop_enabled {
            let loop_x1 = x_from_beat(app, clip.loop_end_beat, inner.min.x);
            if loop_x1 > x1 + 4.0 {
                // Each repeat is drawn as a dimmer copy of the bubble (opaque, so it reads
                // on light and dark themes) with the same mini piano roll inside.
                let one = (x1 - x0).max(4.0);
                let dim = blend(Color32::from_rgb(38, 38, 44), [color.r(), color.g(), color.b()], 0.45);
                let mut rx = x1;
                let mut n = 0;
                while rx < loop_x1 - 1.0 && n < 512 {
                    let rep = Rect::from_min_max(
                        egui::pos2(rx, inner.min.y + 1.0),
                        egui::pos2((rx + one).min(loop_x1), inner.max.y - 1.0),
                    );
                    painter.rect_filled(rep, 5.0, dim);
                    dashed_outline(painter, rep, Color32::from_rgb(140, 235, 170));
                    let full = Rect::from_min_size(rep.min, Vec2::new(one, rep.height()));
                    if clip.is_audio() {
                        draw_clip_waveform(app, &painter.with_clip_rect(rep), clip, full);
                    } else {
                        draw_clip_note_preview(&painter.with_clip_rect(rep), &clip, full, color);
                    }
                    rx += one;
                    n += 1;
                }
                painter.text(
                    egui::pos2(x1 + 6.0, inner.min.y + 4.0),
                    egui::Align2::LEFT_TOP,
                    "↻ loop",
                    theme::font(theme::FONT_XS),
                    Color32::from_rgb(160, 245, 190),
                );
            }
        }

        if app.current_track == track_index {
            interact_clip(app, ui, clip_rect, track_index, clip_idx, grid_origin_x, clip, bw);
        }
    }
}

/// An audio clip's waveform (mirrored peaks) under its name.
fn draw_clip_waveform(app: &DAWApp, painter: &egui::Painter, clip: &crate::model::NoteClip, clip_rect: Rect) {
    let Some(src) = &clip.audio else { return };
    let area = Rect::from_min_max(
        egui::pos2(clip_rect.min.x + 2.0, clip_rect.min.y + 17.0),
        egui::pos2(clip_rect.max.x - 2.0, clip_rect.max.y - 2.0),
    );
    if area.width() < 2.0 || area.height() < 4.0 {
        return;
    }
    let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
    let Some(loaded) = crate::library::audio_files::get(&src.file, app.audio.sample_rate()) else {
        let msg = match crate::library::audio_files::load_error(&src.file, app.audio.sample_rate()) {
            Some(_) => "⚠ sound file missing",
            None => "loading…",
        };
        painter.text(area.left_center(), egui::Align2::LEFT_CENTER, msg, theme::font(theme::FONT_XS), Color32::from_gray(220));
        return;
    };
    let bps = app.project.beats_per_second().max(1e-6);
    let secs_per_px = clip.visible_length() / bps / area.width() as f64;
    let trim_secs = clip.trim_start / bps;
    let mid = area.center().y;
    let half = area.height() * 0.5;
    let gain = src.gain;
    // Only the columns on screen.
    let vis = painter.clip_rect();
    let x_from = vis.min.x.max(area.min.x).floor() as i32;
    let x_to = vis.max.x.min(area.max.x).ceil() as i32;
    let stroke = egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 190));
    for x in x_from..x_to {
        let t0 = trim_secs + (x as f32 - area.min.x) as f64 * secs_per_px;
        if t0 > src.duration_secs {
            break;
        }
        let p = (loaded.peak_between(t0, t0 + secs_per_px) * gain).min(1.0);
        let h = (p * half).max(0.5);
        painter.line_segment([egui::pos2(x as f32 + 0.5, mid - h), egui::pos2(x as f32 + 0.5, mid + h)], stroke);
    }
}

/// While a voice take records: a red box growing from where it started to the playhead.
fn draw_audio_take(app: &DAWApp, painter: &egui::Painter, inner: Rect, track_index: usize) {
    let Some((t, start)) = app.audio_take else { return };
    if t != track_index {
        return;
    }
    let x0 = x_from_beat(app, start, inner.min.x);
    let x1 = x_from_beat(app, app.project.playhead_beat, inner.min.x).max(x0 + 4.0);
    let r = Rect::from_min_max(egui::pos2(x0, inner.min.y), egui::pos2(x1, inner.max.y));
    painter.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(220, 60, 70, 150));
    painter.rect_stroke(r, 6.0, egui::Stroke::new(2.0_f32, Color32::from_rgb(255, 70, 70)));
    let level = app.mic.as_ref().map(|m| m.level()).unwrap_or(0.0);
    painter.text(
        r.left_top() + Vec2::new(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        format!("● REC {}", ph::MICROPHONE),
        theme::font(theme::FONT_MD),
        Color32::WHITE,
    );
    let h = (level.sqrt() * (r.height() - 20.0) * 0.5).max(1.0);
    let mid = r.center().y + 7.0;
    painter.rect_filled(
        Rect::from_min_max(egui::pos2(x1 - 6.0, mid - h), egui::pos2(x1 - 2.0, mid + h)),
        1.0,
        Color32::WHITE,
    );
}

/// While files are dragged over the window: show where they can go.
fn draw_file_drop_hint(ui: &Ui, area: Rect) {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    if !hovering || area.width() < 10.0 {
        return;
    }
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("file_drop_hint")));
    let r = area.shrink(6.0);
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(20, 20, 26, 170));
    dashed_outline(&p, r, Color32::from_rgb(200, 200, 210));
    p.text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        format!("{}  Drop an audio file on a track — or anywhere else for a new audio track", ph::MUSIC_NOTES_PLUS),
        theme::font(theme::FONT_MD),
        Color32::WHITE,
    );
}

/// Opaque mix of `base` toward an RGB colour (`t` = 0 → base, 1 → colour).
fn blend(base: Color32, rgb: [u8; 3], t: f32) -> Color32 {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(mix(base.r(), rgb[0]), mix(base.g(), rgb[1]), mix(base.b(), rgb[2]))
}

fn dashed_outline(painter: &egui::Painter, r: Rect, color: Color32) {
    let stroke = egui::Stroke::new(1.0, color);
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// A miniature piano roll inside the bubble: x = time, y = pitch (high at the top),
/// width = note length, brightness = velocity. Pitch range fits the clip's own notes.
fn draw_clip_note_preview(
    painter: &egui::Painter,
    clip: &crate::model::NoteClip,
    clip_rect: Rect,
    _color: Color32,
) {
    let visible: Vec<&crate::model::Note> =
        clip.notes.iter().filter(|n| clip.note_is_visible(n)).collect();
    if visible.is_empty() {
        return;
    }
    // Below the name label, with a little padding.
    let area = Rect::from_min_max(
        egui::pos2(clip_rect.min.x + 3.0, clip_rect.min.y + 17.0),
        egui::pos2(clip_rect.max.x - 3.0, clip_rect.max.y - 3.0),
    );
    if area.height() < 4.0 || area.width() < 4.0 {
        return;
    }
    let lo = visible.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
    let hi = visible.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
    // At least an octave of range so a single repeated note sits mid-height.
    let span = (hi - lo).max(12.0);
    let mid = (hi + lo) * 0.5;
    let (lo, hi) = (mid - span * 0.5, mid + span * 0.5);
    let row_h = (area.height() / (span + 1.0)).clamp(1.5, 4.0);
    let vis_len = clip.visible_length().max(0.01) as f32;
    let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));

    for note in visible {
        let t0 = (note.start_beat - clip.trim_start) as f32 / vis_len;
        let t1 = (note.end_beat() - clip.trim_start) as f32 / vis_len;
        let x0 = area.min.x + t0 * area.width();
        let x1 = (area.min.x + t1 * area.width()).max(x0 + 2.0);
        let y_frac = (hi - note.pitch as f32) / (hi - lo).max(1.0);
        let y = area.min.y + y_frac * (area.height() - row_h);
        let alpha = (120.0 + 135.0 * note.velocity.clamp(0.0, 1.0)) as u8;
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + row_h)),
            1.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
        );
    }
}

fn interact_clip(
    app: &mut DAWApp,
    ui: &mut Ui,
    clip_rect: Rect,
    track_index: usize,
    clip_idx: usize,
    grid_origin_x: f32,
    clip: &crate::model::NoteClip,
    bw: f32,
) {
    let trim_start_handle = Rect::from_center_size(
        egui::pos2(clip_rect.min.x + 4.0, clip_rect.center().y),
        egui::vec2(CLIP_HANDLE_WIDTH, clip_rect.height() - 6.0),
    );
    let trim_end_handle = Rect::from_center_size(
        egui::pos2(clip_rect.max.x - 4.0, clip_rect.center().y),
        egui::vec2(CLIP_HANDLE_WIDTH, clip_rect.height() - 6.0),
    );
    let loop_handle = Rect::from_center_size(
        egui::pos2(
            clip_rect.min.x + (clip.loop_end_beat - clip.start_beat) as f32 * bw,
            clip_rect.center().y,
        ),
        egui::vec2(CLIP_HANDLE_WIDTH, clip_rect.height() - 6.0),
    );

    let body_rect = clip_rect.shrink2(egui::vec2(CLIP_HANDLE_WIDTH + 2.0, 0.0));

    let body_resp = ui.interact(
        body_rect,
        ui.id().with(("clip_body", track_index, clip_idx)),
        Sense::click_and_drag(),
    );
    let trim_start_resp = ui.interact(
        trim_start_handle,
        ui.id().with(("clip_trim_start", track_index, clip_idx)),
        Sense::drag(),
    );
    let trim_end_resp = ui.interact(
        trim_end_handle,
        ui.id().with(("clip_trim_end", track_index, clip_idx)),
        Sense::drag(),
    );
    let loop_resp = ui.interact(
        loop_handle,
        ui.id().with(("clip_loop_extend", track_index, clip_idx)),
        Sense::drag(),
    );

    if body_resp.hovered() || body_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if body_resp.hovered() && app.clip_drag.is_none() {
        let melodic = app.project.tracks.get(track_index).map(|t| !t.is_drum()).unwrap_or(false);
        if let (true, Some(pos)) = (melodic, body_resp.hover_pos()) {
            let beat = beat_from_x(app, pos.x, grid_origin_x);
            let mut spans = Vec::new();
            crate::app::clip_spans(clip, app.project.total_beats, &mut spans);
            let chord = crate::music::chord_segments(&spans)
                .into_iter()
                .find(|(a, b, _)| beat >= *a && beat < *b);
            let text = match chord {
                Some((_, _, c)) => format!(
                    "{}: {}  ({})\nBass note: {}",
                    clip.name,
                    c.name,
                    c.tone_names(),
                    crate::music::NOTE_NAMES[c.root as usize]
                ),
                None => clip.name.clone(),
            };
            body_resp.clone().on_hover_text_at_pointer(text);
        }
    }
    if trim_start_resp.hovered() || trim_end_resp.hovered() || loop_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    if body_resp.clicked() {
        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if add {
            app.toggle_clip_selected(track_index, clip_idx);
        } else {
            app.select_single_clip(track_index, clip_idx);
        }
    }
    body_resp.context_menu(|ui| clip_context_menu(app, ui, track_index, clip_idx));

    if trim_start_resp.drag_started() {
        app.selected_clip = Some(clip_idx);
        if let Some(pos) = trim_start_resp.interact_pointer_pos() {
            app.clip_drag = Some(ClipDragState {
                track_index,
                clip_index: clip_idx,
                mode: ClipDragMode::TrimStart,
                grab_beat: beat_from_x(app, pos.x, grid_origin_x),
                orig_start: clip.start_beat,
                orig_trim_start: clip.trim_start,
                orig_trim_end: clip.trim_end,
                orig_loop_end: clip.loop_end_beat,
            });
        }
    }
    if trim_end_resp.drag_started() {
        app.selected_clip = Some(clip_idx);
        if let Some(pos) = trim_end_resp.interact_pointer_pos() {
            app.clip_drag = Some(ClipDragState {
                track_index,
                clip_index: clip_idx,
                mode: ClipDragMode::TrimEnd,
                grab_beat: beat_from_x(app, pos.x, grid_origin_x),
                orig_start: clip.start_beat,
                orig_trim_start: clip.trim_start,
                orig_trim_end: clip.trim_end,
                orig_loop_end: clip.loop_end_beat,
            });
        }
    }
    if loop_resp.drag_started() {
        app.selected_clip = Some(clip_idx);
        if let Some(pos) = loop_resp.interact_pointer_pos() {
            app.clip_drag = Some(ClipDragState {
                track_index,
                clip_index: clip_idx,
                mode: ClipDragMode::ExtendLoop,
                grab_beat: beat_from_x(app, pos.x, grid_origin_x),
                orig_start: clip.start_beat,
                orig_trim_start: clip.trim_start,
                orig_trim_end: clip.trim_end,
                orig_loop_end: clip.loop_end_beat,
            });
        }
    }
    if body_resp.drag_started() {
        app.selected_clip = Some(clip_idx);
        if let Some(pos) = body_resp.interact_pointer_pos() {
            app.clip_drag = Some(ClipDragState {
                track_index,
                clip_index: clip_idx,
                mode: ClipDragMode::Move,
                grab_beat: beat_from_x(app, pos.x, grid_origin_x) - clip.start_beat,
                orig_start: clip.start_beat,
                orig_trim_start: clip.trim_start,
                orig_trim_end: clip.trim_end,
                orig_loop_end: clip.loop_end_beat,
            });
        }
    }
}

pub fn handle_clip_drag(app: &mut DAWApp, ui: &mut Ui, grid_origin_x: f32) {
    let Some(drag) = app.clip_drag else {
        return;
    };
    if !ui.input(|i| i.pointer.primary_down()) {
        app.clip_drag = None;
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
        return;
    };

    let beat = beat_from_x(app, pos.x, grid_origin_x);
    let track_idx = drag.track_index;
    let clip_idx = drag.clip_index;

    // Magnet: an edge within ~10 px of the playhead lands exactly on it.
    let playhead = app.project.playhead_beat;
    let snap_on = app.snap_clips_to_playhead && !ui.input(|i| i.modifiers.alt);
    let reach = 10.0 / beat_width(app).max(1.0) as f64;
    let near = |b: f64| snap_on && (b - playhead).abs() <= reach;
    // Otherwise edges and moves land on grid lines (so a clip can be padded to exactly
    // 4 bars, say); Alt drags freely.
    let free = ui.input(|i| i.modifiers.alt);
    let g = crate::ui::grid::grid_subdivision_beats(app.timeline_zoom);
    let gs = |b: f64| if free { b } else { ((b / g).round() * g).max(0.0) };
    let mut snapped = false;

    if let Some(clip) = app
        .project
        .tracks
        .get_mut(track_idx)
        .and_then(|t| t.clips.get_mut(clip_idx))
    {
        match drag.mode {
            ClipDragMode::Move => {
                let mut new_start = (beat - drag.grab_beat).max(0.0);
                let len = clip.visible_length();
                if near(new_start) {
                    new_start = playhead;
                    snapped = true;
                } else if near(new_start + len) && playhead - len >= 0.0 {
                    new_start = playhead - len;
                    snapped = true;
                } else {
                    new_start = gs(new_start);
                }
                let delta = new_start - clip.start_beat;
                clip.offset_on_timeline(delta);
            }
            ClipDragMode::TrimStart => {
                // The notes stay put; the left edge moves over them (hiding or revealing).
                let beat = if near(beat) {
                    snapped = true;
                    playhead
                } else {
                    gs(beat)
                };
                let origin = drag.orig_start - drag.orig_trim_start;
                clip.drag_left_edge(origin, beat);
            }
            ClipDragMode::TrimEnd => {
                let beat = if near(beat) {
                    snapped = true;
                    playhead
                } else {
                    gs(beat)
                };
                clip.drag_right_edge(beat);
            }
            ClipDragMode::ExtendLoop => {
                let beat = if near(beat) {
                    snapped = true;
                    playhead
                } else {
                    gs(beat)
                };
                clip.loop_enabled = true;
                clip.set_loop_end(beat.max(clip.start_beat + clip.visible_length()));
            }
        }
    }
    app.clip_snapped = snapped;
}

/// Right-click menu on a clip bubble. Right-clicking a clip outside the selection
/// selects just that clip first, like most editors.
fn clip_context_menu(app: &mut DAWApp, ui: &mut Ui, track_index: usize, clip_idx: usize) {
    let in_selection = app.current_track == track_index
        && app.selected_clip_indices().contains(&clip_idx);
    if !in_selection {
        app.select_single_clip(track_index, clip_idx);
    }
    let n = app.selected_clip_indices().len();
    let what = if n == 1 { "clip".to_string() } else { format!("{n} clips") };
    if ui.button(format!("Copy {what}  (Ctrl+C)")).clicked() {
        if let Some(json) = app.copy_selected_clips() {
            ui.ctx().copy_text(json);
        }
        ui.close_menu();
    }
    if ui
        .add_enabled(app.clip_clipboard.is_some(), egui::Button::new("Paste at playhead  (Ctrl+V)"))
        .clicked()
    {
        app.paste_clips_at_playhead();
        ui.close_menu();
    }
    if ui.button(format!("Duplicate {what}  (Ctrl+D)")).clicked() {
        app.duplicate_selected_clips();
        ui.close_menu();
    }
    if ui.button(format!("Move {what} to playhead")).clicked() {
        app.move_selected_clips_to_playhead();
        ui.close_menu();
    }
    ui.menu_button("Length", |ui| {
        for bars in [1u32, 2, 4, 8, 16] {
            let label = if bars == 1 { "1 bar".to_string() } else { format!("{bars} bars") };
            if ui
                .button(label)
                .on_hover_text("Pad out (or trim) the selected clips to this length; turn on Loop to repeat it")
                .clicked()
            {
                app.set_selected_clip_length_bars(bars as f64);
                ui.close_menu();
            }
        }
    });
    let any_audio = app
        .project
        .tracks
        .get(app.current_track)
        .map(|t| app.selected_clip_indices().iter().any(|&i| t.clips.get(i).map(|c| c.is_audio()).unwrap_or(false)))
        .unwrap_or(false);
    if !any_audio {
    ui.menu_button("Speed", |ui| {
        for (label, speed) in [("Half speed", 0.5), ("Slower 5%", 1.0 / 1.05), ("Faster 5%", 1.05), ("Double speed", 2.0)] {
            if ui.button(label).clicked() {
                app.set_selected_clips_speed(speed);
                ui.close_menu();
            }
        }
        ui.separator();
        for bars in [1u32, 2, 4, 8] {
            let label = if bars == 1 { "Stretch to 1 bar".to_string() } else { format!("Stretch to {bars} bars") };
            if ui
                .button(label)
                .on_hover_text("Speed up or slow down so the clip lasts exactly this long")
                .clicked()
            {
                app.stretch_selected_clips_to_bars(bars as f64);
                ui.close_menu();
            }
        }
    });
    }
    if ui.button("Split at playhead  (Ctrl+E)").clicked() {
        app.split_clips_at_playhead();
        ui.close_menu();
    }
    if !any_audio
        && ui
            .button(format!("Quantize to {}  (Ctrl+U)", crate::app::quantize_label(app.quantize_grid)))
            .clicked()
    {
        app.quantize_selected_clips();
        ui.close_menu();
    }
    if ui.button("Loop these clips").on_hover_text("Set the transport loop around the selection and turn it on").clicked() {
        app.loop_region = None;
        app.loop_enabled = false;
        app.toggle_loop();
        ui.close_menu();
    }
    if !any_audio
        && ui
        .add_enabled(n >= 2, egui::Button::new(format!("Merge {what} into one")))
        .on_disabled_hover_text("Ctrl+click or Shift+click more clips to merge them")
        .clicked()
    {
        app.merge_selected_clips();
        ui.close_menu();
    }
    if ui.button("Select all clips on track").clicked() {
        app.select_all_clips();
        ui.close_menu();
    }
    ui.separator();
    if ui.button(format!("Delete {what}")).clicked() {
        app.delete_selected_clips();
        ui.close_menu();
    }
}

/// Left-column controls for an open automation lane: which parameter, clear, close.
fn draw_lane_header(app: &mut DAWApp, ui: &mut Ui, rect: Rect, index: usize) {
    ui.painter_at(rect).rect_filled(rect, 0.0, Color32::from_rgb(28, 29, 34));
    let Some(param) = app.project.tracks[index].lane_view else { return };
    let inner = rect.shrink2(Vec2::new(8.0, 6.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
        let mut choice = param;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(ph::CHART_LINE).color(dj_widgets::AUTOMATED));
            egui::ComboBox::from_id_salt(("lane_param", index))
                .width(TRACK_HEADER_WIDTH - 44.0)
                .selected_text(egui::RichText::new(param.label()).small())
                .show_ui(ui, |ui| {
                    for &p in FxParam::all() {
                        let has = app.project.tracks[index].lane(p).is_some();
                        let label = if has { format!("{} ●", p.label()) } else { p.label().to_string() };
                        ui.selectable_value(&mut choice, p, label);
                    }
                });
        });
        ui.horizontal(|ui| {
            let has = app.project.tracks[index].lane(param).is_some();
            if ui
                .add_enabled(has, egui::Button::new(egui::RichText::new(format!("{} Clear", ph::TRASH)).small()))
                .on_hover_text("Remove every point on this lane (the knob keeps its current value)")
                .clicked()
            {
                app.dj_clear_automation(crate::dj::DjTarget::Track(index, param));
            }
            if ui
                .button(egui::RichText::new(format!("{} Hide", ph::X)).small())
                .clicked()
            {
                app.project.tracks[index].lane_view = None;
            }
        });
        if choice != param {
            app.project.tracks[index].lane_view = Some(choice);
        }
    });
}

/// An automation lane under a track: the curve over time for one parameter.
fn draw_lane(
    app: &mut DAWApp,
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    index: usize,
    origin_x: f32,
) {
    let Some(param) = app.project.tracks[index].lane_view else { return };
    let c = app.project.tracks[index].color;
    draw_target_lane(
        app,
        ui,
        painter,
        rect,
        DjTarget::Track(index, param),
        origin_x,
        Color32::from_rgb(c[0], c[1], c[2]),
    );
}

/// Range, neutral value and name of what a lane automates.
fn lane_spec(t: DjTarget) -> (f32, f32, bool, f32, String) {
    match t {
        DjTarget::Track(_, p) => {
            let (lo, hi) = p.range();
            (lo, hi, p.bipolar() || p == FxParam::Volume, p.neutral(), p.label().to_string())
        }
        DjTarget::Crossfader => (-1.0, 1.0, true, 0.0, "Crossfader".to_string()),
    }
}

fn lane_points(app: &DAWApp, t: DjTarget) -> Vec<(f64, f32)> {
    let lane = match t {
        DjTarget::Track(i, p) => app.project.tracks.get(i).and_then(|tr| tr.lane(p)),
        DjTarget::Crossfader => Some(&app.project.dj.crossfader_lane),
    };
    lane.map(|l| l.points.iter().map(|p| (p.beat, p.value)).collect()).unwrap_or_default()
}

fn lane_mut(app: &mut DAWApp, t: DjTarget) -> &mut crate::model::automation::AutomationLane {
    match t {
        DjTarget::Track(i, p) => app.project.tracks[i].lane_mut(p),
        DjTarget::Crossfader => &mut app.project.dj.crossfader_lane,
    }
}

fn lane_static(app: &DAWApp, t: DjTarget) -> f32 {
    match t {
        DjTarget::Track(i, p) => app.project.tracks[i].static_value(p),
        DjTarget::Crossfader => app.project.dj.crossfader,
    }
}

fn lane_value_at(app: &DAWApp, t: DjTarget, beat: f64) -> f32 {
    match t {
        DjTarget::Track(i, p) => app.project.tracks[i].value_at(p, beat),
        DjTarget::Crossfader => app.project.dj.crossfader_at(beat),
    }
}

fn lane_describe(t: DjTarget, v: f32) -> String {
    match t {
        DjTarget::Track(_, p) => p.describe(v),
        DjTarget::Crossfader => {
            if v < -0.95 {
                "all A".to_string()
            } else if v > 0.95 {
                "all B".to_string()
            } else if v.abs() < 0.05 {
                "centre".to_string()
            } else if v < 0.0 {
                format!("{:.0}% toward A", -v * 100.0)
            } else {
                format!("{:.0}% toward B", v * 100.0)
            }
        }
    }
}

/// An automation curve for any DJ target (a track effect or the crossfader). Click to
/// add a point, drag to move it, double- or right-click to delete it.
fn draw_target_lane(
    app: &mut DAWApp,
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    target: DjTarget,
    origin_x: f32,
    color: Color32,
) {
    let (lo, hi, bipolar, neutral, label) = lane_spec(target);
    let clamp = |v: f32| v.clamp(lo, hi);
    painter.rect_filled(rect, 0.0, Color32::from_rgb(26, 27, 32));
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, Color32::from_rgb(50, 52, 60)),
    );
    let area = rect.shrink2(Vec2::new(0.0, 6.0));
    let y_for = |v: f32| area.max.y - (v - lo) / (hi - lo) * area.height();
    let v_for = |y: f32| clamp(lo + (area.max.y - y) / area.height() * (hi - lo));
    if bipolar {
        let y = y_for(neutral);
        painter.extend(egui::Shape::dashed_line(
            &[egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)],
            egui::Stroke::new(1.0, Color32::from_rgb(60, 62, 72)),
            4.0,
            4.0,
        ));
    }

    let points = lane_points(app, target);
    let bw = beat_width(app);
    let pos_of = |b: f64, v: f32| egui::pos2(origin_x + b as f32 * bw, y_for(v));
    let beat_at = |x: f32| ((x - origin_x) / bw).max(0.0) as f64;

    if points.is_empty() {
        let v = lane_static(app, target);
        painter.line_segment(
            [egui::pos2(rect.min.x, y_for(v)), egui::pos2(rect.max.x, y_for(v))],
            egui::Stroke::new(1.0, Color32::from_rgb(110, 112, 124)),
        );
        painter.text(
            egui::pos2(rect.min.x + 8.0, rect.min.y + 6.0),
            egui::Align2::LEFT_TOP,
            format!(
                "{label}: fixed at {}. Click to add points, or arm WRITE in DJ mode and move the control while playing.",
                lane_describe(target, v)
            ),
            theme::font(theme::FONT_SM),
            Color32::from_rgb(140, 142, 154),
        );
    } else {
        let curve = dj_widgets::mix(Color32::from_rgb(26, 27, 32), color, 0.9);
        let mut line = vec![egui::pos2(rect.min.x, y_for(points[0].1))];
        line.extend(points.iter().map(|&(b, v)| pos_of(b, v)));
        line.push(egui::pos2(rect.max.x, y_for(points[points.len() - 1].1)));
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b.x - a.x < 0.5 {
                continue;
            }
            painter.add(egui::Shape::convex_polygon(
                vec![a, b, egui::pos2(b.x, area.max.y), egui::pos2(a.x, area.max.y)],
                dj_widgets::mix(Color32::from_rgb(26, 27, 32), color, 0.18),
                egui::Stroke::NONE,
            ));
        }
        painter.add(egui::Shape::line(line, egui::Stroke::new(2.0, curve)));
    }

    // Interaction.
    let id = ui.id().with(("lane", target));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
    let near = |p: egui::Pos2| -> Option<usize> {
        points
            .iter()
            .enumerate()
            .map(|(i, &(b, v))| (i, pos_of(b, v).distance(p)))
            .filter(|(_, d)| *d < 8.0)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
    };
    let hovered_point = pointer.and_then(near);
    let drag_key = id.with("drag");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_key)).flatten();
    let snap = |b: f64| ((b / LANE_SNAP).round() * LANE_SNAP).max(0.0);

    if resp.drag_started() {
        if let Some(p) = pointer {
            dragging = Some(match near(p) {
                Some(i) => i,
                None => lane_mut(app, target).set_point(snap(beat_at(p.x)), v_for(p.y)),
            });
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(p)) = (dragging, pointer) {
            let beat = snap(beat_at(p.x));
            lane_mut(app, target).move_point(i, beat, v_for(p.y));
        }
    }
    if resp.drag_stopped() {
        dragging = None;
    }
    ui.data_mut(|d| d.insert_temp(drag_key, dragging));

    let delete = resp.double_clicked() || resp.secondary_clicked();
    if delete {
        if let Some(i) = hovered_point {
            let lane = lane_mut(app, target);
            lane.remove_point(i);
            if lane.is_empty() {
                if let DjTarget::Track(ti, param) = target {
                    app.project.tracks[ti].clear_lane(param);
                }
            }
        }
    } else if resp.clicked() && hovered_point.is_none() {
        if let Some(p) = pointer {
            lane_mut(app, target).set_point(snap(beat_at(p.x)), v_for(p.y));
        }
    }

    // Points (drawn after edits so they track the cursor this frame).
    for (i, (b, v)) in lane_points(app, target).into_iter().enumerate() {
        let hot = hovered_point == Some(i) || dragging == Some(i);
        let c = pos_of(b, v);
        painter.circle_filled(c, if hot { 5.5 } else { 3.5 }, if hot { Color32::WHITE } else { color });
        painter.circle_stroke(c, if hot { 5.5 } else { 3.5 }, egui::Stroke::new(1.0, Color32::from_rgb(16, 16, 20)));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if hovered_point.is_some() { CursorIcon::Grab } else { CursorIcon::Crosshair });
        if let Some(p) = pointer {
            let beat = beat_at(p.x);
            resp.on_hover_text(format!(
                "{label} at beat {:.2}: {}\nClick = add point · drag = move · double/right-click = delete",
                beat + 1.0,
                lane_describe(target, lane_value_at(app, target, beat))
            ));
        }
    }
}

/// Every recorded DJ move in the project, for the DJ row's picker: the crossfader plus
/// each track parameter that has automation.
fn dj_targets(app: &DAWApp) -> Vec<(DjTarget, String, bool)> {
    let mut out = vec![(
        DjTarget::Crossfader,
        "Crossfader".to_string(),
        !app.project.dj.crossfader_lane.is_empty(),
    )];
    for (i, t) in app.project.tracks.iter().enumerate() {
        for &p in FxParam::all() {
            if t.lane(p).map(|l| !l.is_empty()).unwrap_or(false) {
                out.push((DjTarget::Track(i, p), format!("{} · {}", t.name, p.label()), true));
            }
        }
    }
    out
}

/// The DJ row is shown once there are recorded DJ moves, or while DJ mode is open.
pub fn show_dj_row(app: &DAWApp) -> bool {
    app.show_dj_panel
        || !app.project.dj.crossfader_lane.is_empty()
        || app.project.tracks.iter().any(|t| t.has_automation())
}

/// Header of the DJ row: what's recorded, and which lane to show and edit.
fn draw_dj_row_header(app: &mut DAWApp, ui: &mut Ui, rect: Rect) {
    ui.painter_at(rect).rect_filled(rect, 0.0, Color32::from_rgb(30, 26, 36));
    let targets = dj_targets(app);
    if !targets.iter().any(|(t, _, _)| *t == app.dj_row_target) {
        app.dj_row_target = DjTarget::Crossfader;
    }
    let recorded = targets.iter().filter(|t| t.2).count();
    let inner = rect.shrink2(Vec2::new(8.0, 6.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("{} DJ mix", ph::VINYL_RECORD)).strong());
            ui.label(
                egui::RichText::new(if recorded == 1 { "1 lane".to_string() } else { format!("{recorded} lanes") })
                    .small()
                    .color(Color32::GRAY),
            );
        });
        let current = targets
            .iter()
            .find(|(t, _, _)| *t == app.dj_row_target)
            .map(|(_, l, _)| l.clone())
            .unwrap_or_default();
        let mut choice = app.dj_row_target;
        egui::ComboBox::from_id_salt("dj_row_target")
            .width(TRACK_HEADER_WIDTH - 20.0)
            .selected_text(egui::RichText::new(current).small())
            .show_ui(ui, |ui| {
                for (t, label, has) in &targets {
                    let text = if *has { format!("{label} ●") } else { label.clone() };
                    ui.selectable_value(&mut choice, *t, text);
                }
            });
        app.dj_row_target = choice;
        let has = targets.iter().any(|(t, _, h)| *t == app.dj_row_target && *h);
        if ui
            .add_enabled(has, egui::Button::new(egui::RichText::new(format!("{} Clear", ph::TRASH)).small()))
            .on_hover_text("Remove the recorded moves on this lane")
            .clicked()
        {
            app.dj_clear_automation(app.dj_row_target);
        }
    });
}

/// The DJ row's lane: the selected recorded move as an editable curve, with small marks
/// along the top wherever any other lane changes.
fn draw_dj_row(app: &mut DAWApp, ui: &mut Ui, painter: &egui::Painter, rect: Rect, origin_x: f32) {
    let target = app.dj_row_target;
    draw_target_lane(app, ui, painter, rect, target, origin_x, Color32::from_rgb(230, 160, 50));
    let bw = beat_width(app);
    for (t, _, has) in dj_targets(app) {
        if !has || t == target {
            continue;
        }
        let color = match t {
            DjTarget::Track(i, _) => {
                let c = app.project.tracks[i].color;
                Color32::from_rgb(c[0], c[1], c[2])
            }
            DjTarget::Crossfader => Color32::from_rgb(230, 160, 50),
        };
        for (b, _) in lane_points(app, t) {
            let x = origin_x + b as f32 * bw;
            painter.line_segment(
                [egui::pos2(x, rect.min.y + 1.0), egui::pos2(x, rect.min.y + 6.0)],
                egui::Stroke::new(1.5_f32, color),
            );
        }
    }
}
