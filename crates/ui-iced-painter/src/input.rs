//! Pointer / canvas interaction dispatch.

use std::time::Instant;

use iced::{Task, mouse};
use photon_painter_engine::painter::PainterDocumentSlot;
use photon_painter_engine::{CommandInvocation, LassoMode, MarqueeMode, PainterState, PainterTool};
use photon_painter_ui_iced_kit::{RULER_THICKNESS_PX, StagePointerEvent, StagePointerKind};
use photon_painter_ui_kit::hit_test_transform_handle;
use photon_painter_ui_kit::transform_overlay::hit_test_warp_handle;

/// PhotoCraft #18681: Scrubby Zoom deadzone (`12 px`) ignoring initial hand jitter before zooming.
pub(crate) const SCRUBBY_ZOOM_DEADZONE_PX: f32 = 12.0;

#[must_use]
pub(crate) fn scrubby_zoom_deadzone_delta(dx: f32) -> f32 {
    if dx.abs() <= SCRUBBY_ZOOM_DEADZONE_PX { 0.0 } else { dx - SCRUBBY_ZOOM_DEADZONE_PX * dx.signum() }
}

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

pub(crate) mod magnetic;
pub(crate) mod move_input;
mod object;
pub(crate) mod refine;
pub(crate) mod split_view;
mod transform_input;

pub(crate) use transform_input::TransformDragState;
use transform_input::compute_transform_drag_params;

/// Krita-style smooth zoom drag state (`Ctrl+Middle-drag` or `Ctrl+Space+Left-drag`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoomDragState {
    pub anchor_stage: iced::Point,
    pub stage_size: iced::Size,
    pub start_y: f32,
    pub start_zoom: f32,
    pub fit_zoom: f32,
}

/// Interactive brush resize drag (`Shift+Left-drag` in Krita/Hybrid mode, `Alt+Right-drag` in all modes).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BrushResizeState {
    pub start_x: f32,
    pub start_y: f32,
    pub start_stage_pos: [f32; 2],
    pub start_size: f32,
    pub start_hardness: f32,
    pub current_size: f32,
    pub current_hardness: f32,
    pub adjust_hardness: bool,
    pub dragging: bool,
    pub hybrid_shift_click_doc: Option<[f64; 2]>,
}

fn is_brush_resize_tool(tool: PainterTool) -> bool {
    matches!(
        tool,
        PainterTool::Brush
            | PainterTool::VectorBrush
            | PainterTool::Eraser
            | PainterTool::CloneStamp
            | PainterTool::SpotHealing
            | PainterTool::Blur
            | PainterTool::Dodge
            | PainterTool::QuickSelect
            | PainterTool::SelectionBrush
    )
}

pub(crate) mod selection;
#[cfg(test)]
mod touch_tests;

use self::selection::{DragBox, constrain_marquee_box};

