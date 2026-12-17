use std::time::{Duration, Instant};

use iced::{Point, keyboard, mouse};
use photon_painter_engine::CommandInvocation;
use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
use serde_json::{Value, json};

use crate::PainterApp;

#[derive(Clone, Debug)]
pub(crate) struct RefineControls {
    pub dialog_id: u64,
    pub tool: String,
    pub view: String,
    pub show_edge: bool,
    pub show_original: bool,
    pub brush_size: f32,
}

#[derive(Default)]
pub(crate) struct RefineGesture {
    points: Vec<[f64; 2]>,
    pan_at: Option<Point>,
    last_preview: Option<Instant>,
    subtract: bool,
}

impl PainterApp {
    pub(super) fn handle_refine_pointer(&mut self, event: StagePointerEvent) {
        let Some(ui) = self.snapshot.refine_controls.clone() else {
            return;
        };
        self.last_doc_pointer = Some(event.doc_pos);
        match event.kind {
            StagePointerKind::Pressed(mouse::Button::Middle) => self.refine_gesture.pan_at = Some(event.stage_pos),
            StagePointerKind::Pressed(mouse::Button::Left) => self.refine_press(&ui, event),
            StagePointerKind::Pressed(mouse::Button::Right) => self.refine_gesture = RefineGesture::default(),
            StagePointerKind::Moved => self.refine_move(&ui, event),
            StagePointerKind::Released(mouse::Button::Left) => {
                self.refine_gesture.pan_at = None;
                if !self.refine_gesture.points.is_empty() {
                    self.refine_gesture.points.push(event.doc_pos);
                    self.submit_refine_edit(&ui, false);
                    self.refine_gesture.points.clear();
                }
            }
            StagePointerKind::Released(mouse::Button::Middle) => self.refine_gesture.pan_at = None,
            StagePointerKind::Scrolled(delta) => {
                let _ = self.handle_canvas_scroll(delta, event);
            }
            _ => {}
        }
    }

    fn refine_press(&mut self, ui: &RefineControls, ev: StagePointerEvent) {
        match ui.tool.as_str() {
            "pan" => self.refine_gesture.pan_at = Some(ev.stage_pos),
            "zoom" => self.refine_zoom(ev, if self.modifiers.alt() { -120.0 } else { 120.0 }),
            _ => {
                self.refine_gesture.points = vec![ev.doc_pos];
                self.refine_gesture.subtract = self.modifiers.alt();
                self.refine_gesture.last_preview = None;
            }
        }
    }

    fn refine_move(&mut self, ui: &RefineControls, ev: StagePointerEvent) {
        if let Some(prev) = self.refine_gesture.pan_at.replace(ev.stage_pos) {
            let delta = ev.stage_pos - prev;
            self.exec_view_only(
                "refine.pan",
                CommandInvocation::new("painter.view.pan", json!({ "dx": delta.x, "dy": delta.y })),
            );
            return;
        }
        self.refine_gesture.pan_at = None;
        let points = &mut self.refine_gesture.points;
        if points.len() >= 8192
            || !points.last().is_some_and(|&[x, y]| (ev.doc_pos[0] - x).hypot(ev.doc_pos[1] - y) > 0.8)
        {
            return;
        }
        points.push(ev.doc_pos);
        if self.refine_gesture.last_preview.is_none_or(|t| t.elapsed() > Duration::from_millis(60)) {
            self.refine_gesture.last_preview = Some(Instant::now());
            self.submit_refine_edit(ui, true);
        }
    }

    fn refine_zoom(&mut self, ev: StagePointerEvent, delta: f32) {
        self.exec_view_only(
            "refine.zoom",
            CommandInvocation::new(
                "painter.view.zoomStep",
                json!({
                    "delta": delta, "fit_zoom": self.compute_fit_zoom(ev.stage_size),
                    "anchor_stage": [ev.stage_pos.x, ev.stage_pos.y],
                    "stage_size": [ev.stage_size.width, ev.stage_size.height],
                }),
            ),
        );
    }

