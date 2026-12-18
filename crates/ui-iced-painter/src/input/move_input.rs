//! Move tool pointer gestures and floating selection offsets.

use photon_painter_engine::painter::float_selection::should_float_selected_pixels;
use photon_painter_engine::{CommandInvocation, PainterDocumentSlot, PainterState, PainterTool};
use photon_painter_ui_iced_kit::StagePointerEvent;
use photon_painter_ui_kit::{TransformHandle, hit_test_transform_handle};

use super::{TransformDragState, constrain_move_delta};
use crate::PainterApp;

#[derive(Clone, Copy, Debug)]
pub(crate) struct MoveCtrlPending {
    pub(crate) start_doc: [f64; 2],
    pub(crate) start_stage: iced::Point,
    pub(crate) inside_box: bool,
    pub(crate) alt: bool,
    pub(crate) stage_size: iced::Size,
}

impl PainterApp {
    pub(crate) fn move_pick_tolerance(&self, stage_size: iced::Size) -> f64 {
        let zoom = self
            .snapshot
            .active_doc
            .as_ref()
            .and_then(|d| d.zoom_override)
            .unwrap_or_else(|| self.compute_fit_zoom(stage_size))
            .max(0.05);
        (6.0 / f64::from(zoom)).clamp(3.0, 12.0)
    }

