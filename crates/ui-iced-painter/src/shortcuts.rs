//! Keyboard shortcut mapping.

use iced::{Task, keyboard};
use photon_painter_engine::{CommandInvocation, LassoMode, PainterState, PainterTool};
use photon_painter_system_dialog::SystemDialogKind;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

impl PainterApp {
    fn dispatch_resolved_shortcut(&mut self, cmd: CommandInvocation) -> Task<PainterMsg> {
        if cmd.id == "painter.dialog.open" {
            return self.open_system_file_dialog(SystemDialogKind::OpenFile);
        }
        if cmd.id == "painter.dialog.export" {
            return self.open_system_file_dialog(SystemDialogKind::SaveFile);
        }
        if cmd.id == "painter.doc.save" && self.active_doc_has_no_path() {
            return self.open_system_file_dialog(SystemDialogKind::SaveFile);
        }
        if cmd.id == "painter.brush.set" {
            self.exec_brush_resize("shortcut", cmd);
            return Task::none();
        }
        let direct_vec = self.snapshot.active_tool == PainterTool::DirectSelect
            && self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_vector_layer);
        if direct_vec && cmd.id == "painter.layer.duplicate" {
            self.exec("shortcut.path_join", CommandInvocation::new("painter.path.joinNodes", serde_json::json!({})));
            return Task::none();
        }
        if direct_vec && cmd.id == "painter.select.all" {
            self.exec(
                "shortcut.path_select_all",
                CommandInvocation::new("painter.path.selectAll", serde_json::json!({})),
            );
            return Task::none();
        }
        self.exec("shortcut", cmd);
        Task::none()
    }

    fn handle_f6_shortcut(&mut self, modifiers: keyboard::Modifiers) -> Task<PainterMsg> {
        if modifiers.shift() && !modifiers.alt() && !modifiers.command() && self.snapshot.active_doc.is_some() {
            self.exec("key.feather", CommandInvocation::new("painter.dialog.select.feather", serde_json::json!({})));
            return Task::none();
        }
        self.handle_studio_event(photon_painter_ui_iced_kit::StudioEvent::OpenColorPicker { target_bg: false })
    }

    fn try_jump_tab_shortcut(
        &mut self,
        key: &keyboard::Key,
        modifiers: keyboard::Modifiers,
    ) -> Option<Task<PainterMsg>> {
        if !modifiers.alt() || modifiers.command() || modifiers.shift() {
            return None;
        }
        let digit = match key.as_ref() {
            keyboard::Key::Character(c) => match c {
                "1" => 0usize,
                "2" => 1,
                "3" => 2,
                "4" => 3,
                "5" => 4,
                "6" => 5,
                "7" => 6,
                "8" => 7,
                "9" => usize::MAX,
                _ => return None,
            },
            _ => return None,
        };
        let tabs = &self.snapshot.doc_tabs.tabs;
        if tabs.is_empty() {
            return None;
        }
        let target_id = if digit == usize::MAX { tabs[tabs.len() - 1].id } else { tabs.get(digit)?.id };
        self.exec(
            "key.alt_tab_jump",
            CommandInvocation::new("painter.doc.select", serde_json::json!({ "id": target_id })),
        );
        Some(Task::none())
    }

    fn try_close_doc_shortcut(
        &mut self,
        key: &keyboard::Key,
        modifiers: keyboard::Modifiers,
    ) -> Option<Task<PainterMsg>> {
        let has_any_doc = self.snapshot.active_doc.is_some() || !self.snapshot.doc_tabs.tabs.is_empty();
        if modifiers.command() && has_any_doc && matches!(key.as_ref(), keyboard::Key::Character("w" | "W")) {
            let cmd = if modifiers.alt() {
                CommandInvocation::new("painter.doc.closeAll", serde_json::json!({}))
            } else {
                CommandInvocation::new("painter.doc.close", serde_json::json!({}))
            };
            return Some(self.dispatch_resolved_shortcut(cmd));
        }
        None
    }

    fn handle_tab_shortcut(&mut self, modifiers: keyboard::Modifiers) -> Task<PainterMsg> {
        if modifiers.command() {
            let tabs = &self.snapshot.doc_tabs.tabs;
            if !tabs.is_empty() {
                let target_id = if let Some(idx) = tabs.iter().position(|t| t.active) {
                    let next =
                        if modifiers.shift() { (idx + tabs.len() - 1) % tabs.len() } else { (idx + 1) % tabs.len() };
                    tabs[next].id
                } else if modifiers.shift() {
                    tabs[tabs.len() - 1].id
                } else {
                    tabs[0].id
                };
                self.exec(
                    "key.ctrl_tab",
                    CommandInvocation::new("painter.doc.select", serde_json::json!({ "id": target_id })),
                );
            }
        } else if !self.snapshot.splash_open && !modifiers.alt() && !modifiers.shift() {
            self.exec("key.tab", CommandInvocation::new("painter.view.canvasOnly", serde_json::json!({})));
        }
        Task::none()
    }

    fn handle_f5_shortcut(&mut self, modifiers: keyboard::Modifiers) -> Task<PainterMsg> {
        if modifiers.shift() && !modifiers.alt() && !modifiers.command() {
            self.exec("key.fill", CommandInvocation::new("painter.dialog.edit.fill", serde_json::json!({})));
        } else {
            self.exec(
                "key.f5.brush_settings",
                CommandInvocation::new(
                    "painter.view.toggleSidebarFlyout",
                    serde_json::json!({ "id": "brush_settings" }),
                ),
            );
        }
        Task::none()
    }

    fn handle_modal_shortcut(
        &mut self,
        key: &keyboard::Key,
        modifiers: keyboard::Modifiers,
    ) -> Option<Task<PainterMsg>> {
        if self.size_dialog.is_some() {
            if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
                return Some(self.handle_size_dialog_event(crate::components::size_dialog::SizeDialogMsg::Cancel));
            }
            if matches!(key, keyboard::Key::Named(keyboard::key::Named::Enter))
                && !modifiers.shift()
                && !modifiers.alt()
                && !modifiers.command()
            {
                return Some(self.handle_size_dialog_event(crate::components::size_dialog::SizeDialogMsg::Ok));
            }
            return Some(Task::none());
        }
        if let Some(dlg) = self.snapshot.ui_dialog.as_ref() {
            if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
                self.pending_dialog_preview = None;
                let id = dlg.id;
                self.exec(
                    "ui_dialog.esc",
                    CommandInvocation::new("ui.dialog.cancel", serde_json::json!({ "dialog_id": id })),
                );
                return Some(self.follow_up_unsaved_close());
            }
            if matches!(key, keyboard::Key::Named(keyboard::key::Named::Enter))
                && !modifiers.shift()
                && !modifiers.alt()
                && !modifiers.command()
                && dlg.right_buttons.iter().any(|b| b.id == "confirm")
            {
                self.pending_dialog_preview = None;
                let id = dlg.id;
                self.exec(
                    "ui_dialog.enter",
                    CommandInvocation::new("ui.dialog.confirm", serde_json::json!({ "dialog_id": id })),
                );
                return Some(self.follow_up_unsaved_close());
            }
            return Some(Task::none());
        }
        if self.handle_picker_shortcut(key, modifiers) {
            return Some(Task::none());
        }
        if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape))
            && self.snapshot.right_sidebar.active_flyout_id.is_some()
            && (!self.snapshot.right_sidebar.floating || !self.snapshot.right_sidebar.pinned)
        {
            self.exec(
                "sidebar.flyout.esc",
                CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({})),
            );
            return Some(Task::none());
        }
        None
    }

    fn handle_picker_shortcut(&mut self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        let Some(picker) = self.snapshot.color_picker.as_ref() else { return false };
        let id = picker.dialog_id;
        if let keyboard::Key::Named(named) = key {
            match named {
                keyboard::key::Named::Escape if modifiers.alt() => {
                    self.exec(
                        "picker.reset",
                        CommandInvocation::new("ui.dialog.reset", serde_json::json!({ "dialog_id": id })),
                    );
                }
                keyboard::key::Named::Escape => {
                    self.exec(
                        "picker.cancel",
                        CommandInvocation::new("ui.dialog.cancel", serde_json::json!({ "dialog_id": id })),
                    );
                }
                keyboard::key::Named::Enter => {
                    self.exec(
                        "picker.confirm",
                        CommandInvocation::new("ui.dialog.confirm", serde_json::json!({ "dialog_id": id })),
                    );
                }
                _ => {}
            }
        }
        true
    }

    fn handle_geometry_key(&mut self, key: &keyboard::Key) -> bool {
        if !self.geometry_points.is_empty() {
            match key {
                keyboard::Key::Named(keyboard::key::Named::Escape) => {
                    self.geometry_points.clear();
                    return true;
                }
                keyboard::Key::Named(keyboard::key::Named::Enter)
                    if self.snapshot.geometry
                        == photon_painter_engine::painter::raster_geometry::Geometry::Polyline =>
                {
                    self.commit_geometry();
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    pub(crate) fn handle_key_shortcut(
        &mut self,
        key: keyboard::Key,
        modifiers: keyboard::Modifiers,
    ) -> Task<PainterMsg> {
        if self.system_dialogs.is_open() {
            return Task::none();
        }
        if self.handle_refine_shortcut(&key, modifiers) {
            return Task::none();
        }
        if let Some(task) = self.handle_modal_shortcut(&key, modifiers) {
            return task;
        }
        if self.snapshot.new_doc_dialog.is_some() {
            if let keyboard::Key::Named(named) = key {
                match named {
                    keyboard::key::Named::Escape => {
                        self.exec(
                            "new_doc.esc",
                            CommandInvocation::new("painter.newDocDialog.close", serde_json::json!({})),
                        );
                    }
                    keyboard::key::Named::Enter => {
                        self.exec(
                            "new_doc.enter",
                            CommandInvocation::new("painter.newDocDialog.confirm", serde_json::json!({})),
                        );
                    }
                    _ => {}
                }
            }
            return Task::none();
        }
        if self.renaming_layer.is_some() {
            if let keyboard::Key::Named(named) = key {
                match named {
                    keyboard::key::Named::Escape => {
                        self.renaming_layer = None;
                        self.refresh_snapshot();
                    }
                    keyboard::key::Named::Enter => {
                        let _ = self.handle_studio_event(photon_painter_ui_iced_kit::StudioEvent::LayerRenameCommit);
                    }
                    _ => {}
                }
            }
            return Task::none();
        }
        if self.snapshot.inline_text.is_some() {
            if let keyboard::Key::Named(named) = key {
                match named {
                    keyboard::key::Named::Escape => {
                        self.exec(
                            "inline_text.esc",
                            CommandInvocation::new("painter.text.inline.cancel", serde_json::json!({})),
                        );
                    }
                    keyboard::key::Named::Enter if modifiers.command() => {
                        let body = self.inline_text_content.text();
                        self.exec(
                            "inline_text.commit",
                            CommandInvocation::new("painter.text.inline.commit", serde_json::json!({ "body": body })),
                        );
                    }
                    _ => {}
                }
            }
            return Task::none();
        }
        if self.handle_geometry_key(&key)
            || self.handle_magnetic_shortcut(&key, modifiers)
            || self.handle_object_shortcut(&key, modifiers)
        {
            return Task::none();
        }
        if let keyboard::Key::Named(named) = key {
            match named {
                keyboard::key::Named::F5 => return self.handle_f5_shortcut(modifiers),
                keyboard::key::Named::Escape => {
                    if self.gradient_editor.is_some() {
                        self.handle_gradient_editor_event(
                            &photon_painter_ui_iced_kit::StudioEvent::GradientEditorCancel,
                        );
                        return Task::none();
                    }
                    if self.cancel_gradient_drag_box() || self.cancel_gradient_widget_drag() {
                        return Task::none();
                    }
                    if self.snapshot.canvas_only
                        && self.snapshot.transform_overlay.is_none()
                        && self.snapshot.pen_knots.is_empty()
                        && self.lasso_draft.points.is_empty()
                        && !self.magnetic_lasso.is_active()
                    {
                        self.exec(
                            "key.esc.canvas_only",
                            CommandInvocation::new("painter.view.canvasOnly", serde_json::json!({ "enabled": false })),
                        );
                        return Task::none();
                    }
                    self.handle_escape_shortcut();
                    return Task::none();
                }
                keyboard::key::Named::Enter => {
                    if self.gradient_editor.is_some() {
                        self.handle_gradient_editor_event(
                            &photon_painter_ui_iced_kit::StudioEvent::GradientEditorConfirm,
                        );
                        return Task::none();
                    }
                    if self.gradient_canvas_drag.is_some() {
                        self.commit_gradient_widget_drag();
                        return Task::none();
                    }
                    if self.snapshot.transform_overlay.is_some() {
                        self.transform_drag = None;
                        self.transform_interactive_cpu = false;
                        self.exec(
                            "transform.commit",
                            CommandInvocation::new("painter.transform.commit", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    if self.snapshot.has_floating_selection {
                        self.exec(
                            "key.float.drop",
                            CommandInvocation::new("painter.select.drop", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    if self.crop_draft.is_some() {
                        self.commit_active_crop();
                    } else if self.snapshot.active_tool == PainterTool::Lasso
                        && self.snapshot.lasso_mode == LassoMode::Polygonal
                        && self.lasso_draft.points.len() >= 3
                    {
                        let draft = std::mem::take(&mut self.lasso_draft);
                        self.exec("lasso.commit", self.lasso_invocation(draft.points, draft.op));
                    } else if self.snapshot.pen_knots.len() >= 2 {
                        self.dragging_pen_handle = false;
                        self.pen_options_dirty = false;
                        let curve = self.snapshot.active_tool == PainterTool::CurvaturePen;
                        let invocation = if modifiers.shift() {
                            CommandInvocation::new(
                                "painter.pen.close",
                                serde_json::json!({ "closed": true, "curve": curve }),
                            )
                        } else {
                            CommandInvocation::new("painter.pen.finishOpen", serde_json::json!({ "curve": curve }))
                        };
                        self.exec("pen.commit", invocation);
                    }
                    return Task::none();
                }
                keyboard::key::Named::Delete | keyboard::key::Named::Backspace => {
                    self.handle_delete_shortcut(modifiers);
                    return Task::none();
                }
                keyboard::key::Named::F6 if !self.snapshot.splash_open => {
                    return self.handle_f6_shortcut(modifiers);
                }
                keyboard::key::Named::F7 if !self.snapshot.splash_open => {
                    self.exec("key.f7", CommandInvocation::new("painter.view.toggleSidebar", serde_json::json!({})));
                    return Task::none();
                }
                keyboard::key::Named::Tab if !self.snapshot.splash_open || modifiers.command() => {
                    return self.handle_tab_shortcut(modifiers);
                }
                keyboard::key::Named::ArrowUp
                | keyboard::key::Named::ArrowDown
                | keyboard::key::Named::ArrowLeft
                | keyboard::key::Named::ArrowRight
                    if !self.snapshot.splash_open && self.snapshot.active_doc.is_some() =>
                {
                    let (ux, uy) = match named {
                        keyboard::key::Named::ArrowLeft => (-1.0, 0.0),
                        keyboard::key::Named::ArrowRight => (1.0, 0.0),
                        keyboard::key::Named::ArrowUp => (0.0, -1.0),
                        keyboard::key::Named::ArrowDown => (0.0, 1.0),
                        _ => (0.0, 0.0),
                    };
                    self.handle_arrow_nudge(ux, uy, modifiers);
                    return Task::none();
                }
                _ => {}
            }
        }
        if let Some(task) = self.try_jump_tab_shortcut(&key, modifiers) {
            return task;
        }
        if let Some(task) = self.try_close_doc_shortcut(&key, modifiers) {
            return task;
        }
        let doc_visible = self.snapshot.active_doc.is_some() && !self.snapshot.splash_open;
        if let Some(cmd) = resolve_custom_shortcut(&key, modifiers, &self.snapshot.shortcut_overrides, doc_visible) {
            return self.dispatch_resolved_shortcut(cmd);
        }
        let scheme = self.snapshot.canvas_control_scheme;
        if let Some(cmd) = shortcut_for_tool(
            &key,
            modifiers,
            doc_visible,
            self.snapshot.splash_open,
            scheme,
            self.snapshot.active_tool,
        ) {
            return self.dispatch_resolved_shortcut(cmd);
        }
        Task::none()
    }

    fn handle_delete_shortcut(&mut self, modifiers: keyboard::Modifiers) {
        if self.snapshot.splash_open {
            return;
        }
        if self.snapshot.active_doc.is_some() && !modifiers.shift() && (modifiers.alt() ^ modifiers.command()) {
            let source = if modifiers.alt() { "fg" } else { "bg" };
            self.exec("key.fill", CommandInvocation::new("painter.edit.fill", serde_json::json!({ "source": source })));
            return;
        }
        let path_nodes_selected =
            matches!(self.snapshot.active_tool, PainterTool::PathSelect | PainterTool::DirectSelect)
                && self.snapshot.canvas_control_scheme.path_delete_removes_nodes()
                && (self.snapshot.selected_path_node.is_some()
                    || self
                        .session
                        .lock()
                        .ok()
                        .and_then(|g| g.slot::<PainterState>().ok().map(|ws| !ws.selected_path_nodes.is_empty()))
                        .unwrap_or(false));
        if path_nodes_selected {
            self.exec("key.delete.path_node", CommandInvocation::new("painter.path.deleteNode", serde_json::json!({})));
        } else if !self.snapshot.pen_knots.is_empty() {
            self.dragging_pen_handle = false;
            self.last_pen_click = None;
            let prev_len = self.snapshot.pen_knots.len();
            self.exec_pen_hot_path(
                "key.backspace.pen",
                CommandInvocation::new("painter.pen.popPoint", serde_json::json!({})),
            );
            if prev_len <= 2 {
                self.pen_options_dirty = false;
                self.refresh_snapshot();
            }
        } else if self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection) {
            self.exec("key.delete", CommandInvocation::new("painter.select.delete", serde_json::json!({})));
        }
    }

    fn handle_escape_shortcut(&mut self) {
        if self.close_toolbar_popover() {
            return;
        }
        if self.snapshot.active_tool == PainterTool::DirectSelect
            && self.snapshot.path_edit_mode != photon_painter_engine::painter::PathEditSubMode::Select
        {
            self.exec(
                "key.escape.path_mode",
                CommandInvocation::new("painter.path.setEditMode", serde_json::json!({ "mode": "select" })),
            );
            return;
        }
        if self.snapshot.transform_overlay.is_some() {
            self.transform_drag = None;
            self.transform_interactive_cpu = false;
            self.exec(
                "key.escape.transform",
                CommandInvocation::new("painter.transform.cancel", serde_json::json!({})),
            );
        } else if self.painting {
            self.painting = false;
            self.exec("key.escape", CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})));
        } else if self.retouching {
            self.retouching = false;
            self.exec("key.escape.retouch", CommandInvocation::new("painter.retouch.cancel", serde_json::json!({})));
        } else if self.rotating_view || self.snapshot.active_tool == PainterTool::RotateView {
            self.rotating_view = false;
            self.exec("key.escape.rotate", CommandInvocation::new("painter.view.rotate.reset", serde_json::json!({})));
        } else if self.bending_path_segment {
            self.bending_path_segment = false;
            self.last_path_step_at = None;
            self.exec(
                "key.escape.path_bend",
                CommandInvocation::new("painter.path.bendSegmentCancel", serde_json::json!({})),
            );
        } else if self.moving_path_nodes {
            self.moving_path_nodes = false;
            self.last_path_step_at = None;
            self.exec(
                "key.escape.path_multi",
                CommandInvocation::new("painter.path.moveNodesCancel", serde_json::json!({})),
            );
        } else if self.editing_path_node {
            self.editing_path_node = false;
            self.path_edit_force_break = false;
            self.exec(
                "key.escape.path_node",
                CommandInvocation::new("painter.path.moveNodeCancel", serde_json::json!({})),
            );
        } else if !self.vector_brush_draft.is_empty() || self.width_drag.is_some() || self.vector_erasing {
            self.vector_brush_draft.clear();
            self.vector_brush_last_move = None;
            self.width_drag = None;
            self.vector_erasing = false;
        } else if self.moving_selection_float || self.snapshot.has_floating_selection {
            self.moving_selection_float = false;
            self.move_start_doc_pos = None;
            self.move_float_copy = false;
            self.temp_move_cmd = false;
            self.exec("key.escape.float", CommandInvocation::new("painter.select.floatCancel", serde_json::json!({})));
        } else if self.moving_selection_outline || self.selection_outline_start_doc_pos.is_some() {
            self.moving_selection_outline = false;
            self.selection_outline_start_doc_pos = None;
            self.exec(
                "key.escape.outline",
                CommandInvocation::new("painter.select.outlineMoveCancel", serde_json::json!({})),
            );
        } else if self.moving_layer || self.move_start_doc_pos.is_some() {
            self.moving_layer = false;
            self.move_start_doc_pos = None;
            self.temp_move_cmd = false;
            self.exec("key.escape.move", CommandInvocation::new("painter.layer.moveCancel", serde_json::json!({})));
        } else if !self.snapshot.pen_knots.is_empty() {
            self.dragging_pen_handle = false;
            self.pen_options_dirty = false;
            self.last_pen_click = None;
            self.exec("key.escape.pen", CommandInvocation::new("painter.pen.cancel", serde_json::json!({})));
        } else if self.magnetic_lasso.is_active() {
            self.magnetic_lasso = Default::default();
        } else if self.drag_box.is_some()
            || !self.lasso_draft.points.is_empty()
            || !self.quick_select_draft.points.is_empty()
            || self.crop_draft.is_some()
        {
            let had_crop = self.crop_draft.take().is_some();
            self.crop_drag = None;
            self.last_crop_click = None;
            self.drag_box = None;
            self.lasso_draft.clear();
            self.quick_select_draft.clear();
            if had_crop {
                self.exec(
                    "key.escape.crop",
                    CommandInvocation::new("painter.crop.set", serde_json::json!({ "clear": true })),
                );
            }
        } else if self.renaming_layer.is_some() {
            self.renaming_layer = None;
            self.refresh_snapshot();
        } else if self.brush_picker_anchor.is_some() || self.snapshot.popup_palette_open {
            self.brush_picker_anchor = None;
            self.snapshot.brush_picker_anchor = None;
            if self.snapshot.popup_palette_open {
                self.exec(
                    "key.esc.popup_palette",
                    CommandInvocation::new("painter.view.popupPalette", serde_json::json!({ "open": false })),
                );
            }
        } else if self.open_tool_flyout_id.is_some() {
            self.open_tool_flyout_id = None;
            self.open_tool_flyout_anchor = None;
            self.refresh_snapshot();
        } else if self.open_menu_id.is_some() || self.tab_context_menu.is_some() || self.layer_context_menu.is_some() {
            self.open_menu_id = None;
            self.hovered_submenu_id = None;
            self.tab_context_menu = None;
            self.layer_context_menu = None;
            self.refresh_snapshot();
        }
    }

    fn handle_object_shortcut(&mut self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        if self.object_tool_active()
            && !modifiers.command()
            && !modifiers.alt()
            && matches!(key.as_ref(), keyboard::Key::Character("n" | "N"))
        {
            self.exec(
                "object.show_all",
                CommandInvocation::new(
                    "painter.select.options.set",
                    serde_json::json!({ "object_show_all": !self.snapshot.object_show_all }),
                ),
            );
            return true;
        }
        false
    }

    fn handle_arrow_nudge(&mut self, ux: f64, uy: f64, mods: keyboard::Modifiers) {
        let stage_size = self.last_stage_size.unwrap_or(iced::Size::new(1.0, 1.0));
        let zoom = f64::from(self.effective_zoom(stage_size)).max(0.05);
        let step = if mods.shift() { 10.0 } else { (1.0 / zoom).floor().max(1.0) };
        let dx = ux * step;
        let dy = uy * step;
        if matches!(self.snapshot.active_tool, PainterTool::PathSelect | PainterTool::DirectSelect)
            && self.snapshot.canvas_control_scheme.path_arrow_nudges_nodes()
            && (self.snapshot.selected_path_node.is_some()
                || self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| !ws.selected_path_nodes.is_empty()))
                    .unwrap_or(false))
        {
            self.exec(
                "key.nudge.path_nodes",
                CommandInvocation::new("painter.path.nudgeSelected", serde_json::json!({ "dx": dx, "dy": dy })),
            );
            return;
        }
        let is_move = self.snapshot.active_tool == PainterTool::Move || mods.command();
        if is_move {
            if self.active_doc_has_selection_float() {
                self.exec(
                    "key.nudge.float",
                    CommandInvocation::new(
                        "painter.select.float",
                        serde_json::json!({ "dx": dx, "dy": dy, "copy": mods.alt() && !self.snapshot.has_floating_selection }),
                    ),
                );
            } else {
                self.exec(
                    "key.nudge.layer",
                    CommandInvocation::new("painter.layer.move", serde_json::json!({ "dx": dx, "dy": dy })),
                );
            }
        } else if matches!(
            self.snapshot.active_tool,
            PainterTool::MarqueeRect | PainterTool::Lasso | PainterTool::QuickSelect | PainterTool::SelectionBrush
        ) && self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection)
        {
            self.exec(
                "key.nudge.selection",
                CommandInvocation::new("painter.select.translate", serde_json::json!({ "dx": dx, "dy": dy })),
            );
        }
    }
}

/// Resolves logical `key` with a `physical_key` fallback so shortcuts stay reliable under
/// Vietnamese IME (Telex/VNI), non-US keyboard layouts, shifted symbol combos, and numpad keys.
pub(crate) fn resolve_shortcut_key(
    key: &keyboard::Key,
    physical: keyboard::key::Physical,
    mods: keyboard::Modifiers,
) -> keyboard::Key {
    if matches!(key, keyboard::Key::Named(_)) {
        return key.clone();
    }
    let physical_resolved = match physical {
        keyboard::key::Physical::Code(code) => physical_code_to_key(code),
        keyboard::key::Physical::Unidentified(_) => None,
    };
    let is_ascii_letter =
        matches!(key, keyboard::Key::Character(s) if s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphabetic()));
    let is_ascii_shortcut =
        matches!(key, keyboard::Key::Character(s) if s.len() == 1 && s.bytes().all(|b| b.is_ascii_graphic()));
    if mods.command()
        && !is_ascii_letter
        && let Some(phys) = physical_resolved.as_ref()
    {
        return phys.clone();
    }
    if is_ascii_shortcut { key.clone() } else { physical_resolved.unwrap_or_else(|| key.clone()) }
}

fn physical_code_to_key(code: keyboard::key::Code) -> Option<keyboard::Key> {
    use keyboard::key::{Code, Named};
    let ch = match code {
        Code::KeyA => "a",
        Code::KeyB => "b",
        Code::KeyC => "c",
        Code::KeyD => "d",
        Code::KeyE => "e",
        Code::KeyF => "f",
        Code::KeyG => "g",
        Code::KeyH => "h",
        Code::KeyI => "i",
        Code::KeyJ => "j",
        Code::KeyK => "k",
        Code::KeyL => "l",
        Code::KeyM => "m",
        Code::KeyN => "n",
        Code::KeyO => "o",
        Code::KeyP => "p",
        Code::KeyQ => "q",
        Code::KeyR => "r",
        Code::KeyS => "s",
        Code::KeyT => "t",
        Code::KeyU => "u",
        Code::KeyV => "v",
        Code::KeyW => "w",
        Code::KeyX => "x",
        Code::KeyY => "y",
        Code::KeyZ => "z",
        Code::Digit0 | Code::Numpad0 => "0",
        Code::Digit1 | Code::Numpad1 => "1",
        Code::Digit2 | Code::Numpad2 => "2",
        Code::Digit3 | Code::Numpad3 => "3",
        Code::Digit4 | Code::Numpad4 => "4",
        Code::Digit5 | Code::Numpad5 => "5",
        Code::Digit6 | Code::Numpad6 => "6",
        Code::Digit7 | Code::Numpad7 => "7",
        Code::Digit8 | Code::Numpad8 => "8",
        Code::Digit9 | Code::Numpad9 => "9",
        Code::BracketLeft => "[",
        Code::BracketRight => "]",
        Code::Equal | Code::NumpadAdd => "+",
        Code::Minus | Code::NumpadSubtract => "-",
        Code::Backslash => "\\",
        Code::Semicolon => ";",
        Code::Slash => "/",
        Code::Comma => ",",
        Code::Period => ".",
        Code::Tab => return Some(keyboard::Key::Named(Named::Tab)),
        Code::Space => return Some(keyboard::Key::Named(Named::Space)),
        Code::Enter | Code::NumpadEnter => return Some(keyboard::Key::Named(Named::Enter)),
        Code::Escape => return Some(keyboard::Key::Named(Named::Escape)),
        Code::Backspace => return Some(keyboard::Key::Named(Named::Backspace)),
        Code::Delete => return Some(keyboard::Key::Named(Named::Delete)),
        Code::F5 => return Some(keyboard::Key::Named(Named::F5)),
        Code::F6 => return Some(keyboard::Key::Named(Named::F6)),
        Code::F7 => return Some(keyboard::Key::Named(Named::F7)),
        Code::ArrowUp => return Some(keyboard::Key::Named(Named::ArrowUp)),
        Code::ArrowDown => return Some(keyboard::Key::Named(Named::ArrowDown)),
        Code::ArrowLeft => return Some(keyboard::Key::Named(Named::ArrowLeft)),
        Code::ArrowRight => return Some(keyboard::Key::Named(Named::ArrowRight)),
        _ => return None,
    };
    Some(keyboard::Key::Character(ch.into()))
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn shortcut_command(
    key: &keyboard::Key,
    mods: keyboard::Modifiers,
    has_doc: bool,
    splash_open: bool,
) -> Option<CommandInvocation> {
    shortcut_command_with_mode(key, mods, has_doc, splash_open, false)
}

pub(crate) fn shortcut_command_with_mode(
    key: &keyboard::Key,
    mods: keyboard::Modifiers,
    has_doc: bool,
    splash_open: bool,
    krita_mode: bool,
) -> Option<CommandInvocation> {
    let scheme = if krita_mode {
        photon_painter_engine::CanvasControlScheme::Krita
    } else {
        photon_painter_engine::CanvasControlScheme::Photoshop
    };
    shortcut_command_with_scheme(key, mods, has_doc, splash_open, scheme)
}

fn view_or_opacity_shortcut(
    ch: &str,
    mods: keyboard::Modifiers,
    has_doc: bool,
    scheme: photon_painter_engine::CanvasControlScheme,
) -> Option<CommandInvocation> {
    if scheme.krita_view_number_keys() && has_doc {
        match ch {
            "1" => return Some(CommandInvocation::new("painter.view.zoomReset", serde_json::json!({ "fit": false }))),
            "2" => return Some(CommandInvocation::new("painter.view.zoomReset", serde_json::json!({ "fit": true }))),
            "4" => {
                return Some(CommandInvocation::new(
                    "painter.view.rotate",
                    serde_json::json!({ "delta_deg": -15.0, "respect_mirror": true }),
                ));
            }
            "5" => return Some(CommandInvocation::new("painter.view.rotate.reset", serde_json::json!({}))),
            "6" => {
                return Some(CommandInvocation::new(
                    "painter.view.rotate",
                    serde_json::json!({ "delta_deg": 15.0, "respect_mirror": true }),
                ));
            }
            _ => {}
        }
    }
    if has_doc && ch == "m" {
        if scheme.m_key_mirrors_canvas() && !mods.shift() {
            return Some(CommandInvocation::new("painter.view.toggleMirror", serde_json::json!({})));
        }
        if scheme == photon_painter_engine::CanvasControlScheme::Hybrid && mods.shift() {
            return Some(CommandInvocation::new("painter.view.toggleMirror", serde_json::json!({})));
        }
    }
    if has_doc && ch == "w" {
        if scheme.w_key_toggles_wrap_around() && !mods.shift() {
            return Some(CommandInvocation::new("painter.view.toggleWrapAround", serde_json::json!({})));
        }
        if scheme == photon_painter_engine::CanvasControlScheme::Hybrid && mods.shift() {
            return Some(CommandInvocation::new("painter.view.toggleWrapAround", serde_json::json!({})));
        }
    }
    if !scheme.krita_view_number_keys() && has_doc {
        let pct = match ch {
            "1" | "!" => Some(10.0),
            "2" | "@" => Some(20.0),
            "3" | "#" => Some(30.0),
            "4" | "$" => Some(40.0),
            "5" | "%" => Some(50.0),
            "6" | "^" => Some(60.0),
            "7" | "&" => Some(70.0),
            "8" | "*" => Some(80.0),
            "9" | "(" => Some(90.0),
            "0" | ")" => Some(100.0),
            _ => None,
        };
        if let Some(val) = pct {
            let key = if mods.shift() { "flow" } else { "opacity" };
            return Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ key: val })));
        }
    }
    None
}

