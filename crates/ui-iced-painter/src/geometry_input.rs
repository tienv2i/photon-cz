//! Keep control points local until release, Enter, or the fourth cubic point.
use crate::PainterApp;
use photon_painter_engine::{CommandInvocation, painter::raster_geometry::Geometry};
use serde_json::json;

impl PainterApp {
    pub(crate) fn start_geometry(&mut self, pos: [f64; 2]) -> bool {
        let mode = self.snapshot.geometry;
        if mode == Geometry::Freehand
            || !self.snapshot.canvas_control_scheme.plain_geometry_press(
                self.modifiers.shift(),
                self.modifiers.command(),
                self.modifiers.alt(),
            )
        {
            return false;
        }
        if mode.drag() {
            self.geometry_points.clear();
        }
        if self.geometry_points.len() < 4096 {
            self.geometry_points.push(pos);
        }
        if mode == Geometry::Bezier && self.geometry_points.len() == 4 {
            self.commit_geometry();
        }
        true
    }
    pub(crate) fn commit_geometry(&mut self) {
        let kind = self.snapshot.geometry;
        let mut points = std::mem::take(&mut self.geometry_points);
        if kind.drag()
            && let Some(pos) = self.last_doc_pointer
        {
            points.push(pos);
        }
        if points.len() < 2 || kind == Geometry::Freehand || kind == Geometry::Bezier && points.len() != 4 {
            return;
        }
        self.exec(
            "geometry.commit",
            CommandInvocation::new("painter.stroke.geometry", json!({"kind":kind.id(),"points":points})),
        );
    }
    pub(crate) fn geometry_preview(&self, w: f32, h: f32) -> Vec<[f32; 2]> {
        let mut points = self.geometry_points.clone();
        if let Some(cursor) = self.last_doc_pointer {
            points.push(cursor);
        }
        self.snapshot.geometry.path(&points).into_iter().map(|[x, y]| [x as f32 / w, y as f32 / h]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::PainterApp;
    use iced::{Point, Size, keyboard, mouse};
    use photon_painter_engine::{CanvasControlScheme, CommandInvocation, Session};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    #[test]
    fn geometry_gestures_only_rasterize_on_commit() {
        for &scheme in CanvasControlScheme::ALL {
            let session = Arc::new(Mutex::new(Session::painter()));
            let (mut app, _) = PainterApp::boot(session, 0, [1440.0, 900.0]);
            app.exec("new", CommandInvocation::new("painter.doc.new", json!({"width":256,"height":128})));
            app.exec("add", CommandInvocation::new("painter.layer.add", json!({})));
            app.exec("scheme", CommandInvocation::new("settings.apply", json!({"canvas_control_scheme":scheme.id()})));
            let ev = |kind, x| StagePointerEvent {
                kind,
                doc_pos: [x, 30.0 + x * 0.2],
                stage_pos: Point::new(200.0 + x as f32, 200.0),
                stage_size: Size::new(800.0, 600.0),
            };
            let press = StagePointerKind::Pressed(mouse::Button::Left);
            let release = StagePointerKind::Released(mouse::Button::Left);
            for (kind, n) in [("line", 1), ("ellipse", 1), ("rectangle", 1), ("polyline", 3), ("bezier", 4)] {
                app.exec("mode", CommandInvocation::new("painter.brush.geometry", json!({"kind":kind})));
                let revision = |app: &PainterApp| app.snapshot.active_doc.as_ref().map(|d| d.revision);
                let before = revision(&app);
                for i in 0..n {
                    let x = 30.0 + 20.0 * i as f64;
                    assert_eq!(revision(&app), before);
                    let _ = app.handle_stage_pointer(ev(press, x));
                    let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, x + 5.0));
                    if i == 0 {
                        assert_eq!(revision(&app), before);
                        assert!(!app.geometry_points.is_empty());
                    }
                    let _ = app.handle_stage_pointer(ev(release, x + 10.0));
                }
                if kind == "polyline" {
                    assert_eq!(revision(&app), before);
                    let _ = app.handle_key_shortcut(
                        keyboard::Key::Named(keyboard::key::Named::Enter),
                        keyboard::Modifiers::empty(),
                    );
                }
                assert_ne!(revision(&app), before, "{kind} {scheme:?}");
                assert!(app.geometry_points.is_empty());
            }
        }
    }
}
