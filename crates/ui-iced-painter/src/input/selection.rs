use iced::keyboard::Modifiers;
use photon_painter_engine::{CommandInvocation, MarqueeStyle, PainterTool, SelectOp, WandToolMode};
use serde_json::json;

use crate::{PainterApp, PainterSnapshot};

#[derive(Clone, Copy, Debug)]
pub(crate) struct DragBox {
    pub tool: PainterTool,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub op: SelectOp,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PointSelectDraft {
    pub points: Vec<[f64; 2]>,
    pub op: SelectOp,
}

impl PointSelectDraft {
    pub(crate) fn clear(&mut self) {
        self.points.clear();
        self.op = SelectOp::Replace;
    }
}

pub(crate) fn effective_select_op(op: SelectOp, shift: bool, alt: bool) -> SelectOp {
    match (shift, alt) {
        (true, true) => SelectOp::Intersect,
        (true, false) => SelectOp::Add,
        (false, true) => SelectOp::Subtract,
        (false, false) => op,
    }
}

pub(crate) fn resolve_select_op(
    tool: PainterTool,
    bar: SelectOp,
    shift: bool,
    alt: bool,
    has_selection: bool,
) -> SelectOp {
    if tool == PainterTool::SelectionBrush {
        return if alt && !shift {
            SelectOp::Subtract
        } else if shift || bar != SelectOp::Subtract {
            SelectOp::Add
        } else {
            SelectOp::Subtract
        };
    }
    let op = effective_select_op(bar, shift, alt);
    if !has_selection && (shift || alt) && matches!(op, SelectOp::Subtract | SelectOp::Intersect) {
        SelectOp::Replace
    } else {
        op
    }
}

pub(crate) fn constrain_marquee_box(
    snap: &PainterSnapshot,
    anchor: [f64; 2],
    pointer: [f64; 2],
    modifiers: Modifiers,
) -> ([f64; 2], [f64; 2]) {
    let delta = [pointer[0] - anchor[0], pointer[1] - anchor[1]];
    let ratio = match snap.marquee_style {
        MarqueeStyle::FixedRatio => Some(snap.marquee_ratio[0] / snap.marquee_ratio[1]),
        MarqueeStyle::Normal if modifiers.shift() => Some(1.0),
        _ => None,
    };
    let extent = if snap.marquee_style == MarqueeStyle::FixedSize {
        let multiplier = if modifiers.alt() { 0.5 } else { 1.0 };
        snap.marquee_size.map(|px| px * multiplier)
    } else if let Some(ratio) = ratio {
        let width = delta[0].abs().max(delta[1].abs() * ratio);
        [width, width / ratio]
    } else {
        delta.map(f64::abs)
    };
    let signed = [extent[0].copysign(delta[0]), extent[1].copysign(delta[1])];
    let end = [anchor[0] + signed[0], anchor[1] + signed[1]];
    let start = if modifiers.alt() { [anchor[0] - signed[0], anchor[1] - signed[1]] } else { anchor };
    (start, end)
}

impl PainterApp {
    pub(crate) fn selection_gesture_op(&self) -> SelectOp {
        let has_selection = self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection);
        resolve_select_op(
            self.snapshot.active_tool,
            self.snapshot.selection_op,
            self.modifiers.shift(),
            self.modifiers.alt(),
            has_selection,
        )
    }

    pub(crate) fn lasso_invocation(&self, points: Vec<[f64; 2]>, op: SelectOp) -> CommandInvocation {
        CommandInvocation::new("painter.select.lasso", json!({ "points": points, "mode": op.id() }))
    }

