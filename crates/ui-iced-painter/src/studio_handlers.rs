//! Studio chrome / tab / menu / panel event handlers.

use std::path::Path;

use iced::{Point, Task};
use photon_painter_engine::{CommandInvocation, PainterTool};
use photon_painter_system_dialog::SystemDialogKind;
use photon_painter_ui_iced_kit::StudioEvent;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::snapshot::PainterSnapshot;

fn picker_channel_params(snap: &PainterSnapshot, index: usize, value: f32) -> serde_json::Value {
    let Some(picker) = snap.color_picker.as_ref() else { return serde_json::json!({}) };
    let keys: &[&str] = match picker.active_model.as_str() {
        "hsb" => &["h", "s", "b"],
        "rgb" => &["r", "g", "b"],
        "cmyk" => &["c", "m", "y", "k"],
        "lab" => &["l", "a", "b"],
        "oklch" => &["l", "c", "h"],
        _ => &[],
    };
    if keys.is_empty() {
        return serde_json::json!({});
    }
    let mut model_values = serde_json::json!({ "model": picker.active_model.clone() });
    if let Some(obj) = model_values.as_object_mut() {
        for (i, key) in keys.iter().enumerate() {
            let v = if i == index { value } else { picker.channels.get(i).map_or(0.0, |c| c.value) };
            obj.insert((*key).to_string(), serde_json::json!(v));
        }
    }
    serde_json::json!({ "model_values": model_values })
}

impl PainterApp {
    /// Mirrors L6-only popover UI state into the snapshot without rebuilding the session view.
    pub(crate) fn sync_toolbar_popover_state(&mut self) {
        self.snapshot.apply_toolbar_popover_ui(
            self.active_toolbar_popover.clone(),
            &self.brush_popover_filter,
            &self.gradient_popover_filter,
        );
    }

    /// Closes any open toolbar popover. Returns `true` when a popover was actually dismissed.
    pub(crate) fn close_toolbar_popover(&mut self) -> bool {
        if self.active_toolbar_popover.is_none() {
            return false;
        }
        self.active_toolbar_popover = None;
        self.sync_toolbar_popover_state();
        true
    }

    /// Handles the three toolbar-popover events; returns `true` when the event was consumed.
    fn handle_toolbar_popover_event(&mut self, ev: &StudioEvent) -> bool {
        match ev {
            StudioEvent::ToggleToolbarPopover { id, anchor_x, anchor_y, anchor_h } => {
                let same = self.active_toolbar_popover.as_ref().is_some_and(|(active, _, _)| active == id);
                if same {
                    self.active_toolbar_popover = None;
                } else {
                    self.active_toolbar_popover = Some((id.clone(), Point::new(*anchor_x, *anchor_y), *anchor_h));
                    self.open_menu_id = None;
                    self.hovered_submenu_id = None;
                    self.open_tool_flyout_id = None;
                    self.open_tool_flyout_anchor = None;
                    self.tab_context_menu = None;
                    self.layer_context_menu = None;
                    self.brush_picker_anchor = None;
                    self.snapshot.open_menu_id = None;
                    self.snapshot.hovered_submenu_id = None;
                    self.snapshot.open_tool_flyout_id = None;
                    self.snapshot.open_tool_flyout_anchor = None;
                    self.snapshot.tab_context_menu = None;
                    self.snapshot.tab_context_items.clear();
                    self.snapshot.layer_context_menu = None;
                    self.snapshot.layer_context_items.clear();
                    self.snapshot.brush_picker_anchor = None;
                }
                self.sync_toolbar_popover_state();
            }
            StudioEvent::CloseToolbarPopover => {
                self.close_toolbar_popover();
            }
            StudioEvent::SetBrushPopoverFilter(query) => {
                if self.active_toolbar_popover.as_ref().is_some_and(|(id, _, _)| id == "brush.preset") {
                    self.brush_popover_filter = query.clone();
                    self.sync_toolbar_popover_state();
                }
            }
            StudioEvent::GradientPopoverSearch(query) => {
                if self.active_toolbar_popover.as_ref().is_some_and(|(id, _, _)| id == "grad.preset") {
                    self.gradient_popover_filter = query.clone();
                    self.sync_toolbar_popover_state();
                }
            }
            _ => return false,
        }
        true
    }

    fn open_doc_tab_menu_hot(&mut self, id: u64) {
        self.open_menu_id = None;
        self.hovered_submenu_id = None;
        self.snapshot.open_menu_id = None;
        self.snapshot.hovered_submenu_id = None;
        let anchor = self.window_pointer.map_or(Point::new(160.0, 96.0), |p| Point::new(p.x, p.y.max(0.0)));
        self.tab_context_menu = Some((id, anchor));
        self.snapshot.apply_tab_context(self.tab_context_menu);
        self.tab_context_menu = self.snapshot.tab_context_menu;
    }

    fn close_context_menus_hot(&mut self) {
        self.tab_context_menu = None;
        self.layer_context_menu = None;
        self.hovered_submenu_id = None;
        self.snapshot.hovered_submenu_id = None;
        self.snapshot.apply_tab_context(None);
        self.snapshot.apply_layer_context(None);
    }

    fn show_home_or_noop(&mut self) {
        self.open_menu_id = None;
        self.hovered_submenu_id = None;
        self.tab_context_menu = None;
        if self.snapshot.splash_open {
            self.snapshot.open_menu_id = None;
            self.snapshot.hovered_submenu_id = None;
            self.snapshot.apply_tab_context(None);
            return;
        }
        self.exec("tabs.home", CommandInvocation::new("painter.doc.openSplash", serde_json::json!({})));
    }