    fn submit_refine_edit(&mut self, ui: &RefineControls, transient: bool) {
        let cmd = CommandInvocation::new(
            "painter.select.refineEdge.edit",
            json!({
                "tool": ui.tool,
                "points": self.refine_gesture.points,
                "size": ui.brush_size,
                "subtract": self.refine_gesture.subtract,
                "transient": transient,
            }),
        );
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(cmd);
        }
    }

    pub(crate) fn handle_refine_shortcut(&mut self, key: &keyboard::Key, mods: keyboard::Modifiers) -> bool {
        let Some(ui) = self.snapshot.refine_controls.as_ref() else {
            return false;
        };
        if mods.command() || mods.alt() {
            return false;
        }
        let (field, value) = match key.as_ref() {
            keyboard::Key::Character("f" | "F") => ("view", json!(next_view(&ui.view))),
            keyboard::Key::Character("j" | "J") => ("show_edge", json!(!ui.show_edge)),
            keyboard::Key::Character("p" | "P") => ("show_original", json!(!ui.show_original)),
            keyboard::Key::Character("[") => ("brush_size", json!((ui.brush_size * 0.9).max(1.0))),
            keyboard::Key::Character("]") => ("brush_size", json!((ui.brush_size * 1.1).min(500.0))),
            _ => return false,
        };
        self.set_refine_field(ui.dialog_id, field, value);
        true
    }

    fn set_refine_field(&mut self, dialog_id: u64, field: &str, value: Value) {
        if !self.exec_dialog_field_hot(dialog_id, field, &value) {
            self.exec(
                "refine.field",
                CommandInvocation::new(
                    "ui.dialog.setField",
                    json!({
                        "dialog_id": dialog_id, "field": field, "value": value,
                    }),
                ),
            );
        }
    }
}

fn next_view(current: &str) -> &str {
    const VIEWS: [&str; 7] =
        ["marching_ants", "overlay", "on_black", "on_white", "black_and_white", "on_layers", "onion_skin"];
    VIEWS.iter().position(|&id| id == current).map_or(VIEWS[0], |i| VIEWS[(i + 1) % VIEWS.len()])
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use iced::keyboard;
    use photon_painter_engine::{CommandInvocation, Session};
    use serde_json::json;

    use crate::{PainterApp, PainterMsg};

    #[test]
    fn refine_workspace_previews_sliders_and_confirms_or_cancels() {
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec(
            "test",
            CommandInvocation::new("painter.select.rect", json!({ "x": 16, "y": 16, "width": 32, "height": 32 })),
        );
        app.exec("test", CommandInvocation::new("ui.locale.set", json!({ "locale": "vi" })));
        let _ = app.handle_key_shortcut(
            keyboard::Key::Character("r".into()),
            keyboard::Modifiers::CTRL | keyboard::Modifiers::ALT,
        );
        let dialog = app.snapshot.ui_dialog.as_ref();
        assert_eq!(dialog.map(|dialog| dialog.title.as_str()), Some("Chọn và tạo mặt nạ…"));
        assert!(dialog.is_some_and(|dialog| {
            dialog.fields.iter().all(|field| !field.label.is_empty() && !field.label.starts_with("painter."))
        }));
        let dialog_id = dialog.map(|dialog| dialog.id).unwrap_or_default();
        app.set_refine_field(dialog_id, "radius", json!(3));
        app.set_refine_field(dialog_id, "view", json!("black_and_white"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.snapshot.refine_image.as_ref().is_some_and(|image| image.overlay.is_some())
            && Instant::now() < deadline
        {
            let _ = app.update(PainterMsg::SelectionAnimationTick);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.snapshot.refine_image.as_ref().is_some_and(|image| image.overlay.is_some()));
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(app.snapshot.refine_controls.is_none());
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| !doc.dirty));
        app.exec("test", CommandInvocation::new("painter.dialog.select.refineEdge", json!({})));
        let dialog_id = app.snapshot.ui_dialog.as_ref().map(|dialog| dialog.id).unwrap_or_default();
        app.set_refine_field(dialog_id, "output", json!("layer_mask"));
        app.exec("test", CommandInvocation::new("ui.dialog.confirm", json!({ "dialog_id": dialog_id })));
        assert!(app.snapshot.refine_controls.is_none());
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| doc.dirty));
    }
}
