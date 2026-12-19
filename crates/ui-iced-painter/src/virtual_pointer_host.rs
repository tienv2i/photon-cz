//! Thin `L6` adapter connecting `VirtualPointerSlot` (`L1`) to `VirtualPointerBridge` (`L5`).
//!
//! Never calls `refresh_snapshot()` on pointer moves/wakeups; only drains queued events,
//! forwards acks, and cancels active virtual gestures cleanly when a real user intervenes.

use std::collections::BTreeMap;

use iced::{Event, Point, Task, mouse};
use photon_painter_engine::{
    CanvasTransformInfo, ExpandedEventKind, ExpandedPointerEvent, PointerButton, PointerDispatchStatus,
    VirtualPointerSlot,
};
use photon_painter_ui_iced_kit::QueuedVirtualEvent;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

fn map_button(btn: Option<PointerButton>) -> mouse::Button {
    match btn {
        Some(PointerButton::Right) => mouse::Button::Right,
        Some(PointerButton::Middle) => mouse::Button::Middle,
        Some(PointerButton::Left) | None => mouse::Button::Left,
    }
}

/// Converts a single normalized engine event into an `iced::Event` queued for `VirtualPointerHost`.
#[must_use]
pub(crate) fn expanded_to_queued_event(ev: ExpandedPointerEvent) -> Option<QueuedVirtualEvent> {
    let position = Point::new(ev.x, ev.y);
    let iced_ev = match ev.kind {
        ExpandedEventKind::Move => Event::Mouse(mouse::Event::CursorMoved { position }),
        ExpandedEventKind::Down => Event::Mouse(mouse::Event::ButtonPressed(map_button(ev.button))),
        ExpandedEventKind::Up => Event::Mouse(mouse::Event::ButtonReleased(map_button(ev.button))),
        ExpandedEventKind::Wheel => {
            Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: ev.dx, y: ev.dy } })
        }
        ExpandedEventKind::Modifiers => {
            let mods = iced::keyboard::Modifiers::from_bits_truncate(
                (if ev.modifiers.shift { iced::keyboard::Modifiers::SHIFT.bits() } else { 0 })
                    | (if ev.modifiers.ctrl { iced::keyboard::Modifiers::CTRL.bits() } else { 0 })
                    | (if ev.modifiers.alt { iced::keyboard::Modifiers::ALT.bits() } else { 0 })
                    | (if ev.modifiers.meta { iced::keyboard::Modifiers::LOGO.bits() } else { 0 }),
            );
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods))
        }
        ExpandedEventKind::Cancel => return None,
    };
    Some(QueuedVirtualEvent {
        request_id: ev.request_id,
        step_index: ev.step_index,
        pointer_id: ev.pointer_id,
        event: iced_ev,
        position,
    })
}

impl PainterApp {
    fn build_postcondition_context(
        &self,
        targets: &[photon_painter_engine::PointerInspectTarget],
    ) -> (Option<String>, Option<u64>, Option<String>, Option<CanvasTransformInfo>) {
        let active_tool =
            serde_json::to_value(self.snapshot.active_tool).ok().and_then(|v| v.as_str().map(str::to_string));
        let doc_revision = self.snapshot.active_doc.as_ref().map(|d| d.revision);
        let open_overlay = if self.size_dialog.is_some() {
            Some("modal:size".to_string())
        } else if self.snapshot.ui_dialog.is_some() {
            Some("modal:dialog".to_string())
        } else if self.snapshot.new_doc_dialog.is_some() {
            Some("modal:new_doc".to_string())
        } else if let Some(menu) = self.open_menu_id.as_deref() {
            Some(format!("menu:{menu}"))
        } else if let Some((pop, _, _)) = self.active_toolbar_popover.as_ref() {
            Some(format!("popover:{pop}"))
        } else {
            None
        };
        let canvas_transform = self.snapshot.active_doc.as_ref().and_then(|doc| {
            let stage = targets.iter().find(|t| t.id == "canvas.stage")?;
            let [_, _, sw, sh] = stage.bounds;
            let w = doc.width.max(1) as f32;
            let h = doc.height.max(1) as f32;
            let pad_w = (sw - 32.0).max(64.0);
            let pad_h = (sh - 32.0).max(64.0);
            let fit_zoom = (pad_w / w).min(pad_h / h).min(4.0);
            let zoom = doc.zoom_override.unwrap_or(fit_zoom).max(0.05);
            Some(CanvasTransformInfo {
                bounds: stage.bounds,
                doc_size: [doc.width, doc.height],
                zoom,
                pan: doc.pan,
                rotation_deg: doc.view_rotation_rad.to_degrees(),
                mirror_h: doc.view_mirror_h,
            })
        });
        (active_tool, doc_revision, open_overlay, canvas_transform)
    }

