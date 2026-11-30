use crate::app::DAWApp;
use crate::ui::theme;
use egui::{Color32, Painter, Rect, Ui};

pub const RULER_HEIGHT: f32 = 22.0;
pub const MIN_ZOOM: f32 = 0.12;
pub const MAX_ZOOM: f32 = 6.0;

pub fn beat_width(app: &DAWApp) -> f32 {
    crate::ui::constants::BEAT_WIDTH * app.timeline_zoom
}

pub fn beat_from_x(app: &DAWApp, x: f32, origin_x: f32) -> f64 {
    ((x - origin_x) / beat_width(app)).max(0.0) as f64
}

pub fn x_from_beat(app: &DAWApp, beat: f64, origin_x: f32) -> f32 {
    origin_x + beat as f32 * beat_width(app)
}

/// Round to the nearest visible grid line (the subdivision depends on zoom).
pub fn snap_to_grid(app: &DAWApp, beat: f64) -> f64 {
    let g = grid_subdivision_beats(app.timeline_zoom);
    ((beat / g).round() * g).max(0.0)
}

/// Where the playhead should go for a click/drag at `beat`: on a grid line when
/// "snap playhead" is on, unless Alt is held.
pub fn playhead_target(app: &DAWApp, ui: &Ui, beat: f64) -> f64 {
    if app.snap_playhead && !ui.input(|i| i.modifiers.alt) {
        snap_to_grid(app, beat)
    } else {
        beat
    }
}

/// Height of the loop strip along the top of the timeline ruler.
pub const LOOP_STRIP_HEIGHT: f32 = 11.0;

#[derive(Clone, Copy)]
enum LoopDrag {
    /// Dragging out a new loop from this beat.
    New(f64),
    /// Moving one edge; the other edge stays at this beat.
    Edge(f64),
    /// Moving the whole loop; pointer offset from its start.
    Move(f64),
}