    fn exec_layer_opacity_hot(&mut self, opacity: f32) {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard
                .execute(CommandInvocation::new("painter.layer.setOpacity", serde_json::json!({ "opacity": opacity })));
            if let Ok(docs) = guard.slot::<photon_painter_engine::PainterDocumentSlot>()
                && let Some(doc) = docs.active_doc()
                && let Some(lid) = doc.active_layer_id
                && let Some(layer) = doc.layer(lid)
            {
                let pct = (layer.opacity * 100.0).round().clamp(0.0, 100.0) as u8;
                let update_lp = |lp: &mut photon_painter_ui_kit::LayersPanelSpec| {
                    lp.active_opacity_pct = pct;
                    if let Some(row) = lp.rows.iter_mut().find(|r| r.id == lid) {
                        row.opacity_pct = pct;
                    }
                };
                for grp in &mut self.snapshot.right_sidebar.expanded_groups {
                    for tab in &mut grp.tabs {
                        if let Some(lp) = tab.layers_panel.as_mut() {
                            update_lp(lp);
                        }
                    }
                }
                for tab in &mut self.snapshot.right_sidebar.collapsed_icons {
                    if let Some(lp) = tab.layers_panel.as_mut() {
                        update_lp(lp);
                    }
                }
                if let Some(row) = self.snapshot.all_layer_rows.iter_mut().find(|r| r.id == lid) {
                    row.opacity_pct = pct;
                }
            }
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    fn exec_color_hot(&mut self, params: serde_json::Value) {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.colors.set", params));
            if let (Ok(ws), Ok(docs)) = (
                guard.slot::<photon_painter_engine::PainterState>(),
                guard.slot::<photon_painter_engine::PainterDocumentSlot>(),
            ) {
                let fg = ws.fg_color;
                let bg = ws.bg_color;
                let active_color = if ws.picker_target_bg { bg } else { fg };
                let [_, sat, val] = photon_painter_ui_kit::rgb_to_hsv(active_color);
                let hex = format!("#{:02X}{:02X}{:02X}", active_color.r, active_color.g, active_color.b);
                self.snapshot.tool_rail.fg_color = fg;
                self.snapshot.tool_rail.bg_color = bg;
                self.snapshot.popup_palette.fg_color = fg;
                self.snapshot.popup_palette.bg_color = bg;
                self.snapshot.popup_palette.recent_colors = ws.recent_colors.iter().copied().take(8).collect();
                for grp in &mut self.snapshot.right_sidebar.expanded_groups {
                    for tab in &mut grp.tabs {
                        if let Some(cp) = tab.color_panel.as_mut() {
                            cp.fg_color = fg;
                            cp.bg_color = bg;
                            cp.target_bg = ws.picker_target_bg;
                            cp.hue_deg = ws.picker_hue_deg;
                            cp.sat = sat;
                            cp.val = val;
                            cp.hex_label = hex.clone();
                            cp.recent_colors = ws.recent_colors.iter().copied().take(8).collect();
                        }
                        if let Some(sp) = tab.swatches_panel.as_mut() {
                            sp.active_fg = fg;
                        }
                    }
                }
                crate::gpu_cache::refresh_options_bar_from_session(&guard, docs, ws, &mut self.snapshot);
            }
        }
    }

    fn exec_adjustment_layer_hot(&mut self, params: serde_json::Value) {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.layer.updateAdjustment", params));
            if let (Ok(docs), Ok(ui)) = (
                guard.slot::<photon_painter_engine::PainterDocumentSlot>(),
                guard.slot::<photon_painter_engine::UiState>(),
            ) {
                let tr = |k: &str| ui.i18n.tr(ui.locale, k);
                let controls = crate::sidebar_snapshot::build_properties_controls(docs.active_doc(), &tr);
                if let Some(props) =
                    self.snapshot.right_sidebar.collapsed_icons.iter_mut().find(|t| t.id == "properties")
                {
                    props.controls = controls;
                }
            }
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    fn select_brush_panel_tab(&mut self, tab: photon_painter_ui_kit::BrushPanelTab) {
        let id = match tab {
            photon_painter_ui_kit::BrushPanelTab::Settings => photon_painter_ui_kit::BRUSH_SETTINGS_FLYOUT_ID,
            photon_painter_ui_kit::BrushPanelTab::Presets => photon_painter_ui_kit::BRUSHES_FLYOUT_ID,
        };
        if self.snapshot.right_sidebar.active_flyout_id.as_deref() != Some(id) {
            self.exec(
                "brush_panel.tab",
                CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({ "id": id })),
            );
        }
    }

    fn close_brush_picker_and_popup_palette(&mut self) {
        self.brush_picker_anchor = None;
        self.snapshot.brush_picker_anchor = None;
        if self.snapshot.popup_palette_open {
            self.exec(
                "popup_palette.close",
                CommandInvocation::new("painter.view.popupPalette", serde_json::json!({ "open": false })),
            );
        }
    }

    fn dismiss_menus_for_command(&mut self, command_id: &str) {
        if command_id == "painter.brush.geometry" {
            self.close_toolbar_popover();
        }
        self.open_menu_id = None;
        self.hovered_submenu_id = None;
        self.open_tool_flyout_id = None;
        self.open_tool_flyout_anchor = None;
        self.tab_context_menu = None;
        self.layer_context_menu = None;
    }