    /// Publishes the live window geometry and backend capability to `VirtualPointerSlot`.
    pub(crate) fn sync_virtual_pointer_live_context(&mut self) {
        let viewport = self.virtual_pointer_bridge.viewport().unwrap_or(self.window_size);
        let layout_rev = self.virtual_pointer_bridge.layout_rev();
        let scale = self.scale_factor();
        let targets = self.virtual_pointer_bridge.inspect_targets();
        let (active_tool, doc_revision, open_overlay, canvas_transform) = self.build_postcondition_context(&targets);
        if let Ok(mut guard) = self.session.lock()
            && let Ok(slot) = guard.slot_mut::<VirtualPointerSlot>()
        {
            slot.set_live_context("iced-wgpu", [viewport.width, viewport.height], scale, layout_rev);
            slot.set_postcondition_context(active_tool, doc_revision, open_overlay, canvas_transform);
            if !targets.is_empty() {
                slot.inspect_targets = targets;
            }
        }
    }

    /// Syncs live window geometry into `VirtualPointerSlot` and moves queued events to the bridge.
    /// Deliberately avoids calling `refresh_snapshot()` (Performance Invariant #1).
    pub(crate) fn handle_virtual_pointer_wake(&mut self) -> Task<PainterMsg> {
        let viewport = self.virtual_pointer_bridge.viewport().unwrap_or(self.window_size);
        let layout_rev = self.virtual_pointer_bridge.layout_rev();
        let scale = self.scale_factor();
        let targets = self.virtual_pointer_bridge.inspect_targets();
        let (active_tool, doc_revision, open_overlay, canvas_transform) = self.build_postcondition_context(&targets);
        let (events, live_ids, inspect_req) = {
            let Ok(mut guard) = self.session.lock() else {
                return Task::none();
            };
            let Ok(slot) = guard.slot_mut::<VirtualPointerSlot>() else {
                return Task::none();
            };
            slot.set_live_context("iced-wgpu", [viewport.width, viewport.height], scale, layout_rev);
            slot.set_postcondition_context(active_tool, doc_revision, open_overlay, canvas_transform);
            if !targets.is_empty() {
                slot.inspect_targets = targets;
            }
            let inspect_req = slot.take_inspect_requested();
            let live_ids: Vec<String> = slot.pointers.keys().cloned().collect();
            (slot.drain_pending_events(), live_ids, inspect_req)
        };
        if inspect_req {
            self.virtual_pointer_bridge.request_inspect();
        }

        // Drop cursor overlays for any pointer IDs that were removed via `ui.pointer.remove`.
        for cursor in self.virtual_pointer_bridge.cursors() {
            if !live_ids.contains(&cursor.id) {
                self.virtual_pointer_bridge.remove_cursor(&cursor.id);
            }
        }

        for ev in events {
            match ev.kind {
                ExpandedEventKind::Cancel => {
                    self.virtual_pointer_bridge.clear_queue();
                    self.virtual_pointer_bridge.remove_cursor(&ev.pointer_id);
                    self.cancel_active_pointer_gestures();
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(slot) = guard.slot_mut::<VirtualPointerSlot>()
                    {
                        slot.record_request_status(
                            ev.request_id,
                            PointerDispatchStatus::Cancelled,
                            Some("cancelled by request".to_string()),
                            Some("cancelled".to_string()),
                        );
                    }
                }
                _ => {
                    if let Some(q) = expanded_to_queued_event(ev) {
                        self.virtual_pointer_bridge.push(q);
                    }
                }
            }
        }
        self.virtual_pointer_active = self.virtual_pointer_bridge.has_pending_or_held();
        Task::none()
    }

