use std::time::{Duration, Instant};

use photon_painter_engine::painter::PixelSize;
use photon_painter_engine::{CommandInvocation, PainterTool, SelectOp, WandToolMode};
use serde_json::json;

use crate::PainterApp;

use super::selection::DragBox;

impl PainterApp {
    pub(crate) fn object_tool_active(&self) -> bool {
        self.snapshot.active_tool == PainterTool::QuickSelect
            && self.snapshot.wand_mode == WandToolMode::ObjectSelection
    }

    pub(super) fn begin_object_selection(&mut self, pos: [f64; 2]) {
        self.snapshot.object_tint = None;
        self.object_hover = None;
        let op = self.selection_gesture_op();
        if self.snapshot.object_lasso {
            self.quick_select_draft.points.clear();
            self.quick_select_draft.points.push(pos);
            self.quick_select_draft.op = op;
        } else {
            self.drag_box = Some(DragBox { tool: PainterTool::QuickSelect, start: pos, end: pos, op });
        }
    }

    pub(super) fn finish_object_rect(&mut self, a: [f64; 2], b: [f64; 2], op: SelectOp) {
        let op = op.id();
        let params = if (b[0] - a[0]).abs() < 2.0 || (b[1] - a[1]).abs() < 2.0 {
            json!({ "mode": "point", "x": a[0], "y": a[1], "op": op })
        } else {
            json!({ "mode": "rect", "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1], "op": op })
        };
        self.exec("canvas.object", CommandInvocation::new("painter.select.object", params));
    }

    pub(super) fn queue_object_hover(&mut self, point: [f64; 2]) {
        if self.snapshot.object_show_all || !self.snapshot.object_finder {
            return;
        }
        let in_canvas = self.snapshot.active_doc.as_ref().is_some_and(|doc| {
            point[0] >= 0.0 && point[1] >= 0.0 && point[0] < f64::from(doc.width) && point[1] < f64::from(doc.height)
        });
        if !in_canvas {
            self.object_hover = None;
            self.snapshot.object_tint = None;
            return;
        }
        self.object_hover = Some((point, Instant::now()));
    }

    pub(crate) fn tick_object_finder(&mut self) {
        if !self.object_tool_active() || !self.snapshot.object_finder {
            return;
        }
        let Some(doc) = self.snapshot.active_doc.as_ref() else { return };
        let req = self
            .object_hover
            .filter(|(_, at)| at.elapsed() >= Duration::from_millis(120))
            .map(|([x, y], _)| json!({ "x": x, "y": y }));
        if let Ok(mut session) = self.session.lock() {
            if let Some(req) = req {
                self.object_hover = None;
                let _ = session.execute(CommandInvocation::new("painter.select.objectFinder.scan", req));
            }
            if let Some(result) = photon_painter_engine::painter::poll_object_finder(&mut session)
                && result.doc_id == doc.id
            {
                let size = PixelSize { width: doc.width, height: doc.height };
                self.snapshot.object_tint = Some(crate::gpu_cache::object_tint(&result.mask, size, doc.view_mirror_h));
            }
        }
    }

    pub(crate) fn sync_object_finder(&mut self, previous_active: bool, previous_all: bool) {
        let active = self.object_tool_active() && self.snapshot.object_finder;
        if !active {
            self.object_hover = None;
            return;
        }
        if self.snapshot.object_show_all && (!previous_active || !previous_all) {
            self.object_hover = None;
            if let Ok(mut session) = self.session.lock() {
                let _ =
                    session.execute(CommandInvocation::new("painter.select.objectFinder.scan", json!({ "all": true })));
            }
        } else if previous_all
            && !self.snapshot.object_show_all
            && let Some(point) = self.last_doc_pointer
        {
            self.queue_object_hover(point);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::{Point, Size, mouse};
    use photon_painter_engine::{CommandInvocation, Session};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
    use serde_json::json;

    use crate::PainterApp;

    #[test]
    fn object_tool_rect_and_point_gestures_invoke_headless_command() {
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100 })));
        app.exec(
            "test",
            CommandInvocation::new("painter.select.rect", json!({ "x": 40, "y": 40, "width": 20, "height": 20 })),
        );
        app.exec(
            "test",
            CommandInvocation::new("painter.edit.fill", json!({ "contents": "color", "color": "#b91f32" })),
        );
        app.exec("test", CommandInvocation::new("painter.select.deselect", json!({})));
        app.exec(
            "test",
            CommandInvocation::new(
                "painter.tool.select",
                json!({
                    "tool": "quick_select", "sub_mode": "object_selection"
                }),
            ),
        );
        let send = |app: &mut PainterApp, kind, [x, y]: [f64; 2]| {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind,
                doc_pos: [x, y],
                stage_pos: Point::new(x as f32, y as f32),
                stage_size: Size::new(400.0, 400.0),
            });
        };
        let press = StagePointerKind::Pressed(mouse::Button::Left);
        let release = StagePointerKind::Released(mouse::Button::Left);
        send(&mut app, press, [32.0, 32.0]);
        send(&mut app, StagePointerKind::Moved, [71.0, 71.0]);
        send(&mut app, release, [71.0, 71.0]);
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| doc.has_selection));
        app.exec("test", CommandInvocation::new("painter.select.deselect", json!({})));
        send(&mut app, press, [50.0, 50.0]);
        send(&mut app, release, [50.0, 50.0]);
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| doc.has_selection));
    }

    #[test]
    fn selection_brush_paints_a_sparse_tint() {
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 512 })));
        app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "selection_brush" })));
        app.exec("test", CommandInvocation::new("painter.stroke.apply", json!({ "size": 10, "points": [[50, 50]] })));
        assert!(app.snapshot.selection_tint.as_ref().is_some_and(|tint| tint.tiles.len() == 1));
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| doc.has_selection && !doc.dirty));
        app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "marquee_rect" })));
        assert!(app.snapshot.selection_tint.is_none());
        assert!(!app.snapshot.selection_edges_uv.is_empty());
    }
}