// Ctrl+Alt+digits also address channels. Keep that mapping outside the raster brush tools.
fn shortcut_for_tool(
    key: &keyboard::Key,
    mods: keyboard::Modifiers,
    has_doc: bool,
    splash_open: bool,
    scheme: photon_painter_engine::CanvasControlScheme,
    tool: PainterTool,
) -> Option<CommandInvocation> {
    if matches!(tool, PainterTool::Brush | PainterTool::Eraser)
        && has_doc
        && !splash_open
        && scheme.quick_brush_slot(mods.control(), mods.alt())
        && let keyboard::Key::Character(ch) = key
        && ch.len() == 1
        && let Some(n) = ch.chars().next().and_then(|c| c.to_digit(10))
    {
        return Some(CommandInvocation::new(
            "painter.brushes.slot",
            serde_json::json!({"slot":if n==0{10}else{n},"action":if mods.shift(){"assign"}else{"select"}}),
        ));
    }
    shortcut_command_with_scheme(key, mods, has_doc, splash_open, scheme)
}

pub(crate) fn shortcut_command_with_scheme(
    key: &keyboard::Key,
    mods: keyboard::Modifiers,
    has_doc: bool,
    splash_open: bool,
    scheme: photon_painter_engine::CanvasControlScheme,
) -> Option<CommandInvocation> {
    let ch = match key.as_ref() {
        keyboard::Key::Character(c) => c.to_ascii_lowercase(),
        _ => return None,
    };
    if mods.command() {
        return command_modifier_shortcut(ch.as_str(), mods, has_doc);
    }
    if splash_open {
        return None;
    }
    // PhotoCraft #4911: Alt+Shift+, / Alt+Shift+. rotate canvas view by ±15° (respecting mirror).
    if mods.alt() && mods.shift() && has_doc {
        return match ch.as_str() {
            "," | "<" => Some(CommandInvocation::new(
                "painter.view.rotate",
                serde_json::json!({ "delta_deg": -15.0, "respect_mirror": true }),
            )),
            "." | ">" => Some(CommandInvocation::new(
                "painter.view.rotate",
                serde_json::json!({ "delta_deg": 15.0, "respect_mirror": true }),
            )),
            _ => None,
        };
    }
    if mods.alt() {
        if has_doc && !mods.shift() && ch == "z" {
            return Some(CommandInvocation::new("painter.layer.selectionUndo", serde_json::json!({})));
        }
        return None;
    }
    if let Some(cmd) = view_or_opacity_shortcut(&ch, mods, has_doc, scheme) {
        return Some(cmd);
    }
    match ch.as_str() {
        "[" | "{" if mods.shift() => {
            Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "delta_hardness": -10.0 })))
        }
        "]" | "}" if mods.shift() => {
            Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "delta_hardness": 10.0 })))
        }
        "[" => Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "scale_size": 0.909 }))),
        "]" => Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "scale_size": 1.1 }))),
        "/" if has_doc && !mods.shift() => {
            Some(CommandInvocation::new("painter.layer.toggleLockAlpha", serde_json::json!({})))
        }
        "x" => Some(CommandInvocation::new("painter.colors.swap", serde_json::json!({}))),
        "d" => Some(CommandInvocation::new("painter.colors.reset", serde_json::json!({}))),
        "q" => Some(CommandInvocation::new("painter.select.quick_mask.toggle", serde_json::json!({}))),
        "f" => Some(CommandInvocation::new("painter.view.cycleScreenMode", serde_json::json!({}))),
        "v" if has_doc && scheme.v_draws_brush_line() && !mods.shift() => {
            Some(CommandInvocation::new("painter.brush.geometry", serde_json::json!({"kind":"line"})))
        }
        "v" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" }))),
        "m" | "l" | "w" | "o" if mods.shift() => {
            let tool = match ch.as_str() {
                "m" => "marquee_rect",
                "l" => "lasso",
                "w" => "quick_select",
                _ => "dodge",
            };
            Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": tool, "cycle": true })))
        }
        "m" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "marquee_rect" }))),
        "l" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "lasso" }))),
        "w" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "quick_select" }))),
        "c" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "crop" }))),
        "j" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "spot_healing" }))),
        "b" if mods.shift() => {
            Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "brush", "cycle": true })))
        }
        "b" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "brush" }))),
        "s" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "clone_stamp" }))),
        "e" if scheme.e_key_toggles_eraser_mode() => {
            Some(CommandInvocation::new("painter.brush.toggleEraserMode", serde_json::json!({})))
        }
        "e" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "eraser" }))),
        "g" if mods.shift() => {
            Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "gradient" })))
        }
        "g" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "fill_bucket" }))),
        "o" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "dodge" }))),
        "i" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "eyedropper" }))),
        "p" if mods.shift() => {
            Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "pen", "cycle": true })))
        }
        "p" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "pen" }))),
        "t" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "type" }))),
        "a" if mods.shift() => Some(CommandInvocation::new(
            "painter.tool.select",
            serde_json::json!({ "tool": "path_select", "cycle": true }),
        )),
        "a" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "path_select" }))),
        "u" if mods.shift() => {
            Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "shape", "cycle": true })))
        }
        "u" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "shape" }))),
        "h" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "hand" }))),
        "r" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "rotate_view" }))),
        "z" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "zoom" }))),
        _ => None,
    }
}