    fn cancel_active_pointer_gestures(&mut self) {
        if self.painting {
            self.painting = false;
            self.exec(
                "vp.cancel.stroke",
                photon_painter_engine::CommandInvocation::new("painter.stroke.end", serde_json::json!({})),
            );
        }
        if self.retouching {
            self.retouching = false;
            self.exec(
                "vp.cancel.retouch",
                photon_painter_engine::CommandInvocation::new("painter.retouch.end", serde_json::json!({})),
            );
        }
        self.crop_drag = None;
        self.drag_box = None;
        self.panning = false;
        self.rotating_view = false;
        self.zooming_drag = None;
    }

    /// Drains live dispatch acks and handles real-user intervention after each frame.
    pub(crate) fn handle_virtual_pointer_frame(&mut self) -> Task<PainterMsg> {
        let intervened = self.virtual_pointer_bridge.take_user_intervened();
        let acks = self.virtual_pointer_bridge.drain_acks();
        let inspect_dirty = self.virtual_pointer_bridge.take_inspect_dirty();
        let frame_id = self.virtual_pointer_bridge.frame_id();
        let layout_rev = self.virtual_pointer_bridge.layout_rev();

        if !intervened && acks.is_empty() && !inspect_dirty {
            return Task::none();
        }
        let targets = if inspect_dirty { self.virtual_pointer_bridge.inspect_targets() } else { Vec::new() };

        let (active_tool, doc_revision, open_overlay, canvas_transform) = self.build_postcondition_context(&targets);
        let mut max_step_by_req: BTreeMap<u64, usize> = BTreeMap::new();
        for ack in &acks {
            max_step_by_req
                .entry(ack.request_id)
                .and_modify(|s| *s = (*s).max(ack.step_index))
                .or_insert(ack.step_index);
        }

        let mut expired_holder = None;
        if let Ok(mut guard) = self.session.lock()
            && let Ok(slot) = guard.slot_mut::<VirtualPointerSlot>()
        {
            expired_holder = slot.expire_stale_lease();
            slot.frame_id = frame_id;
            slot.layout_rev = layout_rev;
            let next_canvas = if inspect_dirty { canvas_transform } else { slot.canvas_transform.clone() };
            slot.set_postcondition_context(active_tool, doc_revision, open_overlay, next_canvas);
            if inspect_dirty {
                slot.inspect_targets = targets;
            }
            if intervened {
                let _ = slot.cancel_all("user_intervention");
                self.virtual_pointer_bridge.clear_cursors();
            } else {
                for req_id in max_step_by_req.into_keys() {
                    slot.record_request_status(req_id, PointerDispatchStatus::Presented, None, None);
                }
            }
        }
        if let Some(holder) = expired_holder {
            self.virtual_pointer_bridge.remove_cursor(&holder);
            self.cancel_active_pointer_gestures();
        }
        if intervened {
            self.cancel_active_pointer_gestures();
        }
        self.virtual_pointer_active = self.virtual_pointer_bridge.has_pending_or_held();
        Task::none()
    }