/// The loop strip: drag to set a loop, drag its edges to resize it, drag the middle to
/// move it, click it to turn looping on or off. Also shades the loop over the tracks.
fn loop_strip(app: &mut DAWApp, ui: &mut Ui, strip: Rect, grid: Rect, id: &str) {
    let origin_x = strip.min.x;
    let resp = ui
        .interact(strip, ui.id().with((id, "loop_strip")), egui::Sense::click_and_drag())
        .on_hover_text("Loop: drag here to set a loop · drag its ends to resize · click it to turn looping on/off (Ctrl+L)");
    let drag_id = ui.id().with((id, "loop_drag"));
    let free = ui.input(|i| i.modifiers.alt);
    let beat_at = |app: &DAWApp, x: f32| {
        let b = beat_from_x(app, x, origin_x);
        if free { b } else { snap_to_grid(app, b) }
    };

    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let b = beat_at(app, pos.x);
            let mode = match app.loop_region {
                Some((s, e)) => {
                    let (xs, xe) = (x_from_beat(app, s, origin_x), x_from_beat(app, e, origin_x));
                    if (pos.x - xs).abs() <= 6.0 {
                        LoopDrag::Edge(e)
                    } else if (pos.x - xe).abs() <= 6.0 {
                        LoopDrag::Edge(s)
                    } else if pos.x > xs && pos.x < xe {
                        LoopDrag::Move(beat_from_x(app, pos.x, origin_x) - s)
                    } else {
                        LoopDrag::New(b)
                    }
                }
                None => LoopDrag::New(b),
            };
            ui.data_mut(|d| d.insert_temp(drag_id, mode));
        }
    }
    if resp.dragged() {
        let mode: Option<LoopDrag> = ui.data(|d| d.get_temp(drag_id));
        if let (Some(mode), Some(pos)) = (mode, resp.interact_pointer_pos()) {
            let b = beat_at(app, pos.x);
            match mode {
                LoopDrag::New(a) | LoopDrag::Edge(a) => app.set_loop_region(a, b),
                LoopDrag::Move(offset) => {
                    if let Some((s, e)) = app.loop_region {
                        let len = e - s;
                        let raw = beat_from_x(app, pos.x, origin_x) - offset;
                        let start = if free { raw } else { snap_to_grid(app, raw) };
                        let start = start.clamp(0.0, (app.project.total_beats - len).max(0.0));
                        app.loop_region = Some((start, start + len));
                    }
                }
            }
        }
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<LoopDrag>(drag_id));
    }

    // The loop's start and end lines can be grabbed anywhere down the timeline too.
    if let (true, Some((s, e))) = (app.loop_enabled, app.loop_region) {
        for (which, beat) in [(0u8, s), (1u8, e)] {
            let x = x_from_beat(app, beat, origin_x);
            let hit = Rect::from_min_max(egui::pos2(x - 4.0, grid.min.y), egui::pos2(x + 4.0, grid.max.y));
            let r = ui.interact(hit, ui.id().with((id, "loop_edge", which)), egui::Sense::drag());
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            if r.dragged() {
                if let Some(pos) = r.interact_pointer_pos() {
                    let b = beat_at(app, pos.x);
                    if which == 0 {
                        app.set_loop_region(b.min(e - 0.25), e);
                    } else {
                        app.set_loop_region(s, b.max(s + 0.25));
                    }
                }
            }
        }
    }
    if resp.clicked() {
        if let (Some(pos), Some((s, e))) = (resp.interact_pointer_pos(), app.loop_region) {
            let b = beat_from_x(app, pos.x, origin_x);
            if b >= s && b <= e {
                app.loop_enabled = !app.loop_enabled;
            }
        }
    }

    let painter = ui.painter();
    painter.rect_filled(strip, 0.0, Color32::from_rgb(20, 20, 26));
    if let Some((s, e)) = app.loop_region {
        let r = Rect::from_min_max(
            egui::pos2(x_from_beat(app, s, origin_x), strip.min.y),
            egui::pos2(x_from_beat(app, e, origin_x), strip.max.y),
        );
        let (fill, edge) = if app.loop_enabled {
            (Color32::from_rgb(230, 160, 50), Color32::from_rgb(255, 200, 90))
        } else {
            (Color32::from_rgb(80, 80, 92), Color32::from_rgb(130, 130, 145))
        };
        painter.rect_filled(r, 2.0, fill);
        // Grab handles: a darker bracket at each end.
        for (x, dir) in [(r.min.x, 1.0_f32), (r.max.x, -1.0_f32)] {
            painter.rect_filled(
                Rect::from_min_max(
                    egui::pos2(x.min(x + dir * 5.0), strip.min.y),
                    egui::pos2(x.max(x + dir * 5.0), strip.max.y),
                ),
                1.0,
                edge,
            );
        }
        if app.loop_enabled {
            // Faint band over the tracks, with the loop's ends marked.
            let band = Rect::from_min_max(egui::pos2(r.min.x, grid.min.y), egui::pos2(r.max.x, grid.max.y));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(230, 160, 50, 18));
            for x in [r.min.x, r.max.x] {
                painter.line_segment(
                    [egui::pos2(x, strip.min.y), egui::pos2(x, grid.max.y)],
                    egui::Stroke::new(1.0_f32, edge),
                );
            }
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
}

pub fn grid_subdivision_beats(zoom: f32) -> f64 {
    if zoom >= 4.0 {
        0.125
    } else if zoom >= 2.0 {
        0.25
    } else if zoom >= 1.0 {
        0.5
    } else {
        1.0
    }
}

pub fn show_zoom_controls(app: &mut DAWApp, ui: &mut Ui, id: &str) {
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            ui.label("Zoom:");
            if ui.button("−").clicked() {
                app.adjust_timeline_zoom(-0.15);
            }
            ui.add(
                egui::Slider::new(&mut app.timeline_zoom, MIN_ZOOM..=MAX_ZOOM).logarithmic(true),
            );
            if ui.button("+").clicked() {
                app.adjust_timeline_zoom(0.15);
            }
            ui.label(format!("{:.0}%", app.timeline_zoom * 100.0));
        });
    });
}

pub fn handle_zoom_scroll(app: &mut DAWApp, ui: &Ui, hovered: bool) {
    if !hovered {
        return;
    }
    let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.raw_scroll_delta.y);
    if scroll.abs() < 0.01 {
        return;
    }
    let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
    if ctrl {
        let factor = if scroll > 0.0 { 1.12 } else { 1.0 / 1.12 };
        app.timeline_zoom = (app.timeline_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    }
}