pub(crate) fn command_modifier_shortcut(
    ch: &str,
    mods: keyboard::Modifiers,
    has_doc: bool,
) -> Option<CommandInvocation> {
    let shift = mods.shift();
    let alt = mods.alt();
    let global = match ch {
        "n" if !shift && alt => Some(("painter.doc.newFromClipboard", serde_json::json!({}))),
        "n" if !shift && !alt => Some(("painter.newDocDialog.open", serde_json::json!({}))),
        "o" => Some(("painter.dialog.open", serde_json::json!({}))),
        "k" => Some(("settings.open", serde_json::json!({}))),
        _ => None,
    };
    let (id, params) = if let Some(pair) = global {
        pair
    } else if has_doc {
        doc_modifier_shortcut(ch, shift, alt)?
    } else {
        return None;
    };
    Some(CommandInvocation::new(id, params))
}

fn doc_modifier_shortcut(ch: &str, shift: bool, alt: bool) -> Option<(&'static str, serde_json::Value)> {
    let pair = match (ch, shift, alt) {
        ("z", true, _) => ("engine.history.redo", serde_json::json!({})),
        ("z", _, _) => ("engine.history.undo", serde_json::json!({})),
        ("y", _, _) => ("engine.history.redo", serde_json::json!({})),
        ("r", false, false) => ("painter.view.toggleRulers", serde_json::json!({})),
        ("n", true, _) => ("painter.layer.add", serde_json::json!({})),
        ("w", _, true) => ("painter.doc.closeAll", serde_json::json!({})),
        ("w", _, _) => ("painter.doc.close", serde_json::json!({})),
        ("s", true, _) => ("painter.dialog.export", serde_json::json!({})),
        ("s", _, _) => ("painter.doc.save", serde_json::json!({})),
        ("+" | "=", _, _) => ("painter.view.zoomStep", serde_json::json!({ "delta": 120.0 })),
        ("-", _, _) => ("painter.view.zoomStep", serde_json::json!({ "delta": -120.0 })),
        ("0", _, _) => ("painter.view.zoomReset", serde_json::json!({ "fit": true })),
        ("1", _, _) => ("painter.view.zoomReset", serde_json::json!({ "fit": false })),
        ("2", _, true) => ("painter.select.load_from_channel", serde_json::json!({ "source": "composite" })),
        ("2", _, _) => ("painter.channels.target", serde_json::json!({ "target": "composite" })),
        ("3", _, _) => ("painter.channels.target", serde_json::json!({ "target": "r" })),
        ("4", _, _) => ("painter.channels.target", serde_json::json!({ "target": "g" })),
        ("5", _, _) => ("painter.channels.target", serde_json::json!({ "target": "b" })),
        ("6", _, _) => ("painter.channels.target", serde_json::json!({ "target": "alpha", "index": 0 })),
        ("7", _, _) => ("painter.channels.target", serde_json::json!({ "target": "alpha", "index": 1 })),
        ("8", _, _) => ("painter.channels.target", serde_json::json!({ "target": "alpha", "index": 2 })),
        ("9", _, _) => ("painter.channels.target", serde_json::json!({ "target": "alpha", "index": 3 })),
        ("\\", _, _) => ("painter.channels.target", serde_json::json!({ "target": "mask" })),
        ("h", false, false) => ("painter.view.toggleSelectionEdges", serde_json::json!({})),
        ("a", true, false) => ("painter.filter.cameraRaw.open", serde_json::json!({})),
        ("a", _, _) => ("painter.select.all", serde_json::json!({})),
        ("d", true, false) => ("painter.select.reselect", serde_json::json!({})),
        ("d", _, _) => ("painter.select.deselect", serde_json::json!({})),
        ("j", _, _) => ("painter.layer.duplicate", serde_json::json!({})),
        ("e", true, _) => ("painter.layer.mergeVisible", serde_json::json!({})),
        ("e", _, _) => ("painter.layer.mergeDown", serde_json::json!({})),
        ("g", _, true) => ("painter.layer.toggleClippingMask", serde_json::json!({})),
        ("g", true, _) => ("painter.layer.ungroup", serde_json::json!({})),
        ("g", _, _) => ("painter.layer.group", serde_json::json!({})),
        ("r", false, true) => ("painter.dialog.select.refineEdge", serde_json::json!({})),
        ("i", _, true) => ("painter.dialog.imageSize", serde_json::json!({})),
        ("i", true, _) => ("painter.select.invert", serde_json::json!({})),
        ("i", _, _) => ("painter.adjust.invert", serde_json::json!({})),
        ("b", true, true) => ("painter.dialog.blackAndWhite", serde_json::json!({})),
        ("b", true, false) => ("painter.adjust.autoColor", serde_json::json!({})),
        ("b", false, false) => ("painter.dialog.colorBalance", serde_json::json!({})),
        ("f", false, false) => ("painter.filter.repeatLast", serde_json::json!({})),
        ("l", true, true) => ("painter.adjust.autoContrast", serde_json::json!({})),
        ("l", true, false) => ("painter.adjust.autoTone", serde_json::json!({})),
        ("l", _, _) => ("painter.dialog.levels", serde_json::json!({})),
        ("m", _, _) => ("painter.dialog.curves", serde_json::json!({})),
        ("]" | "}", true, false) => ("painter.layer.reorder", serde_json::json!({ "direction": "top" })),
        ("[" | "{", true, false) => ("painter.layer.reorder", serde_json::json!({ "direction": "bottom" })),
        ("]", false, false) => ("painter.layer.reorder", serde_json::json!({ "direction": "up" })),
        ("[", false, false) => ("painter.layer.reorder", serde_json::json!({ "direction": "down" })),
        (";" | ":", true, false) => ("painter.view.toggleSnap", serde_json::json!({})),
        (";", false, true) => ("painter.guides.toggleLock", serde_json::json!({})),
        (";", false, false) => ("painter.view.toggleGuides", serde_json::json!({})),
        ("u", true, _) => ("painter.adjust.desaturate", serde_json::json!({})),
        ("u", _, _) => ("painter.dialog.hueSaturation", serde_json::json!({})),
        ("c", _, true) => ("painter.dialog.canvasSize", serde_json::json!({})),
        ("c", true, false) => ("painter.edit.copyMerged", serde_json::json!({})),
        ("c", _, _) => ("painter.edit.copy", serde_json::json!({})),
        ("x", true, false) => ("painter.filter.liquify.open", serde_json::json!({})),
        ("x", _, _) => ("painter.edit.cut", serde_json::json!({})),
        ("v", true, false) => ("painter.edit.pasteInPlace", serde_json::json!({})),
        ("v", _, _) => ("painter.edit.paste", serde_json::json!({})),
        ("t", _, _) => ("painter.transform.begin", serde_json::json!({})),
        _ => return None,
    };
    Some(pair)
}