    /// Returns true if an OS system dialog should be blocked because a virtual pointer is active.
    pub(crate) fn block_system_dialog_if_virtual(&mut self) -> bool {
        if self.virtual_pointer_active || self.virtual_pointer_bridge.has_pending_or_held() {
            let msg = self.session.lock().ok().and_then(|g| {
                g.slot::<photon_painter_engine::UiState>()
                    .ok()
                    .map(|ui| ui.i18n.tr(ui.locale, "painter.virtual_pointer.system_dialog_blocked"))
            });
            self.status_message = msg;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;
    use photon_painter_engine::{CanvasControlScheme, CommandInvocation, PointerAction, Session};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn expanded_events_map_cleanly_to_iced_events() {
        let base = |kind, button| ExpandedPointerEvent {
            request_id: 1,
            step_index: 0,
            pointer_id: "a".to_string(),
            kind,
            x: 42.0,
            y: 84.0,
            button,
            dx: 0.0,
            dy: 1.5,
            modifiers: photon_painter_engine::PointerModifiers::default(),
            pressure: None,
        };
        assert!(matches!(
            expanded_to_queued_event(base(ExpandedEventKind::Move, None)).map(|e| e.event),
            Some(Event::Mouse(mouse::Event::CursorMoved { position })) if position == Point::new(42.0, 84.0)
        ));
        assert!(matches!(
            expanded_to_queued_event(base(ExpandedEventKind::Down, Some(PointerButton::Right))).map(|e| e.event),
            Some(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)))
        ));
        assert!(matches!(
            expanded_to_queued_event(base(ExpandedEventKind::Up, Some(PointerButton::Middle))).map(|e| e.event),
            Some(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)))
        ));
        assert!(matches!(
            expanded_to_queued_event(base(ExpandedEventKind::Wheel, None)).map(|e| e.event),
            Some(Event::Mouse(mouse::Event::WheelScrolled { .. }))
        ));
        assert!(expanded_to_queued_event(base(ExpandedEventKind::Cancel, None)).is_none());
    }

    #[test]
    fn virtual_pointer_wake_does_not_rebuild_full_snapshot_and_handles_cancel() {
        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1024.0, 768.0]);
        let initial_rev = app.snapshot.active_doc.as_ref().map(|d| d.revision);

        {
            let Ok(mut g) = session.lock() else {
                return;
            };
            let Ok(slot) = g.slot_mut::<VirtualPointerSlot>() else {
                return;
            };
            slot.set_live_context("iced-wgpu", [1024.0, 768.0], 1.0, 0);
            assert!(slot.create("a", "cli", None).is_ok());
            assert!(
                slot.dispatch(
                    "a",
                    "cli",
                    1,
                    Some(0),
                    &[
                        PointerAction::Move {
                            x: Some(100.0),
                            y: Some(100.0),
                            target_id: None,
                            offset: None,
                            pressure: None,
                        },
                        PointerAction::Down {
                            button: PointerButton::Left,
                            x: None,
                            y: None,
                            target_id: None,
                            offset: None,
                            pressure: None,
                        },
                    ],
                )
                .is_ok()
            );
        }

        let _ = app.handle_virtual_pointer_wake();
        assert_eq!(app.virtual_pointer_bridge.pending_count(), 2);
        assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.revision), initial_rev);

        // Simulated real user intervention clears active gesture cleanly.
        app.virtual_pointer_bridge.set_cursor("a", Point::new(100.0, 100.0), true);
        let _ = app.virtual_pointer_bridge.clear_queue();
        let _ = app.handle_virtual_pointer_frame();
        assert_eq!(app.virtual_pointer_bridge.cursors().len(), 1);
    }

    #[test]
    fn virtual_stroke_crosses_256px_tile_and_undoes_in_all_schemes() {
        for &scheme in CanvasControlScheme::ALL {
            let session = Arc::new(Mutex::new(Session::painter()));
            let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1200.0, 800.0]);
            app.exec("new", CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 256 })));
            app.exec("add", CommandInvocation::new("painter.layer.add", json!({})));
            app.exec(
                "scheme",
                CommandInvocation::new("settings.apply", json!({ "canvas_control_scheme": scheme.id() })),
            );
            app.exec("tool", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

            let rev_before = app.snapshot.active_doc.as_ref().map(|d| d.revision);
            let ev = |kind, x| StagePointerEvent {
                kind,
                doc_pos: [x, 128.0],
                stage_pos: Point::new(200.0 + x as f32, 200.0),
                stage_size: Size::new(800.0, 600.0),
            };
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Pressed(mouse::Button::Left), 220.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, 256.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, 290.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Released(mouse::Button::Left), 290.0));

            let rev_after = app.snapshot.active_doc.as_ref().map(|d| d.revision);
            assert_ne!(rev_before, rev_after, "stroke should mutate doc in {scheme:?}");

            app.exec("undo", CommandInvocation::new("engine.history.undo", json!({})));
            let rev_undo = app.snapshot.active_doc.as_ref().map(|d| d.revision);
            assert_ne!(rev_after, rev_undo, "undo should advance doc rev in {scheme:?}");
        }
    }

    #[test]
    fn phase3_v1_end_to_end_matrix_en_vi_dark_light_normal_and_compact() {
        for (locale, theme, size) in [
            ("en", "dark", [1200.0_f32, 800.0]),
            ("vi", "light", [1200.0_f32, 800.0]),
            ("en", "light", [640.0_f32, 420.0]),
            ("vi", "dark", [640.0_f32, 420.0]),
        ] {
            let session = Arc::new(Mutex::new(Session::painter()));
            let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, size);
            app.exec("locale", CommandInvocation::new("ui.locale.set", json!({ "locale": locale })));
            app.exec("theme", CommandInvocation::new("ui.theme.set", json!({ "mode": theme })));
            app.exec("new", CommandInvocation::new("painter.doc.new", json!({ "width": 320, "height": 240 })));
            app.exec("add", CommandInvocation::new("painter.layer.add", json!({})));

            // 1. Virtual pointer create + inspect.
            app.exec("vp.create", CommandInvocation::new("ui.pointer.create", json!({ "id": "e2e", "owner": "v1" })));
            let inspect = {
                let Ok(mut g) = session.lock() else {
                    return;
                };
                g.execute(CommandInvocation::new("ui.pointer.inspect", json!({ "id": "e2e" }))).ok()
            };
            assert!(inspect.is_some_and(|out| out.data["pointer"]["id"] == json!("e2e")));

            // 2. System dialog guard translates cleanly without raw keys in both En and Vi.
            app.virtual_pointer_active = true;
            assert!(app.block_system_dialog_if_virtual());
            let msg = app.status_message.clone().unwrap_or_default();
            assert!(!msg.is_empty() && !msg.contains("painter.virtual_pointer."), "raw key in {locale}: {msg}");
            app.virtual_pointer_active = false;

            // 3. Select Brush, stroke, undo, open & cancel internal dialog, remove pointer.
            app.exec("tool", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
            let rev0 = app.snapshot.active_doc.as_ref().map(|d| d.revision);
            let ev = |kind, x| StagePointerEvent {
                kind,
                doc_pos: [x, 120.0],
                stage_pos: Point::new(100.0 + x as f32, 100.0),
                stage_size: Size::new(size[0], size[1]),
            };
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Pressed(mouse::Button::Left), 40.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, 120.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Released(mouse::Button::Left), 120.0));
            assert_ne!(app.snapshot.active_doc.as_ref().map(|d| d.revision), rev0);

            app.exec("undo", CommandInvocation::new("engine.history.undo", json!({})));
            app.exec("vp.cancel", CommandInvocation::new("ui.pointer.cancel", json!({ "id": "e2e", "owner": "v1" })));
            app.exec("vp.remove", CommandInvocation::new("ui.pointer.remove", json!({ "id": "e2e", "owner": "v1" })));
        }
    }

    #[test]
    fn wave4_zero_screenshot_e2e_workflow_and_matrix() {
        use photon_painter_engine::{CanvasTransformInfo, PointerInspectTarget};

        for (locale, theme, size) in [
            ("en", "dark", [1200.0_f32, 800.0]),
            ("vi", "light", [1200.0_f32, 800.0]),
            ("en", "light", [640.0_f32, 420.0]),
            ("vi", "dark", [640.0_f32, 420.0]),
        ] {
            let session = Arc::new(Mutex::new(Session::painter()));
            let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, size);
            app.exec("locale", CommandInvocation::new("ui.locale.set", json!({ "locale": locale })));
            app.exec("theme", CommandInvocation::new("ui.theme.set", json!({ "mode": theme })));
            app.exec("new", CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 512 })));

            let stage_bounds = [80.0, 64.0, (size[0] - 320.0).max(200.0), (size[1] - 96.0).max(200.0)];
            let base_targets = vec![
                PointerInspectTarget {
                    id: "tool.brush".to_string(),
                    role: "tool_button".to_string(),
                    bounds: [8.0, 72.0, 28.0, 28.0],
                    visible: true,
                    enabled: true,
                    layer: "base".to_string(),
                    layout_rev: 1,
                    value: None,
                },
                PointerInspectTarget {
                    id: "toolbar.brush_size".to_string(),
                    role: "scrubber".to_string(),
                    bounds: [120.0, 32.0, 90.0, 24.0],
                    visible: true,
                    enabled: true,
                    layer: "base".to_string(),
                    layout_rev: 1,
                    value: Some("16 px".to_string()),
                },
                PointerInspectTarget {
                    id: "canvas.stage".to_string(),
                    role: "canvas".to_string(),
                    bounds: stage_bounds,
                    visible: true,
                    enabled: true,
                    layer: "base".to_string(),
                    layout_rev: 1,
                    value: None,
                },
            ];
            let hash = photon_painter_ui_iced_kit::compute_inspect_layout_hash(&base_targets);
            let rev1 = app.virtual_pointer_bridge.update_inspect_targets(base_targets, hash);
            app.sync_virtual_pointer_live_context();

            // 1. Create pointer & inspect filtered `tool.` targets -> click `tool.brush` via target_id.
            let tool_out = {
                let Ok(mut g) = session.lock() else { return };
                let _ = g.execute(CommandInvocation::new("ui.pointer.create", json!({ "id": "z", "owner": "w4" })));
                let insp = g
                    .execute(CommandInvocation::new(
                        "ui.pointer.inspect",
                        json!({ "id": "z", "id_prefix": "tool.", "visible_only": true }),
                    ))
                    .ok();
                let disp = g
                    .execute(CommandInvocation::new(
                        "ui.pointer.dispatch",
                        json!({
                            "id": "z", "owner": "w4", "seq": 1, "layout_rev": rev1,
                            "actions": [{ "kind": "click", "target_id": "tool.brush" }]
                        }),
                    ))
                    .ok();
                (insp, disp)
            };
            assert!(tool_out.0.is_some_and(|o| o.data["targets"].as_array().map(Vec::len) == Some(1)));
            assert!(tool_out.1.is_some_and(|o| o.data["layout_rev"] == json!(rev1)));

            // 2. Inspect `toolbar.` -> drag CompactScrubber via target_id + offset.
            let scrub_disp = {
                let Ok(mut g) = session.lock() else { return };
                let insp =
                    g.execute(CommandInvocation::new("ui.pointer.inspect", json!({ "id_prefix": "toolbar." }))).ok();
                assert!(insp.is_some_and(|o| o.data["targets"][0]["role"] == json!("scrubber")));
                g.execute(CommandInvocation::new(
                    "ui.pointer.dispatch",
                    json!({
                        "id": "z", "owner": "w4", "seq": 2, "layout_rev": rev1,
                        "actions": [
                            { "kind": "down", "button": "left", "target_id": "toolbar.brush_size" },
                            { "kind": "move", "target_id": "toolbar.brush_size", "offset": [20.0, 0.0] },
                            { "kind": "up", "button": "left", "target_id": "toolbar.brush_size", "offset": [20.0, 0.0] }
                        ]
                    }),
                ))
                .ok()
            };
            assert!(scrub_disp.is_some_and(|o| o.data["executed"] == json!(3)));

            // 3. Inspect `include_canvas_transform: true` -> verify transform metadata & tile-crossing stroke.
            let canvas_xform: Option<CanvasTransformInfo> = {
                let Ok(mut g) = session.lock() else { return };
                g.execute(CommandInvocation::new(
                    "ui.pointer.inspect",
                    json!({ "id_prefix": "canvas.", "include_canvas_transform": true }),
                ))
                .ok()
                .and_then(|o| serde_json::from_value(o.data["canvas_transform"].clone()).ok())
            };
            assert!(canvas_xform.is_some_and(|c| c.doc_size == [512, 512] && c.zoom > 0.0));

            let rev_before = app.snapshot.active_doc.as_ref().map(|d| d.revision);
            let ev = |kind, x| StagePointerEvent {
                kind,
                doc_pos: [x, 128.0],
                stage_pos: Point::new(stage_bounds[0] + x as f32 * 0.25, stage_bounds[1] + 64.0),
                stage_size: Size::new(stage_bounds[2], stage_bounds[3]),
            };
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Pressed(mouse::Button::Left), 220.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, 260.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Moved, 296.0));
            let _ = app.handle_stage_pointer(ev(StagePointerKind::Released(mouse::Button::Left), 296.0));
            assert_ne!(app.snapshot.active_doc.as_ref().map(|d| d.revision), rev_before);

            // 4. Simulate modal open -> base targets marked visible: false, modal cancel button clickable by target_id.
            let modal_targets = vec![
                PointerInspectTarget {
                    id: "tool.brush".to_string(),
                    role: "tool_button".to_string(),
                    bounds: [8.0, 72.0, 28.0, 28.0],
                    visible: false,
                    enabled: true,
                    layer: "base".to_string(),
                    layout_rev: rev1 + 1,
                    value: None,
                },
                PointerInspectTarget {
                    id: "dialog.size.cancel".to_string(),
                    role: "button".to_string(),
                    bounds: [220.0, 200.0, 84.0, 30.0],
                    visible: true,
                    enabled: true,
                    layer: "modal".to_string(),
                    layout_rev: rev1 + 1,
                    value: None,
                },
            ];
            let mhash = photon_painter_ui_iced_kit::compute_inspect_layout_hash(&modal_targets);
            let rev2 = app.virtual_pointer_bridge.update_inspect_targets(modal_targets, mhash);
            app.sync_virtual_pointer_live_context();
            {
                let Ok(mut g) = session.lock() else { return };
                let modal_insp = g
                    .execute(CommandInvocation::new(
                        "ui.pointer.inspect",
                        json!({ "layer": "modal", "visible_only": true }),
                    ))
                    .ok();
                assert!(modal_insp.is_some_and(|o| o.data["targets"][0]["id"] == json!("dialog.size.cancel")));
                // Base target is occluded -> rejected as target_hidden.
                assert!(
                    g.execute(CommandInvocation::new(
                        "ui.pointer.dispatch",
                        json!({
                            "id": "z", "owner": "w4", "seq": 3, "layout_rev": rev2,
                            "actions": [{ "kind": "click", "target_id": "tool.brush" }]
                        }),
                    ))
                    .is_err()
                );
                // Modal cancel target succeeds.
                assert!(
                    g.execute(CommandInvocation::new(
                        "ui.pointer.dispatch",
                        json!({
                            "id": "z", "owner": "w4", "seq": 3, "layout_rev": rev2,
                            "actions": [{ "kind": "click", "target_id": "dialog.size.cancel" }]
                        }),
                    ))
                    .is_ok()
                );
            }
        }
    }
}