    pub(crate) fn handle_studio_event(&mut self, ev: StudioEvent) -> Task<PainterMsg> {
        if self.system_dialogs.is_open() {
            return Task::none();
        }
        match ev {
            StudioEvent::ToggleMenu(id) => {
                self.close_toolbar_popover();
                self.tab_context_menu = None;
                self.layer_context_menu = None;
                self.hovered_submenu_id = None;
                self.open_menu_id = if self.open_menu_id.as_deref() == Some(&id) { None } else { Some(id) };
                self.snapshot.tab_context_menu = None;
                self.snapshot.tab_context_items.clear();
                self.snapshot.layer_context_menu = None;
                self.snapshot.layer_context_items.clear();
                self.snapshot.open_menu_id = self.open_menu_id.clone();
                self.snapshot.hovered_submenu_id = None;
                Task::none()
            }
            StudioEvent::HoverMenu(id) => {
                self.close_toolbar_popover();
                if self.open_menu_id.is_some() && self.open_menu_id.as_deref() != Some(&id) {
                    self.tab_context_menu = None;
                    self.layer_context_menu = None;
                    self.open_menu_id = Some(id.clone());
                    self.hovered_submenu_id = None;
                    self.snapshot.tab_context_menu = None;
                    self.snapshot.tab_context_items.clear();
                    self.snapshot.layer_context_menu = None;
                    self.snapshot.layer_context_items.clear();
                    self.snapshot.open_menu_id = Some(id);
                    self.snapshot.hovered_submenu_id = None;
                }
                Task::none()
            }
            StudioEvent::CloseMenu => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.layer_context_menu = None;
                self.snapshot.open_menu_id = None;
                self.snapshot.hovered_submenu_id = None;
                self.snapshot.layer_context_menu = None;
                self.snapshot.layer_context_items.clear();
                Task::none()
            }
            StudioEvent::HoverSubmenu(sub) => {
                if self.hovered_submenu_id != sub {
                    self.hovered_submenu_id = sub.clone();
                    self.snapshot.hovered_submenu_id = sub;
                }
                Task::none()
            }
            StudioEvent::OptionTextChanged { id, value } => {
                self.handle_option_text_changed(id, value);
                Task::none()
            }
            StudioEvent::OptionTextSubmit { id, command_id, param_key } => {
                self.handle_option_text_submit(id, command_id, param_key);
                Task::none()
            }
            StudioEvent::RunCommand { command_id, params } => {
                self.dismiss_menus_for_command(&command_id);
                if command_id == "painter.layer.updateAdjustment" {
                    self.exec_adjustment_layer_hot(params);
                    return Task::none();
                }
                if command_id == "painter.layer.startRename" {
                    if let Some(lid) = params.get("id").and_then(serde_json::Value::as_u64) {
                        let current = self
                            .session
                            .lock()
                            .ok()
                            .and_then(|g| {
                                g.slot::<photon_painter_engine::PainterDocumentSlot>()
                                    .ok()
                                    .and_then(|d| d.active_doc().and_then(|doc| doc.layer(lid).map(|l| l.name.clone())))
                            })
                            .unwrap_or_default();
                        self.renaming_layer = Some((lid, current));
                        self.refresh_snapshot();
                    }
                    return Task::none();
                }
                if let Some(task) = self.try_intercept_file_dialog_command(&command_id, &params) {
                    return task;
                }
                if command_id == "painter.session.commit" {
                    if self.snapshot.inline_text.is_some() {
                        let body = self.inline_text_content.text();
                        self.exec(
                            "inline_text.commit",
                            CommandInvocation::new("painter.text.inline.commit", serde_json::json!({ "body": body })),
                        );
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
                    if self.crop_draft.is_some() {
                        self.commit_active_crop();
                    } else if self.snapshot.pen_knots.len() >= 2 {
                        self.dragging_pen_handle = false;
                        self.pen_options_dirty = false;
                        let curve = self.snapshot.active_tool == PainterTool::CurvaturePen;
                        self.exec(
                            "pen.commit",
                            CommandInvocation::new("painter.pen.finishOpen", serde_json::json!({ "curve": curve })),
                        );
                    }
                    return Task::none();
                }
                if command_id == "painter.session.cancel" {
                    if self.snapshot.inline_text.is_some() {
                        self.exec(
                            "inline_text.cancel",
                            CommandInvocation::new("painter.text.inline.cancel", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    if self.snapshot.transform_overlay.is_some() {
                        self.transform_drag = None;
                        self.transform_interactive_cpu = false;
                        self.exec(
                            "transform.cancel",
                            CommandInvocation::new("painter.transform.cancel", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    let had_crop = self.crop_draft.take().is_some();
                    self.crop_drag = None;
                    self.last_crop_click = None;
                    self.drag_box = None;
                    self.lasso_draft.clear();
                    self.dragging_pen_handle = false;
                    self.pen_options_dirty = false;
                    if had_crop {
                        self.exec(
                            "session.crop_cancel",
                            CommandInvocation::new("painter.crop.set", serde_json::json!({ "clear": true })),
                        );
                    }
                    self.exec(
                        "session.pen_cancel",
                        CommandInvocation::new("painter.pen.cancel", serde_json::json!({})),
                    );
                    return Task::none();
                }
                let mut params = params;
                if command_id == "painter.transform.update"
                    && params.get("preview").and_then(serde_json::Value::as_bool) == Some(true)
                {
                    let (live, gpu_ok) = self.transform_preview_mode();
                    if live
                        && !gpu_ok
                        && let Some(obj) = params.as_object_mut()
                    {
                        obj.insert("preview".to_string(), serde_json::json!(false));
                        obj.insert("interactive".to_string(), serde_json::json!(true));
                    }
                    self.exec_stroke_move("menu.or.bar", CommandInvocation::new(command_id, params));
                    return Task::none();
                }
                if command_id == "painter.transform.setLive" {
                    self.exec("menu.or.bar", CommandInvocation::new(command_id, params));
                    let (live, gpu_ok) = self.transform_preview_mode();
                    let deferred = self
                        .session
                        .lock()
                        .ok()
                        .and_then(|g| {
                            g.slot::<photon_painter_engine::PainterState>()
                                .ok()
                                .and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred))
                        })
                        .unwrap_or(false);
                    if live && !gpu_ok && deferred {
                        self.exec(
                            "transform.live.flush",
                            CommandInvocation::new("painter.transform.update", serde_json::json!({ "preview": false })),
                        );
                    }
                    return Task::none();
                }
                if command_id == "painter.select.options.set"
                    && let Some(obj) = params.as_object_mut()
                    && let Some(tol) = obj.get("tolerance").and_then(serde_json::Value::as_f64)
                {
                    obj.insert("tolerance".to_string(), serde_json::json!(tol.round().clamp(0.0, 255.0) as u64));
                }
                let sync_cmd = command_id.clone();
                let sync_params = params.clone();
                self.exec("menu.or.bar", CommandInvocation::new(command_id, params));
                self.maybe_sync_active_gradient_layer(&sync_cmd, &sync_params);
                Task::none()
            }
            StudioEvent::SelectTool(id) => self.select_tool_item(id, None),
            StudioEvent::SelectToolItem { id, sub_mode } => self.select_tool_item(id, sub_mode),
            StudioEvent::ToggleToolFlyout(id) => {
                self.close_toolbar_popover();
                self.open_tool_flyout_anchor = if id.is_some() {
                    self.window_pointer.map(|p| Point::new((p.x + 6.0).max(4.0), (p.y - 16.0).max(0.0)))
                } else {
                    None
                };
                self.open_tool_flyout_id = id.clone();
                self.snapshot.open_tool_flyout_id = id;
                self.snapshot.open_tool_flyout_anchor = self.open_tool_flyout_anchor;
                Task::none()
            }
            StudioEvent::OpenToolFlyout { slot_id, anchor } => {
                self.close_toolbar_popover();
                self.open_tool_flyout_anchor = Some(anchor);
                self.open_tool_flyout_id = Some(slot_id);
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::ToggleToolbarPopover { .. }
            | StudioEvent::CloseToolbarPopover
            | StudioEvent::SetBrushPopoverFilter(_)
            | StudioEvent::GradientPopoverSearch(_) => {
                self.handle_toolbar_popover_event(&ev);
                Task::none()
            }
            StudioEvent::OpenGradientEditor
            | StudioEvent::GradientEditorCancel
            | StudioEvent::GradientEditorConfirm
            | StudioEvent::GradientEditorSelectStop { .. }
            | StudioEvent::GradientEditorAddStop { .. }
            | StudioEvent::GradientEditorMoveStop { .. }
            | StudioEvent::GradientEditorDeleteStop { .. }
            | StudioEvent::GradientEditorSetMidpoint { .. }
            | StudioEvent::GradientEditorSetHex(_)
            | StudioEvent::GradientEditorSetColor(_)
            | StudioEvent::GradientEditorOpenColorPicker
            | StudioEvent::GradientEditorSetStopSource(_)
            | StudioEvent::GradientEditorSetAlpha(_)
            | StudioEvent::GradientEditorToggleReverse
            | StudioEvent::GradientEditorPresetName(_)
            | StudioEvent::GradientEditorSavePreset
            | StudioEvent::GradientEditorLoadPreset(_) => {
                self.handle_gradient_editor_event(&ev);
                Task::none()
            }
            StudioEvent::ToggleRailColumns => {
                self.exec(
                    "tool_rail.cols",
                    CommandInvocation::new("painter.tool.toggleTwoColumn", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::OpenColorPicker { target_bg } => {
                self.open_menu_id = None;
                self.open_tool_flyout_id = None;
                self.open_tool_flyout_anchor = None;
                let defer = self.painting
                    || self.retouching
                    || self.moving_layer
                    || self.moving_selection_float
                    || self.moving_selection_outline
                    || self.transform_drag.is_some()
                    || self.drag_box.is_some()
                    || self.resizing_brush.is_some()
                    || self.zooming_drag.is_some()
                    || self.snapshot.inline_text.is_some();
                self.exec(
                    "tool_rail.color_picker",
                    CommandInvocation::new(
                        "painter.colorPicker.open",
                        serde_json::json!({
                            "target": if target_bg { "bg" } else { "fg" },
                            "defer_tool_switch": defer,
                        }),
                    ),
                );
                Task::none()
            }
            StudioEvent::SetPickerRgba { color, hue_deg } => {
                let mut params = serde_json::json!({ "rgba": [color.r, color.g, color.b, color.a] });
                if let Some(hue) = hue_deg
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.insert("hue_deg".to_string(), serde_json::json!(hue));
                }
                self.exec("picker.set", CommandInvocation::new("painter.colorPicker.set", params));
                Task::none()
            }
            StudioEvent::SetPickerHex(hex) => {
                self.exec(
                    "picker.hex",
                    CommandInvocation::new("painter.colorPicker.set", serde_json::json!({ "hex": hex })),
                );
                Task::none()
            }
            StudioEvent::SetPickerAlpha(alpha) => {
                self.exec(
                    "picker.alpha",
                    CommandInvocation::new("painter.colorPicker.set", serde_json::json!({ "alpha": alpha })),
                );
                Task::none()
            }
            StudioEvent::SetPickerModel(model) => {
                self.exec(
                    "picker.model",
                    CommandInvocation::new("painter.colorPicker.set", serde_json::json!({ "model": model })),
                );
                Task::none()
            }
            StudioEvent::SetPickerChannel { index, value } => {
                let params = picker_channel_params(&self.snapshot, index, value);
                self.exec("picker.channel", CommandInvocation::new("painter.colorPicker.set", params));
                Task::none()
            }
            StudioEvent::TogglePickerOnlyWeb(enabled) => {
                self.exec(
                    "picker.only_web",
                    CommandInvocation::new(
                        "painter.colorPicker.set",
                        serde_json::json!({ "only_web_colors": enabled }),
                    ),
                );
                Task::none()
            }
            StudioEvent::SelectPickerRecent(color) | StudioEvent::SelectPickerSwatch(color) => {
                self.exec(
                    "picker.swatch",
                    CommandInvocation::new(
                        "painter.colorPicker.set",
                        serde_json::json!({ "rgba": [color.r, color.g, color.b, color.a] }),
                    ),
                );
                Task::none()
            }
            StudioEvent::ResetPicker => {
                let dialog_id = self.snapshot.color_picker.as_ref().map(|p| p.dialog_id);
                self.exec(
                    "picker.reset",
                    CommandInvocation::new("ui.dialog.reset", serde_json::json!({ "dialog_id": dialog_id })),
                );
                Task::none()
            }
            StudioEvent::PickScreenColor => self.handle_pick_screen_color(),
            StudioEvent::SnapPickerWarning { gamut } => {
                let dialog_id = self.snapshot.color_picker.as_ref().map(|p| p.dialog_id);
                self.exec(
                    "picker.snap_warning",
                    CommandInvocation::new(
                        "painter.colorPicker.snapWarning",
                        serde_json::json!({
                            "dialog_id": dialog_id,
                            "which": if gamut { "gamut" } else { "web" },
                        }),
                    ),
                );
                Task::none()
            }
            StudioEvent::SwapColors => {
                self.exec("swatches.swap", CommandInvocation::new("painter.colors.swap", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::ResetColors => {
                self.exec("swatches.reset", CommandInvocation::new("painter.colors.reset", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::SetColorRgba { target_bg, color, hue_deg } => {
                let mut params = serde_json::json!({
                    "color": [color.r, color.g, color.b, color.a],
                    "target": if target_bg { "bg" } else { "fg" },
                });
                if let Some(h) = hue_deg
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.insert("hue_deg".to_string(), serde_json::json!(h));
                }
                self.exec_color_hot(params);
                Task::none()
            }
            StudioEvent::SelectSwatch(color) => {
                self.exec(
                    "swatches.pick",
                    CommandInvocation::new(
                        "painter.colors.set",
                        serde_json::json!({ "color": [color.r, color.g, color.b, color.a] }),
                    ),
                );
                Task::none()
            }
            StudioEvent::AddSwatch => {
                self.exec("swatches.add", CommandInvocation::new("painter.swatches.add", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::ImportSwatches(title) => self.open_swatches_gpl_dialog(true, title),
            StudioEvent::ExportSwatches(title) => self.open_swatches_gpl_dialog(false, title),
            StudioEvent::ToggleQuickMask => {
                self.exec(
                    "tool_rail.qmask",
                    CommandInvocation::new("painter.select.quick_mask.toggle", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::CycleScreenMode => {
                self.exec(
                    "tool_rail.screen",
                    CommandInvocation::new("painter.view.cycleScreenMode", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::SelectSidebarTab { group_id, tab_index } => {
                self.exec(
                    "sidebar.tab",
                    CommandInvocation::new(
                        "painter.view.selectSidebarTab",
                        serde_json::json!({ "group_id": group_id, "tab_index": tab_index }),
                    ),
                );
                Task::none()
            }
            StudioEvent::ToggleSidebarFlyout(id) => {
                self.exec(
                    "sidebar.flyout",
                    CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::CloseSidebarFlyout | StudioEvent::CloseBrushPanel => {
                self.exec(
                    "sidebar.flyout.close",
                    CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::SelectBrushPanelTab(tab) => {
                self.select_brush_panel_tab(tab);
                Task::none()
            }
            StudioEvent::SelectBrushSection(sec) => {
                self.brush_panel_section = sec;
                self.snapshot.brush_panel_section = sec;
                Task::none()
            }
            StudioEvent::OpenRecentFile(path) => {
                if Path::new(&path).is_file() {
                    self.exec(
                        "splash.recent",
                        CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path })),
                    );
                } else {
                    let prefix = self.tr_key("painter.status.missing_recent");
                    self.status_message = Some(format!("{prefix}: {path}"));
                    self.refresh_snapshot();
                }
                Task::none()
            }
            StudioEvent::RemoveRecentFile(path) => {
                self.exec(
                    "splash.remove_recent",
                    CommandInvocation::new("painter.doc.removeRecent", serde_json::json!({ "path": path })),
                );
                Task::none()
            }
            StudioEvent::ClearRecentFiles => {
                self.exec(
                    "splash.clear_recent",
                    CommandInvocation::new("painter.doc.clearRecent", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::NewDocumentRequest => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.exec("splash.new", CommandInvocation::new("painter.newDocDialog.open", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::NewFromClipboardRequest => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.exec(
                    "splash.clipboard",
                    CommandInvocation::new("painter.doc.newFromClipboard", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::ImportBrushImage { target, mode, title } => self.import_brush_image(target, mode, title),
            StudioEvent::OpenFileRequest => self.open_system_file_dialog(SystemDialogKind::OpenFile),
            StudioEvent::SelectDocTab(id) => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.exec("tabs.select", CommandInvocation::new("painter.doc.select", serde_json::json!({ "id": id })));
                Task::none()
            }
            StudioEvent::CloseDocTab(id) => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.exec("tabs.close", CommandInvocation::new("painter.doc.close", serde_json::json!({ "id": id })));
                Task::none()
            }
            StudioEvent::OpenDocTabMenu(id) => {
                self.open_doc_tab_menu_hot(id);
                Task::none()
            }
            StudioEvent::CloseTabContextMenu => {
                self.close_context_menus_hot();
                Task::none()
            }
            StudioEvent::ShowHome => {
                self.show_home_or_noop();
                Task::none()
            }
            StudioEvent::SelectLayer(_)
            | StudioEvent::ClickLayerThumb(_)
            | StudioEvent::ClickMaskThumb(_)
            | StudioEvent::ToggleLayerVisibility(_)
            | StudioEvent::AddLayer
            | StudioEvent::DeleteLayer(_)
            | StudioEvent::CycleLayerBlend(_)
            | StudioEvent::StepLayerOpacity(_)
            | StudioEvent::SetLayerBlend(_)
            | StudioEvent::SetLayerOpacity(_)
            | StudioEvent::OpenLayerContextMenu(_)
            | StudioEvent::ToggleBackgroundPopup
            | StudioEvent::OpenBackgroundContextMenu
            | StudioEvent::ToggleLayerFilter
            | StudioEvent::LayerFilterChanged(_)
            | StudioEvent::StartLayerRename(_)
            | StudioEvent::LayerRenameChanged(_)
            | StudioEvent::LayerRenameCommit
            | StudioEvent::LayerRenameCancel
            | StudioEvent::SelectChannel { .. } => {
                self.handle_layer_studio_event(ev);
                Task::none()
            }
            StudioEvent::SelectBrushPreset(id) => {
                self.brush_picker_anchor = None;
                self.exec(
                    "brushes.select",
                    CommandInvocation::new("painter.brushes.select", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::CloseBrushPicker => {
                self.close_brush_picker_and_popup_palette();
                Task::none()
            }
            StudioEvent::AddBrushPreset => {
                self.exec("brushes.add", CommandInvocation::new("painter.brushes.add", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::DeleteBrushPreset(id) => {
                self.exec(
                    "brushes.delete",
                    CommandInvocation::new("painter.brushes.delete", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::ResetBrushPresets => {
                self.exec("brushes.reset", CommandInvocation::new("painter.brushes.reset", serde_json::json!({})));
                Task::none()
            }
            other => {
                self.handle_new_doc_studio_event(other);
                Task::none()
            }
        }
    }

    fn handle_layer_studio_event(&mut self, ev: StudioEvent) {
        match ev {
            StudioEvent::SelectLayer(id) => {
                let mode = if self.modifiers.shift() {
                    "range"
                } else if self.modifiers.command() {
                    "toggle"
                } else {
                    "replace"
                };
                let now = std::time::Instant::now();
                let dbl = mode == "replace"
                    && self.renaming_layer.is_none()
                    && self
                        .last_layer_click
                        .as_ref()
                        .is_some_and(|(prev, t)| *prev == id && now.duration_since(*t).as_millis() <= 400);
                self.last_layer_click = if mode == "replace" { Some((id, now)) } else { None };
                self.exec(
                    "layers.select",
                    CommandInvocation::new(
                        "painter.layer.select",
                        serde_json::json!({ "id": id, "target": "content", "mode": mode }),
                    ),
                );
                if dbl {
                    self.last_layer_click = None;
                    self.exec(
                        "layers.dblclick.effects",
                        CommandInvocation::new("painter.effectsDialog.open", serde_json::json!({ "id": id })),
                    );
                }
            }
            StudioEvent::ClickLayerThumb(id) => {
                if self.modifiers.command() || self.modifiers.control() {
                    let op = match (self.modifiers.shift(), self.modifiers.alt()) {
                        (true, true) => "intersect",
                        (true, false) => "add",
                        (false, true) => "subtract",
                        (false, false) => "replace",
                    };
                    self.exec(
                        "layers.thumb.select_from_layer",
                        CommandInvocation::new(
                            "painter.select.fromLayer",
                            serde_json::json!({ "id": id, "target": "content", "op": op }),
                        ),
                    );
                } else {
                    self.exec(
                        "layers.thumb.select",
                        CommandInvocation::new(
                            "painter.layer.select",
                            serde_json::json!({ "id": id, "target": "content", "mode": "replace" }),
                        ),
                    );
                }
            }
            StudioEvent::ClickMaskThumb(id) => {
                if self.modifiers.command() || self.modifiers.control() {
                    let op = match (self.modifiers.shift(), self.modifiers.alt()) {
                        (true, true) => "intersect",
                        (true, false) => "add",
                        (false, true) => "subtract",
                        (false, false) => "replace",
                    };
                    self.exec(
                        "layers.mask_thumb.select_from_mask",
                        CommandInvocation::new(
                            "painter.select.fromLayer",
                            serde_json::json!({ "id": id, "target": "mask", "op": op }),
                        ),
                    );
                } else if self.modifiers.shift() {
                    self.exec(
                        "layers.mask_thumb.toggle",
                        CommandInvocation::new("painter.mask.toggle", serde_json::json!({ "id": id })),
                    );
                } else {
                    self.exec(
                        "layers.mask_thumb.select",
                        CommandInvocation::new(
                            "painter.layer.select",
                            serde_json::json!({ "id": id, "target": "mask", "mode": "replace" }),
                        ),
                    );
                    self.exec(
                        "layers.mask_thumb.target",
                        CommandInvocation::new(
                            "painter.mask.setTarget",
                            serde_json::json!({ "id": id, "target": "mask" }),
                        ),
                    );
                }
            }
            StudioEvent::ToggleLayerVisibility(id) => {
                self.exec(
                    "layers.vis",
                    CommandInvocation::new(
                        if self.modifiers.alt() { "painter.layer.isolate" } else { "painter.layer.setVisibility" },
                        serde_json::json!({ "id": id }),
                    ),
                );
            }
            StudioEvent::AddLayer => {
                self.exec("layers.add", CommandInvocation::new("painter.layer.add", serde_json::json!({})));
            }
            StudioEvent::DeleteLayer(id) => {
                self.exec(
                    "layers.delete",
                    CommandInvocation::new("painter.layer.delete", serde_json::json!({ "id": id })),
                );
            }
            StudioEvent::CycleLayerBlend(delta) => self.cycle_active_layer_blend(delta),
            StudioEvent::StepLayerOpacity(delta) => self.step_active_layer_opacity(delta),
            StudioEvent::SetLayerBlend(label) => {
                let canonical = self
                    .snapshot
                    .right_sidebar
                    .expanded_groups
                    .iter()
                    .flat_map(|g| &g.tabs)
                    .find_map(|t| t.layers_panel.as_ref())
                    .and_then(|layers| {
                        layers.blend_options.iter().position(|o| *o == label).and_then(|idx| {
                            if layers.active_is_group {
                                if idx == 0 {
                                    Some(photon_painter_engine::painter::BlendMode::PassThrough)
                                } else {
                                    photon_painter_engine::painter::BlendMode::all().get(idx - 1).copied()
                                }
                            } else {
                                photon_painter_engine::painter::BlendMode::all().get(idx).copied()
                            }
                        })
                    })
                    .map_or(label.as_str(), |b| b.label());
                self.exec(
                    "layers.blend",
                    CommandInvocation::new("painter.layer.setBlend", serde_json::json!({ "blend": canonical })),
                );
            }
            StudioEvent::SetLayerOpacity(opacity) => {
                self.exec_layer_opacity_hot(opacity);
            }
            StudioEvent::OpenLayerContextMenu(id) => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.snapshot.open_menu_id = None;
                self.snapshot.hovered_submenu_id = None;
                self.snapshot.apply_tab_context(None);
                let anchor = self.window_pointer.map_or(Point::new(1100.0, 420.0), |p| Point::new(p.x, p.y.max(0.0)));
                self.layer_context_menu = Some((id, anchor));
                self.snapshot.apply_layer_context(self.layer_context_menu);
                self.layer_context_menu = self.snapshot.layer_context_menu;
            }
            StudioEvent::ToggleBackgroundPopup | StudioEvent::OpenBackgroundContextMenu => {
                self.bg_popup_open = !self.bg_popup_open;
                let rename_ref = self.renaming_layer.as_ref().map(|(id, s)| (*id, s.as_str()));
                self.snapshot.apply_layer_ui_state(
                    self.layer_filter_open,
                    &self.layer_filter_query,
                    rename_ref,
                    self.bg_popup_open,
                );
            }
            StudioEvent::ToggleLayerFilter => {
                self.layer_filter_open = !self.layer_filter_open;
                if !self.layer_filter_open {
                    self.layer_filter_query.clear();
                }
                let rename_ref = self.renaming_layer.as_ref().map(|(id, s)| (*id, s.as_str()));
                self.snapshot.apply_layer_ui_state(
                    self.layer_filter_open,
                    &self.layer_filter_query,
                    rename_ref,
                    self.bg_popup_open,
                );
            }
            StudioEvent::LayerFilterChanged(q) => {
                self.layer_filter_query = q;
                let rename_ref = self.renaming_layer.as_ref().map(|(id, s)| (*id, s.as_str()));
                self.snapshot.apply_layer_ui_state(
                    self.layer_filter_open,
                    &self.layer_filter_query,
                    rename_ref,
                    self.bg_popup_open,
                );
            }
            StudioEvent::StartLayerRename(id) => {
                let current = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.slot::<photon_painter_engine::PainterDocumentSlot>()
                            .ok()
                            .and_then(|d| d.active_doc().and_then(|doc| doc.layer(id).map(|l| l.name.clone())))
                    })
                    .unwrap_or_default();
                self.renaming_layer = Some((id, current));
                self.refresh_snapshot();
            }
            StudioEvent::LayerRenameChanged(text) => {
                if let Some((id, ref mut draft)) = self.renaming_layer {
                    *draft = text;
                    let draft_clone = draft.clone();
                    self.snapshot.apply_layer_ui_state(
                        self.layer_filter_open,
                        &self.layer_filter_query,
                        Some((id, draft_clone.as_str())),
                        self.bg_popup_open,
                    );
                }
            }
            StudioEvent::LayerRenameCommit => {
                if let Some((id, name)) = self.renaming_layer.take() {
                    if !name.trim().is_empty() {
                        self.exec(
                            "layers.rename",
                            CommandInvocation::new(
                                "painter.layer.rename",
                                serde_json::json!({ "id": id, "name": name }),
                            ),
                        );
                    } else {
                        self.refresh_snapshot();
                    }
                }
            }
            StudioEvent::LayerRenameCancel => {
                self.renaming_layer = None;
                self.refresh_snapshot();
            }
            StudioEvent::SelectChannel { target, alpha_id } => {
                if self.modifiers.command() {
                    if target == "mask" {
                        self.exec(
                            "channels.load_mask_sel",
                            CommandInvocation::new("painter.select.fromLayer", serde_json::json!({ "target": "mask" })),
                        );
                    } else {
                        let params = if let Some(aid) = alpha_id {
                            serde_json::json!({ "id": aid })
                        } else if matches!(target.as_str(), "composite" | "r" | "g" | "b" | "c" | "m" | "y" | "k") {
                            serde_json::json!({ "source": target })
                        } else {
                            serde_json::json!({ "source": "composite" })
                        };
                        self.exec(
                            "channels.load_sel",
                            CommandInvocation::new("painter.select.load_from_channel", params),
                        );
                    }
                } else {
                    let mut params = serde_json::json!({ "target": target });
                    if let Some(obj) = params.as_object_mut() {
                        if let Some(aid) = alpha_id {
                            obj.insert("id".to_string(), serde_json::json!(aid));
                        }
                        if self.modifiers.shift() {
                            obj.insert("extend".to_string(), serde_json::json!(true));
                        }
                    }
                    self.exec("channels.target", CommandInvocation::new("painter.channels.target", params));
                }
            }
            _ => {}
        }
    }

    fn select_tool_item(&mut self, id: String, sub_mode: Option<String>) -> Task<PainterMsg> {
        self.close_toolbar_popover();
        self.open_menu_id = None;
        self.open_tool_flyout_id = None;
        self.open_tool_flyout_anchor = None;
        self.vector_brush_draft.clear();
        self.vector_brush_last_move = None;
        self.width_drag = None;
        self.vector_erasing = false;
        self.path_edit_force_break = false;
        if self.snapshot.inline_text.is_some() {
            let body = self.inline_text_content.text();
            self.exec(
                "tool_rail.inline_text_commit",
                CommandInvocation::new("painter.text.inline.commit", serde_json::json!({ "body": body })),
            );
        }
        if self.painting {
            self.painting = false;
            self.exec("tool_rail.cancel", CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})));
        }
        if self.retouching {
            self.retouching = false;
            self.exec(
                "tool_rail.retouch_cancel",
                CommandInvocation::new("painter.retouch.cancel", serde_json::json!({})),
            );
        }
        self.move_start_doc_pos = None;
        self.move_float_copy = false;
        self.temp_move_cmd = false;
        self.selection_outline_start_doc_pos = None;
        if self.moving_selection_float {
            self.moving_selection_float = false;
            self.exec("tool_rail.float_drop", CommandInvocation::new("painter.select.drop", serde_json::json!({})));
        }
        if self.moving_selection_outline {
            self.moving_selection_outline = false;
            self.exec(
                "tool_rail.outline_cancel",
                CommandInvocation::new("painter.select.outlineMoveCancel", serde_json::json!({})),
            );
        }
        if self.moving_layer {
            self.moving_layer = false;
            self.exec(
                "tool_rail.move_cancel",
                CommandInvocation::new("painter.layer.moveCancel", serde_json::json!({})),
            );
        }
        self.rotating_view = false;
        self.drag_box = None;
        self.lasso_draft.clear();
        self.quick_select_draft.clear();
        self.crop_drag = None;
        if id == "crop" {
            self.enter_crop_tool();
        } else {
            self.crop_draft = None;
        }
        self.eyedropping = false;
        let params = match sub_mode {
            Some(sub) => serde_json::json!({ "tool": id, "sub_mode": sub }),
            None => serde_json::json!({ "tool": id }),
        };
        self.exec("tool_rail", CommandInvocation::new("painter.tool.select", params));
        Task::none()
    }

    fn handle_pick_screen_color(&mut self) -> Task<PainterMsg> {
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        Task::perform(photon_painter_system_dialog::run_pick_screen_color_async(), PainterMsg::ScreenColorPicked)
    }

    fn handle_option_text_changed(&mut self, id: String, value: String) {
        self.option_text_drafts.insert(id.clone(), value.clone());
        for ctrl in &mut self.snapshot.options_bar.controls {
            if let photon_painter_ui_kit::OptionControlSpec::TextInput { id: cid, value: cval, .. } = ctrl
                && *cid == id
            {
                *cval = value.clone();
            }
        }
    }

    fn handle_option_text_submit(&mut self, id: String, command_id: String, param_key: String) {
        let val = self.option_text_drafts.remove(&id).or_else(|| {
            self.snapshot.options_bar.controls.iter().find_map(|ctrl| match ctrl {
                photon_painter_ui_kit::OptionControlSpec::TextInput { id: cid, value, .. } if *cid == id => {
                    Some(value.clone())
                }
                _ => None,
            })
        });
        if let Some(val) = val {
            self.exec("option_text.submit", CommandInvocation::new(command_id, serde_json::json!({ param_key: val })));
            self.refresh_snapshot();
        }
    }

    /// Enters Crop tool: if an active selection exists, its bounding box becomes the initial
    /// crop frame; otherwise enters init mode (`crop_draft = None`, nothing drawn).
    pub(crate) fn enter_crop_tool(&mut self) {
        let sel_rect = self.session.lock().ok().and_then(|g| {
            let slot = g.slot::<photon_painter_engine::PainterDocumentSlot>().ok()?;
            let doc = slot.active_doc()?;
            let b = doc.selection.as_ref()?.bounds()?;
            (!b.is_empty()).then_some([f64::from(b.x0), f64::from(b.y0), f64::from(b.x1), f64::from(b.y1)])
        });
        self.crop_draft = sel_rect;
        self.crop_drag = None;
        self.last_crop_click = None;
        if let Some(r) = sel_rect {
            self.exec("crop.enter", CommandInvocation::new("painter.crop.set", serde_json::json!({ "rect": r })));
        }
    }

    /// Commits the active crop frame, auto-fits the canvas to view, and initializes a new
    /// full-canvas crop frame matching the post-crop document bounds.
    pub(crate) fn commit_active_crop(&mut self) {
        let Some([x0, y0, x1, y1]) = self.crop_draft.take() else {
            return;
        };
        self.crop_drag = None;
        self.last_crop_click = None;
        let (preserve_pixels, allow_outside) = self
            .session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<photon_painter_engine::PainterState>()
                    .ok()
                    .map(|ws| (ws.crop_preserve_pixels, ws.crop_allow_outside))
            })
            .unwrap_or((self.crop_preserve_pixels, false));
        self.exec(
            "crop.commit",
            CommandInvocation::new(
                "painter.doc.crop",
                serde_json::json!({
                    "x0": x0,
                    "y0": y0,
                    "x1": x1,
                    "y1": y1,
                    "preserve_pixels": preserve_pixels,
                    "allow_outside": allow_outside,
                }),
            ),
        );
        self.exec("crop.fit", CommandInvocation::new("painter.view.fit", serde_json::json!({})));
        if let Some(doc) = self.snapshot.active_doc.as_ref() {
            let full = [0.0, 0.0, f64::from(doc.width), f64::from(doc.height)];
            self.crop_draft = Some(full);
            self.exec(
                "crop.reset_rect",
                CommandInvocation::new("painter.crop.set", serde_json::json!({ "rect": full })),
            );
        }
    }
}