    pub(super) fn finish_quick_select(&mut self, draft: PointSelectDraft) {
        let op = draft.op.id();
        let pts = draft.points;
        let cmd = match self.snapshot.wand_mode {
            WandToolMode::MagicWand => {
                let Some(&[x, y]) = pts.first() else { return };
                CommandInvocation::new("painter.select.magic_wand", json!({ "x": x, "y": y, "op": op }))
            }
            WandToolMode::ObjectSelection => {
                let Some(&[x, y]) = pts.first() else { return };
                let args = if pts.len() >= 3 {
                    json!({ "mode": "lasso", "points": pts, "op": op })
                } else {
                    json!({ "mode": "point", "x": x, "y": y, "op": op })
                };
                CommandInvocation::new("painter.select.object", args)
            }
            WandToolMode::QuickSelect => CommandInvocation::new(
                "painter.select.quick",
                json!({ "points": pts, "size": self.snapshot.brush_cursor.map_or(30.0, |cursor| cursor.diameter_px), "op": op }),
            ),
        };
        self.exec("canvas.wand", cmd);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::{Point, Size, keyboard, mouse};
    use photon_painter_engine::{CommandInvocation, Session};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
    use serde_json::json;

    use crate::PainterApp;

    #[test]
    fn selection_gestures_dispatch_boolean_modes_and_brush_diameter() {
        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 120 })));
        app.exec(
            "test",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 10, "y0": 10, "x1": 90, "y1": 90 })),
        );
        app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "marquee_rect" })));

        let pointer = |app: &mut PainterApp, kind, doc_pos: [f64; 2]| {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind,
                doc_pos,
                stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
                stage_size: Size::new(500.0, 500.0),
            });
        };
        let press = StagePointerKind::Pressed(mouse::Button::Left);
        let release = StagePointerKind::Released(mouse::Button::Left);
        for (modifiers, mode) in [
            (keyboard::Modifiers::SHIFT, "add"),
            (keyboard::Modifiers::ALT, "subtract"),
            (keyboard::Modifiers::SHIFT | keyboard::Modifiers::ALT, "intersect"),
        ] {
            app.modifiers = modifiers;
            pointer(&mut app, press, [30.0, 30.0]);
            pointer(&mut app, StagePointerKind::Moved, [45.0, 50.0]);
            pointer(&mut app, release, [45.0, 50.0]);
            let dispatched = session.lock().ok().and_then(|g| g.journal().last().map(|entry| entry.invocation.clone()));
            assert_eq!(
                dispatched.map(|invocation| (invocation.id, invocation.params["mode"].clone())),
                Some(("painter.select.rect".to_string(), json!(mode)))
            );
        }

        let _ = app.handle_key_shortcut(keyboard::Key::Character("m".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.marquee_mode, photon_painter_engine::MarqueeMode::Ellipse);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("l".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.lasso_mode, photon_painter_engine::LassoMode::Polygonal);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("w".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.wand_mode, photon_painter_engine::WandToolMode::MagicWand);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("w".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.wand_mode, photon_painter_engine::WandToolMode::ObjectSelection);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("w".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.active_tool, photon_painter_engine::PainterTool::SelectionBrush);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("w".into()), keyboard::Modifiers::SHIFT);
        assert_eq!(app.snapshot.active_tool, photon_painter_engine::PainterTool::QuickSelect);
        assert_eq!(app.snapshot.wand_mode, photon_painter_engine::WandToolMode::QuickSelect);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("h".into()), keyboard::Modifiers::CTRL);
        assert!(!app.snapshot.show_selection_edges);

        app.modifiers = keyboard::Modifiers::empty();
        app.exec("test", CommandInvocation::new("painter.brush.set", json!({ "size": 71.0 })));
        pointer(&mut app, press, [60.0, 60.0]);
        pointer(&mut app, release, [60.0, 60.0]);
        let dispatched = session.lock().ok().and_then(|g| g.journal().last().map(|entry| entry.invocation.clone()));
        assert_eq!(
            dispatched.map(|invocation| (invocation.id, invocation.params["size"].clone())),
            Some(("painter.select.quick".to_string(), json!(71.0)))
        );
    }
    #[test]
    fn fill_shortcut_opens_localized_dialog_and_reselect_restores_selection() {
        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1000.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("test", CommandInvocation::new("painter.select.all", json!({})));
        app.exec("test", CommandInvocation::new("painter.select.deselect", json!({})));
        let _ = app.handle_key_shortcut(
            keyboard::Key::Character("d".into()),
            keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT,
        );
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|doc| doc.has_selection));
        for (locale, title) in [("en", "Fill…"), ("vi", "Tô màu…")] {
            app.exec("test.locale", CommandInvocation::new("ui.locale.set", json!({ "locale": locale })));
            let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F5), keyboard::Modifiers::SHIFT);
            let dialog = app.snapshot.ui_dialog.as_ref();
            assert_eq!(dialog.map(|dlg| dlg.title.as_str()), Some(title));
            assert!(dialog.is_some_and(|dlg| dlg.fields.iter().any(|field| {
                matches!(&field.kind, photon_painter_engine::DialogFieldKind::LocalizedSelect { options }
                    if options.iter().all(|option| !option.label.is_empty() && !option.label.starts_with("painter.")))
            })));
            let _ = app
                .handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        }
    }

    #[test]
    fn marquee_locks_boolean_op_on_press_while_shift_and_alt_toggle_geometry_live() {
        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })));
        app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "marquee_rect" })));

        let pointer = |app: &mut PainterApp, kind, doc_pos: [f64; 2]| {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind,
                doc_pos,
                stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
                stage_size: Size::new(500.0, 500.0),
            });
        };
        let press = StagePointerKind::Pressed(mouse::Button::Left);
        let release = StagePointerKind::Released(mouse::Button::Left);

        // 1. On empty canvas, Alt+Drag (center-out) creates a Replace selection instead of subtracting to empty.
        app.modifiers = keyboard::Modifiers::ALT;
        pointer(&mut app, press, [30.0, 30.0]);
        pointer(&mut app, StagePointerKind::Moved, [45.0, 40.0]);
        pointer(&mut app, release, [45.0, 40.0]);
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection));
        let last = session.lock().ok().and_then(|g| g.journal().last().map(|e| e.invocation.clone()));
        assert_eq!(last.map(|i| i.params["mode"].clone()), Some(json!("replace")));

        // 2. Existing selection [15..45, 20..40]: press Shift+MouseDown (locks Add), release Shift mid-drag
        // to draw a non-square rectangle [60..120, 20..50] -> commits Add without square constraint.
        app.modifiers = keyboard::Modifiers::SHIFT;
        pointer(&mut app, press, [60.0, 20.0]);
        pointer(&mut app, StagePointerKind::Moved, [120.0, 50.0]);
        let (sa, sb) = super::constrain_marquee_box(&app.snapshot, [60.0, 20.0], [120.0, 50.0], app.modifiers);
        assert_eq!((sb[0] - sa[0], sb[1] - sa[1]), (60.0, 60.0));
        app.modifiers = keyboard::Modifiers::empty();
        let (ra, rb) = super::constrain_marquee_box(&app.snapshot, [60.0, 20.0], [120.0, 50.0], app.modifiers);
        assert_eq!((rb[0] - ra[0], rb[1] - ra[1]), (60.0, 30.0));
        pointer(&mut app, release, [120.0, 50.0]);
        let last = session.lock().ok().and_then(|g| g.journal().last().map(|e| e.invocation.clone()));
        assert_eq!(
            last.map(|i| (i.params["mode"].clone(), i.params["x1"].clone(), i.params["y1"].clone())),
            Some((json!("add"), json!(120.0), json!(50.0)))
        );
        // Both original [25, 30] and newly added [90, 35] are selected.
        let (orig_sel, added_sel) = session
            .lock()
            .ok()
            .and_then(|g| {
                let doc = g.slot::<photon_painter_engine::painter::PainterDocumentSlot>().ok()?.active_doc()?;
                let sel = doc.selection.as_ref()?;
                Some((sel.byte_at(25, 30) > 0, sel.byte_at(90, 35) > 0))
            })
            .unwrap_or((false, false));
        assert!(orig_sel && added_sel);

        // 3. Start Replace drag with no modifiers, hold Shift mid-drag to constrain to square -> keeps Replace!
        app.modifiers = keyboard::Modifiers::empty();
        pointer(&mut app, press, [10.0, 10.0]);
        app.modifiers = keyboard::Modifiers::SHIFT;
        pointer(&mut app, StagePointerKind::Moved, [40.0, 25.0]);
        pointer(&mut app, release, [40.0, 25.0]);
        let last = session.lock().ok().and_then(|g| g.journal().last().map(|e| e.invocation.clone()));
        assert_eq!(
            last.map(|i| (i.params["mode"].clone(), i.params["x1"].clone(), i.params["y1"].clone())),
            Some((json!("replace"), json!(40.0), json!(40.0)))
        );
    }

    #[test]
    fn polygonal_and_magnetic_lasso_lock_op_at_first_anchor() {
        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 120 })));
        app.exec(
            "test",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 5, "y0": 5, "x1": 25, "y1": 25 })),
        );

        let click = |app: &mut PainterApp, doc_pos: [f64; 2]| {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind: StagePointerKind::Pressed(mouse::Button::Left),
                doc_pos,
                stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
                stage_size: Size::new(500.0, 500.0),
            });
        };

        // Polygonal lasso: Shift on first click, released before remaining clicks & Enter commit -> Add.
        app.exec(
            "test",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "lasso", "sub_mode": "polygonal" })),
        );
        app.modifiers = keyboard::Modifiers::SHIFT;
        click(&mut app, [40.0, 40.0]);
        app.modifiers = keyboard::Modifiers::empty();
        click(&mut app, [70.0, 40.0]);
        click(&mut app, [70.0, 70.0]);
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        let last = session.lock().ok().and_then(|g| g.journal().last().map(|e| e.invocation.clone()));
        assert_eq!(
            last.map(|i| (i.id, i.params["mode"].clone())),
            Some(("painter.select.lasso".to_string(), json!("add")))
        );

        // Magnetic lasso: Shift on first anchor, Alt held during straight closing commit -> keeps Add!
        app.exec(
            "test",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "lasso", "sub_mode": "magnetic" })),
        );
        app.modifiers = keyboard::Modifiers::SHIFT;
        click(&mut app, [80.0, 80.0]);
        app.modifiers = keyboard::Modifiers::ALT;
        click(&mut app, [100.0, 80.0]);
        click(&mut app, [100.0, 100.0]);
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        let last = session.lock().ok().and_then(|g| g.journal().last().map(|e| e.invocation.clone()));
        assert_eq!(
            last.map(|i| (i.id, i.params["mode"].clone())),
            Some(("painter.select.lasso".to_string(), json!("add")))
        );
    }
}
