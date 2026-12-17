//! Move tool pointer gestures and floating selection offsets.

use photon_painter_engine::painter::float_selection::should_float_selected_pixels;
use photon_painter_engine::{CommandInvocation, PainterDocumentSlot, PainterState, PainterTool};
use photon_painter_ui_iced_kit::StagePointerEvent;
use photon_painter_ui_kit::{TransformHandle, hit_test_transform_handle};

use super::{TransformDragState, constrain_move_delta};
use crate::PainterApp;

impl PainterApp {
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
        if self.begin_move_transform(ev) {
            return;
        }
        if !self.active_doc_has_selection_float()
            && self.take_canvas_double_click(PainterTool::Move, &ev)
            && self.try_drill_move_to_path_select(ev)
        {
            return;
        }
        if !self.active_doc_has_selection_float() && (self.snapshot.move_auto_select != self.modifiers.command()) {
            let hit = self.exec_with_output(
                "canvas.move.pick",
                CommandInvocation::new(
                    "painter.layer.pickAt",
                    serde_json::json!({
                        "x": ev.doc_pos[0],
                        "y": ev.doc_pos[1],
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