    pub(crate) fn point_in_move_box(&self, doc_pos: [f64; 2], stage_size: iced::Size) -> bool {
        let Some(uv) = self.snapshot.move_selection_box_uv.or(self.snapshot.move_show_transform_box_uv) else {
            return false;
        };
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return false;
        };
        let dw = f64::from(doc.width.max(1));
        let dh = f64::from(doc.height.max(1));
        let x0 = f64::from(uv[0].min(uv[2])) * dw;
        let y0 = f64::from(uv[1].min(uv[3])) * dh;
        let x1 = f64::from(uv[0].max(uv[2])) * dw;
        let y1 = f64::from(uv[1].max(uv[3])) * dh;
        let margin = self.move_pick_tolerance(stage_size);
        doc_pos[0] >= x0 - margin && doc_pos[0] <= x1 + margin && doc_pos[1] >= y0 - margin && doc_pos[1] <= y1 + margin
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
        guard.slot::<PainterState>().is_ok_and(|ws| {
            ws.active_float.as_ref().is_some_and(|float| float.doc_id == doc.id && float.layer_id == layer.id)
        }) || (doc.move_layer_ids().len() == 1 && should_float_selected_pixels(doc, layer))
    }

    pub(super) fn begin_move_gesture(&mut self, ev: StagePointerEvent) {
        self.move_ctrl_pending = None;
        if self.begin_move_transform(ev) {
            return;
        }
        if !self.active_doc_has_selection_float()
            && self.take_canvas_double_click(PainterTool::Move, &ev)
            && self.try_drill_move_to_path_select(ev)
        {
            return;
        }
        if self.active_doc_has_selection_float() {
            self.move_start_doc_pos = Some(ev.doc_pos);
            self.capture_float_origin();
            return;
        }
        if self.modifiers.command() {
            self.move_ctrl_pending = Some(MoveCtrlPending {
                start_doc: ev.doc_pos,
                start_stage: ev.stage_pos,
                inside_box: self.point_in_move_box(ev.doc_pos, ev.stage_size),
                alt: self.modifiers.alt(),
                stage_size: ev.stage_size,
            });
            return;
        }
        let inside_box = self.point_in_move_box(ev.doc_pos, ev.stage_size);
        if !inside_box && self.snapshot.move_auto_select {
            let tol = self.move_pick_tolerance(ev.stage_size);
            let hit = self.exec_with_output(
                "canvas.move.pick",
                CommandInvocation::new(
                    "painter.layer.pickAt",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
                        "tol": tol,
                        "toggle": self.modifiers.shift(),
                    }),
                ),
            );
            if hit.is_none_or(|result| result["layer_id"].is_null()) {
                self.drag_box = Some(super::selection::DragBox {
                    tool: PainterTool::Move,
                    start: ev.doc_pos,
                    end: ev.doc_pos,
                    op: photon_painter_engine::SelectOp::Replace,
                });
                return;
            }
        }
        self.move_start_doc_pos = Some(ev.doc_pos);
        self.capture_float_origin();
    }

    fn begin_move_transform(&mut self, ev: StagePointerEvent) -> bool {
        let Some(overlay) = self.snapshot.move_transform_controls() else {
            return false;
        };
        let Some(doc) = self.snapshot.active_doc.as_ref() else {
            return false;
        };
        let to_doc = |[u, v]: [f32; 2]| [f64::from(u) * f64::from(doc.width), f64::from(v) * f64::from(doc.height)];
        let zoom = doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(0.05);
        let tol = (12.0 / f64::from(zoom)).clamp(6.0, 48.0);
        let handle = hit_test_transform_handle(
            overlay.corners_uv.map(to_doc),
            overlay.handles_uv.map(to_doc),
            to_doc(overlay.rotate_handle_uv),
            to_doc(overlay.pivot_uv),
            ev.doc_pos,
            tol,
        );
        let Some(handle) = handle.filter(|handle| !matches!(handle, TransformHandle::Body | TransformHandle::Pivot))
        else {
            return false;
        };
        self.exec("canvas.move.transform", CommandInvocation::new("painter.transform.begin", serde_json::json!({})));
        if let Some(ov) = self.snapshot.transform_overlay {
            self.transform_drag = Some(TransformDragState::from_overlay(ov, handle, ev.doc_pos));
        }
        true
    }

    pub(super) fn capture_float_origin(&mut self) {
        let float = self.session.lock().ok().and_then(|guard| {
            let active_doc = guard.slot::<PainterDocumentSlot>().ok()?.active_doc()?;
            let float = guard.slot::<PainterState>().ok()?.active_float.as_ref()?;
            (float.doc_id == active_doc.id && active_doc.active_layer_id == Some(float.layer_id))
                .then_some([float.offset_x, float.offset_y])
        });
        self.move_float_origin = float.unwrap_or([0, 0]);
        self.move_float_copy = self.modifiers.alt() && float.is_none();
    }

    pub(super) fn step_move_ctrl_pending(&mut self, ev: StagePointerEvent) -> bool {
        let Some(pending) = self.move_ctrl_pending else {
            return false;
        };
        if ev.stage_pos.distance(pending.start_stage) >= 4.0 {
            self.move_ctrl_pending = None;
            if pending.inside_box && !pending.alt {
                self.move_start_doc_pos = Some(pending.start_doc);
                self.capture_float_origin();
                self.handle_move_drag(pending.start_doc, ev.doc_pos);
            } else {
                self.drag_box = Some(super::selection::DragBox {
                    tool: PainterTool::Move,
                    start: pending.start_doc,
                    end: ev.doc_pos,
                    op: photon_painter_engine::SelectOp::Add,
                });
            }
        }
        true
    }

    pub(super) fn handle_move_drag(&mut self, start: [f64; 2], doc_pos: [f64; 2]) {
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
                let preview = self.can_preview_selection_float();
                self.exec_stroke_move(
                    "canvas.select.float",
                    CommandInvocation::new(
                        "painter.select.float",
                        serde_json::json!({ "dx": dx + f64::from(self.move_float_origin[0]), "dy": dy + f64::from(self.move_float_origin[1]), "copy": copy, "absolute": true, "preview": preview }),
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
                let preview = self.can_preview_active_move();
                self.exec_stroke_move(
                    "canvas.move.step",
                    CommandInvocation::new(
                        "painter.layer.moveStep",
                        serde_json::json!({ "dx": dx, "dy": dy, "absolute": true, "preview": preview }),
                    ),
                );
            } else {
                self.move_start_doc_pos = None;
            }
        } else if self.moving_selection_float {
            let preview = self.can_preview_selection_float();
            self.exec_stroke_move(
                "canvas.select.float",
                CommandInvocation::new(
                    "painter.select.float",
                    serde_json::json!({ "dx": dx + f64::from(self.move_float_origin[0]), "dy": dy + f64::from(self.move_float_origin[1]), "absolute": true, "preview": preview }),
                ),
            );
        } else {
            let preview = self.can_preview_active_move();
            self.exec_stroke_move(
                "canvas.move.step",
                CommandInvocation::new(
                    "painter.layer.moveStep",
                    serde_json::json!({ "dx": dx, "dy": dy, "absolute": true, "preview": preview }),
                ),
            );
        }
    }

    fn can_preview_active_move(&self) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return false;
        };
        let Ok(ws) = guard.slot::<PainterState>() else {
            return false;
        };
        let (Some(doc), Some(mv)) = (docs.active_doc(), ws.active_move.as_ref()) else {
            return false;
        };
        let moving_ids: Vec<u64> = mv.layers.iter().map(|l| l.id).collect();
        mv.doc_id == doc.id && crate::gpu_cache::can_gpu_move_preview_ids(doc, &moving_ids)
    }

    fn can_preview_selection_float(&self) -> bool {
        let Ok(guard) = self.session.lock() else {
            return false;
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return false;
        };
        let Ok(ws) = guard.slot::<PainterState>() else {
            return false;
        };
        let Some(doc) = docs.active_doc() else {
            return false;
        };
        if ws.quick_mask {
            return false;
        }
        match ws.active_float.as_ref() {
            Some(fl) => fl.doc_id == doc.id && fl.deferred && crate::gpu_cache::can_gpu_float_preview(doc, fl),
            None => crate::gpu_cache::can_gpu_float_preview_doc(doc),
        }
    }
}