fn iced_key_to_chord(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
) -> Option<photon_painter_engine::ShortcutChord> {
    let token = match key {
        keyboard::Key::Character(s) => {
            let mut chars = s.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            ch.to_ascii_uppercase().to_string()
        }
        keyboard::Key::Named(named) => match named {
            keyboard::key::Named::Tab => "Tab".to_string(),
            keyboard::key::Named::Space => "Space".to_string(),
            keyboard::key::Named::Enter => "Enter".to_string(),
            keyboard::key::Named::Escape => "Escape".to_string(),
            keyboard::key::Named::Delete => "Delete".to_string(),
            keyboard::key::Named::Backspace => "Backspace".to_string(),
            keyboard::key::Named::F1 => "F1".to_string(),
            keyboard::key::Named::F2 => "F2".to_string(),
            keyboard::key::Named::F3 => "F3".to_string(),
            keyboard::key::Named::F4 => "F4".to_string(),
            keyboard::key::Named::F5 => "F5".to_string(),
            keyboard::key::Named::F6 => "F6".to_string(),
            keyboard::key::Named::F7 => "F7".to_string(),
            keyboard::key::Named::F8 => "F8".to_string(),
            keyboard::key::Named::F9 => "F9".to_string(),
            keyboard::key::Named::F10 => "F10".to_string(),
            keyboard::key::Named::F11 => "F11".to_string(),
            keyboard::key::Named::F12 => "F12".to_string(),
            _ => return None,
        },
        _ => return None,
    };
    Some(photon_painter_engine::ShortcutChord {
        command: modifiers.command(),
        shift: modifiers.shift(),
        alt: modifiers.alt(),
        key: token,
    })
}