/// The movable playhead: click or drag anywhere in the ruler, or grab the red line in the
/// grid. Draws the line plus a triangular handle in the ruler. While playing, keeps the
/// playhead on screen by scrolling the enclosing horizontal `ScrollArea`.
pub fn playhead_scrubber(app: &mut DAWApp, ui: &mut Ui, ruler: Rect, grid: Rect, id: &str) {
    let origin_x = ruler.min.x;
    let (strip, ruler_rest) = (
        Rect::from_min_max(ruler.min, egui::pos2(ruler.max.x, ruler.min.y + LOOP_STRIP_HEIGHT)),
        Rect::from_min_max(egui::pos2(ruler.min.x, ruler.min.y + LOOP_STRIP_HEIGHT), ruler.max),
    );
    loop_strip(app, ui, strip, grid, id);
    let ruler_resp = ui.interact(ruler_rest, ui.id().with((id, "ruler")), egui::Sense::click_and_drag());

    // Grab handles: ▼ in the ruler at the top, ▲ at the bottom of the tracks, and the line.
    const S: f32 = 8.0;
    let x = x_from_beat(app, app.project.playhead_beat, origin_x);
    let line_hit = Rect::from_min_max(egui::pos2(x - 6.0, grid.min.y), egui::pos2(x + 6.0, grid.max.y));
    let line_resp = ui.interact(line_hit, ui.id().with((id, "line")), egui::Sense::drag());
    let bottom_hit = Rect::from_min_max(
        egui::pos2(x - S - 4.0, grid.max.y - 2.0 * S - 2.0),
        egui::pos2(x + S + 4.0, grid.max.y),
    );
    let bottom_resp = ui.interact(bottom_hit, ui.id().with((id, "bottom")), egui::Sense::drag());

    let active = ruler_resp.dragged() || line_resp.dragged() || bottom_resp.dragged();
    let hovered = ruler_resp.hovered() || line_resp.hovered() || bottom_resp.hovered();
    if hovered || active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if ruler_resp.clicked() || active {
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            let beat = playhead_target(app, ui, beat_from_x(app, pos.x, origin_x));
            app.set_playhead(beat);
        }
    }

    let x = x_from_beat(app, app.project.playhead_beat, origin_x);
    let hot = active || hovered;
    let color = if hot { Color32::from_rgb(255, 130, 130) } else { Color32::from_rgb(255, 80, 80) };
    let painter = ui.painter();
    painter.line_segment(
        [egui::pos2(x, grid.min.y), egui::pos2(x, grid.max.y)],
        egui::Stroke::new(if hot { 3.0 } else { 2.0 }, color),
    );
    let outline = egui::Stroke::new(1.0, Color32::from_rgb(120, 20, 20));
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x - S, ruler.min.y + 2.0),
            egui::pos2(x + S, ruler.min.y + 2.0),
            egui::pos2(x, ruler.max.y - 1.0),
        ],
        color,
        outline,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x, grid.max.y - 2.0 * S),
            egui::pos2(x + S, grid.max.y - 1.0),
            egui::pos2(x - S, grid.max.y - 1.0),
        ],
        color,
        outline,
    ));

    if app.playing && !active {
        let view = ui.clip_rect();
        if x > view.max.x - 30.0 || x < view.min.x {
            // Follow horizontally only. scroll_to_rect also scrolled the enclosing vertical
            // ScrollArea to the grid top, pushing the bar-number ruler out of view.
            // Not animated: the playhead stays off-screen during an animation and the
            // deltas would pile up.
            ui.scroll_with_delta_animation(
                egui::vec2(view.min.x + 40.0 - x, 0.0),
                egui::style::ScrollAnimation::none(),
            );
        }
    }
}

pub fn draw_time_ruler(app: &DAWApp, painter: &Painter, rect: Rect, total_beats: f32) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(28, 28, 34));

    let beats_per_bar = app.project.time_sig_numerator as i32;
    let bw = beat_width(app);
    let show_sub_beats = bw >= 14.0;

    for beat in 0..=(total_beats as i32) {
        let x = rect.min.x + beat as f32 * bw;
        if x > rect.max.x + 1.0 {
            break;
        }
        let is_bar = beat % beats_per_bar == 0;
        if is_bar {
            painter.line_segment(
                [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
                egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
            );
            let bar_num = beat / beats_per_bar + 1;
            painter.text(
                egui::pos2(x + 4.0, rect.min.y + 2.0),
                egui::Align2::LEFT_TOP,
                format!("Bar {bar_num}"),
                theme::font(theme::FONT_SM),
                Color32::from_rgb(210, 210, 230),
            );
        } else if show_sub_beats {
            painter.line_segment(
                [
                    egui::pos2(x, rect.min.y + 10.0),
                    egui::pos2(x, rect.max.y),
                ],
                egui::Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 35)),
            );
        }

        if show_sub_beats && !is_bar {
            let beat_in_bar = (beat % beats_per_bar) + 1;
            painter.text(
                egui::pos2(x + 2.0, rect.min.y + 11.0),
                egui::Align2::LEFT_TOP,
                beat_in_bar.to_string(),
                theme::font(theme::FONT_XS),
                Color32::from_rgb(130, 130, 150),
            );
        } else if is_bar && bw >= 28.0 {
            for b in 1..beats_per_bar {
                let bx = rect.min.x + (beat + b) as f32 * bw;
                if bx > rect.max.x {
                    break;
                }
                painter.text(
                    egui::pos2(bx + 2.0, rect.min.y + 11.0),
                    egui::Align2::LEFT_TOP,
                    (b + 1).to_string(),
                    theme::font(theme::FONT_XS),
                    Color32::from_rgb(130, 130, 150),
                );
            }
        }
    }
}

