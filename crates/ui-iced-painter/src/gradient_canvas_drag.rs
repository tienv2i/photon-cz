//! On-canvas interactive Live Gradient Fill widget hit-testing & hot-path drag controller (`L6`).

use photon_cz_engine::painter::{GradientLayerData, GradientStop, StopColor, sample_gradient_stops};
use photon_cz_engine::{CommandInvocation, GradientToolMode, LayerKind, PainterDocumentSlot, PainterState, Rgba8};
use photon_cz_ui_iced_kit::StageGradientWidget;
use serde_json::{Value, json};

use crate::PainterApp;

/// Lightweight summary of an active `LayerKind::GradientFill` projected into `PainterSnapshot`.
#[derive(Clone, Debug)]
pub struct ActiveGradientLayerSummary {
    pub layer_id: u64,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub stops: Vec<(f32, Rgba8)>,
    pub midpoints: Vec<f32>,
}

impl ActiveGradientLayerSummary {
    pub fn from_data(layer_id: u64, g: &GradientLayerData) -> Self {
        let stops: Vec<(f32, Rgba8)> = g.stops.iter().map(|s| (s.pos, s.color.resolve(g.fg, g.bg))).collect();
        let midpoints: Vec<f32> =
            g.stops.windows(2).map(|w| w[0].pos + (w[1].pos - w[0].pos) * w[0].midpoint).collect();
        Self { layer_id, start: g.start, end: g.end, stops, midpoints }
    }
}

/// Hit-test target on the on-canvas Live Gradient widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientCanvasHit {
    StartEndpoint,
    EndEndpoint,
    ColorStop(usize),
    Midpoint(usize),
    AxisAddStop(f32),
}