fn resolve_custom_shortcut(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    overrides: &std::collections::BTreeMap<String, String>,
    doc_visible: bool,
) -> Option<CommandInvocation> {
    if !doc_visible || overrides.is_empty() {
        return None;
    }
    let chord = iced_key_to_chord(key, modifiers)?;
    let (cmd_id, params) = photon_painter_engine::resolve_shortcut_override(overrides, &chord)?;
    Some(CommandInvocation::new(cmd_id, params))
}

#[cfg(test)]
mod shape_shortcut_tests {
    use iced::keyboard;

    use super::*;

    #[test]
    fn ten_brushes_and_geometry_scheme_matrix() {
        use photon_painter_engine::CanvasControlScheme;
        for &scheme in CanvasControlScheme::ALL {
            let resolve = |key: &str, mods| {
                shortcut_for_tool(&keyboard::Key::Character(key.into()), mods, true, false, scheme, PainterTool::Brush)
            };
            let chord = keyboard::Modifiers::CTRL | keyboard::Modifiers::ALT;
            let channel =
                shortcut_for_tool(&keyboard::Key::Character("2".into()), chord, true, false, scheme, PainterTool::Move);
            assert!(channel.is_some_and(|cmd| cmd.id == "painter.select.load_from_channel"));
            for i in 1..=10 {
                for (mods, action) in [(chord, "select"), (chord | keyboard::Modifiers::SHIFT, "assign")] {
                    let cmd = resolve(&(i % 10).to_string(), mods);
                    assert!(cmd.is_some_and(|c| c.id == "painter.brushes.slot"
                        && c.params["slot"] == i
                        && c.params["action"] == action));
                }
            }
            let v = resolve("v", keyboard::Modifiers::empty());
            if scheme == CanvasControlScheme::Krita {
                assert!(v.is_some_and(|c| c.params["kind"] == "line"));
            } else {
                assert!(v.is_some_and(|c| c.params["tool"] == "move"));
            }
            assert!(scheme.plain_geometry_press(false, false, false));
            assert!(!scheme.plain_geometry_press(true, false, false));
            assert!(!scheme.plain_geometry_press(false, true, false));
            assert!(!scheme.plain_geometry_press(false, false, true));
        }
    }
    #[test]
    fn shift_u_cycles_shape_flyout_tool() {
        let inv = shortcut_command_with_scheme(
            &keyboard::Key::Character("u".into()),
            keyboard::Modifiers::SHIFT,
            true,
            false,
            photon_painter_engine::CanvasControlScheme::Krita,
        );
        assert_eq!(inv.as_ref().map(|c| c.id.as_str()), Some("painter.tool.select"));
        assert_eq!(inv.as_ref().map(|c| &c.params["tool"]), Some(&serde_json::json!("shape")));
        assert_eq!(inv.as_ref().map(|c| &c.params["cycle"]), Some(&serde_json::json!(true)));
    }