pub fn draw_beat_grid_lines(app: &DAWApp, painter: &Painter, rect: Rect, total_beats: f32) {
    let beats_per_bar = app.project.time_sig_numerator as i32;
    let bw = beat_width(app);
    let subdiv = grid_subdivision_beats(app.timeline_zoom);
    let show_subdiv = subdiv < 1.0 && bw * subdiv as f32 >= 6.0;

    if show_subdiv {
        let max_units = (total_beats as f64 / subdiv) as i32 + 2;
        for unit in 0..=max_units {
            let beat = unit as f64 * subdiv;
            if beat > total_beats as f64 + 0.001 {
                break;
            }
            let x = rect.min.x + beat as f32 * bw;
            let is_bar = (beat.round() as i32) % beats_per_bar == 0 && (beat.fract() < 0.001);
            let is_beat = (beat * 4.0).fract() < 0.001;
            let color = if is_bar {
                Color32::from_rgba_unmultiplied(255, 255, 255, 55)
            } else if is_beat {
                Color32::from_rgba_unmultiplied(255, 255, 255, 30)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 12)
            };
            let width = if is_bar { 1.5_f32 } else if is_beat { 0.75_f32 } else { 0.5_f32 };
            painter.line_segment(
                [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
                egui::Stroke::new(width, color),
            );
        }
    } else {
        for beat in 0..=total_beats as i32 {
            let x = rect.min.x + beat as f32 * bw;
            let is_bar = beat % beats_per_bar == 0;
            let color = if is_bar {
                Color32::from_rgba_unmultiplied(255, 255, 255, 60)
            } else if bw >= 8.0 {
                Color32::from_rgba_unmultiplied(255, 255, 255, 25)
            } else {
                continue;
            };
            let width = if is_bar { 1.5_f32 } else { 0.5_f32 };
            painter.line_segment(
                [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
                egui::Stroke::new(width, color),
            );
        }
    }
}

const SECTION_COLORS: [(u8, u8, u8); 6] = [
    (80, 120, 200),
    (120, 180, 100),
    (200, 130, 80),
    (180, 100, 180),
    (200, 180, 80),
    (100, 180, 180),
];

pub fn section_color(index: usize) -> Color32 {
    let (r, g, b) = SECTION_COLORS[index % SECTION_COLORS.len()];
    Color32::from_rgb(r, g, b)
}

pub fn draw_song_sections(
    app: &DAWApp,
    painter: &Painter,
    rect: Rect,
    show_labels: bool,
) {
    let beats_per_bar = app.project.beats_per_bar();
    for (idx, section) in app.project.sections.iter().enumerate() {
        let x0 = x_from_beat(app, section.start_beat, rect.min.x);
        let x1 = x_from_beat(app, section.end_beat(beats_per_bar), rect.min.x);
        let color = section_color(idx);
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(x0, rect.min.y), egui::pos2(x1, rect.max.y)),
            0.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 22),
        );
        if show_labels && x1 - x0 > 24.0 {
            let label = format!("{} ({} bars)", section.label, section.bar_count);
            painter.text(
                egui::pos2(x0 + 4.0, rect.min.y + 2.0),
                egui::Align2::LEFT_TOP,
                label,
                theme::font(theme::FONT_SM),
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 200),
            );
        }
        painter.line_segment(
            [egui::pos2(x0, rect.min.y), egui::pos2(x0, rect.max.y)],
            egui::Stroke::new(1.5_f32, color),
        );
    }
}