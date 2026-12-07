//! Studio chrome / dialog / tab / menu handlers.

use std::path::Path;
use std::time::Instant;

use iced::{Point, Task};
use photon_cz_engine::{BlendMode, CommandInvocation, CommandSource, PainterDocumentSlot, format_unit_dim, unit_to_px};
use photon_cz_system_dialog::{SystemDialogKind, SystemDialogSpec, run_open_file_async, run_save_file_async};
use photon_cz_ui_iced_kit::{KitEvent, NewDocDraftInputs, StudioEvent};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::gpu_cache::sync_snapshot_with_cache;

impl PainterApp {
    pub(crate) fn handle_studio_event(&mut self, ev: StudioEvent) -> Task<PainterMsg> {
        if self.system_dialogs.is_open() {
            return Task::none();
        }
        match ev {
            StudioEvent::ToggleMenu(id) => {
                self.tab_context_menu = None;
                self.hovered_submenu_id = None;
                self.open_menu_id = if self.open_menu_id.as_deref() == Some(&id) { None } else { Some(id) };
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::HoverMenu(id) => {
                if self.open_menu_id.is_some() && self.open_menu_id.as_deref() != Some(&id) {
                    self.tab_context_menu = None;
                    self.open_menu_id = Some(id);
                    self.hovered_submenu_id = None;
                    self.refresh_snapshot();
                }
                Task::none()
            }
            StudioEvent::CloseMenu => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::HoverSubmenu(sub) => {
                if self.hovered_submenu_id != sub {
                    self.hovered_submenu_id = sub;
                    self.refresh_snapshot();
                }
                Task::none()
            }
            StudioEvent::RunCommand { command_id, params } => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                if command_id == "painter.dialog.open" {
                    return self.open_system_file_dialog(SystemDialogKind::OpenFile);
                }
                if command_id == "painter.dialog.export" {
                    return self.open_system_file_dialog(SystemDialogKind::SaveFile);
                }
                if command_id == "painter.menu.saveStub" && self.active_doc_has_no_path() {
                    return self.open_system_file_dialog(SystemDialogKind::SaveFile);
                }
                if command_id == "painter.session.commit" {
                    if self.snapshot.transform_overlay.is_some() {
                        self.transform_drag = None;
                        self.exec(
                            "transform.commit",
                            CommandInvocation::new("painter.transform.commit", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    if let Some([x0, y0, x1, y1]) = self.crop_draft.take() {
                        self.exec(
                            "crop.commit",
                            CommandInvocation::new(
                                "painter.doc.crop",
                                serde_json::json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 }),
                            ),
                        );
                    } else if self.snapshot.pen_points.len() >= 2 {
                        self.exec(
                            "pen.commit",
                            CommandInvocation::new("painter.pen.close", serde_json::json!({ "closed": true })),
                        );
                    }
                    return Task::none();
                }
                if command_id == "painter.session.cancel" {
                    if self.snapshot.transform_overlay.is_some() {
                        self.transform_drag = None;
                        self.exec(
                            "transform.cancel",
                            CommandInvocation::new("painter.transform.cancel", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    self.crop_draft = None;
                    self.drag_box = None;
                    self.lasso_pts.clear();
                    self.exec(
                        "session.pen_cancel",
                        CommandInvocation::new("painter.pen.cancel", serde_json::json!({})),
                    );
                    return Task::none();
                }
                let mut params = params;
                if command_id == "painter.select.options.set"
                    && let Some(obj) = params.as_object_mut()
                    && let Some(tol) = obj.get("tolerance").and_then(serde_json::Value::as_f64)
                {
                    obj.insert("tolerance".to_string(), serde_json::json!(tol.round().clamp(0.0, 255.0) as u64));
                }
                self.exec("menu.or.bar", CommandInvocation::new(command_id, params));
                Task::none()
            }
            StudioEvent::SelectTool(id) => {
                self.open_menu_id = None;
                self.open_tool_flyout_id = None;
                if self.painting {
                    self.painting = false;
                    self.exec(
                        "tool_rail.cancel",
                        CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})),
                    );
                }
                if self.retouching {
                    self.retouching = false;
                    self.exec(
                        "tool_rail.retouch_cancel",
                        CommandInvocation::new("painter.retouch.cancel", serde_json::json!({})),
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
                self.lasso_pts.clear();
                self.quick_select_pts.clear();
                self.crop_draft = None;
                self.eyedropping = false;
                self.exec(
                    "tool_rail",
                    CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": id })),
                );
                Task::none()
            }
            StudioEvent::ToggleToolFlyout(id) => {
                self.open_tool_flyout_id = id;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::ToggleRailColumns => {
                self.exec(
                    "tool_rail.cols",
                    CommandInvocation::new("painter.tool.toggleTwoColumn", serde_json::json!({})),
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
                self.exec("color.picker", CommandInvocation::new("painter.colors.set", params));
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
            StudioEvent::CloseSidebarFlyout => {
                self.exec(
                    "sidebar.flyout.close",
                    CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::OpenRecentFile(path) => {
                if Path::new(&path).is_file() {
                    self.exec(
                        "splash.recent",
                        CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path })),
                    );
                } else {
                    self.status_message = Some(format!("Missing recent file: {path}"));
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
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                let top_inset = self.chrome.active_top_inset(false);
                let anchor = self
                    .window_pointer
                    .map_or(Point::new(160.0, 96.0), |p| Point::new(p.x, (p.y - top_inset).max(0.0)));
                self.tab_context_menu = Some((id, anchor));
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::CloseTabContextMenu => {
                self.tab_context_menu = None;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::ShowHome => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.tab_context_menu = None;
                self.exec("tabs.home", CommandInvocation::new("painter.doc.openSplash", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::SelectLayer(id) => {
                self.exec(
                    "layers.select",
                    CommandInvocation::new("painter.layer.select", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::ToggleLayerVisibility(id) => {
                self.exec(
                    "layers.vis",
                    CommandInvocation::new("painter.layer.setVisibility", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::AddLayer => {
                self.exec("layers.add", CommandInvocation::new("painter.layer.add", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::DeleteLayer(id) => {
                self.exec(
                    "layers.delete",
                    CommandInvocation::new("painter.layer.delete", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::CycleLayerBlend(delta) => {
                self.cycle_active_layer_blend(delta);
                Task::none()
            }
            StudioEvent::StepLayerOpacity(delta) => {
                self.step_active_layer_opacity(delta);
                Task::none()
            }
            StudioEvent::SelectBrushPreset(id) => {
                self.exec(
                    "brushes.select",
                    CommandInvocation::new("painter.brushes.select", serde_json::json!({ "id": id })),
                );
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

    pub(crate) fn handle_new_doc_studio_event(&mut self, ev: StudioEvent) {
        match ev {
            StudioEvent::NewDocClose => {
                self.exec("new_doc.close", CommandInvocation::new("painter.newDocDialog.close", serde_json::json!({})));
            }
            StudioEvent::NewDocReset => {
                self.exec("new_doc.reset", CommandInvocation::new("painter.newDocDialog.reset", serde_json::json!({})));
            }
            StudioEvent::NewDocConfirm => {
                self.exec(
                    "new_doc.confirm",
                    CommandInvocation::new("painter.newDocDialog.confirm", serde_json::json!({})),
                );
            }
            StudioEvent::NewDocSearchChanged(q) => {
                self.exec(
                    "new_doc.search",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "search": q })),
                );
            }
            StudioEvent::NewDocSelectCategory(cat) => {
                self.exec(
                    "new_doc.cat",
                    CommandInvocation::new(
                        "painter.newDocDialog.selectCategory",
                        serde_json::json!({ "category": cat }),
                    ),
                );
            }
            StudioEvent::NewDocSelectPreset(id) => {
                let now = Instant::now();
                let dbl = self
                    .last_preset_click
                    .as_ref()
                    .is_some_and(|(prev, t)| prev == &id && now.duration_since(*t).as_millis() <= 400);
                self.last_preset_click = Some((id.clone(), now));
                self.exec(
                    "new_doc.preset",
                    CommandInvocation::new("painter.newDocDialog.selectPreset", serde_json::json!({ "id": id })),
                );
                if dbl {
                    self.exec(
                        "new_doc.preset_confirm",
                        CommandInvocation::new("painter.newDocDialog.confirm", serde_json::json!({})),
                    );
                }
            }
            StudioEvent::NewDocNameChanged(name) => {
                self.exec(
                    "new_doc.name",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "name": name })),
                );
            }
            StudioEvent::NewDocWidthTextChanged(txt) => {
                self.new_doc_inputs.width_text = txt.clone();
                self.update_numeric_dim("width_px", &txt);
            }
            StudioEvent::NewDocHeightTextChanged(txt) => {
                self.new_doc_inputs.height_text = txt.clone();
                self.update_numeric_dim("height_px", &txt);
            }
            StudioEvent::NewDocPpiTextChanged(txt) => {
                self.new_doc_inputs.ppi_text = txt.clone();
                if let Ok(ppi) = txt.trim().parse::<u64>()
                    && (36..=1200).contains(&ppi)
                {
                    self.exec(
                        "new_doc.ppi",
                        CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "ppi": ppi })),
                    );
                }
            }
            StudioEvent::NewDocUnitChanged(unit) => {
                self.exec(
                    "new_doc.unit",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "unit": unit })),
                );
            }
            StudioEvent::NewDocSwapOrientation => {
                self.exec(
                    "new_doc.swap",
                    CommandInvocation::new(
                        "painter.newDocDialog.update",
                        serde_json::json!({ "swap_orientation": true }),
                    ),
                );
            }
            StudioEvent::NewDocColorModelChanged(cm) => {
                self.exec(
                    "new_doc.color_mode",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "color_mode": cm })),
                );
            }
            StudioEvent::NewDocBgPresetChanged(bg) => {
                self.exec(
                    "new_doc.bg",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "bg_preset": bg })),
                );
            }
            StudioEvent::NewDocBgModeChanged(mode) => {
                self.exec(
                    "new_doc.bg_mode",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "bg_mode": mode })),
                );
            }
            StudioEvent::NewDocToggleEmptyLayer(v) => {
                self.exec(
                    "new_doc.empty_layer",
                    CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ "add_empty_layer": v })),
                );
            }
            StudioEvent::NewDocSavePreset => {
                self.exec(
                    "new_doc.save_preset",
                    CommandInvocation::new("painter.newDocDialog.savePreset", serde_json::json!({})),
                );
            }
            StudioEvent::NewDocDeletePreset => {
                self.exec(
                    "new_doc.del_preset",
                    CommandInvocation::new("painter.newDocDialog.deletePreset", serde_json::json!({})),
                );
            }
            _ => {}
        }
    }

    pub(crate) fn update_numeric_dim(&mut self, key: &str, txt: &str) {
        let Ok(val) = txt.trim().parse::<f64>() else {
            return;
        };
        if val <= 0.0 {
            return;
        }
        let px_opt = if let Ok(guard) = self.session.lock()
            && let Ok(docs) = guard.slot::<PainterDocumentSlot>()
            && let Some(modal) = docs.new_doc_modal.as_ref()
        {
            Some(unit_to_px(val, modal.draft.ppi, modal.draft.unit))
        } else {
            None
        };
        if let Some(px) = px_opt {
            self.exec(
                "new_doc.dim",
                CommandInvocation::new("painter.newDocDialog.update", serde_json::json!({ key: px })),
            );
        }
    }

    pub(crate) fn active_doc_has_no_path(&self) -> bool {
        self.snapshot.active_doc.as_ref().is_some_and(|d| d.file_path.is_none())
    }

    pub(crate) fn cycle_active_layer_blend(&mut self, delta: i8) {
        let next_key = if let Ok(g) = self.session.lock()
            && let Ok(docs) = g.slot::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc()
            && let Some(layer) = doc.active_layer()
        {
            let modes = BlendMode::all();
            let cur_idx = modes.iter().position(|&m| m == layer.blend).unwrap_or(0) as isize;
            let len = modes.len() as isize;
            let next_idx = ((cur_idx + isize::from(delta)).rem_euclid(len)) as usize;
            Some(modes[next_idx].key().to_string())
        } else {
            None
        };
        if let Some(blend) = next_key {
            self.exec(
                "layers.blend",
                CommandInvocation::new("painter.layer.setBlend", serde_json::json!({ "blend": blend })),
            );
        }
    }

    pub(crate) fn step_active_layer_opacity(&mut self, delta: f32) {
        let next_op = if let Ok(g) = self.session.lock()
            && let Ok(docs) = g.slot::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc()
            && let Some(layer) = doc.active_layer()
        {
            Some((layer.opacity + delta).clamp(0.0, 1.0))
        } else {
            None
        };
        if let Some(opacity) = next_op {
            self.exec(
                "layers.opacity",
                CommandInvocation::new("painter.layer.setOpacity", serde_json::json!({ "opacity": opacity })),
            );
        }
    }

    pub(crate) fn handle_kit_event(&mut self, ev: KitEvent) {
        match ev {
            KitEvent::DialogFieldChanged { dialog_id, field, value, .. } => {
                self.exec(
                    "ui_dialog.field",
                    CommandInvocation::new(
                        "ui.dialog.setField",
                        serde_json::json!({ "dialog_id": dialog_id, "field": field, "value": value }),
                    ),
                );
            }
            KitEvent::DialogLivePreviewToggled { dialog_id, enabled, .. } => {
                self.exec(
                    "ui_dialog.live_preview",
                    CommandInvocation::new(
                        "ui.dialog.setLivePreview",
                        serde_json::json!({ "dialog_id": dialog_id, "enabled": enabled }),
                    ),
                );
            }
            KitEvent::DialogButtonPressed { dialog_id, button_id, .. } => {
                self.exec(
                    "ui_dialog.button",
                    CommandInvocation::new(
                        "ui.dialog.pressButton",
                        serde_json::json!({ "dialog_id": dialog_id, "button_id": button_id }),
                    ),
                );
            }
            _ => {}
        }
    }

    pub(crate) fn exec(&mut self, control_id: &str, cmd: CommandInvocation) {
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            if let Err(err) = guard.execute_from(src, cmd) {
                self.status_message = Some(err.to_string());
            } else {
                self.status_message = None;
            }
        }
        self.refresh_snapshot();
    }