/// Pure hit-tester for the on-canvas gradient widget (in document coordinates, scaled by `zoom`).
#[must_use]
pub fn hit_test_gradient_widget(
    start: [f64; 2],
    end: [f64; 2],
    stops: &[(f32, Rgba8)],
    midpoints: &[f32],
    doc_pos: [f64; 2],
    zoom: f32,
) -> Option<GradientCanvasHit> {
    let z = f64::from(zoom.max(0.05));
    let end_r = 12.0 / z;
    let stop_r = 10.0 / z;
    let mid_r = 9.0 / z;
    let line_r = 8.0 / z;

    let dist_sq = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);

    // 1. Endpoints first so start/end are always easy to grab.
    if dist_sq(doc_pos, start) <= end_r * end_r {
        return Some(GradientCanvasHit::StartEndpoint);
    }
    if dist_sq(doc_pos, end) <= end_r * end_r {
        return Some(GradientCanvasHit::EndEndpoint);
    }

    // 2. Interior color stops along the axis.
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    for (idx, &(pos, _)) in stops.iter().enumerate() {
        let sp = [start[0] + dx * f64::from(pos), start[1] + dy * f64::from(pos)];
        if dist_sq(doc_pos, sp) <= stop_r * stop_r {
            return Some(GradientCanvasHit::ColorStop(idx));
        }
    }

    // 3. Color midpoint diamonds between consecutive stops.
    for (idx, &mid_pos) in midpoints.iter().enumerate() {
        let mp = [start[0] + dx * f64::from(mid_pos), start[1] + dy * f64::from(mid_pos)];
        if dist_sq(doc_pos, mp) <= mid_r * mid_r {
            return Some(GradientCanvasHit::Midpoint(idx));
        }
    }

    // 4. Axis line segment -> click to add a new stop at projected `t`.
    let len_sq = dx * dx + dy * dy;
    if len_sq > 1e-4 {
        let t = (((doc_pos[0] - start[0]) * dx + (doc_pos[1] - start[1]) * dy) / len_sq).clamp(0.0, 1.0);
        let proj = [start[0] + dx * t, start[1] + dy * t];
        if dist_sq(doc_pos, proj) <= line_r * line_r {
            return Some(GradientCanvasHit::AxisAddStop(t as f32));
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientDragMode {
    StartEndpoint,
    EndEndpoint,
    ColorStop(usize),
    Midpoint(usize),
}

/// Active on-canvas drag session for a live `LayerKind::GradientFill` layer.
#[derive(Clone, Debug)]
pub(crate) struct GradientCanvasDrag {
    pub layer_id: u64,
    pub mode: GradientDragMode,
    pub orig_start: [f64; 2],
    pub orig_end: [f64; 2],
    pub orig_stops: Vec<GradientStop>,
    pub cur_start: [f64; 2],
    pub cur_end: [f64; 2],
    pub cur_stops: Vec<GradientStop>,
    pub fg: Rgba8,
    pub bg: Rgba8,
    pub last_doc_pos: [f64; 2],
    pub deleted_stop: bool,
}

fn stops_to_json(stops: &[GradientStop]) -> Value {
    Value::Array(
        stops
            .iter()
            .map(|s| {
                let color = match s.color {
                    StopColor::Foreground => json!("fg"),
                    StopColor::Background => json!("bg"),
                    StopColor::Fixed(c) => json!([c.r, c.g, c.b, c.a]),
                };
                json!({ "pos": s.pos, "color": color, "midpoint": s.midpoint })
            })
            .collect(),
    )
}

fn snap_angle_45(origin: [f64; 2], target: [f64; 2]) -> [f64; 2] {
    let dx = target[0] - origin[0];
    let dy = target[1] - origin[1];
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return target;
    }
    let step = std::f64::consts::FRAC_PI_4;
    let snapped = (dy.atan2(dx) / step).round() * step;
    [origin[0] + len * snapped.cos(), origin[1] + len * snapped.sin()]
}

impl PainterApp {
    /// Returns the active `StageGradientWidget` overlay when `Gradient` tool is active on a `GradientFill` layer.
    pub(crate) fn live_gradient_widget_overlay(&self) -> Option<StageGradientWidget> {
        if self.snapshot.active_tool != photon_cz_engine::PainterTool::Gradient {
            return None;
        }
        let doc = self.snapshot.active_doc.as_ref()?;
        let w = doc.width.max(1) as f32;
        let h = doc.height.max(1) as f32;
        if let Some(drag) = self.gradient_canvas_drag.as_ref() {
            let stops: Vec<(f32, Rgba8)> =
                drag.cur_stops.iter().map(|s| (s.pos, s.color.resolve(drag.fg, drag.bg))).collect();
            let midpoints: Vec<f32> =
                drag.cur_stops.windows(2).map(|win| win[0].pos + (win[1].pos - win[0].pos) * win[0].midpoint).collect();
            let active_stop = match drag.mode {
                GradientDragMode::ColorStop(i) => Some(i),
                _ => None,
            };
            return Some(StageGradientWidget {
                start_uv: [drag.cur_start[0] as f32 / w, drag.cur_start[1] as f32 / h],
                end_uv: [drag.cur_end[0] as f32 / w, drag.cur_end[1] as f32 / h],
                stops,
                midpoints,
                active_stop,
            });
        }
        if let Some(drag) = self.drag_box
            && drag.tool == photon_cz_engine::PainterTool::Gradient
            && self.gradient_redraw_origin.is_none()
            && self.is_live_gradient_mode()
            && (drag.end[0] - drag.start[0]).hypot(drag.end[1] - drag.start[1]) >= 2.0
            && let Ok(guard) = self.session.lock()
            && let Ok(ws) = guard.slot::<PainterState>()
        {
            let stops: Vec<(f32, Rgba8)> =
                ws.gradient_stops.iter().map(|s| (s.pos, s.color.resolve(ws.fg_color, ws.bg_color))).collect();
            let midpoints: Vec<f32> = ws
                .gradient_stops
                .windows(2)
                .map(|win| win[0].pos + (win[1].pos - win[0].pos) * win[0].midpoint)
                .collect();
            return Some(StageGradientWidget {
                start_uv: [drag.start[0] as f32 / w, drag.start[1] as f32 / h],
                end_uv: [drag.end[0] as f32 / w, drag.end[1] as f32 / h],
                stops,
                midpoints,
                active_stop: None,
            });
        }
        let g = self.snapshot.active_gradient_layer.as_ref()?;
        let (start, end) = if self.gradient_redraw_origin.is_some()
            && let Some(drag) = self.drag_box
            && drag.tool == photon_cz_engine::PainterTool::Gradient
        {
            (drag.start, drag.end)
        } else {
            (g.start, g.end)
        };
        Some(StageGradientWidget {
            start_uv: [start[0] as f32 / w, start[1] as f32 / h],
            end_uv: [end[0] as f32 / w, end[1] as f32 / h],
            stops: g.stops.clone(),
            midpoints: g.midpoints.clone(),
            active_stop: None,
        })
    }

    /// Attempts to begin an on-canvas live gradient handle drag; returns `true` when consumed.
    pub(crate) fn try_begin_gradient_widget_drag(&mut self, doc_pos: [f64; 2]) -> bool {
        let Some(summary) = self.snapshot.active_gradient_layer.clone() else {
            return false;
        };
        let zoom =
            self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(self.snapshot.fit_zoom_hint);
        let Some(hit) =
            hit_test_gradient_widget(summary.start, summary.end, &summary.stops, &summary.midpoints, doc_pos, zoom)
        else {
            return false;
        };
        let data = self.session.lock().ok().and_then(|g| {
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let layer = docs.active_doc()?.layer(summary.layer_id)?;
            match &layer.kind {
                LayerKind::GradientFill(gd) => Some(gd.clone()),
                _ => None,
            }
        });
        let Some(gd) = data else {
            return false;
        };

        match hit {
            GradientCanvasHit::StartEndpoint => {
                if self.try_open_canvas_stop_picker(0, summary.layer_id, &gd) {
                    return true;
                }
                self.gradient_canvas_drag = Some(GradientCanvasDrag {
                    layer_id: summary.layer_id,
                    mode: GradientDragMode::StartEndpoint,
                    orig_start: gd.start,
                    orig_end: gd.end,
                    orig_stops: gd.stops.clone(),
                    cur_start: gd.start,
                    cur_end: gd.end,
                    cur_stops: gd.stops,
                    fg: gd.fg,
                    bg: gd.bg,
                    last_doc_pos: doc_pos,
                    deleted_stop: false,
                });
                true
            }
            GradientCanvasHit::EndEndpoint => {
                let end_idx = gd.stops.len().saturating_sub(1);
                if self.try_open_canvas_stop_picker(end_idx, summary.layer_id, &gd) {
                    return true;
                }
                self.gradient_canvas_drag = Some(GradientCanvasDrag {
                    layer_id: summary.layer_id,
                    mode: GradientDragMode::EndEndpoint,
                    orig_start: gd.start,
                    orig_end: gd.end,
                    orig_stops: gd.stops.clone(),
                    cur_start: gd.start,
                    cur_end: gd.end,
                    cur_stops: gd.stops,
                    fg: gd.fg,
                    bg: gd.bg,
                    last_doc_pos: doc_pos,
                    deleted_stop: false,
                });
                true
            }
            GradientCanvasHit::ColorStop(idx) => {
                if self.try_open_canvas_stop_picker(idx, summary.layer_id, &gd) {
                    return true;
                }
                self.gradient_canvas_drag = Some(GradientCanvasDrag {
                    layer_id: summary.layer_id,
                    mode: GradientDragMode::ColorStop(idx),
                    orig_start: gd.start,
                    orig_end: gd.end,
                    orig_stops: gd.stops.clone(),
                    cur_start: gd.start,
                    cur_end: gd.end,
                    cur_stops: gd.stops,
                    fg: gd.fg,
                    bg: gd.bg,
                    last_doc_pos: doc_pos,
                    deleted_stop: false,
                });
                true
            }
            GradientCanvasHit::Midpoint(idx) => {
                self.last_grad_stop_click = None;
                self.gradient_canvas_drag = Some(GradientCanvasDrag {
                    layer_id: summary.layer_id,
                    mode: GradientDragMode::Midpoint(idx),
                    orig_start: gd.start,
                    orig_end: gd.end,
                    orig_stops: gd.stops.clone(),
                    cur_start: gd.start,
                    cur_end: gd.end,
                    cur_stops: gd.stops,
                    fg: gd.fg,
                    bg: gd.bg,
                    last_doc_pos: doc_pos,
                    deleted_stop: false,
                });
                true
            }
            GradientCanvasHit::AxisAddStop(t) => {
                let sample =
                    sample_gradient_stops(&gd.stops, &gd.alpha_stops, gd.fg, gd.bg, t, gd.method, gd.transparency);
                let rgba = Rgba8::rgb(
                    (sample[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (sample[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (sample[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                );
                let mut next_stops = gd.stops;
                next_stops.push(GradientStop::fixed(t, rgba));
                next_stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                self.exec(
                    "grad.canvas.add_stop",
                    CommandInvocation::new(
                        "painter.layer.updateGradientFill",
                        json!({ "layer_id": summary.layer_id, "stops": stops_to_json(&next_stops) }),
                    ),
                );
                true
            }
        }
    }

    /// Hot-path live preview update during gradient widget drag (never calls `refresh_snapshot()`).
    pub(crate) fn update_gradient_widget_drag(&mut self, doc_pos: [f64; 2]) {
        self.last_grad_stop_click = None;
        let zoom =
            self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(self.snapshot.fit_zoom_hint);
        let shift = self.modifiers.shift();
        let space = self.space_held;
        let Some(drag) = self.gradient_canvas_drag.as_mut() else {
            return;
        };
        let ddx = doc_pos[0] - drag.last_doc_pos[0];
        let ddy = doc_pos[1] - drag.last_doc_pos[1];
        drag.last_doc_pos = doc_pos;

        if space {
            drag.cur_start[0] += ddx;
            drag.cur_start[1] += ddy;
            drag.cur_end[0] += ddx;
            drag.cur_end[1] += ddy;
        } else {
            match drag.mode {
                GradientDragMode::StartEndpoint => {
                    drag.cur_start = if shift { snap_angle_45(drag.cur_end, doc_pos) } else { doc_pos };
                }
                GradientDragMode::EndEndpoint => {
                    drag.cur_end = if shift { snap_angle_45(drag.cur_start, doc_pos) } else { doc_pos };
                }
                GradientDragMode::ColorStop(idx) => {
                    let ax = drag.cur_end[0] - drag.cur_start[0];
                    let ay = drag.cur_end[1] - drag.cur_start[1];
                    let len_sq = ax * ax + ay * ay;
                    if len_sq > 1e-4 {
                        let t = (((doc_pos[0] - drag.cur_start[0]) * ax + (doc_pos[1] - drag.cur_start[1]) * ay)
                            / len_sq)
                            .clamp(0.0, 1.0);
                        let proj = [drag.cur_start[0] + ax * t, drag.cur_start[1] + ay * t];
                        let perp_px = (doc_pos[0] - proj[0]).hypot(doc_pos[1] - proj[1]) * f64::from(zoom.max(0.05));
                        if perp_px > 32.0 && drag.cur_stops.len() > 2 && idx < drag.cur_stops.len() {
                            drag.cur_stops.remove(idx);
                            drag.deleted_stop = true;
                        } else if !drag.deleted_stop
                            && let Some(st) = drag.cur_stops.get_mut(idx)
                        {
                            let target_c = st.color;
                            st.pos = t as f32;
                            drag.cur_stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                            if let Some(next_i) = drag
                                .cur_stops
                                .iter()
                                .position(|s| (s.pos - t as f32).abs() < 1e-5 && s.color == target_c)
                            {
                                drag.mode = GradientDragMode::ColorStop(next_i);
                            }
                        }
                    }
                }
                GradientDragMode::Midpoint(idx) => {
                    let ax = drag.cur_end[0] - drag.cur_start[0];
                    let ay = drag.cur_end[1] - drag.cur_start[1];
                    let len_sq = ax * ax + ay * ay;
                    if len_sq > 1e-4 && idx + 1 < drag.cur_stops.len() {
                        let t = (((doc_pos[0] - drag.cur_start[0]) * ax + (doc_pos[1] - drag.cur_start[1]) * ay)
                            / len_sq)
                            .clamp(0.0, 1.0) as f32;
                        let s0 = drag.cur_stops[idx].pos;
                        let s1 = drag.cur_stops[idx + 1].pos;
                        let span = (s1 - s0).max(1e-4);
                        drag.cur_stops[idx].midpoint = ((t - s0) / span).clamp(0.05, 0.95);
                    }
                }
            }
        }

        let params = json!({
            "layer_id": drag.layer_id,
            "x0": drag.cur_start[0],
            "y0": drag.cur_start[1],
            "x1": drag.cur_end[0],
            "y1": drag.cur_end[1],
            "stops": stops_to_json(&drag.cur_stops),
        });
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", params));
        }
        self.sync_active_doc_tiles_only();
    }

    /// Commits an active on-canvas gradient drag as a single atomic Undo step.
    pub(crate) fn commit_gradient_widget_drag(&mut self) {
        let Some(drag) = self.gradient_canvas_drag.take() else {
            return;
        };
        // Restore original state quietly first so the Undo snapshot captures pre-drag values!
        let restore = json!({
            "layer_id": drag.layer_id,
            "x0": drag.orig_start[0],
            "y0": drag.orig_start[1],
            "x1": drag.orig_end[0],
            "y1": drag.orig_end[1],
            "stops": stops_to_json(&drag.orig_stops),
        });
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", restore));
        }
        let commit = json!({
            "layer_id": drag.layer_id,
            "x0": drag.cur_start[0],
            "y0": drag.cur_start[1],
            "x1": drag.cur_end[0],
            "y1": drag.cur_end[1],
            "stops": stops_to_json(&drag.cur_stops),
        });
        self.exec("grad.canvas.commit", CommandInvocation::new("painter.layer.updateGradientFill", commit));
    }

    /// Cancels an in-progress on-canvas gradient drag (`Esc`) and restores original state cleanly.
    pub(crate) fn cancel_gradient_widget_drag(&mut self) -> bool {
        self.last_grad_stop_click = None;
        let Some(drag) = self.gradient_canvas_drag.take() else {
            return false;
        };
        let restore = json!({
            "layer_id": drag.layer_id,
            "x0": drag.orig_start[0],
            "y0": drag.orig_start[1],
            "x1": drag.orig_end[0],
            "y1": drag.orig_end[1],
            "stops": stops_to_json(&drag.orig_stops),
        });
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", restore));
        }
        self.refresh_snapshot();
        true
    }

    /// Executes either `painter.layer.addGradientFill` (Live mode) or `painter.tool.gradient` (Classic mode).
    pub(crate) fn apply_gradient_drag_box(&mut self, a: [f64; 2], b: [f64; 2]) {
        let cmd = if self.is_live_gradient_mode() { "painter.layer.addGradientFill" } else { "painter.tool.gradient" };
        self.exec(
            "canvas.gradient",
            CommandInvocation::new(cmd, json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] })),
        );
    }

    /// Returns whether the Gradient tool is currently in `Gradient` (Live Fill Layer) mode.
    pub(crate) fn is_live_gradient_mode(&self) -> bool {
        self.session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().map(|w| w.gradient_mode == GradientToolMode::Gradient))
            .unwrap_or(false)
    }

    fn try_open_canvas_stop_picker(&mut self, stop_idx: usize, layer_id: u64, gd: &GradientLayerData) -> bool {
        let now = std::time::Instant::now();
        let dbl = self
            .last_grad_stop_click
            .is_some_and(|(prev_i, t)| prev_i == stop_idx && now.duration_since(t).as_millis() <= 400);
        if dbl {
            self.last_grad_stop_click = None;
            if let Some(stop) = gd.stops.get(stop_idx) {
                let rgba = stop.color.resolve(gd.fg, gd.bg);
                self.exec(
                    "grad.canvas.pick_stop_color",
                    CommandInvocation::new(
                        "painter.colorPicker.open",
                        json!({
                            "color": [rgba.r, rgba.g, rgba.b, rgba.a],
                            "title_key": "painter.colorPicker.title_stop",
                            "preview_command": "painter.gradient.layer.setStopColor",
                            "preview_params": { "layer": layer_id, "stop_idx": stop_idx },
                            "defer_tool_switch": true,
                        }),
                    ),
                );
            }
            return true;
        }
        self.last_grad_stop_click = Some((stop_idx, now));
        false
    }

    /// Records active `GradientFill` layer origin when starting a new canvas drag in Live mode so dragging redraws it instead of duplicating.
    pub(crate) fn try_begin_active_gradient_redraw(&mut self) {
        self.gradient_redraw_origin = None;
        if !self.is_live_gradient_mode() {
            return;
        }
        let Some(summary) = self.snapshot.active_gradient_layer.as_ref() else {
            return;
        };
        let unlocked_visible = self.session.lock().ok().is_some_and(|g| {
            g.slot::<PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc()?.layer(summary.layer_id))
                .is_some_and(|l| l.visible && !l.locked && matches!(l.kind, LayerKind::GradientFill(_)))
        });
        if unlocked_visible {
            self.gradient_redraw_origin = Some((summary.layer_id, summary.start, summary.end));
        }
    }

    /// Streams live pixels while dragging a new or redrawn gradient stroke across the canvas (zero Undo pollution).
    pub(crate) fn step_gradient_drag_box(&mut self, a: [f64; 2], b: [f64; 2]) {
        if (b[0] - a[0]).hypot(b[1] - a[1]) < 2.0 {
            crate::gpu_cache::sync_live_gradient_preview(&self.session, &mut self.gpu_cache, None);
            return;
        }
        if let Some((layer_id, _, _)) = self.gradient_redraw_origin {
            let params = json!({ "layer_id": layer_id, "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] });
            if let Ok(mut guard) = self.session.lock() {
                let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", params));
            }
            self.sync_active_doc_tiles_only();
        } else {
            crate::gpu_cache::sync_live_gradient_preview(&self.session, &mut self.gpu_cache, Some((a, b)));
        }
    }

    /// Finalizes a canvas gradient drag (`Released`), committing one atomic Undo step (redraw or create).
    pub(crate) fn finish_gradient_drag_box(&mut self, a: [f64; 2], b: [f64; 2], bw: f64, bh: f64) {
        crate::gpu_cache::sync_live_gradient_preview(&self.session, &mut self.gpu_cache, None);
        if let Some((layer_id, orig_start, orig_end)) = self.gradient_redraw_origin.take() {
            let restore = json!({
                "layer_id": layer_id,
                "x0": orig_start[0],
                "y0": orig_start[1],
                "x1": orig_end[0],
                "y1": orig_end[1],
            });
            if let Ok(mut guard) = self.session.lock() {
                let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", restore));
            }
            if bw >= 2.0 || bh >= 2.0 {
                self.exec(
                    "grad.canvas.redraw",
                    CommandInvocation::new(
                        "painter.layer.updateGradientFill",
                        json!({ "layer_id": layer_id, "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] }),
                    ),
                );
            } else {
                self.refresh_snapshot();
            }
        } else if bw >= 2.0 || bh >= 2.0 {
            self.apply_gradient_drag_box(a, b);
        }
    }

    /// Cancels an active canvas gradient stroke drag (`Escape`), dropping GPU preview & restoring active layer.
    pub(crate) fn cancel_gradient_drag_box(&mut self) -> bool {
        let was_grad_box = self.drag_box.is_some_and(|d| d.tool == photon_cz_engine::PainterTool::Gradient);
        if !was_grad_box && self.gradient_redraw_origin.is_none() {
            return false;
        }
        self.drag_box = None;
        crate::gpu_cache::sync_live_gradient_preview(&self.session, &mut self.gpu_cache, None);
        if let Some((layer_id, orig_start, orig_end)) = self.gradient_redraw_origin.take() {
            let restore = json!({
                "layer_id": layer_id,
                "x0": orig_start[0],
                "y0": orig_start[1],
                "x1": orig_end[0],
                "y1": orig_end[1],
            });
            if let Ok(mut guard) = self.session.lock() {
                let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", restore));
            }
            self.refresh_snapshot();
        }
        true
    }

    /// Refreshes only the GPU composite tiles of the active document (zero Menu/Sidebar/Histogram rebuild).
    fn sync_active_doc_tiles_only(&mut self) {
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }
}
