use iced::keyboard;
use photon_painter_engine::{CommandInvocation, CommandSource, LassoMode, PainterTool, SelectOp};
use serde_json::json;

use crate::PainterApp;

type Point = [f64; 2];

#[derive(Default)]
pub(crate) struct MagneticLasso {
    segments: Vec<Vec<Point>>,
    live: Vec<Point>,
    last_pointer: Option<Point>,
    op: SelectOp,
}

impl MagneticLasso {
    pub(crate) fn is_active(&self) -> bool {
        !self.segments.is_empty()
    }

    pub(crate) fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.segments.iter().flatten().copied().chain(self.live.iter().copied())
    }

    pub(crate) fn pop_anchor(&mut self) {
        self.segments.pop();
        self.live.clear();
        self.last_pointer = None;
    }

    fn start(&self) -> Option<Point> {
        self.segments.first()?.first().copied()
    }

    fn end(&self) -> Option<Point> {
        self.segments.last()?.last().copied()
    }
}

impl PainterApp {
    pub(crate) fn handle_magnetic_shortcut(&mut self, key: &keyboard::Key, mods: keyboard::Modifiers) -> bool {
        if self.snapshot.active_tool != PainterTool::Lasso || self.snapshot.lasso_mode != LassoMode::Magnetic {
            return false;
        }
        match key.as_ref() {
            keyboard::Key::Named(keyboard::key::Named::Enter) if self.magnetic_lasso.is_active() => {
                self.magnetic_commit()
            }
            keyboard::Key::Named(keyboard::key::Named::Backspace) if self.magnetic_lasso.is_active() => {
                self.magnetic_lasso.pop_anchor();
            }
            keyboard::Key::Character(ch @ ("[" | "]")) if !mods.command() && !mods.alt() => {
                let delta = if ch == "[" { -1.0 } else { 1.0 };
                self.exec(
                    "key.magnetic_width",
                    CommandInvocation::new(
                        "painter.select.options.set",
                        json!({ "magnetic_width": self.snapshot.magnetic_width + delta }),
                    ),
                );
            }
            _ => return false,
        }
        true
    }

    pub(super) fn magnetic_anchor(&mut self, pointer: Point) {
        let Some(anchor) = self.magnetic_lasso.end() else {
            self.magnetic_lasso.op = self.selection_gesture_op();
            let point = self.trace_magnetic(pointer, pointer, true);
            self.magnetic_lasso.segments.push(point);
            return;
        };
        let near_start = self.magnetic_lasso.start().is_some_and(|start| distance(pointer, start) <= 6.0);
        if near_start && self.magnetic_lasso.segments.len() >= 3 {
            self.magnetic_commit();
        } else if distance(anchor, pointer) >= 1.0 {
            let segment = self.trace_magnetic(anchor, pointer, true);
            self.magnetic_lasso.segments.push(segment.into_iter().skip(1).collect());
            self.magnetic_lasso.live.clear();
        } else if self.magnetic_lasso.segments.len() >= 3 {
            self.magnetic_commit();
        }
    }

    pub(super) fn magnetic_move(&mut self, pointer: Point) {
        let Some(anchor) = self.magnetic_lasso.end() else { return };
        if self.magnetic_lasso.last_pointer.is_some_and(|last| distance(last, pointer) < 1.0) {
            return;
        }
        self.magnetic_lasso.last_pointer = Some(pointer);
        let frequency = self.snapshot.magnetic_frequency;
        if frequency != 0 && !self.modifiers.alt() && distance(anchor, pointer) > 20.0 + (100.0 - f64::from(frequency))
        {
            let segment = self.trace_magnetic(anchor, pointer, true);
            self.magnetic_lasso.segments.push(segment.into_iter().skip(1).collect());
            self.magnetic_lasso.live.clear();
            return;
        }
        self.magnetic_lasso.live = self.trace_magnetic(anchor, pointer, false).into_iter().skip(1).collect();
    }

    fn magnetic_commit(&mut self) {
        let Some(start) = self.magnetic_lasso.start() else { return };
        let Some(end) = self.magnetic_lasso.end() else { return };
        if self.magnetic_lasso.segments.len() < 3 {
            return;
        }
        let close = self.trace_magnetic(end, start, false);
        let draft = std::mem::take(&mut self.magnetic_lasso);
        let mut points: Vec<_> = draft.segments.into_iter().flatten().collect();
        points.extend(close.into_iter().skip(1));
        self.exec("canvas.magnetic_lasso", self.lasso_invocation(points, draft.op));
    }

    fn trace_magnetic(&self, from: Point, to: Point, snap: bool) -> Vec<Point> {
        let invocation = CommandInvocation::new(
            "painter.select.magnetic.trace",
            json!({
                "from": from, "to": to, "snap": snap, "straight": self.modifiers.alt(),
            }),
        );
        self.session
            .lock()
            .ok()
            .and_then(|mut session| {
                let source =
                    CommandSource::Gui { window_id: "win:1".to_string(), control_id: "canvas.magnetic".to_string() };
                let output = session.execute_from(source, invocation).ok()?;
                serde_json::from_value(output.data.get("points")?.clone()).ok()
            })
            .filter(|points: &Vec<Point>| !points.is_empty())
            .unwrap_or_else(|| vec![from, to])
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::{Point, Size, keyboard, mouse};
    use photon_painter_engine::{CommandInvocation, Session};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
    use serde_json::json;

    use crate::PainterApp;

    fn click(app: &mut PainterApp, [x, y]: [f64; 2]) {
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [x, y],
            stage_pos: Point::new(x as f32, y as f32),
            stage_size: Size::new(400.0, 400.0),
        });
    }

    #[test]
    fn anchors_backspace_and_enter_commit_magnetic_lasso() {
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100 })));
        app.exec(
            "test",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "lasso", "sub_mode": "magnetic" })),
        );
        click(&mut app, [30.0, 30.0]);
        click(&mut app, [75.0, 30.0]);
        click(&mut app, [75.0, 70.0]);
        let _ = app
            .handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Backspace), keyboard::Modifiers::empty());
        assert_eq!(app.magnetic_lasso.segments.len(), 2);
        click(&mut app, [55.0, 74.0]);
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        assert!(!app.magnetic_lasso.is_active());
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection));
    }

    #[test]
    fn color_range_panel_samples_canvas_and_commits() {
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 40, "height": 40 })));
        app.exec("test", CommandInvocation::new("painter.dialog.select.colorRange", json!({})));
        assert!(app.snapshot.color_range_active);
        assert!(app.snapshot.color_range_thumbnail.is_some());
        click(&mut app, [32.0, 32.0]);
        let id = app.snapshot.ui_dialog.as_ref().map(|d| d.id);
        app.exec("test", CommandInvocation::new("ui.dialog.confirm", json!({ "dialog_id": id })));
        assert!(!app.snapshot.color_range_active);
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection && !d.dirty));
    }
}