    pub(crate) fn refresh_snapshot(&mut self) {
        let prev_active = self.snapshot.active_doc.as_ref().map(|d| d.id);
        self.snapshot = sync_snapshot_with_cache(
            &self.session,
            &mut self.gpu_cache,
            self.open_menu_id.clone(),
            self.hovered_submenu_id.clone(),
            self.open_tool_flyout_id.clone(),
            self.status_message.clone(),
        );
        let next_active = self.snapshot.active_doc.as_ref().map(|d| d.id);
        if prev_active != next_active {
            self.tab_context_menu = None;
        }
        self.snapshot.apply_tab_context(self.tab_context_menu);
        self.tab_context_menu = self.snapshot.tab_context_menu;
        self.snapshot.system_dialog_open = self.system_dialogs.is_open();
        self.sync_new_doc_text_buffers();
    }

    pub(crate) fn open_system_file_dialog(&mut self, kind: SystemDialogKind) -> Task<PainterMsg> {
        self.open_menu_id = None;
        self.hovered_submenu_id = None;
        self.tab_context_menu = None;
        self.open_tool_flyout_id = None;
        let Some(id) = self.system_dialogs.begin(kind) else {
            self.refresh_snapshot();
            return Task::none();
        };
        self.refresh_snapshot();
        match kind {
            SystemDialogKind::OpenFile => Task::perform(
                run_open_file_async(id, SystemDialogSpec::painter_open()),
                PainterMsg::SystemDialogFinished,
            ),
            SystemDialogKind::SaveFile => Task::perform(
                run_save_file_async(id, SystemDialogSpec::painter_export()),
                PainterMsg::SystemDialogFinished,
            ),
            SystemDialogKind::PickFolder => Task::none(),
        }
    }

    pub(crate) fn sync_new_doc_text_buffers(&mut self) {
        let Ok(guard) = self.session.lock() else {
            return;
        };
        let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
            return;
        };
        let Some(modal) = docs.new_doc_modal.as_ref() else {
            return;
        };
        if modal.sync_nonce != self.last_new_doc_sync {
            self.last_new_doc_sync = modal.sync_nonce;
            self.new_doc_inputs = NewDocDraftInputs {
                width_text: format_unit_dim(modal.draft.width_px, modal.draft.ppi, modal.draft.unit),
                height_text: format_unit_dim(modal.draft.height_px, modal.draft.ppi, modal.draft.unit),
                ppi_text: modal.draft.ppi.to_string(),
            };
        }
    }
}