    #[test]
    fn layer_order_guides_auto_adjust_lock_alpha_and_flow_shortcuts_resolve() {
        use photon_painter_engine::CanvasControlScheme;
        let ctrl = keyboard::Modifiers::COMMAND;
        let ctrl_shift = keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT;
        let ctrl_alt = keyboard::Modifiers::COMMAND | keyboard::Modifiers::ALT;
        let ctrl_alt_shift = ctrl_shift | keyboard::Modifiers::ALT;

        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("]".into()),
                ctrl,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| (c.id, c.params["direction"].clone())),
            Some(("painter.layer.reorder".into(), serde_json::json!("up")))
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("[".into()),
                ctrl_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| (c.id, c.params["direction"].clone())),
            Some(("painter.layer.reorder".into(), serde_json::json!("bottom")))
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("/".into()),
                keyboard::Modifiers::NONE,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.layer.toggleLockAlpha".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("l".into()),
                ctrl_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.adjust.autoTone".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("l".into()),
                ctrl_alt_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.adjust.autoContrast".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("b".into()),
                ctrl_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.adjust.autoColor".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character("b".into()),
                ctrl_alt_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.dialog.blackAndWhite".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character(";".into()),
                ctrl,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.view.toggleGuides".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character(";".into()),
                ctrl_alt,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.guides.toggleLock".into())
        );
        assert_eq!(
            shortcut_command_with_scheme(
                &keyboard::Key::Character(";".into()),
                ctrl_shift,
                true,
                false,
                CanvasControlScheme::Krita
            )
            .map(|c| c.id),
            Some("painter.view.toggleSnap".into())
        );
        // Shift+5 sets Brush Flow to 50% in Photoshop / Hybrid schemes.
        let flow = shortcut_command_with_scheme(
            &keyboard::Key::Character("5".into()),
            keyboard::Modifiers::SHIFT,
            true,
            false,
            CanvasControlScheme::Photoshop,
        );
        assert_eq!(flow.as_ref().map(|c| c.id.as_str()), Some("painter.brush.set"));
        assert_eq!(flow.as_ref().map(|c| &c.params["flow"]), Some(&serde_json::json!(50.0)));
    }

    #[test]
    fn custom_shortcut_override_takes_precedence_across_all_schemes() {
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert("shortcut.layer.inherit_alpha".to_string(), "Alt+A".to_string());
        let alt = keyboard::Modifiers::ALT;
        let cmd = resolve_custom_shortcut(&keyboard::Key::Character("a".into()), alt, &overrides, true);
        assert_eq!(cmd.as_ref().map(|c| c.id.as_str()), Some("painter.layer.setInheritAlpha"));
        assert!(resolve_custom_shortcut(&keyboard::Key::Character("a".into()), alt, &overrides, false).is_none());
    }

    #[test]
    fn e_key_toggles_eraser_mode_in_krita_and_selects_eraser_in_ps_hybrid() {
        use photon_painter_engine::CanvasControlScheme;
        let none = keyboard::Modifiers::empty();
        let krita = shortcut_command_with_scheme(
            &keyboard::Key::Character("e".into()),
            none,
            true,
            false,
            CanvasControlScheme::Krita,
        );
        assert_eq!(krita.as_ref().map(|c| c.id.as_str()), Some("painter.brush.toggleEraserMode"));
        for scheme in [CanvasControlScheme::Photoshop, CanvasControlScheme::Hybrid] {
            let cmd = shortcut_command_with_scheme(&keyboard::Key::Character("e".into()), none, true, false, scheme);
            assert_eq!(cmd.as_ref().map(|c| c.id.as_str()), Some("painter.tool.select"));
            assert_eq!(cmd.as_ref().map(|c| &c.params["tool"]), Some(&serde_json::json!("eraser")));
        }
    }
}
