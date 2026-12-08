//! Pointer / canvas interaction dispatch.

use iced::{Task, mouse};
use photon_cz_engine::painter::PainterDocumentSlot;
use photon_cz_engine::painter::float_selection::should_float_selected_pixels;
use photon_cz_engine::{CommandInvocation, LassoMode, MarqueeMode, PainterState, PainterTool, TransformParams};
use photon_cz_ui_iced_kit::{RULER_THICKNESS_PX, StagePointerEvent, StagePointerKind};
use photon_cz_ui_kit::{TransformHandle, hit_test_transform_handle};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TransformDragState {
    pub handle: TransformHandle,
    pub start_doc_pos: [f64; 2],
    pub start_params: TransformParams,
    pub src_bounds: [f64; 4],
}

/// Krita-style smooth zoom drag state (`Ctrl+Middle-drag` or `Ctrl+Space+Left-drag`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoomDragState {
    pub anchor_stage: iced::Point,
    pub stage_size: iced::Size,
    pub start_y: f32,
    pub start_zoom: f32,
    pub fit_zoom: f32,
}

/// Krita-style interactive brush resize drag (`Shift+Left-drag` when Brush/Eraser active).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BrushResizeState {
    pub start_x: f32,
    pub start_size: f32,
}

impl PainterApp {
    pub(crate) fn handle_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        if self.system_dialogs.is_open() {
            return Task::none();
        }
        if self.open_menu_id.is_some() {
            if matches!(ev.kind, StagePointerKind::Pressed(_)) {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.refresh_snapshot();
            }
            return Task::none();
        }
        match ev.kind {
            StagePointerKind::Pressed(btn) => self.on_stage_press(btn, ev),
            StagePointerKind::Moved => self.on_stage_move(ev),
            StagePointerKind::Released(btn) => self.on_stage_release(btn),
            StagePointerKind::Scrolled(delta) => self.handle_canvas_scroll(delta, ev),
        }
    }

    pub(crate) fn on_stage_press(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> Task<PainterMsg> {
        self.last_pointer = Some(ev.stage_pos);
        self.last_doc_pointer = Some(ev.doc_pos);
        let krita = self.snapshot.krita_canvas_mode;
        let nav_trigger = btn == mouse::Button::Middle || (btn == mouse::Button::Left && self.space_held);
        if nav_trigger {
            if krita && self.modifiers.command() {
                let fit_zoom = self.compute_fit_zoom(ev.stage_size);
                let start_zoom = self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(fit_zoom);
                self.zooming_drag = Some(ZoomDragState {
                    anchor_stage: ev.stage_pos,
                    stage_size: ev.stage_size,
                    start_y: ev.stage_pos.y,
                    start_zoom: start_zoom.max(0.05),
                    fit_zoom,
                });
                return Task::none();
            }
            if krita && self.modifiers.shift() {
                self.rotating_view = true;
                return Task::none();
            }
            self.panning = true;
            return Task::none();
        }
        if btn == mouse::Button::Left && self.snapshot.active_tool == PainterTool::Hand {
            self.panning = true;
            return Task::none();
        }
        if btn == mouse::Button::Right && self.snapshot.active_tool == PainterTool::Zoom {
            let fit_zoom = self.compute_fit_zoom(ev.stage_size);
            self.exec(
                "canvas.zoom",
                CommandInvocation::new(
                    "painter.view.zoomStep",
                    serde_json::json!({
                        "delta": -120.0,
                        "fit_zoom": fit_zoom,
                        "anchor_stage": [ev.stage_pos.x, ev.stage_pos.y],
                        "stage_size": [ev.stage_size.width, ev.stage_size.height],
                    }),
                ),
            );
            return Task::none();
        }
        if btn == mouse::Button::Right
            && matches!(
                self.snapshot.active_tool,
                PainterTool::Brush
                    | PainterTool::Eraser
                    | PainterTool::CloneStamp
                    | PainterTool::SpotHealing
                    | PainterTool::Blur
                    | PainterTool::Dodge
                    | PainterTool::QuickSelect
            )
        {
            self.brush_picker_anchor = Some(self.last_pointer.unwrap_or(ev.stage_pos));
            self.snapshot.brush_picker_anchor = self.brush_picker_anchor;
            return Task::none();
        }
        if btn == mouse::Button::Right
            && self.snapshot.active_tool == PainterTool::Lasso
            && self.snapshot.lasso_mode == LassoMode::Polygonal
            && !self.lasso_pts.is_empty()
        {
            self.lasso_pts.clear();
            return Task::none();
        }
        if btn != mouse::Button::Left {
            return Task::none();
        }
        if self.snapshot.show_rulers {
            if ev.stage_pos.y < RULER_THICKNESS_PX && ev.stage_pos.x >= RULER_THICKNESS_PX {
                self.dragging_guide = Some(true);
                return Task::none();
            }
            if ev.stage_pos.x < RULER_THICKNESS_PX && ev.stage_pos.y >= RULER_THICKNESS_PX {
                self.dragging_guide = Some(false);
                return Task::none();
            }
        }
        if let Some(ov) = self.snapshot.transform_overlay {
            let zoom = self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(1.0).max(0.1);
            let tol = (12.0 / f64::from(zoom)).clamp(6.0, 48.0);
            if let Some(handle) =
                hit_test_transform_handle(ov.corners_doc, ov.handles_doc, ov.rotate_doc, ov.pivot_doc, ev.doc_pos, tol)
            {
                self.transform_drag = Some(TransformDragState {
                    handle,
                    start_doc_pos: ev.doc_pos,
                    start_params: ov.params,
                    src_bounds: ov.src_bounds,
                });
            }
            return Task::none();
        }
        if self.modifiers.command()
            && !matches!(
                self.snapshot.active_tool,
                PainterTool::Move | PainterTool::Zoom | PainterTool::Hand | PainterTool::RotateView
            )
        {
            self.temp_move_cmd = true;
            self.move_start_doc_pos = Some(ev.doc_pos);
            self.move_float_copy = self.modifiers.alt();
            return Task::none();
        }
        match self.snapshot.active_tool {
            PainterTool::Brush | PainterTool::Eraser => {
                // Krita mode: Shift+Left-drag resizes brush interactively; Ctrl/Alt+Left-click samples color.
                // PhotoCraft mode: Alt+Left-click samples color; Shift+Left-click paints normally.
                if krita && self.modifiers.shift() && !self.modifiers.command() && !self.modifiers.alt() {
                    let start_size = self
                        .session
                        .lock()
                        .ok()
                        .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.brush_size))
                        .unwrap_or(16.0);
                    self.resizing_brush = Some(BrushResizeState { start_x: ev.stage_pos.x, start_size });
                    return Task::none();
                }
                if self.modifiers.alt() || (krita && self.modifiers.command()) {
                    self.eyedropping = true;
                    self.exec(
                        "canvas.eyedrop",
                        CommandInvocation::new(
                            "painter.tool.eyedrop",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                        ),
                    );
                    return Task::none();
                }
                // PhotoCraft mode: Shift+Left-click connects a straight stroke from the last endpoint.
                if !krita
                    && self.modifiers.shift()
                    && !self.modifiers.command()
                    && !self.modifiers.alt()
                    && let Some(prev) = self.last_stroke_doc_pos
                {
                    self.last_stroke_doc_pos = Some(ev.doc_pos);
                    self.exec(
                        "canvas.stroke.shift_line",
                        CommandInvocation::new(
                            "painter.stroke.apply",
                            serde_json::json!({
                                "points": [
                                    { "x": prev[0], "y": prev[1] },
                                    { "x": ev.doc_pos[0], "y": ev.doc_pos[1] }
                                ]
                            }),
                        ),
                    );
                    return Task::none();
                }
                self.painting = true;
                self.last_stroke_doc_pos = Some(ev.doc_pos);
                self.exec(
                    "canvas.stroke.begin",
                    CommandInvocation::new(
                        "painter.stroke.begin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Move => {
                if !self.active_doc_has_selection_float()
                    && (self.snapshot.move_auto_select != self.modifiers.command())
                {
                    self.exec(
                        "canvas.move.pick",
                        CommandInvocation::new(
                            "painter.layer.pickAt",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                        ),
                    );
                }
                self.move_start_doc_pos = Some(ev.doc_pos);
                self.move_float_copy = self.modifiers.alt();
            }
            PainterTool::PathSelect => {
                let zoom = self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(1.0).max(0.1);
                let tol = (10.0 / f64::from(zoom)).clamp(4.0, 48.0);
                self.exec(
                    "canvas.path.node_begin",
                    CommandInvocation::new(
                        "painter.path.moveNodeBegin",
                        serde_json::json!({
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                            "tolerance": tol,
                            "break_smooth": self.modifiers.alt(),
                        }),
                    ),
                );
                let hit = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_path_edit.is_some()))
                    .unwrap_or(false);
                if hit {
                    self.editing_path_node = true;
                } else {
                    self.move_start_doc_pos = Some(ev.doc_pos);
                }
            }
            PainterTool::MarqueeRect | PainterTool::Crop | PainterTool::Shape | PainterTool::Gradient => {
                if self.snapshot.active_tool == PainterTool::MarqueeRect
                    && !self.modifiers.shift()
                    && !self.modifiers.alt()
                    && self.point_inside_selection(ev.doc_pos)
                {
                    self.selection_outline_start_doc_pos = Some(ev.doc_pos);
                } else {
                    self.drag_box = Some((self.snapshot.active_tool, ev.doc_pos, ev.doc_pos));
                    if self.snapshot.active_tool == PainterTool::Crop {
                        self.crop_draft = None;
                    }
                }
            }
            PainterTool::Pen => {
                let close_snap = self.snapshot.pen_points.first().filter(|&&[fx, fy]| {
                    self.snapshot.pen_points.len() >= 3 && (ev.doc_pos[0] - fx).hypot(ev.doc_pos[1] - fy) <= 10.0
                });
                if close_snap.is_some() {
                    self.exec(
                        "canvas.pen.close",
                        CommandInvocation::new("painter.pen.close", serde_json::json!({ "closed": true })),
                    );
                } else {
                    self.exec(
                        "canvas.pen.add",
                        CommandInvocation::new(
                            "painter.pen.addPoint",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                        ),
                    );
                }
            }
            PainterTool::Type => {
                if self.snapshot.inline_text.is_some() {
                    let body = self.inline_text_content.text();
                    self.exec(
                        "canvas.type.commit_prev",
                        CommandInvocation::new("painter.text.inline.commit", serde_json::json!({ "body": body })),
                    );
                }
                self.exec(
                    "canvas.type.inline_begin",
                    CommandInvocation::new(
                        "painter.text.inline.begin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Lasso => {
                if self.lasso_pts.is_empty()
                    && !self.modifiers.shift()
                    && !self.modifiers.alt()
                    && self.point_inside_selection(ev.doc_pos)
                {
                    self.selection_outline_start_doc_pos = Some(ev.doc_pos);
                } else if self.snapshot.lasso_mode == LassoMode::Polygonal {
                    let close_snap = self.lasso_pts.first().filter(|&&[fx, fy]| {
                        self.lasso_pts.len() >= 3 && (ev.doc_pos[0] - fx).hypot(ev.doc_pos[1] - fy) <= 10.0
                    });
                    if close_snap.is_some() {
                        let pts = std::mem::take(&mut self.lasso_pts);
                        self.exec(
                            "canvas.lasso",
                            CommandInvocation::new("painter.select.lasso", serde_json::json!({ "points": pts })),
                        );
                    } else {
                        self.lasso_pts.push(ev.doc_pos);
                    }
                } else {
                    self.lasso_pts.clear();
                    self.lasso_pts.push(ev.doc_pos);
                }
            }
            PainterTool::QuickSelect => {
                if !self.modifiers.shift() && !self.modifiers.alt() && self.point_inside_selection(ev.doc_pos) {
                    self.selection_outline_start_doc_pos = Some(ev.doc_pos);
                } else {
                    self.quick_select_pts.clear();
                    self.quick_select_pts.push(ev.doc_pos);
                }
            }
            PainterTool::CloneStamp => {
                if self.modifiers.alt() {
                    self.exec(
                        "canvas.retouch.source",
                        CommandInvocation::new(
                            "painter.retouch.set_source",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                        ),
                    );
                } else {
                    self.begin_retouch_stroke("clone_stamp", ev.doc_pos);
                }
            }
            PainterTool::SpotHealing => self.begin_retouch_stroke("spot_healing", ev.doc_pos),
            PainterTool::Blur => self.begin_retouch_stroke("blur", ev.doc_pos),
            PainterTool::Dodge => self.begin_retouch_stroke("dodge", ev.doc_pos),
            PainterTool::RotateView => {
                self.rotating_view = true;
            }
            PainterTool::FillBucket => {
                self.exec(
                    "canvas.fill",
                    CommandInvocation::new(
                        "painter.tool.fill",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Eyedropper => {
                self.eyedropping = true;
                self.exec(
                    "canvas.eyedrop",
                    CommandInvocation::new(
                        "painter.tool.eyedrop",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Zoom => {
                let fit_zoom = self.compute_fit_zoom(ev.stage_size);
                self.exec(
                    "canvas.zoom",
                    CommandInvocation::new(
                        "painter.view.zoomStep",
                        serde_json::json!({
                            "delta": 120.0,
                            "fit_zoom": fit_zoom,
                            "anchor_stage": [ev.stage_pos.x, ev.stage_pos.y],
                            "stage_size": [ev.stage_size.width, ev.stage_size.height],
                        }),
                    ),
                );
            }
            _ => {}
        }
        Task::none()
    }

    pub(crate) fn on_stage_move(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let prev_doc = self.last_doc_pointer.replace(ev.doc_pos);
        if let Some(prev) = self.last_pointer.replace(ev.stage_pos) {
            if let Some(zd) = self.zooming_drag {
                let dy = ev.stage_pos.y - zd.start_y;
                let factor = 2.0f32.powf((-dy / 140.0).clamp(-4.0, 4.0));
                let next_zoom = (zd.start_zoom * factor).clamp(0.05, 32.0);
                self.exec(
                    "canvas.zoom.drag",
                    CommandInvocation::new(
                        "painter.view.zoomSet",
                        serde_json::json!({
                            "zoom": next_zoom,
                            "fit_zoom": zd.fit_zoom,
                            "anchor_stage": [zd.anchor_stage.x, zd.anchor_stage.y],
                            "stage_size": [zd.stage_size.width, zd.stage_size.height],
                        }),
                    ),
                );
                return Task::none();
            }
            if let Some(br) = self.resizing_brush {
                let dx = ev.stage_pos.x - br.start_x;
                let next_size = (br.start_size + dx * 0.4).clamp(1.0, 500.0);
                self.exec(
                    "canvas.brush.resize",
                    CommandInvocation::new("painter.brush.set", serde_json::json!({ "size": next_size })),
                );
                return Task::none();
            }
            if self.panning {
                let dx = ev.stage_pos.x - prev.x;
                let dy = ev.stage_pos.y - prev.y;
                if dx.abs() > 0.1 || dy.abs() > 0.1 {
                    self.exec(
                        "pan",
                        CommandInvocation::new("painter.view.pan", serde_json::json!({ "dx": dx, "dy": dy })),
                    );
                }
                return Task::none();
            }
            if self.rotating_view {
                self.step_rotate_view(prev, ev.stage_pos, ev.stage_size);
                return Task::none();
            }
        }
        if let Some(drag) = self.transform_drag {
            self.step_transform_drag(drag, ev.doc_pos);
            return Task::none();
        }
        if self.painting {
            self.last_stroke_doc_pos = Some(ev.doc_pos);
            self.exec_stroke_move(
                "canvas.stroke.move",
                CommandInvocation::new(
                    "painter.stroke.move",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if self.retouching {
            self.exec_stroke_move(
                "canvas.retouch.move",
                CommandInvocation::new(
                    "painter.retouch.move",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if self.editing_path_node {
            self.exec(
                "canvas.path.node_step",
                CommandInvocation::new(
                    "painter.path.moveNodeStep",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "break_smooth": self.modifiers.alt(),
                    }),
                ),
            );
        } else if let Some(start) = self.move_start_doc_pos {
            self.handle_move_drag(start, ev.doc_pos);
        } else if let Some(start) = self.selection_outline_start_doc_pos {
            self.handle_selection_outline_drag(start, ev.doc_pos);
        } else if let Some((tool, start, end)) = &mut self.drag_box {
            if self.space_held
                && let Some(prev) = prev_doc
            {
                let dx = ev.doc_pos[0] - prev[0];
                let dy = ev.doc_pos[1] - prev[1];
                start[0] += dx;
                start[1] += dy;
                end[0] += dx;
                end[1] += dy;
            } else {
                *end = constrain_drag_end(*tool, *start, ev.doc_pos, self.modifiers.shift());
            }
        } else if !self.lasso_pts.is_empty() && self.snapshot.lasso_mode == LassoMode::Freehand {
            let push = self
                .lasso_pts
                .last()
                .is_none_or(|&[lx, ly]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 9.0);
            if push {
                self.lasso_pts.push(ev.doc_pos);
            }
        } else if !self.quick_select_pts.is_empty() {
            let push = self
                .quick_select_pts
                .last()
                .is_none_or(|&[lx, ly]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 9.0);
            if push {
                self.quick_select_pts.push(ev.doc_pos);
            }
        } else if self.eyedropping {
            self.exec(
                "canvas.eyedrop.drag",
                CommandInvocation::new(
                    "painter.tool.eyedrop",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        }
        Task::none()
    }

    pub(crate) fn on_stage_release(&mut self, btn: mouse::Button) -> Task<PainterMsg> {
        self.panning = false;
        self.zooming_drag = None;
        self.resizing_brush = None;
        self.rotating_view = false;
        self.eyedropping = false;
        self.transform_drag = None;
        if btn == mouse::Button::Left && self.painting {
            self.painting = false;
            self.exec("canvas.stroke.end", CommandInvocation::new("painter.stroke.end", serde_json::json!({})));
        }
        if btn == mouse::Button::Left && self.retouching {
            self.retouching = false;
            self.exec("canvas.retouch.end", CommandInvocation::new("painter.retouch.end", serde_json::json!({})));
        }
        if self.editing_path_node {
            self.editing_path_node = false;
            self.exec(
                "canvas.path.node_end",
                CommandInvocation::new("painter.path.moveNodeEnd", serde_json::json!({})),
            );
        }
        if btn == mouse::Button::Left {
            self.finish_left_move_and_outline_drags();
        }
        if let Some((tool, a, b)) = self.drag_box.take() {
            let bw = (b[0] - a[0]).abs();
            let bh = (b[1] - a[1]).abs();
            if bw >= 2.0 || bh >= 2.0 {
                if tool == PainterTool::Crop && bw >= 2.0 && bh >= 2.0 {
                    self.crop_draft = Some([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
                } else if tool == PainterTool::Shape {
                    self.exec(
                        "canvas.shape",
                        CommandInvocation::new(
                            "painter.shape.create",
                            serde_json::json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] }),
                        ),
                    );
                } else if tool == PainterTool::Gradient {
                    self.exec(
                        "canvas.gradient",
                        CommandInvocation::new(
                            "painter.tool.gradient",
                            serde_json::json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] }),
                        ),
                    );
                } else if tool == PainterTool::MarqueeRect && bw >= 2.0 && bh >= 2.0 {
                    let shape = if self.snapshot.marquee_mode == MarqueeMode::Ellipse { "ellipse" } else { "rect" };
                    self.exec(
                        "canvas.marquee",
                        CommandInvocation::new(
                            "painter.select.rect",
                            serde_json::json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "shape": shape }),
                        ),
                    );
                }
            } else if tool == PainterTool::MarqueeRect {
                self.exec(
                    "canvas.marquee.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
        if !self.lasso_pts.is_empty() && self.snapshot.lasso_mode == LassoMode::Freehand {
            let pts = std::mem::take(&mut self.lasso_pts);
            if pts.len() >= 3 {
                self.exec(
                    "canvas.lasso",
                    CommandInvocation::new("painter.select.lasso", serde_json::json!({ "points": pts })),
                );
            } else {
                self.exec(
                    "canvas.lasso.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
        if !self.quick_select_pts.is_empty() {
            let pts = std::mem::take(&mut self.quick_select_pts);
            self.finish_quick_select(pts);
        }
        if let Some(horizontal) = self.dragging_guide.take()
            && let Some([dx, dy]) = self.last_doc_pointer
        {
            let pos_px = if horizontal { dy } else { dx };
            self.exec(
                "canvas.ruler.add_guide",
                CommandInvocation::new(
                    "painter.guides.add",
                    serde_json::json!({ "horizontal": horizontal, "pos_px": pos_px }),
                ),
            );
        }
        Task::none()
    }

    fn begin_retouch_stroke(&mut self, tool: &str, doc_pos: [f64; 2]) {
        self.retouching = true;
        self.exec(
            "canvas.retouch.begin",
            CommandInvocation::new(
                "painter.retouch.begin",
                serde_json::json!({ "x": doc_pos[0], "y": doc_pos[1], "tool": tool }),
            ),
        );
    }

    fn step_rotate_view(&mut self, prev: iced::Point, cur: iced::Point, stage_size: iced::Size) {
        let cx = stage_size.width * 0.5;
        let cy = stage_size.height * 0.5;
        let a0 = (prev.y - cy).atan2(prev.x - cx);
        let a1 = (cur.y - cy).atan2(cur.x - cx);
        let mut delta = (a1 - a0).to_degrees();
        if delta > 180.0 {
            delta -= 360.0;
        } else if delta <= -180.0 {
            delta += 360.0;
        }
        if delta.abs() > 0.05 {
            self.exec(
                "canvas.view.rotate",
                CommandInvocation::new(
                    "painter.view.rotate",
                    serde_json::json!({ "delta_deg": delta, "respect_mirror": true }),
                ),
            );
        }
    }

    fn finish_quick_select(&mut self, pts: Vec<[f64; 2]>) {
        let (tol, contiguous, anti_alias, sample_all) = self
            .session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<PainterState>().ok().map(|ws| {
                    (
                        ws.quick_select_tolerance,
                        ws.quick_select_contiguous,
                        ws.quick_select_anti_alias,
                        ws.quick_select_sample_all,
                    )
                })
            })
            .unwrap_or((32, true, true, false));
        let shift = self.modifiers.shift();
        let alt = self.modifiers.alt();
        if pts.len() <= 1 {
            let op = match (shift, alt) {
                (true, true) => "intersect",
                (true, false) => "add",
                (false, true) => "subtract",
                (false, false) => "replace",
            };
            if let Some(&[x, y]) = pts.first() {
                self.exec(
                    "canvas.magic_wand",
                    CommandInvocation::new(
                        "painter.select.magic_wand",
                        serde_json::json!({
                            "x": x,
                            "y": y,
                            "tolerance": tol,
                            "contiguous": contiguous,
                            "anti_alias": anti_alias,
                            "sample_all_layers": sample_all,
                            "op": op,
                        }),
                    ),
                );
            }
        } else {
            let op = match (shift, alt) {
                (true, true) => "intersect",
                (true, false) => "add",
                (false, true) => "subtract",
                (false, false) => "add",
            };
            self.exec(
                "canvas.quick_select",
                CommandInvocation::new(
                    "painter.select.quick",
                    serde_json::json!({
                        "points": pts,
                        "tolerance": tol,
                        "sample_all_layers": sample_all,
                        "op": op,
                    }),
                ),
            );
        }
    }

    pub(crate) fn step_transform_drag(&mut self, drag: TransformDragState, cur_doc_pos: [f64; 2]) {
        let params = compute_transform_drag_params(drag, cur_doc_pos, self.modifiers.shift());
        self.exec("canvas.transform.update", CommandInvocation::new("painter.transform.update", params));
    }

    pub(crate) fn handle_canvas_scroll(
        &mut self,
        delta: mouse::ScrollDelta,
        ev: StagePointerEvent,
    ) -> Task<PainterMsg> {
        let y = match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * 60.0,
            mouse::ScrollDelta::Pixels { y, .. } => y,
        };
        if y.abs() > 0.1 {
            let fit_zoom = self.compute_fit_zoom(ev.stage_size);
            self.exec(
                "canvas.zoom",
                CommandInvocation::new(
                    "painter.view.zoomStep",
                    serde_json::json!({
                        "delta": y,
                        "fit_zoom": fit_zoom,
                        "anchor_stage": [ev.stage_pos.x, ev.stage_pos.y],
                        "stage_size": [ev.stage_size.width, ev.stage_size.height],
                    }),
                ),
            );
        }
        Task::none()
    }

    fn compute_fit_zoom(&self, stage_size: iced::Size) -> f32 {
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return 1.0;
        };
        let w = doc.width.max(1) as f32;
        let h = doc.height.max(1) as f32;
        let pad_w = (stage_size.width - 32.0).max(64.0);
        let pad_h = (stage_size.height - 32.0).max(64.0);
        (pad_w / w).min(pad_h / h).clamp(0.05, 4.0)
    }

    pub(crate) fn point_inside_selection(&self, doc_pos: [f64; 2]) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return false;
        };
        let Some(doc) = docs.active_doc() else {
            return false;
        };
        doc.selection.as_ref().is_some_and(|s| s.byte_at(doc_pos[0].floor() as i32, doc_pos[1].floor() as i32) > 0)
    }

    pub(crate) fn active_doc_has_selection_float(&self) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return false;
        };
        let Some(doc) = docs.active_doc() else {
            return false;
        };
        let Some(layer) = doc.active_layer() else {
            return false;
        };
        should_float_selected_pixels(doc, layer)
    }

    fn handle_move_drag(&mut self, start: [f64; 2], doc_pos: [f64; 2]) {
        let (dx, dy) = if self.modifiers.shift() {
            constrain_move_delta(doc_pos[0] - start[0], doc_pos[1] - start[1])
        } else {
            (doc_pos[0] - start[0], doc_pos[1] - start[1])
        };
        if !self.moving_layer && !self.moving_selection_float {
            if dx.hypot(dy) < 1.0 {
                return;
            }
            if self.active_doc_has_selection_float() {
                let copy = self.move_float_copy;
                self.exec_stroke_move(
                    "canvas.select.float",
                    CommandInvocation::new(
                        "painter.select.float",
                        serde_json::json!({ "dx": dx, "dy": dy, "copy": copy, "absolute": true }),
                    ),
                );
                let started = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_float.is_some()))
                    .unwrap_or(false);
                if started {
                    self.moving_selection_float = true;
                    self.move_float_copy = false;
                } else {
                    self.move_start_doc_pos = None;
                }
                return;
            }
            let duplicate = self.move_float_copy;
            self.exec(
                "canvas.move.begin",
                CommandInvocation::new("painter.layer.moveBegin", serde_json::json!({ "duplicate": duplicate })),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_move.is_some()))
                .unwrap_or(false);
            if started {
                self.moving_layer = true;
                self.move_float_copy = false;
                self.exec_stroke_move(
                    "canvas.move.step",
                    CommandInvocation::new(
                        "painter.layer.moveStep",
                        serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
                    ),
                );
            } else {
                self.move_start_doc_pos = None;
            }
        } else if self.moving_selection_float {
            self.exec_stroke_move(
                "canvas.select.float",
                CommandInvocation::new(
                    "painter.select.float",
                    serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
                ),
            );
        } else {
            self.exec_stroke_move(
                "canvas.move.step",
                CommandInvocation::new(
                    "painter.layer.moveStep",
                    serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
                ),
            );
        }
    }

    fn handle_selection_outline_drag(&mut self, start: [f64; 2], doc_pos: [f64; 2]) {
        let dx = doc_pos[0] - start[0];
        let dy = doc_pos[1] - start[1];
        if !self.moving_selection_outline {
            if dx.hypot(dy) < 1.0 {
                return;
            }
            self.exec(
                "canvas.select.outline_begin",
                CommandInvocation::new("painter.select.outlineMoveBegin", serde_json::json!({})),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_selection_move.is_some()))
                .unwrap_or(false);
            if started {
                self.moving_selection_outline = true;
                self.exec(
                    "canvas.select.outline_step",
                    CommandInvocation::new(
                        "painter.select.outlineMoveStep",
                        serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
                    ),
                );
            } else {
                self.selection_outline_start_doc_pos = None;
            }
        } else {
            self.exec(
                "canvas.select.outline_step",
                CommandInvocation::new(
                    "painter.select.outlineMoveStep",
                    serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
                ),
            );
        }
    }

    fn finish_left_move_and_outline_drags(&mut self) {
        self.move_start_doc_pos = None;
        self.move_float_copy = false;
        self.temp_move_cmd = false;
        if self.moving_selection_float {
            self.moving_selection_float = false;
            let nonzero = self
                .session
                .lock()
                .ok()
                .and_then(|g| {
                    g.slot::<PainterState>()
                        .ok()
                        .and_then(|ws| ws.active_float.as_ref().map(|f| f.offset_x != 0 || f.offset_y != 0))
                })
                .unwrap_or(false);
            if nonzero {
                self.exec("canvas.select.drop", CommandInvocation::new("painter.select.drop", serde_json::json!({})));
            } else {
                self.exec(
                    "canvas.select.float_cancel",
                    CommandInvocation::new("painter.select.floatCancel", serde_json::json!({})),
                );
            }
        }
        if self.moving_layer {
            self.moving_layer = false;
            let nonzero = self
                .session
                .lock()
                .ok()
                .and_then(|g| {
                    g.slot::<PainterState>()
                        .ok()
                        .and_then(|ws| ws.active_move.as_ref().map(|m| m.last_ix != 0 || m.last_iy != 0))
                })
                .unwrap_or(false);
            if nonzero {
                self.exec("canvas.move.end", CommandInvocation::new("painter.layer.moveEnd", serde_json::json!({})));
            } else {
                self.exec(
                    "canvas.move.cancel_noop",
                    CommandInvocation::new("painter.layer.moveCancel", serde_json::json!({})),
                );
            }
        }
        if self.selection_outline_start_doc_pos.take().is_some() {
            if self.moving_selection_outline {
                self.moving_selection_outline = false;
                let nonzero = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.slot::<PainterState>()
                            .ok()
                            .and_then(|ws| ws.active_selection_move.as_ref().map(|m| m.last_ix != 0 || m.last_iy != 0))
                    })
                    .unwrap_or(false);
                if nonzero {
                    self.exec(
                        "canvas.select.outline_end",
                        CommandInvocation::new("painter.select.outlineMoveEnd", serde_json::json!({})),
                    );
                } else {
                    self.exec(
                        "canvas.select.outline_cancel",
                        CommandInvocation::new("painter.select.outlineMoveCancel", serde_json::json!({})),
                    );
                }
            } else {
                self.exec(
                    "canvas.select.click_deselect",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
    }
}

pub(crate) fn constrain_move_delta(dx: f64, dy: f64) -> (f64, f64) {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax < 1e-6 && ay < 1e-6 {
        return (0.0, 0.0);
    }
    // Snap to nearest of 8 directions (0°, 45°, 90°) using tan(22.5°) = sqrt(2) - 1 ≈ 0.41421356.
    const TAN_22_5: f64 = std::f64::consts::SQRT_2 - 1.0;
    if ay <= ax * TAN_22_5 {
        (dx, 0.0)
    } else if ax <= ay * TAN_22_5 {
        (0.0, dy)
    } else {
        let diag = ax.max(ay);
        (diag * dx.signum(), diag * dy.signum())
    }
}

pub(crate) fn constrain_drag_end(tool: PainterTool, start: [f64; 2], pos: [f64; 2], shift: bool) -> [f64; 2] {
    if !shift {
        return pos;
    }
    let dx = pos[0] - start[0];
    let dy = pos[1] - start[1];
    match tool {
        PainterTool::Gradient => {
            let len = dx.hypot(dy);
            if len < 1e-6 {
                return pos;
            }
            let step = std::f64::consts::FRAC_PI_4;
            let snapped = (dy.atan2(dx) / step).round() * step;
            [start[0] + len * snapped.cos(), start[1] + len * snapped.sin()]
        }
        PainterTool::Shape | PainterTool::MarqueeRect => {
            let side = dx.abs().max(dy.abs());
            [start[0] + side * dx.signum(), start[1] + side * dy.signum()]
        }
        _ => pos,
    }
}

pub(crate) fn compute_transform_drag_params(
    drag: TransformDragState,
    cur_doc_pos: [f64; 2],
    shift: bool,
) -> serde_json::Value {
    let sp = drag.start_params;
    match drag.handle {
        TransformHandle::Body => {
            let mut dx = cur_doc_pos[0] - drag.start_doc_pos[0];
            let mut dy = cur_doc_pos[1] - drag.start_doc_pos[1];
            if shift {
                if dx.abs() >= dy.abs() {
                    dy = 0.0;
                } else {
                    dx = 0.0;
                }
            }
            serde_json::json!({ "tx": sp.tx + dx, "ty": sp.ty + dy })
        }
        TransformHandle::Pivot => {
            let px = cur_doc_pos[0] - sp.tx;
            let py = cur_doc_pos[1] - sp.ty;
            serde_json::json!({ "pivot_x": px, "pivot_y": py })
        }
        TransformHandle::Rotate => {
            let pw = sp.pivot_world();
            let a0 = (drag.start_doc_pos[1] - pw[1]).atan2(drag.start_doc_pos[0] - pw[0]);
            let a1 = (cur_doc_pos[1] - pw[1]).atan2(cur_doc_pos[0] - pw[0]);
            let mut deg = sp.rotation_deg + (a1 - a0).to_degrees();
            if shift {
                deg = (deg / 15.0).round() * 15.0;
            }
            serde_json::json!({ "rotation_deg": deg })
        }
        handle => {
            let pw = sp.pivot_world();
            let inv_rad = -sp.rotation_deg.to_radians();
            let (sin, cos) = inv_rad.sin_cos();
            let to_local = |p: [f64; 2]| -> [f64; 2] {
                let rx = p[0] - pw[0];
                let ry = p[1] - pw[1];
                [rx * cos - ry * sin, rx * sin + ry * cos]
            };
            let s_loc = to_local(drag.start_doc_pos);
            let c_loc = to_local(cur_doc_pos);
            let half_w = ((drag.src_bounds[2] - drag.src_bounds[0]) * 0.5).max(1.0);
            let half_h = ((drag.src_bounds[3] - drag.src_bounds[1]) * 0.5).max(1.0);
            let rx = if handle.scales_x() {
                let denom = if s_loc[0].abs() > 1.0 { s_loc[0].abs() } else { half_w };
                (c_loc[0].abs() / denom).clamp(0.05, 20.0)
            } else {
                1.0
            };
            let ry = if handle.scales_y() {
                let denom = if s_loc[1].abs() > 1.0 { s_loc[1].abs() } else { half_h };
                (c_loc[1].abs() / denom).clamp(0.05, 20.0)
            } else {
                1.0
            };
            let (sx, sy) = if shift && handle.is_corner() {
                let uniform = (rx + ry) * 0.5;
                (sp.scale_x * uniform, sp.scale_y * uniform)
            } else {
                (sp.scale_x * rx, sp.scale_y * ry)
            };
            serde_json::json!({ "scale_x": sx, "scale_y": sy })
        }
    }
}