impl PainterApp {
    pub(crate) fn handle_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        self.last_stage_size = Some(ev.stage_size);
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
        if ev.kind == StagePointerKind::TouchCancelStroke {
            return self.cancel_touch_stroke();
        }
        if let StagePointerKind::TouchTransform { pan_dx, pan_dy, zoom_factor, pivot, rotate_rad } = ev.kind {
            self.handle_touch_transform(pan_dx, pan_dy, zoom_factor, pivot, rotate_rad);
            return Task::none();
        }
        if let StagePointerKind::ScrollbarPan([dx, dy]) = ev.kind {
            self.exec_view_only(
                "canvas.scrollbar",
                CommandInvocation::new("painter.view.pan", serde_json::json!({ "dx": dx, "dy": dy })),
            );
            return Task::none();
        }
        if self.snapshot.refine_controls.is_some() {
            self.handle_refine_pointer(ev);
            return Task::none();
        }
        if self.snapshot.color_range_active {
            if ev.kind == StagePointerKind::Pressed(mouse::Button::Left) {
                let mode = if self.modifiers.shift() {
                    "add"
                } else if self.modifiers.alt() {
                    "subtract"
                } else {
                    "replace"
                };
                self.exec(
                    "color_range.pick",
                    CommandInvocation::new(
                        "painter.select.colorRange.pick",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "mode": mode }),
                    ),
                );
            }
            return Task::none();
        }
        if matches!(ev.kind, StagePointerKind::Pressed(_))
            && self.snapshot.right_sidebar.floating
            && !self.snapshot.right_sidebar.pinned
            && self.snapshot.right_sidebar.active_flyout_id.is_some()
        {
            if let Ok(mut guard) = self.session.lock() {
                let _ =
                    guard.execute(CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({})));
            }
            self.snapshot.right_sidebar.active_flyout_id = None;
        }
        match ev.kind {
            StagePointerKind::Pressed(btn) => self.on_stage_press(btn, ev),
            StagePointerKind::Moved => self.on_stage_move(ev),
            StagePointerKind::ScrollbarPan(_) => Task::none(),
            StagePointerKind::Released(btn) => {
                if btn == mouse::Button::Left
                    && self.last_doc_pointer != Some(ev.doc_pos)
                    && ((!self.geometry_points.is_empty() && self.snapshot.geometry.drag())
                        || self.move_start_doc_pos.is_some()
                        || self.transform_drag.is_some()
                        || self.drag_box.is_some_and(|b| {
                            matches!(b.tool, PainterTool::Move | PainterTool::MarqueeRect | PainterTool::QuickSelect)
                        })
                        || !self.quick_select_draft.points.is_empty()
                        || (!self.lasso_draft.points.is_empty()
                            && (self.snapshot.lasso_mode == LassoMode::Freehand
                                || self.snapshot.active_tool == PainterTool::OutlineFill)))
                {
                    let _ = self.on_stage_move(ev);
                }
                let task = self.on_stage_release(btn);
                if self.snapshot.color_picker.is_some() {
                    self.exec(
                        "picker.sync_tool",
                        CommandInvocation::new("painter.colorPicker.syncTool", serde_json::json!({})),
                    );
                }
                task
            }
            StagePointerKind::Scrolled(delta) => self.handle_canvas_scroll(delta, ev),
            // Dispatched before the refine/color-range gates above; kept here for exhaustiveness.
            StagePointerKind::TouchCancelStroke => self.cancel_touch_stroke(),
            StagePointerKind::TouchTransform { .. } | StagePointerKind::SplitDividerDragged(_) => Task::none(),
        }
    }

    /// Live Pen handle drag: smooth/corner, angle snap and Space anchor move stay on the hot path.
    fn on_pen_handle_drag(&mut self, ev: StagePointerEvent) {
        let already_curved = self
            .snapshot
            .pen_knots
            .last()
            .is_some_and(|k| k.smooth || (k.out_ctrl[0] - k.anchor[0]).hypot(k.out_ctrl[1] - k.anchor[1]) > 0.5);
        let dist = self
            .snapshot
            .pen_knots
            .last()
            .map_or(0.0, |k| (ev.doc_pos[0] - k.anchor[0]).hypot(ev.doc_pos[1] - k.anchor[1]));
        let scheme = self.snapshot.canvas_control_scheme;
        if (self.space_held && scheme.pen_space_moves_anchor()) || already_curved || dist >= 2.0 {
            let mut params = serde_json::json!({
                "x": ev.doc_pos[0],
                "y": ev.doc_pos[1],
                "break_smooth": self.modifiers.alt() && scheme.pen_alt_breaks_handle(),
            });
            if self.space_held
                && scheme.pen_space_moves_anchor()
                && let Some(map) = params.as_object_mut()
            {
                map.insert("move_anchor".to_string(), serde_json::json!(true));
            }
            if self.modifiers.shift()
                && scheme.pen_shift_constrains_angle()
                && !self.space_held
                && let Some(map) = params.as_object_mut()
            {
                map.insert("snap_deg".to_string(), serde_json::json!(45.0));
            }
            self.exec_pen_hot_path("canvas.pen.drag_handle", CommandInvocation::new("painter.pen.dragHandle", params));
        }
    }

    /// Pen / Curvature Pen press: resume, double-click commit, close ring, anchors and modifiers.
    fn on_pen_press(&mut self, ev: StagePointerEvent) {
        let curve = self.snapshot.active_tool == PainterTool::CurvaturePen;
        let scheme = self.snapshot.canvas_control_scheme;
        let zoom = self
            .snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size))
            .max(0.05);
        let snap_radius = pen_anchor_grab_radius(zoom);
        let dist_to = |p: &[f64; 2]| (ev.doc_pos[0] - p[0]).hypot(ev.doc_pos[1] - p[1]);
        let now = Instant::now();
        let double_click = !self.snapshot.pen_knots.is_empty()
            && self
                .last_pen_click
                .is_some_and(|(at, pos)| now.duration_since(at).as_millis() <= 350 && dist_to(&pos) <= snap_radius);
        if double_click {
            self.last_pen_click = None;
            if curve {
                self.exec_pen_hot_path(
                    "canvas.pen.toggle_smooth",
                    CommandInvocation::new(
                        "painter.pen.toggleSmooth",
                        serde_json::json!({ "knot_idx": self.snapshot.pen_knots.len() - 1 }),
                    ),
                );
            } else if self.snapshot.pen_knots.len() >= 2 {
                self.dragging_pen_handle = false;
                self.pen_options_dirty = false;
                self.exec("pen.commit", CommandInvocation::new("painter.pen.finishOpen", serde_json::json!({})));
            }
            return;
        }
        self.last_pen_click = Some((now, ev.doc_pos));
        if self.snapshot.pen_knots.is_empty()
            && !(self.modifiers.alt() && scheme.pen_alt_breaks_handle())
            && self.snapshot.pen_resume_endpoints.iter().any(|p| dist_to(p) <= snap_radius)
        {
            self.exec(
                "canvas.pen.resume",
                CommandInvocation::new(
                    "painter.pen.resumeEndpoint",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": snap_radius,
                    }),
                ),
            );
            return;
        }
        let last_near = self.snapshot.pen_knots.last().is_some_and(|k| dist_to(&k.anchor) <= snap_radius);
        if self.modifiers.alt() && scheme.pen_alt_breaks_handle() && last_near {
            if curve {
                self.exec_pen_hot_path(
                    "canvas.pen.toggle_smooth",
                    CommandInvocation::new(
                        "painter.pen.toggleSmooth",
                        serde_json::json!({ "knot_idx": self.snapshot.pen_knots.len() - 1 }),
                    ),
                );
            } else {
                self.exec_pen_hot_path(
                    "canvas.pen.collapse_handle",
                    CommandInvocation::new(
                        "painter.pen.dragHandle",
                        serde_json::json!({
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                            "collapse": true,
                        }),
                    ),
                );
            }
            return;
        }
        let close_snap = self
            .snapshot
            .pen_knots
            .first()
            .filter(|first| self.snapshot.pen_knots.len() >= 3 && dist_to(&first.anchor) <= snap_radius);
        if close_snap.is_some() {
            self.dragging_pen_handle = false;
            self.pen_options_dirty = false;
            self.exec(
                "canvas.pen.close",
                CommandInvocation::new("painter.pen.close", serde_json::json!({ "closed": true, "curve": curve })),
            );
        } else {
            let prev_len = self.snapshot.pen_knots.len();
            let mut params = serde_json::json!({
                "x": ev.doc_pos[0],
                "y": ev.doc_pos[1],
            });
            if curve && let Some(map) = params.as_object_mut() {
                // Curvature anchors start smooth; double-click toggles them to sharp corners.
                map.insert("smooth".to_string(), serde_json::json!(true));
            }
            if self.modifiers.shift()
                && scheme.pen_shift_constrains_angle()
                && let Some(map) = params.as_object_mut()
            {
                map.insert("snap_deg".to_string(), serde_json::json!(45.0));
            }
            self.exec_pen_hot_path("canvas.pen.add", CommandInvocation::new("painter.pen.addPoint", params));
            // Curvature Pen only enters the drag path for Space anchor moves; its curves are auto-smoothed.
            self.dragging_pen_handle = !curve || (self.space_held && scheme.pen_space_moves_anchor());
            if prev_len < 2 {
                self.pen_options_dirty = true;
            }
        }
    }

    /// Rolls back an interrupted 1-finger stroke when a 2nd finger starts a pinch/pan gesture.
    ///
    /// The engine restores `pre_tiles` for brush/eraser/mask strokes (and cancels selection-brush,
    /// quick-mask and retouch sessions), so no stray dab is left behind. Only dirty GPU tiles are
    /// re-synced for the cancel, then a single snapshot refresh reconciles history/dirty badges.
    pub(crate) fn cancel_touch_stroke(&mut self) -> Task<PainterMsg> {
        self.painting = false;
        self.vector_erasing = false;
        self.retouching = false;
        self.panning = false;
        self.zooming_drag = None;
        self.rotating_view = false;
        self.eyedropping = false;
        self.vector_brush_draft.clear();
        self.vector_brush_last_move = None;
        self.width_drag = None;
        self.transform_drag = None;
        self.transform_interactive_cpu = false;
        self.dragging_pen_handle = false;
        self.editing_path_node = false;
        self.path_edit_force_break = false;
        self.last_path_step_at = None;
        self.last_path_step_pos = None;
        self.selection_outline_start_doc_pos = None;
        self.move_start_doc_pos = None;
        self.move_ctrl_pending = None;
        self.temp_move_cmd = false;
        self.move_float_copy = false;
        self.drag_box = None;
        self.crop_draft = None;
        self.dragging_guide = None;
        self.geometry_points.clear();
        self.lasso_draft.points.clear();
        self.quick_select_draft.points.clear();
        self.magnetic_lasso = Default::default();
        self.exec_stroke_move(
            "canvas.touch.cancel_stroke",
            CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})),
        );
        self.exec_stroke_move(
            "canvas.touch.cancel_retouch",
            CommandInvocation::new("painter.retouch.cancel", serde_json::json!({})),
        );
        self.refresh_snapshot();
        Task::none()
    }

    /// Applies a 2-finger camera delta (pan, pivot-anchored zoom, twist rotation) on the hot path.
    ///
    /// Uses `exec_view_only` so only the active document view transform is written; the menu bar,
    /// sidebar, layer thumbnails, histogram and GPU canvas caches are never rebuilt per touch move.
    pub(crate) fn handle_touch_transform(
        &mut self,
        pan_dx: f32,
        pan_dy: f32,
        zoom_factor: f32,
        pivot: iced::Point,
        rotate_rad: f32,
    ) {
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return;
        };
        let stage_size = self.last_stage_size.unwrap_or(iced::Size::new(1.0, 1.0));
        let fit_zoom = self.compute_fit_zoom(stage_size);
        let cur_zoom = doc.zoom_override.unwrap_or(fit_zoom).max(0.05);
        let next_zoom = (cur_zoom * zoom_factor).clamp(0.05, 32.0);
        if zoom_factor.is_finite() && (next_zoom - cur_zoom).abs() > 1e-4 {
            self.exec_view_only(
                "canvas.touch.zoom",
                CommandInvocation::new(
                    "painter.view.zoomSet",
                    serde_json::json!({
                        "zoom": next_zoom,
                        "fit_zoom": fit_zoom,
                        "anchor_stage": [pivot.x, pivot.y],
                        "stage_size": [stage_size.width, stage_size.height],
                    }),
                ),
            );
        }
        if pan_dx.abs() > 0.01 || pan_dy.abs() > 0.01 {
            self.exec_view_only(
                "canvas.touch.pan",
                CommandInvocation::new("painter.view.pan", serde_json::json!({ "dx": pan_dx, "dy": pan_dy })),
            );
        }
        if rotate_rad.is_finite() && rotate_rad.abs() > 1e-4 {
            self.exec_view_only(
                "canvas.touch.rotate",
                CommandInvocation::new(
                    "painter.view.rotate",
                    serde_json::json!({
                        "delta_deg": rotate_rad.to_degrees(),
                        "respect_mirror": true,
                    }),
                ),
            );
        }
    }

    fn try_press_ruler(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> bool {
        if !self.snapshot.show_rulers || (ev.stage_pos.y >= RULER_THICKNESS_PX && ev.stage_pos.x >= RULER_THICKNESS_PX)
        {
            return false;
        }
        let locked = self
            .session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.guides_locked)))
            .unwrap_or(false);
        if btn == mouse::Button::Left && !locked {
            if ev.stage_pos.y < RULER_THICKNESS_PX && ev.stage_pos.x >= RULER_THICKNESS_PX {
                self.dragging_guide = Some(crate::GuideDragState {
                    horizontal: true,
                    existing_id: None,
                    current_pos_px: ev.doc_pos[1],
                    over_ruler: true,
                });
            } else if ev.stage_pos.x < RULER_THICKNESS_PX && ev.stage_pos.y >= RULER_THICKNESS_PX {
                self.dragging_guide = Some(crate::GuideDragState {
                    horizontal: false,
                    existing_id: None,
                    current_pos_px: ev.doc_pos[0],
                    over_ruler: true,
                });
            }
        }
        true
    }

    fn try_press_symmetry_center(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> bool {
        if btn != mouse::Button::Left || !self.snapshot.symmetry_visible || self.snapshot.symmetry_locked {
            return false;
        }
        let Some(center) = self.snapshot.symmetry_center_doc else {
            return false;
        };
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return false;
        };
        let zoom = doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(0.05);
        let grab_r = (12.0 / f64::from(zoom)).clamp(6.0, 48.0);
        if (ev.doc_pos[0] - center[0]).hypot(ev.doc_pos[1] - center[1]) <= grab_r {
            self.dragging_symmetry_center = true;
            return true;
        }
        false
    }

    fn step_symmetry_center_drag(&mut self, doc_pos: [f64; 2]) {
        let Some(doc_summary) = self.snapshot.active_doc.as_ref() else {
            return;
        };
        let w = f64::from(doc_summary.width.max(1));
        let h = f64::from(doc_summary.height.max(1));
        let clamped = [doc_pos[0].clamp(0.0, w), doc_pos[1].clamp(0.0, h)];
        let size =
            photon_painter_engine::painter::geom::PixelSize::new(doc_summary.width.max(1), doc_summary.height.max(1));
        let lines = photon_painter_engine::painter::symmetry::symmetry_axis_segments_uv(
            doc_summary.symmetry_mode,
            clamped,
            size,
        );
        self.snapshot.symmetry_center_doc = Some(clamped);
        self.snapshot.symmetry_center_uv = Some([(clamped[0] / w) as f32, (clamped[1] / h) as f32]);
        self.snapshot.symmetry_lines_uv = lines;
    }

    fn try_step_symmetry_or_transform_drag(&mut self, doc_pos: [f64; 2]) -> bool {
        if self.dragging_symmetry_center {
            self.step_symmetry_center_drag(doc_pos);
            return true;
        }
        if let Some(drag) = self.transform_drag {
            self.step_transform_drag(drag, doc_pos);
            return true;
        }
        false
    }

    fn try_press_existing_guide(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> bool {
        if btn != mouse::Button::Left || self.snapshot.active_tool != PainterTool::Move || !self.snapshot.show_guides {
            return false;
        }
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let grab_px = (6.0 / f64::from(zoom)).clamp(2.0, 24.0);
        let hit = self.session.lock().ok().and_then(|g| {
            let doc = g.slot::<PainterDocumentSlot>().ok()?.active_doc()?;
            if doc.guides_locked {
                return None;
            }
            doc.guides
                .iter()
                .filter_map(|guide| {
                    let dist = if guide.horizontal {
                        (ev.doc_pos[1] - f64::from(guide.pos_px)).abs()
                    } else {
                        (ev.doc_pos[0] - f64::from(guide.pos_px)).abs()
                    };
                    (dist <= grab_px).then_some((dist, guide.id, guide.horizontal, f64::from(guide.pos_px)))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        if let Some((_, id, horizontal, pos_px)) = hit {
            self.dragging_guide = Some(crate::GuideDragState {
                horizontal,
                existing_id: Some(id),
                current_pos_px: pos_px,
                over_ruler: false,
            });
            return true;
        }
        false
    }

    pub(crate) fn on_stage_press(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> Task<PainterMsg> {
        self.last_pointer = Some(ev.stage_pos);
        self.last_doc_pointer = Some(ev.doc_pos);
        let scheme = self.snapshot.canvas_control_scheme;
        if self.try_tone_dialog_canvas_press(btn, ev)
            || self.try_begin_nav_gesture(btn, ev)
            || self.try_press_ruler(btn, ev)
            || self.try_press_existing_guide(btn, ev)
            || self.try_press_symmetry_center(btn, ev)
        {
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
        if btn == mouse::Button::Right && is_brush_resize_tool(self.snapshot.active_tool) {
            if self.modifiers.alt() && !self.modifiers.command() && !self.modifiers.shift() {
                self.begin_brush_resize(ev.stage_pos, true, None);
                return Task::none();
            }
            let on_pasteboard = self.snapshot.active_doc.as_ref().is_some_and(|doc| {
                let [dx, dy] = ev.doc_pos;
                dx.is_finite()
                    && dy.is_finite()
                    && (dx < 0.0 || dy < 0.0 || dx >= f64::from(doc.width) || dy >= f64::from(doc.height))
            });
            if on_pasteboard {
                self.brush_picker_anchor = None;
                self.snapshot.brush_picker_anchor = None;
                return Task::none();
            }
            self.brush_picker_anchor = Some(self.last_pointer.unwrap_or(ev.stage_pos));
            self.snapshot.brush_picker_anchor = self.brush_picker_anchor;
            return Task::none();
        }
        if btn == mouse::Button::Right && self.magnetic_lasso.is_active() {
            self.magnetic_lasso = Default::default();
            return Task::none();
        }
        if btn == mouse::Button::Right
            && self.snapshot.active_tool == PainterTool::Lasso
            && self.snapshot.lasso_mode == LassoMode::Polygonal
            && !self.lasso_draft.points.is_empty()
        {
            self.lasso_draft.clear();
            return Task::none();
        }
        if btn != mouse::Button::Left {
            return Task::none();
        }
        if self.try_press_transform_overlay(&ev) {
            return Task::none();
        }
        if scheme.allows_shift_drag_resize()
            && self.modifiers.shift()
            && !self.modifiers.alt()
            && !matches!(self.snapshot.active_tool, PainterTool::QuickSelect | PainterTool::SelectionBrush)
            && is_brush_resize_tool(self.snapshot.active_tool)
        {
            let hybrid_line = (scheme == photon_painter_engine::CanvasControlScheme::Hybrid
                && !self.modifiers.command()
                && matches!(self.snapshot.active_tool, PainterTool::Brush | PainterTool::Eraser))
            .then_some(ev.doc_pos);
            self.begin_brush_resize(ev.stage_pos, self.modifiers.command(), hybrid_line);
            return Task::none();
        }
        let ctrl_color_pick = scheme.ctrl_picks_color_on_brush()
            && matches!(self.snapshot.active_tool, PainterTool::Brush | PainterTool::VectorBrush | PainterTool::Eraser);
        if self.modifiers.command()
            && !ctrl_color_pick
            && !matches!(
                self.snapshot.active_tool,
                PainterTool::Move | PainterTool::Zoom | PainterTool::Hand | PainterTool::RotateView
            )
        {
            self.temp_move_cmd = true;
            self.move_start_doc_pos = Some(ev.doc_pos);
            self.capture_float_origin();
            return Task::none();
        }
        match self.snapshot.active_tool {
            PainterTool::Brush | PainterTool::Eraser => {
                // Krita: Ctrl/Alt+Left-click samples color. Photoshop & Hybrid: Alt+Left-click samples color.
                if self.modifiers.alt() || (scheme.ctrl_picks_color_on_brush() && self.modifiers.command()) {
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
                // Pure Photoshop mode: Shift+Left-click connects a straight stroke from the last endpoint.
                if scheme == photon_painter_engine::CanvasControlScheme::Photoshop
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
                if self.start_geometry(ev.doc_pos) {
                    return Task::none();
                }
                let is_eraser = self.snapshot.active_tool == PainterTool::Eraser
                    || (self.snapshot.active_tool == PainterTool::Brush && self.snapshot.brush_eraser_mode);
                if is_eraser && self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_vector_layer && !d.editing_mask)
                {
                    self.vector_erasing = true;
                    self.exec(
                        "canvas.vector_eraser.apply",
                        CommandInvocation::new(
                            "painter.vectorEraser.apply",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                        ),
                    );
                    return Task::none();
                }
                self.painting = true;
                self.last_stroke_doc_pos = Some(ev.doc_pos);
                self.exec_stroke_move(
                    "canvas.stroke.begin",
                    CommandInvocation::new(
                        "painter.stroke.begin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::VectorBrush => {
                if self.modifiers.alt() || (scheme.ctrl_picks_color_on_brush() && self.modifiers.command()) {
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
                self.vector_brush_draft.clear();
                self.vector_brush_draft.push([ev.doc_pos[0], ev.doc_pos[1], 1.0]);
                self.vector_brush_last_move = Some(Instant::now());
            }
            PainterTool::Width => {
                self.width_drag = Some((ev.doc_pos, ev.doc_pos));
            }
            PainterTool::Move => self.begin_move_gesture(ev),
            PainterTool::PathSelect => self.begin_whole_path_select_gesture(ev),
            PainterTool::DirectSelect => self.begin_path_select_gesture(ev),
            PainterTool::Blend => self.on_blend_tool_press(ev),
            PainterTool::AddAnchor => self.on_add_anchor_press(ev),
            PainterTool::DeleteAnchor => self.on_delete_anchor_press(ev),
            PainterTool::ConvertPoint => self.on_convert_point_press(ev),
            PainterTool::MarqueeRect | PainterTool::Crop | PainterTool::Shape | PainterTool::Gradient => {
                if self.snapshot.active_tool == PainterTool::Gradient && self.try_begin_gradient_widget_drag(ev.doc_pos)
                {
                    return Task::none();
                }
                if self.snapshot.active_tool == PainterTool::Gradient {
                    self.try_begin_active_gradient_redraw();
                }
                if self.try_begin_crop_drag(ev) {
                    return Task::none();
                }
                if self.snapshot.active_tool == PainterTool::MarqueeRect
                    && !self.modifiers.shift()
                    && !self.modifiers.alt()
                    && self.snapshot.selection_op == photon_painter_engine::SelectOp::Replace
                    && self.point_inside_selection(ev.doc_pos)
                {
                    self.selection_outline_start_doc_pos = Some(ev.doc_pos);
                } else {
                    let tool = self.snapshot.active_tool;
                    let end = if tool == PainterTool::MarqueeRect
                        && self.snapshot.marquee_style == photon_painter_engine::MarqueeStyle::FixedSize
                    {
                        [ev.doc_pos[0] + self.snapshot.marquee_size[0], ev.doc_pos[1] + self.snapshot.marquee_size[1]]
                    } else {
                        ev.doc_pos
                    };
                    let op = self.selection_gesture_op();
                    self.drag_box = Some(DragBox { tool, start: ev.doc_pos, end, op });
                    self.crop_drag = None;
                }
            }
            PainterTool::Pen | PainterTool::CurvaturePen => self.on_pen_press(ev),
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
            PainterTool::Lasso => self.begin_lasso(ev.doc_pos),
            PainterTool::SelectionBrush => {
                self.painting = true;
                self.last_stroke_doc_pos = Some(ev.doc_pos);
                let op = self.selection_gesture_op().id();
                self.exec_stroke_move(
                    "canvas.selection_brush.begin",
                    CommandInvocation::new(
                        "painter.stroke.begin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "op": op }),
                    ),
                );
            }
            PainterTool::QuickSelect if self.object_tool_active() => self.begin_object_selection(ev.doc_pos),
            PainterTool::QuickSelect => {
                self.quick_select_draft.points.clear();
                self.quick_select_draft.points.push(ev.doc_pos);
                self.quick_select_draft.op = self.selection_gesture_op();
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
            PainterTool::OutlineFill => {
                self.lasso_draft.points.clear();
                self.lasso_draft.points.push(ev.doc_pos);
            }
            PainterTool::Eyedropper => {
                self.eyedropping = true;
                if let Some(picker) = self.snapshot.color_picker.as_ref() {
                    let dialog_id = picker.dialog_id;
                    self.exec(
                        "canvas.picker_sample",
                        CommandInvocation::new(
                            "painter.colorPicker.sample",
                            serde_json::json!({
                                "dialog_id": dialog_id,
                                "x": ev.doc_pos[0],
                                "y": ev.doc_pos[1],
                                "source": "all",
                            }),
                        ),
                    );
                } else {
                    let target = if self.modifiers.alt() { "bg" } else { "fg" };
                    self.exec(
                        "canvas.eyedrop",
                        CommandInvocation::new(
                            "painter.tool.eyedrop",
                            serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "target": target }),
                        ),
                    );
                }
            }
            PainterTool::Zoom => {
                let fit_zoom = self.compute_fit_zoom(ev.stage_size);
                let delta = if self.modifiers.alt() { -120.0 } else { 120.0 };
                self.exec(
                    "canvas.zoom",
                    CommandInvocation::new(
                        "painter.view.zoomStep",
                        serde_json::json!({
                            "delta": delta,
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

    fn crop_constraints_from_session(&self, doc_w: u32, doc_h: u32) -> photon_painter_ui_kit::CropConstraints {
        self.session
            .lock()
            .ok()
            .and_then(|g| {
                let ws = g.slot::<PainterState>().ok()?;
                let ratio = if ws.crop_lock_ratio {
                    photon_painter_engine::painter::crop::parse_crop_ratio(&ws.crop_ratio, doc_w, doc_h).ok().flatten()
                } else {
                    None
                };
                Some(photon_painter_ui_kit::CropConstraints {
                    allow_outside: ws.crop_allow_outside,
                    lock_width: ws.crop_lock_width,
                    lock_height: ws.crop_lock_height,
                    locked_ratio: ratio,
                })
            })
            .unwrap_or_default()
    }

    fn try_begin_crop_drag(&mut self, ev: StagePointerEvent) -> bool {
        if self.snapshot.active_tool != PainterTool::Crop {
            return false;
        }
        self.last_stage_size = Some(ev.stage_size);
        let Some([x0, y0, x1, y1]) = self.crop_draft else {
            return false;
        };
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return false;
        };
        let c = self.crop_constraints_from_session(doc.width, doc.height);
        let rect = photon_painter_ui_kit::CropRect::from_corners_bounded(
            [x0, y0],
            [x1, y1],
            doc.width,
            doc.height,
            c.allow_outside,
        );
        let zoom = f64::from(doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(0.05));
        let hit = photon_painter_ui_kit::hit_test_crop_handle(ev.doc_pos, rect, (10.0 / zoom).max(2.0));
        if hit == photon_painter_ui_kit::CropHandle::NewDrag {
            self.last_crop_click = None;
            return false;
        }
        if hit == photon_painter_ui_kit::CropHandle::Move {
            let now = Instant::now();
            if let Some((prev_t, prev_p)) = self.last_crop_click
                && now.duration_since(prev_t).as_millis() <= 350
                && (ev.doc_pos[0] - prev_p[0]).hypot(ev.doc_pos[1] - prev_p[1]) <= (8.0 / zoom).max(2.0)
            {
                self.last_crop_click = None;
                self.commit_active_crop();
                return true;
            }
            self.last_crop_click = Some((now, ev.doc_pos));
        } else {
            self.last_crop_click = None;
        }
        self.crop_drag = Some((hit, ev.doc_pos, rect));
        true
    }

    fn finish_crop_drag_box(&mut self, a: [f64; 2], b: [f64; 2], bw: f64, bh: f64) {
        self.crop_drag = None;
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return;
        };
        let c = self.crop_constraints_from_session(doc.width, doc.height);
        let next = if bw >= 2.0 && bh >= 2.0 {
            Some(
                photon_painter_ui_kit::CropRect::from_corners_bounded(a, b, doc.width, doc.height, c.allow_outside)
                    .as_array(),
            )
        } else if self.crop_draft.is_none() {
            // Clicking without dragging in init mode creates a full-canvas crop frame.
            Some([0.0, 0.0, f64::from(doc.width), f64::from(doc.height)])
        } else {
            None
        };
        if let Some(rect) = next {
            self.crop_draft = Some(rect);
            self.exec("crop.rect", CommandInvocation::new("painter.crop.set", serde_json::json!({ "rect": rect })));
        }
    }

    fn step_drag_box_move(&mut self, doc_pos: [f64; 2], prev_doc: Option<[f64; 2]>) {
        if let Some((handle, start_doc, start_rect)) = self.crop_drag
            && let Some(doc) = self.snapshot.active_doc.as_ref()
        {
            let mut c = self.crop_constraints_from_session(doc.width, doc.height);
            if self.modifiers.shift() && c.locked_ratio.is_none() {
                c.locked_ratio = Some(1.0);
            }
            let next = photon_painter_ui_kit::apply_crop_handle_drag_constrained(
                start_rect,
                handle,
                [doc_pos[0] - start_doc[0], doc_pos[1] - start_doc[1]],
                doc.width,
                doc.height,
                c,
            );
            self.crop_draft = Some(next.as_array());
            return;
        }
        let grad_line = if let Some(DragBox { tool, start, end, .. }) = &mut self.drag_box {
            if self.space_held
                && let Some(prev) = prev_doc
            {
                let dx = doc_pos[0] - prev[0];
                let dy = doc_pos[1] - prev[1];
                start[0] += dx;
                start[1] += dy;
                end[0] += dx;
                end[1] += dy;
            } else {
                let crop_ratio = if *tool == PainterTool::Crop {
                    self.session.lock().ok().and_then(|g| {
                        g.slot::<PainterState>().ok().and_then(|ws| ws.crop_lock_ratio.then(|| ws.crop_ratio.clone()))
                    })
                } else {
                    None
                };
                *end = if matches!(*tool, PainterTool::MarqueeRect | PainterTool::Shape) {
                    doc_pos
                } else if *tool == PainterTool::Crop {
                    let doc_size = self.snapshot.active_doc.as_ref().map(|d| (d.width, d.height));
                    constrain_crop_end(*start, doc_pos, crop_ratio.as_deref(), doc_size, self.modifiers.shift())
                } else {
                    constrain_drag_end(*tool, *start, doc_pos, self.modifiers.shift())
                };
            }
            (*tool == PainterTool::Gradient).then_some((*start, *end))
        } else {
            None
        };
        if let Some((ga, gb)) = grad_line {
            self.step_gradient_drag_box(ga, gb);
        }
    }

    pub(crate) fn on_stage_move(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        if self.try_tone_dialog_canvas_move(ev) {
            return Task::none();
        }
        if self.gradient_canvas_drag.is_some() {
            self.last_doc_pointer = Some(ev.doc_pos);
            self.update_gradient_widget_drag(ev.doc_pos);
            return Task::none();
        }
        if self.step_guide_drag(ev) || self.step_blend_widget_drag(ev) {
            return Task::none();
        }
        self.on_stage_move_inner(ev)
    }

    fn step_guide_drag(&mut self, ev: StagePointerEvent) -> bool {
        let Some(ref mut gd) = self.dragging_guide else {
            return false;
        };
        self.last_doc_pointer = Some(ev.doc_pos);
        self.last_pointer = Some(ev.stage_pos);
        gd.over_ruler =
            self.snapshot.show_rulers && (ev.stage_pos.x < RULER_THICKNESS_PX || ev.stage_pos.y < RULER_THICKNESS_PX);
        let horiz = gd.horizontal ^ self.modifiers.alt();
        gd.current_pos_px = if horiz { ev.doc_pos[1] } else { ev.doc_pos[0] };
        true
    }

    fn finish_guide_drag(&mut self) {
        let Some(gd) = self.dragging_guide.take() else {
            return;
        };
        if gd.over_ruler {
            if let Some(id) = gd.existing_id {
                self.exec(
                    "canvas.ruler.remove_guide",
                    CommandInvocation::new("painter.guides.remove", serde_json::json!({ "id": id })),
                );
            }
            return;
        }
        if let Some([dx, dy]) = self.last_doc_pointer {
            let horizontal = gd.horizontal ^ self.modifiers.alt();
            let pos_px = if horizontal { dy } else { dx };
            let (tag, cmd, params) = if let Some(id) = gd.existing_id {
                (
                    "canvas.ruler.move_guide",
                    "painter.guides.move",
                    serde_json::json!({ "id": id, "horizontal": horizontal, "pos_px": pos_px }),
                )
            } else {
                (
                    "canvas.ruler.add_guide",
                    "painter.guides.add",
                    serde_json::json!({ "horizontal": horizontal, "pos_px": pos_px }),
                )
            };
            self.exec(tag, CommandInvocation::new(cmd, params));
        }
    }

    fn on_stage_move_inner(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        self.last_stage_size = Some(ev.stage_size);
        let prev_doc = self.last_doc_pointer.replace(ev.doc_pos);
        if let Some(prev) = self.last_pointer.replace(ev.stage_pos) {
            if let Some(zd) = self.zooming_drag {
                let dy = scrubby_zoom_deadzone_delta(ev.stage_pos.y - zd.start_y);
                if dy == 0.0 {
                    return Task::none();
                }
                let factor = 2.0f32.powf((-dy / 140.0).clamp(-4.0, 4.0));
                let next_zoom = (zd.start_zoom * factor).clamp(0.05, 32.0);
                self.exec_view_only(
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
                self.step_brush_resize(br, ev.stage_pos, ev.stage_size);
                return Task::none();
            }
            if self.panning {
                let dx = ev.stage_pos.x - prev.x;
                let dy = ev.stage_pos.y - prev.y;
                if dx.abs() > 0.1 || dy.abs() > 0.1 {
                    self.exec_view_only(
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
        if self.try_step_symmetry_or_transform_drag(ev.doc_pos) {
            return Task::none();
        }
        if self.vector_erasing {
            self.exec(
                "canvas.vector_eraser.apply",
                CommandInvocation::new(
                    "painter.vectorEraser.apply",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if self.painting {
            self.last_stroke_doc_pos = Some(ev.doc_pos);
            self.exec_stroke_move(
                "canvas.stroke.move",
                CommandInvocation::new(
                    "painter.stroke.move",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if !self.vector_brush_draft.is_empty() {
            let push = self
                .vector_brush_draft
                .last()
                .is_none_or(|&[lx, ly, _]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 2.25);
            if push {
                self.vector_brush_draft.push([ev.doc_pos[0], ev.doc_pos[1], 1.0]);
                self.vector_brush_last_move = Some(Instant::now());
            }
        } else if let Some((anchor, _)) = self.width_drag {
            self.width_drag = Some((anchor, ev.doc_pos));
        } else if self.retouching {
            self.exec_stroke_move(
                "canvas.retouch.move",
                CommandInvocation::new(
                    "painter.retouch.move",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if self.dragging_pen_handle {
            self.on_pen_handle_drag(ev);
        } else if self.step_path_gesture(ev) || self.step_move_ctrl_pending(ev) {
        } else if let Some(start) = self.move_start_doc_pos {
            self.handle_move_drag(start, ev.doc_pos);
        } else if let Some(selection_drag) = self.selection_outline_start_doc_pos {
            self.handle_selection_outline_drag(selection_drag, ev.doc_pos);
        } else if self.crop_drag.is_some() || self.drag_box.is_some() {
            self.step_drag_box_move(ev.doc_pos, prev_doc);
        } else if self.magnetic_lasso.is_active() {
            self.magnetic_move(ev.doc_pos);
        } else if !self.lasso_draft.points.is_empty()
            && (self.snapshot.lasso_mode == LassoMode::Freehand
                || self.snapshot.active_tool == PainterTool::OutlineFill)
        {
            let push = self
                .lasso_draft
                .points
                .last()
                .is_none_or(|&[lx, ly]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 9.0);
            if push {
                self.lasso_draft.points.push(ev.doc_pos);
            }
        } else if !self.quick_select_draft.points.is_empty()
            && self.snapshot.wand_mode != photon_painter_engine::WandToolMode::MagicWand
        {
            let push = self
                .quick_select_draft
                .points
                .last()
                .is_none_or(|&[lx, ly]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 9.0);
            if push {
                self.quick_select_draft.points.push(ev.doc_pos);
            }
        } else if self.eyedropping {
            self.step_eyedrop_drag(ev.doc_pos);
        }
        self.step_stage_hover(ev.doc_pos);
        Task::none()
    }

    fn step_stage_hover(&mut self, doc_pos: [f64; 2]) {
        if self.object_tool_active() && self.drag_box.is_none() && self.quick_select_draft.points.is_empty() {
            self.queue_object_hover(doc_pos);
        }
        if matches!(
            self.snapshot.active_tool,
            PainterTool::DirectSelect | PainterTool::AddAnchor | PainterTool::ConvertPoint
        ) && !self.editing_path_node
            && !self.bending_path_segment
            && !self.moving_path_nodes
            && self.drag_box.is_none()
            && self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_vector_layer)
        {
            self.update_path_hover(doc_pos);
        }
    }

    fn step_eyedrop_drag(&mut self, doc_pos: [f64; 2]) {
        if let Some(picker) = self.snapshot.color_picker.as_ref() {
            let dialog_id = picker.dialog_id;
            self.exec(
                "canvas.picker_sample.drag",
                CommandInvocation::new(
                    "painter.colorPicker.sample",
                    serde_json::json!({
                        "dialog_id": dialog_id,
                        "x": doc_pos[0],
                        "y": doc_pos[1],
                        "source": "all",
                    }),
                ),
            );
        } else {
            let target = if self.modifiers.alt() { "bg" } else { "fg" };
            self.exec(
                "canvas.eyedrop.drag",
                CommandInvocation::new(
                    "painter.tool.eyedrop",
                    serde_json::json!({ "x": doc_pos[0], "y": doc_pos[1], "target": target }),
                ),
            );
        }
    }

    /// Photoshop Black Arrow (`PathSelect`): selects and drags whole subpaths without distorting nodes.
    fn finish_vector_brush_draft(&mut self, btn: mouse::Button) {
        if btn == mouse::Button::Left && !self.vector_brush_draft.is_empty() {
            let pts = std::mem::take(&mut self.vector_brush_draft);
            let held_steady = self
                .vector_brush_last_move
                .take()
                .is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(380));
            let quick_shape_enabled = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.vector_brush_quick_shape))
                .unwrap_or(false);
            self.exec(
                "canvas.vector_brush.commit",
                CommandInvocation::new(
                    "painter.vectorBrush.commit",
                    serde_json::json!({ "points": pts, "quick_shape": held_steady && quick_shape_enabled }),
                ),
            );
        }
        if btn == mouse::Button::Left
            && let Some((anchor, cur)) = self.width_drag.take()
        {
            let dist = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]);
            let base = self
                .snapshot
                .active_doc
                .as_ref()
                .and_then(|d| d.active_vector.as_ref().and_then(|v| v.stroke_width))
                .map(f64::from)
                .or_else(|| {
                    self.session
                        .lock()
                        .ok()
                        .and_then(|g| g.slot::<PainterState>().ok().map(|ws| f64::from(ws.brush_size)))
                })
                .unwrap_or(16.0)
                .max(2.0);
            let scale = ((dist * 2.0) / base).clamp(0.1, 4.0);
            self.exec(
                "canvas.width.set",
                CommandInvocation::new(
                    "painter.path.setWidth",
                    serde_json::json!({ "x": anchor[0], "y": anchor[1], "width_scale": scale }),
                ),
            );
        }
    }

    /// Detects an unmodified double-click on the canvas for `Move` / `PathSelect` / `DirectSelect` drill-down.
    pub(super) fn take_canvas_double_click(&mut self, tool: PainterTool, ev: &StagePointerEvent) -> bool {
        if self.modifiers.shift() || self.modifiers.alt() || self.modifiers.command() || self.modifiers.control() {
            self.last_select_click = None;
            return false;
        }
        let zoom = self
            .snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size))
            .max(0.05);
        let max_dist = (8.0 / f64::from(zoom)).clamp(4.0, 48.0);
        let now = Instant::now();
        let is_double = self.last_select_click.is_some_and(|(at, pos, prev_tool)| {
            prev_tool == tool
                && now.duration_since(at).as_millis() <= 350
                && (ev.doc_pos[0] - pos[0]).hypot(ev.doc_pos[1] - pos[1]) <= max_dist
        });
        if is_double {
            self.last_select_click = None;
            true
        } else {
            self.last_select_click = Some((now, ev.doc_pos, tool));
            false
        }
    }

    /// Drills down from `Move` to `PathSelect` when double-clicking a vector shape/path.
    pub(super) fn try_drill_move_to_path_select(&mut self, ev: StagePointerEvent) -> bool {
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return false;
        };
        let zoom = doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let hit = self.session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new(
                "painter.path.hitTest",
                serde_json::json!({
                    "x": ev.doc_pos[0],
                    "y": ev.doc_pos[1],
                    "tolerance": tol,
                    "include_interior": true,
                }),
            ))
            .ok()
        });
        let kind = hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)).unwrap_or("none");
        let hit_lid = hit.as_ref().and_then(|h| h.data.get("layer_id").and_then(serde_json::Value::as_u64));
        let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
        if matches!(kind, "node" | "segment" | "handle" | "interior")
            && let Some(sub_idx) = si
        {
            self.exec(
                "canvas.drill.move_to_path_select",
                CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "path_select" })),
            );
            self.exec(
                "canvas.drill.select_subpath",
                CommandInvocation::new(
                    "painter.path.selectNode",
                    serde_json::json!({
                        "layer_id": hit_lid,
                        "subpath_idx": sub_idx,
                        "whole_subpath": true,
                        "additive": false,
                    }),
                ),
            );
            return true;
        }
        false
    }

    fn begin_whole_path_select_gesture(&mut self, ev: StagePointerEvent) {
        let is_double = self.take_canvas_double_click(PainterTool::PathSelect, &ev);
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let has_doc = self.snapshot.active_doc.is_some();
        let hit = if has_doc {
            self.session.lock().ok().and_then(|mut g| {
                g.execute(CommandInvocation::new(
                    "painter.path.hitTest",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": tol,
                        "include_interior": true,
                    }),
                ))
                .ok()
            })
        } else {
            None
        };
        let kind = hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)).unwrap_or("none");
        let hit_lid = hit.as_ref().and_then(|h| h.data.get("layer_id").and_then(serde_json::Value::as_u64));
        let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
        let ki = hit.as_ref().and_then(|h| h.data.get("knot_idx").and_then(serde_json::Value::as_u64));
        if is_double {
            if matches!(kind, "node" | "segment" | "handle" | "interior")
                && let Some(sub_idx) = si
            {
                self.exec(
                    "canvas.drill.path_to_direct_select",
                    CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "direct_select" })),
                );
                let sel_params = if kind == "node"
                    && let Some(knot_idx) = ki
                {
                    serde_json::json!({
                        "layer_id": hit_lid,
                        "subpath_idx": sub_idx,
                        "knot_idx": knot_idx,
                        "additive": false,
                    })
                } else {
                    serde_json::json!({
                        "layer_id": hit_lid,
                        "subpath_idx": sub_idx,
                        "whole_subpath": true,
                        "additive": false,
                    })
                };
                self.exec(
                    "canvas.drill.direct_select_node",
                    CommandInvocation::new("painter.path.selectNode", sel_params),
                );
                return;
            }
            self.exec(
                "canvas.drill.path_to_move",
                CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" })),
            );
            return;
        }
        if matches!(kind, "node" | "segment" | "handle" | "interior")
            && let Some(sub_idx) = si
        {
            self.exec(
                "canvas.path.select_subpath",
                CommandInvocation::new(
                    "painter.path.selectNode",
                    serde_json::json!({
                        "layer_id": hit_lid,
                        "subpath_idx": sub_idx,
                        "whole_subpath": true,
                        "additive": self.modifiers.shift(),
                    }),
                ),
            );
            if !self.modifiers.shift() {
                self.exec(
                    "canvas.path.subpath_move_begin",
                    CommandInvocation::new(
                        "painter.path.moveNodesBegin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
                let started = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_multi_node_edit.is_some()))
                    .unwrap_or(false);
                if started {
                    self.moving_path_nodes = true;
                    self.last_path_step_at = None;
                    self.last_path_step_pos = Some(ev.doc_pos);
                }
            }
        } else if has_doc {
            self.drag_box = Some(DragBox {
                tool: PainterTool::PathSelect,
                start: ev.doc_pos,
                end: ev.doc_pos,
                op: self.selection_gesture_op(),
            });
        } else {
            self.move_start_doc_pos = Some(ev.doc_pos);
        }
    }

    /// Photoshop Add Anchor Point tool (`Pen` flyout): inserts a de Casteljau anchor on the clicked segment.
    fn on_blend_tool_press(&mut self, ev: StagePointerEvent) {
        if self.modifiers.alt() {
            self.exec("blend.options", CommandInvocation::new("painter.dialog.path.blend", serde_json::json!({})));
            return;
        }
        let zoom = f64::from(self.effective_zoom(ev.stage_size)).max(0.1);
        let hit_tol = 10.0 / zoom;
        let widget_hit = self.session.lock().ok().and_then(|g| {
            let docs = g.slot::<photon_painter_engine::PainterDocumentSlot>().ok()?;
            let doc = docs.active_doc()?;
            let geom = photon_painter_engine::painter::blend_widget_geometry(doc, zoom)?;
            let d_sq = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
            let tol2 = hit_tol * hit_tol;
            if let Some(rh) = geom.ramp_handle
                && d_sq(rh, ev.doc_pos) <= tol2
            {
                let v = photon_painter_engine::painter::project_widget_value(&geom, "ramp", ev.doc_pos);
                return Some((geom, "ramp", v));
            }
            if d_sq(geom.color_handle, ev.doc_pos) <= tol2 {
                let v = photon_painter_engine::painter::project_widget_value(&geom, "color_shift", ev.doc_pos);
                return Some((geom, "color_shift", v));
            }
            None
        });
        if let Some((geom, ctrl, val)) = widget_hit {
            self.blend_widget_drag = Some((geom, ctrl, val));
            self.exec(
                "blend.widget.preview",
                CommandInvocation::new(
                    "painter.path.blend.widgetPreview",
                    serde_json::json!({ "control": ctrl, "value": val }),
                ),
            );
            return;
        }
        self.exec(
            "blend.click",
            CommandInvocation::new(
                "painter.path.blend.click",
                serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "tolerance": hit_tol }),
            ),
        );
    }

    fn step_blend_widget_drag(&mut self, ev: StagePointerEvent) -> bool {
        let Some((geom, ctrl, ref mut last_val)) = self.blend_widget_drag else {
            return false;
        };
        let next_val = photon_painter_engine::painter::project_widget_value(&geom, ctrl, ev.doc_pos);
        if (next_val - *last_val).abs() >= 1.0 {
            *last_val = next_val;
            self.exec(
                "blend.widget.preview",
                CommandInvocation::new(
                    "painter.path.blend.widgetPreview",
                    serde_json::json!({ "control": ctrl, "value": next_val }),
                ),
            );
        }
        true
    }

    fn finish_blend_widget_drag(&mut self) -> bool {
        let Some((_, ctrl, val)) = self.blend_widget_drag.take() else {
            return false;
        };
        self.exec(
            "blend.widget.commit",
            CommandInvocation::new(
                "painter.path.blend.widgetCommit",
                serde_json::json!({ "control": ctrl, "value": val }),
            ),
        );
        true
    }

    fn on_add_anchor_press(&mut self, ev: StagePointerEvent) {
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let hit = self.session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new(
                "painter.path.hitTest",
                serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "tolerance": tol }),
            ))
            .ok()
        });
        if hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)) == Some("segment") {
            let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
            self.exec(
                "canvas.pen.add_anchor",
                CommandInvocation::new(
                    "painter.path.insertAnchorOnSegment",
                    serde_json::json!({ "subpath_idx": si, "x": ev.doc_pos[0], "y": ev.doc_pos[1], "tolerance": tol }),
                ),
            );
        }
    }

    /// Photoshop Delete Anchor Point tool (`Pen` flyout): deletes the clicked anchor directly.
    fn on_delete_anchor_press(&mut self, ev: StagePointerEvent) {
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let hit = self.session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new(
                "painter.path.hitTest",
                serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "tolerance": tol }),
            ))
            .ok()
        });
        if hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)) == Some("node") {
            let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
            let ki = hit.as_ref().and_then(|h| h.data.get("knot_idx").and_then(serde_json::Value::as_u64));
            self.exec(
                "canvas.pen.delete_anchor",
                CommandInvocation::new(
                    "painter.path.deleteNode",
                    serde_json::json!({ "subpath_idx": si, "knot_idx": ki }),
                ),
            );
        }
    }

    /// Photoshop Convert Point tool (`Pen` flyout): drag handle to break tangent; drag anchor for symmetric handles; click anchor for sharp corner.
    fn on_convert_point_press(&mut self, ev: StagePointerEvent) {
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let handle_tol = path_handle_grab_radius(zoom);
        let hit = self.session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new(
                "painter.path.hitTest",
                serde_json::json!({
                    "x": ev.doc_pos[0],
                    "y": ev.doc_pos[1],
                    "tolerance": tol,
                    "handle_tolerance": handle_tol,
                }),
            ))
            .ok()
        });
        let kind = hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)).unwrap_or("none");
        let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
        let ki = hit.as_ref().and_then(|h| h.data.get("knot_idx").and_then(serde_json::Value::as_u64));
        let handle_name =
            hit.as_ref().and_then(|h| h.data.get("handle").and_then(serde_json::Value::as_str)).unwrap_or("anchor");
        if matches!(kind, "handle" | "node") {
            self.exec(
                "canvas.convert.begin",
                CommandInvocation::new(
                    "painter.path.moveNodeBegin",
                    serde_json::json!({
                        "subpath_idx": si,
                        "knot_idx": ki,
                        "handle": if kind == "handle" { handle_name } else { "anchor" },
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": if kind == "handle" { handle_tol } else { tol },
                        "break_smooth": true,
                    }),
                ),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_path_edit.is_some()))
                .unwrap_or(false);
            if started {
                self.editing_path_node = true;
                self.path_edit_force_break = true;
                self.last_path_step_at = None;
                self.last_path_step_pos = Some(ev.doc_pos);
            }
        }
    }

    fn begin_path_select_gesture(&mut self, ev: StagePointerEvent) {
        let zoom = self.effective_zoom(ev.stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let is_double = self.take_canvas_double_click(PainterTool::DirectSelect, &ev);
        let handle_tol = path_handle_grab_radius(zoom);
        let scheme = self.snapshot.canvas_control_scheme;
        let has_doc = self.snapshot.active_doc.is_some();
        let hit = if has_doc {
            self.session.lock().ok().and_then(|mut g| {
                g.execute(CommandInvocation::new(
                    "painter.path.hitTest",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": tol,
                        "handle_tolerance": handle_tol,
                    }),
                ))
                .ok()
            })
        } else {
            None
        };
        let kind = hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)).unwrap_or("none");
        let hit_lid = hit.as_ref().and_then(|h| h.data.get("layer_id").and_then(serde_json::Value::as_u64));
        let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
        let ki = hit.as_ref().and_then(|h| h.data.get("knot_idx").and_then(serde_json::Value::as_u64));
        let handle_name =
            hit.as_ref().and_then(|h| h.data.get("handle").and_then(serde_json::Value::as_str)).unwrap_or("anchor");
        let seg = hit.as_ref().and_then(|h| h.data.get("segment_idx").and_then(serde_json::Value::as_u64));
        let t = hit.as_ref().and_then(|h| h.data.get("t").and_then(serde_json::Value::as_f64));

        // If DirectSelect hit another vector layer (under All Layers), switch active layer to it first.
        if matches!(kind, "node" | "segment" | "handle")
            && let Some(lid) = hit_lid
            && self.snapshot.active_doc.as_ref().and_then(|d| d.active_vector.map(|v| v.layer_id)) != Some(lid)
        {
            self.exec(
                "canvas.path.switch_vector_layer",
                CommandInvocation::new(
                    "painter.path.selectNode",
                    serde_json::json!({ "layer_id": lid, "subpath_idx": si, "knot_idx": ki.unwrap_or(0) }),
                ),
            );
        }

        // Interactive Add Node mode: click anywhere on a segment to insert an anchor right at the click point.
        if self.snapshot.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::AddNode {
            if kind == "segment" {
                self.exec(
                    "canvas.path.add_node_click",
                    CommandInvocation::new(
                        "painter.path.insertAnchorOnSegment",
                        serde_json::json!({
                            "subpath_idx": si,
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                            "tolerance": tol,
                        }),
                    ),
                );
            }
            return;
        }
        // Interactive Delete Node mode: click any anchor to delete it immediately without pre-selecting.
        if self.snapshot.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::DeleteNode {
            if kind == "node" {
                self.exec(
                    "canvas.path.delete_node_click",
                    CommandInvocation::new(
                        "painter.path.deleteNode",
                        serde_json::json!({ "subpath_idx": si, "knot_idx": ki }),
                    ),
                );
            }
            return;
        }

        if kind == "handle" {
            let break_smooth = self.modifiers.alt() && scheme.path_alt_converts_handle();
            self.exec(
                "canvas.path.handle_begin",
                CommandInvocation::new(
                    "painter.path.moveNodeBegin",
                    serde_json::json!({
                        "subpath_idx": si,
                        "knot_idx": ki,
                        "handle": handle_name,
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": handle_tol,
                        "break_smooth": break_smooth,
                    }),
                ),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_path_edit.is_some()))
                .unwrap_or(false);
            if started {
                self.editing_path_node = true;
                self.last_path_step_at = None;
                self.last_path_step_pos = Some(ev.doc_pos);
            }
            return;
        }

        if kind == "node" && scheme.path_shift_toggles_selection() && self.modifiers.shift() {
            self.exec(
                "canvas.path.toggle_node",
                CommandInvocation::new(
                    "painter.path.selectNode",
                    serde_json::json!({ "subpath_idx": si, "knot_idx": ki, "additive": true }),
                ),
            );
            return;
        }
        if kind == "node" {
            let in_multi = self
                .session
                .lock()
                .ok()
                .and_then(|g| {
                    g.slot::<PainterState>().ok().map(|ws| {
                        let Some(si) = si else { return false };
                        let Some(ki) = ki else { return false };
                        ws.selected_path_nodes.len() > 1
                            && ws
                                .selected_path_nodes
                                .iter()
                                .any(|n| n.subpath_idx == si as usize && n.knot_idx == ki as usize)
                    })
                })
                .unwrap_or(false);
            if in_multi {
                self.exec(
                    "canvas.path.multi_begin",
                    CommandInvocation::new(
                        "painter.path.moveNodesBegin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
                let started = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_multi_node_edit.is_some()))
                    .unwrap_or(false);
                if started {
                    self.moving_path_nodes = true;
                    self.last_path_step_at = None;
                    self.last_path_step_pos = Some(ev.doc_pos);
                    return;
                }
            }
            let convert = self.modifiers.alt() && scheme.path_alt_converts_handle();
            self.exec(
                "canvas.path.node_begin",
                CommandInvocation::new(
                    "painter.path.moveNodeBegin",
                    serde_json::json!({
                        "subpath_idx": si,
                        "knot_idx": ki,
                        "handle": "anchor",
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tolerance": tol,
                        "break_smooth": convert,
                    }),
                ),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_path_edit.is_some()))
                .unwrap_or(false);
            if started {
                self.editing_path_node = true;
                self.last_path_step_at = None;
                self.last_path_step_pos = Some(ev.doc_pos);
            } else {
                self.move_start_doc_pos = Some(ev.doc_pos);
            }
        } else if kind == "segment" {
            if self.modifiers.shift() {
                self.exec(
                    "canvas.path.insert_anchor",
                    CommandInvocation::new(
                        "painter.path.insertAnchorOnSegment",
                        serde_json::json!({
                            "subpath_idx": si,
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                            "tolerance": tol,
                        }),
                    ),
                );
            } else {
                self.exec(
                    "canvas.path.bend_begin",
                    CommandInvocation::new(
                        "painter.path.bendSegmentBegin",
                        serde_json::json!({
                            "subpath_idx": si,
                            "segment_idx": seg,
                            "t": t,
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                        }),
                    ),
                );
                let started = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_path_bend.is_some()))
                    .unwrap_or(false);
                if started {
                    self.bending_path_segment = true;
                    self.last_path_step_at = None;
                    self.last_path_step_pos = Some(ev.doc_pos);
                }
            }
        } else if is_double {
            self.exec(
                "canvas.drill.direct_to_path_select",
                CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "path_select" })),
            );
        } else {
            self.drag_box = Some(DragBox {
                tool: PainterTool::DirectSelect,
                start: ev.doc_pos,
                end: ev.doc_pos,
                op: self.selection_gesture_op(),
            });
        }
    }

    fn step_path_gesture(&mut self, ev: StagePointerEvent) -> bool {
        if self.editing_path_node {
            self.last_path_step_pos = Some(ev.doc_pos);
            let now = std::time::Instant::now();
            if self.last_path_step_at.is_none_or(|prev| now.duration_since(prev).as_millis() >= 16) {
                self.last_path_step_at = Some(now);
                self.exec_path_node_step(
                    "canvas.path.node_step",
                    CommandInvocation::new(
                        "painter.path.moveNodeStep",
                        serde_json::json!({
                            "x": ev.doc_pos[0],
                            "y": ev.doc_pos[1],
                            "break_smooth": self.path_edit_force_break || self.modifiers.alt(),
                            "preview": true,
                        }),
                    ),
                );
            }
            return true;
        }
        if self.bending_path_segment || self.moving_path_nodes {
            self.last_path_step_pos = Some(ev.doc_pos);
            let now = std::time::Instant::now();
            if self.last_path_step_at.is_none_or(|prev| now.duration_since(prev).as_millis() >= 16) {
                self.last_path_step_at = Some(now);
                let (id, command) = if self.bending_path_segment {
                    ("canvas.path.bend_step", "painter.path.bendSegmentStep")
                } else {
                    ("canvas.path.multi_step", "painter.path.moveNodesStep")
                };
                self.exec_path_hot_step(
                    id,
                    CommandInvocation::new(
                        command,
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1], "preview": true }),
                    ),
                );
            }
            return true;
        }
        false
    }

    fn finish_path_gestures(&mut self) {
        if self.editing_path_node {
            self.editing_path_node = false;
            let break_smooth = std::mem::take(&mut self.path_edit_force_break) || self.modifiers.alt();
            self.last_path_step_at = None;
            let params = match self.last_path_step_pos.take() {
                Some([x, y]) => serde_json::json!({ "x": x, "y": y, "break_smooth": break_smooth }),
                None => serde_json::json!({}),
            };
            self.exec("canvas.path.node_end", CommandInvocation::new("painter.path.moveNodeEnd", params));
        }
        if self.bending_path_segment {
            self.bending_path_segment = false;
            self.last_path_step_at = None;
            let params = match self.last_path_step_pos.take() {
                Some([x, y]) => serde_json::json!({ "x": x, "y": y }),
                None => serde_json::json!({}),
            };
            self.exec("canvas.path.bend_end", CommandInvocation::new("painter.path.bendSegmentEnd", params));
        }
        if self.moving_path_nodes {
            self.moving_path_nodes = false;
            self.last_path_step_at = None;
            let params = match self.last_path_step_pos.take() {
                Some([x, y]) => serde_json::json!({ "x": x, "y": y }),
                None => serde_json::json!({}),
            };
            self.exec("canvas.path.multi_end", CommandInvocation::new("painter.path.moveNodesEnd", params));
        }
    }

    fn update_path_hover(&mut self, doc_pos: [f64; 2]) {
        let stage_size = self.last_stage_size.unwrap_or(iced::Size::new(1.0, 1.0));
        let zoom = self.effective_zoom(stage_size).max(0.1);
        let tol = pen_anchor_grab_radius(zoom);
        let handle_tol = path_handle_grab_radius(zoom);
        let hit = self.session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new(
                "painter.path.hitTest",
                serde_json::json!({
                    "x": doc_pos[0],
                    "y": doc_pos[1],
                    "tolerance": tol,
                    "handle_tolerance": handle_tol,
                }),
            ))
            .ok()
        });
        let kind = hit.as_ref().and_then(|h| h.data.get("kind").and_then(serde_json::Value::as_str)).unwrap_or("none");
        let params = if kind == "segment" {
            let si = hit.as_ref().and_then(|h| h.data.get("subpath_idx").and_then(serde_json::Value::as_u64));
            let seg = hit.as_ref().and_then(|h| h.data.get("segment_idx").and_then(serde_json::Value::as_u64));
            let layer = hit.as_ref().and_then(|h| h.data.get("layer_id").and_then(serde_json::Value::as_u64));
            serde_json::json!({ "layer_id": layer, "subpath_idx": si, "segment_idx": seg })
        } else {
            serde_json::json!({})
        };
        self.exec_path_hot_step("canvas.path.hover", CommandInvocation::new("painter.path.setHoverSegment", params));
    }

    fn finish_pen_handle_drag(&mut self) {
        if self.dragging_pen_handle {
            self.dragging_pen_handle = false;
            if self.pen_options_dirty {
                self.pen_options_dirty = false;
                self.refresh_snapshot();
            }
        }
    }

    fn begin_lasso(&mut self, doc_pos: [f64; 2]) {
        if self.snapshot.lasso_mode == LassoMode::Magnetic {
            self.magnetic_anchor(doc_pos);
            return;
        }

        if self.lasso_draft.points.is_empty()
            && !self.modifiers.shift()
            && !self.modifiers.alt()
            && self.snapshot.selection_op == photon_painter_engine::SelectOp::Replace
            && self.point_inside_selection(doc_pos)
        {
            self.selection_outline_start_doc_pos = Some(doc_pos);
        } else if self.snapshot.lasso_mode == LassoMode::Polygonal {
            let close_snap = self.lasso_draft.points.first().filter(|&&[fx, fy]| {
                self.lasso_draft.points.len() >= 3 && (doc_pos[0] - fx).hypot(doc_pos[1] - fy) <= 10.0
            });
            if close_snap.is_some() {
                let draft = std::mem::take(&mut self.lasso_draft);
                self.exec("canvas.lasso", self.lasso_invocation(draft.points, draft.op));
            } else {
                if self.lasso_draft.points.is_empty() {
                    self.lasso_draft.op = self.selection_gesture_op();
                }
                self.lasso_draft.points.push(doc_pos);
            }
        } else {
            self.lasso_draft.points.clear();
            self.lasso_draft.points.push(doc_pos);
            self.lasso_draft.op = self.selection_gesture_op();
        }
    }

    pub(crate) fn on_stage_release(&mut self, btn: mouse::Button) -> Task<PainterMsg> {
        if btn == mouse::Button::Left && !self.geometry_points.is_empty() && self.snapshot.geometry.drag() {
            self.commit_geometry();
            return Task::none();
        }
        if btn == mouse::Button::Left && self.try_tone_dialog_canvas_release() {
            return Task::none();
        }
        if btn == mouse::Button::Left && self.gradient_canvas_drag.is_some() {
            self.commit_gradient_widget_drag();
            return Task::none();
        }
        self.on_stage_release_inner(btn)
    }

    fn finish_path_drag_box(&mut self, tool: PainterTool, a: [f64; 2], b: [f64; 2], has_box: bool) {
        if has_box {
            self.exec(
                "canvas.path.marquee_select",
                CommandInvocation::new(
                    "painter.path.selectNodesInRect",
                    serde_json::json!({
                        "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1],
                        "additive": self.modifiers.shift(),
                        "whole_subpath": tool == PainterTool::PathSelect,
                    }),
                ),
            );
        } else if !self.modifiers.shift() {
            self.exec(
                "canvas.path.deselect_empty",
                CommandInvocation::new(
                    "painter.path.deselectNodes",
                    serde_json::json!({ "clear_layers": tool == PainterTool::PathSelect }),
                ),
            );
        }
    }

    fn on_stage_release_inner(&mut self, btn: mouse::Button) -> Task<PainterMsg> {
        self.panning = false;
        self.vector_erasing = false;
        self.zooming_drag = None;
        self.rotating_view = false;
        self.eyedropping = false;
        if let Some(br) = self.resizing_brush.take() {
            self.finish_brush_resize(br);
            return Task::none();
        }
        if btn == mouse::Button::Left && self.dragging_symmetry_center {
            self.dragging_symmetry_center = false;
            if let Some([cx, cy]) = self.snapshot.symmetry_center_doc {
                self.exec(
                    "canvas.symmetry.commit",
                    CommandInvocation::new(
                        "painter.symmetry.set",
                        serde_json::json!({ "center_x": cx, "center_y": cy }),
                    ),
                );
            }
            return Task::none();
        }
        if btn == mouse::Button::Left && self.finish_blend_widget_drag() {
            return Task::none();
        }
        if btn == mouse::Button::Left && self.crop_drag.take().is_some() {
            if let Some(rect) = self.crop_draft {
                self.exec(
                    "crop.drag_end",
                    CommandInvocation::new("painter.crop.set", serde_json::json!({ "rect": rect })),
                );
            }
            return Task::none();
        }
        if btn == mouse::Button::Left && self.transform_drag.take().is_some() {
            let needs_flush = self.transform_interactive_cpu
                || self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred))
                    })
                    .unwrap_or(false);
            self.transform_interactive_cpu = false;
            if needs_flush {
                self.exec(
                    "canvas.transform.flush",
                    CommandInvocation::new("painter.transform.update", serde_json::json!({ "preview": false })),
                );
            }
        }
        if btn == mouse::Button::Left && self.painting {
            self.painting = false;
            self.exec("canvas.stroke.end", CommandInvocation::new("painter.stroke.end", serde_json::json!({})));
        }
        self.finish_vector_brush_draft(btn);
        if btn == mouse::Button::Left && self.retouching {
            self.retouching = false;
            self.exec("canvas.retouch.end", CommandInvocation::new("painter.retouch.end", serde_json::json!({})));
        }
        self.finish_path_gestures();
        if btn == mouse::Button::Left {
            self.finish_pen_handle_drag();
            self.finish_left_move_and_outline_drags();
        }
        if btn == mouse::Button::Left
            && let Some(DragBox { tool, start: a, end: b, op }) = self.drag_box.take()
        {
            if tool == PainterTool::QuickSelect && self.object_tool_active() {
                self.finish_object_rect(a, b, op);
                return Task::none();
            }
            let (a, b) = if tool == PainterTool::MarqueeRect {
                constrain_marquee_box(&self.snapshot, a, b, self.modifiers)
            } else {
                (a, b)
            };
            let bw = (b[0] - a[0]).abs();
            let bh = (b[1] - a[1]).abs();
            if tool == PainterTool::Gradient {
                self.finish_gradient_drag_box(a, b, bw, bh);
            } else if tool == PainterTool::Crop {
                self.finish_crop_drag_box(a, b, bw, bh);
            } else if matches!(tool, PainterTool::PathSelect | PainterTool::DirectSelect) {
                self.finish_path_drag_box(tool, a, b, bw >= 2.0 || bh >= 2.0);
            } else if bw >= 2.0 || bh >= 2.0 || (tool == PainterTool::MarqueeRect && bw >= 1.0 && bh >= 1.0) {
                if tool == PainterTool::Move {
                    self.exec(
                        "canvas.move.marquee",
                        CommandInvocation::new(
                            "painter.layer.selectRect",
                            serde_json::json!({
                                "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1],
                                "add": self.modifiers.shift() || self.modifiers.command(),
                            }),
                        ),
                    );
                } else if tool == PainterTool::Shape {
                    let (sa, sb) = constrain_shape_box(
                        a,
                        b,
                        self.snapshot.shape_kind,
                        self.modifiers.shift(),
                        self.modifiers.alt(),
                    );
                    self.exec(
                        "canvas.shape",
                        CommandInvocation::new(
                            "painter.shape.create",
                            serde_json::json!({ "x0": sa[0], "y0": sa[1], "x1": sb[0], "y1": sb[1] }),
                        ),
                    );
                } else if tool == PainterTool::MarqueeRect && bw >= 1.0 && bh >= 1.0 {
                    let shape = if self.snapshot.marquee_mode == MarqueeMode::Ellipse { "ellipse" } else { "rect" };
                    self.exec(
                        "canvas.marquee",
                        CommandInvocation::new(
                            "painter.select.rect",
                            serde_json::json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "shape": shape, "mode": op.id() }),
                        ),
                    );
                }
            } else if tool == PainterTool::MarqueeRect && op == photon_painter_engine::SelectOp::Replace {
                self.exec(
                    "canvas.marquee.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
        if btn == mouse::Button::Left {
            self.finish_freehand_lasso_or_outline_fill();
        }
        if btn == mouse::Button::Left && !self.quick_select_draft.points.is_empty() {
            let draft = std::mem::take(&mut self.quick_select_draft);
            self.finish_quick_select(draft);
        }
        self.finish_guide_drag();
        Task::none()
    }

    fn finish_freehand_lasso_or_outline_fill(&mut self) {
        if self.lasso_draft.points.is_empty() {
            return;
        }
        if self.snapshot.active_tool == PainterTool::OutlineFill {
            let draft = std::mem::take(&mut self.lasso_draft);
            if draft.points.len() >= 3 {
                self.exec(
                    "canvas.outline_fill",
                    CommandInvocation::new("painter.tool.outlineFill", serde_json::json!({ "points": draft.points })),
                );
            }
        } else if self.snapshot.lasso_mode == LassoMode::Freehand {
            let draft = std::mem::take(&mut self.lasso_draft);
            if draft.points.len() >= 3 {
                self.exec("canvas.lasso", self.lasso_invocation(draft.points, draft.op));
            } else if draft.op == photon_painter_engine::SelectOp::Replace {
                self.exec(
                    "canvas.lasso.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
    }

    fn try_begin_nav_gesture(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> bool {
        let nav_trigger = btn == mouse::Button::Middle || (btn == mouse::Button::Left && self.space_held);
        if !nav_trigger {
            return false;
        }
        let scheme = self.snapshot.canvas_control_scheme;
        let allow_zoom_drag = self.modifiers.command()
            && (btn == mouse::Button::Left || scheme != photon_painter_engine::CanvasControlScheme::Photoshop);
        if allow_zoom_drag {
            let fit_zoom = self.compute_fit_zoom(ev.stage_size);
            let start_zoom = self.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).unwrap_or(fit_zoom);
            self.zooming_drag = Some(ZoomDragState {
                anchor_stage: ev.stage_pos,
                stage_size: ev.stage_size,
                start_y: ev.stage_pos.y,
                start_zoom: start_zoom.max(0.05),
                fit_zoom,
            });
            return true;
        }
        if scheme.allows_space_rotate_drag() && self.modifiers.shift() {
            self.rotating_view = true;
            return true;
        }
        self.panning = true;
        true
    }

    fn finish_brush_resize(&mut self, br: BrushResizeState) {
        if !br.dragging
            && let Some(doc_pos) = br.hybrid_shift_click_doc
            && let Some(prev) = self.last_stroke_doc_pos
        {
            self.last_stroke_doc_pos = Some(doc_pos);
            self.exec(
                "canvas.stroke.shift_line",
                CommandInvocation::new(
                    "painter.stroke.apply",
                    serde_json::json!({
                        "points": [
                            { "x": prev[0], "y": prev[1] },
                            { "x": doc_pos[0], "y": doc_pos[1] }
                        ]
                    }),
                ),
            );
        } else {
            self.refresh_snapshot();
        }
    }

    fn step_brush_resize(&mut self, mut br: BrushResizeState, stage_pos: iced::Point, stage_size: iced::Size) {
        let dx = stage_pos.x - br.start_x;
        let dy = stage_pos.y - br.start_y;
        let zoom = self
            .snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(stage_size))
            .max(0.05);
        // 1:1 screen-radius tracking (Krita style): moving dx screen px shifts diameter by 2*dx/zoom doc px.
        let (eff_dx, eff_dy) = if br.adjust_hardness {
            let ax = dx.abs();
            let ay = dy.abs();
            if ax > 4.0 && ay < ax * 0.35 {
                (dx, 0.0)
            } else if ay > 4.0 && ax < ay * 0.35 {
                (0.0, dy)
            } else {
                (dx, dy)
            }
        } else {
            (dx, 0.0)
        };
        let next_size = (br.start_size + (eff_dx * 2.0) / zoom).clamp(1.0, 1000.0);
        br.dragging = br.dragging || dx.hypot(dy) >= 3.0;
        if !br.dragging && br.hybrid_shift_click_doc.is_some() {
            self.resizing_brush = Some(br);
            return;
        }
        br.current_size = next_size;
        let params = if br.adjust_hardness {
            let next_hardness = (br.start_hardness - eff_dy * 0.5).clamp(0.0, 100.0);
            br.current_hardness = next_hardness;
            serde_json::json!({ "size": next_size, "hardness": next_hardness })
        } else {
            serde_json::json!({ "size": next_size })
        };
        self.resizing_brush = Some(br);
        self.exec_brush_resize("canvas.brush.resize", CommandInvocation::new("painter.brush.set", params));
    }

    fn begin_brush_resize(
        &mut self,
        stage_pos: iced::Point,
        adjust_hardness: bool,
        hybrid_shift_click_doc: Option<[f64; 2]>,
    ) {
        let (start_size, start_hardness) = self
            .session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().map(|ws| (ws.brush_size, ws.brush_hardness)))
            .unwrap_or((16.0, 80.0));
        self.brush_picker_anchor = None;
        self.snapshot.brush_picker_anchor = None;
        self.resizing_brush = Some(BrushResizeState {
            start_x: stage_pos.x,
            start_y: stage_pos.y,
            start_stage_pos: [stage_pos.x, stage_pos.y],
            start_size,
            start_hardness,
            current_size: start_size,
            current_hardness: start_hardness,
            adjust_hardness,
            dragging: false,
            hybrid_shift_click_doc,
        });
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
            self.exec_view_only(
                "canvas.view.rotate",
                CommandInvocation::new(
                    "painter.view.rotate",
                    serde_json::json!({ "delta_deg": delta, "respect_mirror": true }),
                ),
            );
        }
    }

    fn try_press_transform_overlay(&mut self, ev: &StagePointerEvent) -> bool {
        let Some(ov) = self.snapshot.transform_overlay else {
            return false;
        };
        let zoom = self
            .snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size))
            .max(0.05);
        let tol = (12.0 / f64::from(zoom)).clamp(6.0, 48.0);
        let handle = if let Some(warp_pts) = ov.warp_points_doc {
            hit_test_warp_handle(warp_pts, ov.corners_doc, ev.doc_pos, tol)
        } else {
            hit_test_transform_handle(ov.corners_doc, ov.handles_doc, ov.rotate_doc, ov.pivot_doc, ev.doc_pos, tol)
        };
        if let Some(handle) = handle {
            if ov.params.mode == photon_painter_engine::TransformMode::Scale
                && handle == photon_painter_ui_kit::TransformHandle::Rotate
            {
                return true;
            }
            self.transform_drag = Some(TransformDragState::from_overlay(ov, handle, ev.doc_pos));
        }
        true
    }

    pub(crate) fn transform_preview_mode(&self) -> (bool, bool) {
        let Ok(guard) = self.session.lock() else {
            return (true, false);
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return (true, false);
        };
        let Ok(ws) = guard.slot::<PainterState>() else {
            return (true, false);
        };
        let live = ws.transform_live_preview;
        let gpu_ok = docs
            .active_doc()
            .zip(ws.active_transform.as_ref())
            .is_some_and(|(doc, sess)| sess.doc_id == doc.id && crate::gpu_cache::can_gpu_transform_preview(doc, sess));
        (live, gpu_ok)
    }

    pub(crate) fn step_transform_drag(&mut self, drag: TransformDragState, cur_doc_pos: [f64; 2]) {
        if let Some(mut params) = compute_transform_drag_params(
            drag,
            cur_doc_pos,
            self.modifiers.shift(),
            self.modifiers.alt(),
            self.modifiers.command(),
        ) {
            let (live, gpu_ok) = self.transform_preview_mode();
            if let Some(obj) = params.as_object_mut() {
                if !live || gpu_ok {
                    obj.insert("preview".to_string(), serde_json::json!(true));
                } else {
                    obj.insert("preview".to_string(), serde_json::json!(false));
                    obj.insert("interactive".to_string(), serde_json::json!(true));
                    self.transform_interactive_cpu = true;
                }
            }
            self.exec_stroke_move(
                "canvas.transform.update",
                CommandInvocation::new("painter.transform.update", params),
            );
        }
    }

    pub(crate) fn handle_canvas_scroll(
        &mut self,
        delta: mouse::ScrollDelta,
        ev: StagePointerEvent,
    ) -> Task<PainterMsg> {
        let (dx, dy) = match delta {
            mouse::ScrollDelta::Lines { x, y } => (x * 60.0, y * 60.0),
            mouse::ScrollDelta::Pixels { x, y } => (x, y),
        };
        if dx.abs() <= 0.1 && dy.abs() <= 0.1 {
            return Task::none();
        }
        let scheme = self.snapshot.canvas_control_scheme;
        let should_zoom = self.modifiers.alt()
            || (scheme.scroll_zooms_by_default() && !self.modifiers.command() && !self.modifiers.shift());
        if should_zoom {
            if dy.abs() > 0.1 {
                let fit_zoom = self.compute_fit_zoom(ev.stage_size);
                self.exec_view_only(
                    "canvas.zoom",
                    CommandInvocation::new(
                        "painter.view.zoomStep",
                        serde_json::json!({
                            "delta": dy,
                            "fit_zoom": fit_zoom,
                            "anchor_stage": [ev.stage_pos.x, ev.stage_pos.y],
                            "stage_size": [ev.stage_size.width, ev.stage_size.height],
                        }),
                    ),
                );
            }
            return Task::none();
        }
        let (pan_x, pan_y) = match scheme {
            photon_painter_engine::CanvasControlScheme::Photoshop => {
                if self.modifiers.command() {
                    (dy, 0.0)
                } else if self.modifiers.shift() {
                    (dx * 3.0, dy * 3.0)
                } else {
                    (dx, dy)
                }
            }
            photon_painter_engine::CanvasControlScheme::Krita | photon_painter_engine::CanvasControlScheme::Hybrid => {
                if self.modifiers.command() {
                    (0.0, dy)
                } else {
                    (dy, 0.0)
                }
            }
        };
        if pan_x.abs() > 0.1 || pan_y.abs() > 0.1 {
            self.exec_view_only(
                "canvas.scroll_pan",
                CommandInvocation::new("painter.view.pan", serde_json::json!({ "dx": pan_x, "dy": pan_y })),
            );
        }
        Task::none()
    }

    pub(crate) fn effective_zoom(&self, stage_size: iced::Size) -> f32 {
        self.snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(stage_size))
            .max(0.05)
    }

    pub(crate) fn compute_fit_zoom(&self, stage_size: iced::Size) -> f32 {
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

    fn handle_selection_outline_drag(&mut self, start: [f64; 2], doc_pos: [f64; 2]) {
        let dx = doc_pos[0] - start[0];
        let dy = doc_pos[1] - start[1];
        // Quick Mask shows a rubylith overlay instead of marching ants, so keep it on the CPU path.
        let preview = self.snapshot.quick_mask_tiles.is_none();
        if !self.moving_selection_outline {
            if dx.hypot(dy) < 1.0 {
                return;
            }
            self.exec_stroke_move(
                "canvas.select.outline_begin",
                CommandInvocation::new("painter.select.outlineMoveBegin", serde_json::json!({ "preview": preview })),
            );
            let started = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.active_selection_move.is_some()))
                .unwrap_or(false);
            if started {
                self.moving_selection_outline = true;
                self.step_selection_outline_drag(dx, dy, preview);
            } else {
                self.selection_outline_start_doc_pos = None;
            }
        } else {
            self.step_selection_outline_drag(dx, dy, preview);
        }
    }

    fn step_selection_outline_drag(&mut self, dx: f64, dy: f64, preview: bool) {
        let cmd = CommandInvocation::new(
            "painter.select.outlineMoveStep",
            serde_json::json!({ "dx": dx, "dy": dy, "absolute": true }),
        );
        if preview {
            self.exec_selection_outline_step("canvas.select.outline_step", cmd);
        } else {
            self.exec("canvas.select.outline_step", cmd);
        }
    }

    fn finish_left_move_and_outline_drags(&mut self) {
        if let Some(pending) = self.move_ctrl_pending.take() {
            let tol = self.move_pick_tolerance(pending.stage_size);
            self.exec(
                "canvas.move.ctrl_pick",
                CommandInvocation::new(
                    "painter.layer.pickAt",
                    serde_json::json!({
                        "x": pending.start_doc[0],
                        "y": pending.start_doc[1],
                        "tol": tol,
                        "toggle": !pending.alt,
                        "cycle": pending.alt,
                    }),
                ),
            );
        }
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
                self.refresh_snapshot();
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

pub(crate) fn constrain_crop_end(
    start: [f64; 2],
    pos: [f64; 2],
    ratio: Option<&str>,
    doc_size: Option<(u32, u32)>,
    shift: bool,
) -> [f64; 2] {
    let (dw, dh) = doc_size.unwrap_or((1, 1));
    let aspect = ratio
        .and_then(|r| photon_painter_engine::painter::crop::parse_crop_ratio(r, dw, dh).ok().flatten())
        .or_else(|| shift.then_some(1.0));
    let Some(r) = aspect else {
        return pos;
    };
    let dx = pos[0] - start[0];
    let dy = pos[1] - start[1];
    let sx = if dx < 0.0 { -1.0 } else { 1.0 };
    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
    let w = dx.abs().max(dy.abs() * r);
    let h = w / r;
    [start[0] + w * sx, start[1] + h * sy]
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

/// Applies `Shift` (1:1 aspect ratio, or 45° angle for `Line`) and `Alt` (draw from center) to a Shape drag.
pub(crate) fn constrain_shape_box(
    start: [f64; 2],
    end: [f64; 2],
    kind: photon_painter_engine::painter::ShapeKind,
    shift: bool,
    alt: bool,
) -> ([f64; 2], [f64; 2]) {
    let mut b = end;
    if shift {
        let dx = b[0] - start[0];
        let dy = b[1] - start[1];
        if kind == photon_painter_engine::painter::ShapeKind::Line {
            let len = dx.hypot(dy);
            if len >= 1e-6 {
                let step = std::f64::consts::FRAC_PI_4;
                let snapped = (dy.atan2(dx) / step).round() * step;
                b = [start[0] + len * snapped.cos(), start[1] + len * snapped.sin()];
            }
        } else {
            let side = dx.abs().max(dy.abs());
            b = [start[0] + side * dx.signum(), start[1] + side * dy.signum()];
        }
    }
    let a = if alt { [2.0 * start[0] - b[0], 2.0 * start[1] - b[1]] } else { start };
    (a, b)
}

/// Screen-space grab radius (`13 px`, within `12–14 px`) converted to document units for anchor hit-testing.
pub(crate) fn pen_anchor_grab_radius(zoom: f32) -> f64 {
    (13.0 / f64::from(zoom.max(0.05))).clamp(5.0, 56.0)
}

/// Screen-space grab radius (`11 px`, within `10–12 px`) converted to document units for Bézier handle hit-testing.
pub(crate) fn path_handle_grab_radius(zoom: f32) -> f64 {
    (11.0 / f64::from(zoom.max(0.05))).clamp(4.5, 48.0)
}

#[cfg(test)]
mod vector_grab_radius_tests {
    use super::{constrain_shape_box, path_handle_grab_radius, pen_anchor_grab_radius};
    use photon_painter_engine::painter::ShapeKind;

    #[test]
    fn anchor_and_handle_grab_radii_scale_with_zoom_and_clamp() {
        assert!((pen_anchor_grab_radius(1.0) - 13.0).abs() < 1e-6);
        assert!((path_handle_grab_radius(1.0) - 11.0).abs() < 1e-6);
        assert!((pen_anchor_grab_radius(2.0) - 6.5).abs() < 1e-6);
        assert!((path_handle_grab_radius(2.0) - 5.5).abs() < 1e-6);
        assert!(pen_anchor_grab_radius(10.0) >= 5.0);
        assert!(path_handle_grab_radius(10.0) >= 4.5);
        assert!(pen_anchor_grab_radius(0.05) <= 56.0);
        assert!(path_handle_grab_radius(0.05) <= 48.0);
    }

    #[test]
    fn shape_drag_modifiers_constrain_ratio_center_and_line_angle() {
        // Shift locks 1:1 square/circle.
        let (a, b) = constrain_shape_box([10.0, 10.0], [50.0, 30.0], ShapeKind::Rectangle, true, false);
        assert_eq!(a, [10.0, 10.0]);
        assert_eq!(b, [50.0, 50.0]);
        // Alt draws symmetrically from center.
        let (a, b) = constrain_shape_box([50.0, 50.0], [70.0, 60.0], ShapeKind::Ellipse, false, true);
        assert_eq!(a, [30.0, 40.0]);
        assert_eq!(b, [70.0, 60.0]);
        // Shift on Line snaps to 45° multiples.
        let (a, b) = constrain_shape_box([0.0, 0.0], [100.0, 5.0], ShapeKind::Line, true, false);
        assert_eq!(a, [0.0, 0.0]);
        assert!(b[1].abs() < 1e-6);
    }
}
