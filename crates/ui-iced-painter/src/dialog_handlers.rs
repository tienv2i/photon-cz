//! New-document modal, system file dialog, kit dialog, and session refresh handlers.

use std::sync::Arc;
use std::time::Instant;

use iced::{Point, Task};
use photon_painter_engine::{
    BlendMode, ClipboardBuffer, CommandInvocation, CommandSource, PainterDocumentSlot, PainterState, format_unit_dim,
    hash_rgba8_payload, unit_to_px,
};
use photon_painter_system_dialog::{SystemDialogKind, SystemDialogSpec, run_open_files_async, run_save_file_async};
use photon_painter_ui_iced_kit::{KitEvent, NewDocDraftInputs, StudioEvent, ThemeTokens};
use photon_painter_ui_kit::DialogMetrics;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::gpu_cache::sync_snapshot_with_cache;

impl PainterApp {
    pub(crate) fn handle_new_doc_studio_event(&mut self, ev: StudioEvent) {
        match ev {
            StudioEvent::NewDocClose => {
                self.exec("new_doc.close", CommandInvocation::new("painter.newDocDialog.close", serde_json::json!({})));
            }
            StudioEvent::NewDocDragStart => {
                self.dialog_dragging = true;
                self.dialog_drag_cursor = None;
            }
            StudioEvent::NewDocResizeStart => {
                self.dialog_resizing = true;
                self.dialog_resize_cursor = None;
            }
            StudioEvent::NewDocReset => {
                self.exec("new_doc.reset", CommandInvocation::new("painter.newDocDialog.reset", serde_json::json!({})));
            }
            StudioEvent::NewDocFromClipboard => {
                self.exec(
                    "new_doc.from_clipboard",
                    CommandInvocation::new("painter.doc.newFromClipboard", serde_json::json!({})),
                );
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

    /// Hot-path handler for live-preview dialog field changes (`adjust.*`, `filter.*`,
    /// `refineEdge`, `colorRange`, `removeBackground`, `effects`).
    ///
    /// Deduplicates identical values, executes `ui.dialog.setField`, and updates ONLY `ui_dialog`,
    /// `refine_controls`, and canvas preview tiles — never rebuilding `MenuBar`, `Sidebar`,
    /// thumbnails, or histogram. Returns `true` when handled on the hot path.
    pub(crate) fn exec_dialog_field_hot(&mut self, dialog_id: u64, field: &str, value: &serde_json::Value) -> bool {
        self.exec_dialog_field_hot_inner(dialog_id, field, value, false).is_some()
    }

    fn exec_dialog_field_hot_inner(
        &mut self,
        dialog_id: u64,
        field: &str,
        value: &serde_json::Value,
        skip_preview: bool,
    ) -> Option<(bool, bool)> {
        let is_live_dlg = |d: &photon_painter_engine::DialogState| {
            d.preview_command.as_deref() == Some("painter.filter.preview")
                || d.preview_command.as_deref() == Some("painter.effects.preview")
                || d.preview_command.as_deref() == Some("painter.path.blend.preview")
                || d.kind == "painter.select.refineEdge"
                || d.kind == "painter.select.colorRange"
                || d.kind == "painter.layer.removeBackground"
        };
        let (syncs_canvas, unchanged, is_gpu_tone_live) = {
            let Ok(guard) = self.session.lock() else {
                return None;
            };
            let Ok(ui) = guard.slot::<photon_painter_engine::UiState>() else {
                return None;
            };
            let dlg = ui.dialogs.last().filter(|d| d.id == dialog_id && is_live_dlg(d))?;
            let same = dlg.fields.get(field).is_some_and(|cur| match (cur.as_f64(), value.as_f64()) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-6,
                _ => cur == value,
            });
            let syncs = dlg.preview_command.as_deref() == Some("painter.filter.preview")
                || dlg.preview_command.as_deref() == Some("painter.effects.preview")
                || dlg.preview_command.as_deref() == Some("painter.path.blend.preview")
                || dlg.kind == "painter.layer.removeBackground";
            let gpu_tone = crate::tone_dialog_handlers::is_gpu_tone_modal_kind(&dlg.kind) && dlg.live_preview;
            (syncs, same, gpu_tone)
        };
        if unchanged {
            return Some((false, true));
        }
        let cmd = CommandInvocation::new(
            "ui.dialog.setField",
            serde_json::json!({
                "dialog_id": dialog_id,
                "field": field,
                "value": value,
                "skip_preview": skip_preview || is_gpu_tone_live,
            }),
        );
        let viewport = syncs_canvas.then(|| self.visible_doc_viewport()).flatten();
        if let Ok(mut guard) = self.session.lock() {
            if syncs_canvas && let Ok(ws) = guard.slot_mut::<photon_painter_engine::PainterState>() {
                ws.preview_viewport = viewport;
            }
            let _ = guard.execute(cmd);
            if let Ok(ui) = guard.slot::<photon_painter_engine::UiState>() {
                self.snapshot.ui_dialog = photon_painter_ui_kit::DialogViewModel::from_active(ui);
                self.snapshot.refine_controls = crate::snapshot::project_refine_controls(ui);
            }
        }
        if is_gpu_tone_live && self.sync_modal_tone_gpu_preview_if_active() {
            return Some((false, true));
        }
        if !skip_preview && syncs_canvas {
            crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
        }
        Some((syncs_canvas, false))
    }

    /// Flushes a debounced slider live preview when its sequence number is still the latest.
    pub(crate) fn flush_dialog_preview_debounce(&mut self, dialog_id: u64, seq: u64) -> bool {
        let Some((pending_id, pending_seq, syncs_canvas)) = self.pending_dialog_preview else {
            return false;
        };
        if pending_id != dialog_id || pending_seq != seq {
            return false;
        }
        self.pending_dialog_preview = None;
        let viewport = syncs_canvas.then(|| self.visible_doc_viewport()).flatten();
        let cmd = CommandInvocation::new("ui.dialog.flushPreview", serde_json::json!({ "dialog_id": dialog_id }));
        if let Ok(mut guard) = self.session.lock() {
            if syncs_canvas && let Ok(ws) = guard.slot_mut::<photon_painter_engine::PainterState>() {
                ws.preview_viewport = viewport;
            }
            let _ = guard.execute(cmd);
            if let Ok(ui) = guard.slot::<photon_painter_engine::UiState>() {
                self.snapshot.ui_dialog = photon_painter_ui_kit::DialogViewModel::from_active(ui);
                self.snapshot.refine_controls = crate::snapshot::project_refine_controls(ui);
            }
        }
        if syncs_canvas {
            crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
        }
        true
    }

    pub(crate) fn handle_kit_event(&mut self, ev: KitEvent) -> Task<PainterMsg> {
        match ev {
            KitEvent::DialogFieldChanged { dialog_id, field, value, .. } => {
                // Debounce continuous numeric slider drags (~135 ms) so heavy previews never stutter mid-drag.
                let debounce = value.is_number();
                if let Some((syncs_canvas, gpu_handled)) =
                    self.exec_dialog_field_hot_inner(dialog_id, &field, &value, debounce)
                {
                    if debounce && !gpu_handled {
                        self.dialog_preview_debounce_seq = self.dialog_preview_debounce_seq.saturating_add(1);
                        let seq = self.dialog_preview_debounce_seq;
                        self.pending_dialog_preview = Some((dialog_id, seq, syncs_canvas));
                        return schedule_dialog_preview_debounce(dialog_id, seq);
                    }
                    self.pending_dialog_preview = None;
                } else {
                    self.pending_dialog_preview = None;
                    self.exec(
                        "ui_dialog.field",
                        CommandInvocation::new(
                            "ui.dialog.setField",
                            serde_json::json!({ "dialog_id": dialog_id, "field": field, "value": value }),
                        ),
                    );
                }
            }
            KitEvent::DialogLivePreviewToggled { dialog_id, enabled, .. } => {
                self.pending_dialog_preview = None;
                self.exec(
                    "ui_dialog.live_preview",
                    CommandInvocation::new(
                        "ui.dialog.setLivePreview",
                        serde_json::json!({ "dialog_id": dialog_id, "enabled": enabled }),
                    ),
                );
                let _ = self.sync_modal_tone_gpu_preview_if_active();
            }
            KitEvent::DialogButtonPressed { dialog_id, button_id, .. } => {
                self.pending_dialog_preview = None;
                self.exec(
                    "ui_dialog.button",
                    CommandInvocation::new(
                        "ui.dialog.pressButton",
                        serde_json::json!({ "dialog_id": dialog_id, "button_id": button_id }),
                    ),
                );
                let _ = self.sync_modal_tone_gpu_preview_if_active();
                return self.follow_up_unsaved_close();
            }
            KitEvent::DialogDragStart => {
                self.dialog_dragging = true;
                self.dialog_drag_cursor = None;
            }
            KitEvent::DialogResizeStart { pointer, bottom_right } => {
                self.dialog_resizing = true;
                self.dialog_resize_cursor = Some(pointer);
                if let Some([x, y]) = self.dialog_pos {
                    self.dialog_size = Some([bottom_right.x - x, bottom_right.y - y]);
                }
            }
            KitEvent::Picker(ev) => return self.handle_studio_event(ev),
            _ => {}
        }
        Task::none()
    }

    pub(crate) fn handle_global_pointer_move(&mut self, pos: Point) -> Task<PainterMsg> {
        let tokens = ThemeTokens::from_appearance(self.snapshot.theme, self.snapshot.appearance);
        let metrics = DialogMetrics::from_tokens(&tokens.raw);
        let avail = [self.window_size.width.max(200.0), self.window_size.height.max(160.0)];
        let [cap_w, cap_h] = metrics.max_viewport_size(avail);
        let is_new_doc = self.snapshot.new_doc_dialog.is_some();
        let [default_w, default_h] = if is_new_doc {
            photon_painter_ui_iced_kit::new_document::new_document_default_size(self.window_size)
        } else {
            [metrics.card_width.min(cap_w), 420.0_f32.min(cap_h)]
        };
        if self.dialog_resizing {
            if let Some(prev) = self.dialog_resize_cursor.replace(pos) {
                let [cur_w, cur_h] = self.dialog_size.unwrap_or([default_w, default_h]);
                let anchor = self.dialog_pos.unwrap_or_else(|| metrics.initial_top_left(avail, [cur_w, cur_h]));
                let max_from_pos = [(avail[0] - anchor[0] - 12.0).max(160.0), (avail[1] - anchor[1] - 12.0).max(120.0)];
                let [next_w, next_h] = if is_new_doc {
                    [
                        (cur_w + pos.x - prev.x).clamp(380.0_f32.min(max_from_pos[0]), max_from_pos[0]),
                        (cur_h + pos.y - prev.y).clamp(260.0_f32.min(max_from_pos[1]), max_from_pos[1]),
                    ]
                } else {
                    metrics.clamp_size(
                        [max_from_pos[0] + 24.0, max_from_pos[1] + 24.0],
                        [cur_w + pos.x - prev.x, cur_h + pos.y - prev.y],
                    )
                };
                self.dialog_pos = Some(anchor);
                self.dialog_size = Some([next_w, next_h]);
                self.snapshot.dialog_pos = self.dialog_pos;
                self.snapshot.dialog_size = self.dialog_size;
            }
            return Task::none();
        }
        if self.dialog_dragging
            && let Some(prev) = self.dialog_drag_cursor.replace(pos)
        {
            let card_w = self.dialog_size.map_or(default_w, |s| s[0]);
            let card_h =
                self.dialog_size.map_or(if is_new_doc { default_h } else { metrics.min_height.min(cap_h) }, |s| s[1]);
            let cur = self.dialog_pos.unwrap_or_else(|| metrics.initial_top_left(avail, [card_w, default_h]));
            self.dialog_pos = Some(metrics.clamp_top_left(
                avail,
                [card_w, card_h],
                [cur[0] + pos.x - prev.x, cur[1] + pos.y - prev.y],
            ));
            self.snapshot.dialog_pos = self.dialog_pos;
        }
        Task::none()
    }

    pub(crate) fn request_app_close(&mut self, win_id: iced::window::Id) -> Task<PainterMsg> {
        let has_dirty = self
            .session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().map(|d| d.documents.iter().any(|doc| doc.dirty)))
            .unwrap_or(false);
        if has_dirty {
            self.pending_exit_window = Some(win_id);
            self.exec(
                "app.close",
                CommandInvocation::new("painter.doc.closeAll", serde_json::json!({ "for_app_exit": true })),
            );
            Task::none()
        } else {
            self.pending_exit_window = None;
            iced::window::close(win_id)
        }
    }

    pub(crate) fn follow_up_unsaved_close(&mut self) -> Task<PainterMsg> {
        let (needs_save_dialog, has_pending, any_dirty) = self
            .session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<PainterDocumentSlot>().ok().map(|s| {
                    (
                        s.pending_unsaved.as_ref().is_some_and(|p| p.needs_save_dialog),
                        s.pending_unsaved.is_some(),
                        s.documents.iter().any(|d| d.dirty),
                    )
                })
            })
            .unwrap_or((false, false, false));
        if needs_save_dialog {
            return self.open_system_file_dialog(SystemDialogKind::SaveFile);
        }
        if !has_pending
            && let Some(win_id) = self.pending_exit_window.take()
            && !any_dirty
        {
            return iced::window::close(win_id);
        }
        Task::none()
    }

    pub(crate) fn exec(&mut self, control_id: &str, cmd: CommandInvocation) {
        let _ = self.exec_with_output(control_id, cmd);
    }

    pub(crate) fn exec_with_output(&mut self, control_id: &str, cmd: CommandInvocation) -> Option<serde_json::Value> {
        self.execute_prepared(control_id, cmd, None)
    }

    pub(crate) fn execute_prepared(
        &mut self,
        control_id: &str,
        cmd: CommandInvocation,
        png: Option<photon_painter_engine::painter::brush_material::PreparedPng>,
    ) -> Option<serde_json::Value> {
        let cmd_id = cmd.id.clone();
        if matches!(
            cmd_id.as_str(),
            "painter.edit.paste"
                | "painter.edit.pasteInPlace"
                | "painter.doc.newFromClipboard"
                | "painter.newDocDialog.open"
        ) {
            self.pull_system_clipboard_into_session();
        }
        let output = if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            if let Some(prepared) = png {
                *guard.slot_mut::<photon_painter_engine::painter::brush_material::PreparedPng>().ok()? = prepared;
            }
            match guard.execute_from(src, cmd) {
                Ok(out) => {
                    self.status_message =
                        out.data.get("warning_key").and_then(serde_json::Value::as_str).and_then(|key| {
                            guard.slot::<photon_painter_engine::UiState>().ok().map(|ui| ui.i18n.tr(ui.locale, key))
                        });
                    Some(out.data)
                }
                Err(err) => {
                    let msg = err.to_string();
                    if matches!(
                        cmd_id.as_str(),
                        "painter.edit.paste" | "painter.edit.pasteInPlace" | "painter.doc.newFromClipboard"
                    ) && msg.contains("clipboard")
                    {
                        self.status_message = guard
                            .slot::<photon_painter_engine::UiState>()
                            .ok()
                            .map(|ui| ui.i18n.tr(ui.locale, "painter.clipboard.empty_notice"))
                            .or(Some(msg));
                    } else {
                        self.status_message = Some(msg);
                    }
                    None
                }
            }
        } else {
            None
        };
        if output.is_some()
            && matches!(cmd_id.as_str(), "painter.edit.copy" | "painter.edit.copyMerged" | "painter.edit.cut")
        {
            self.push_session_clipboard_to_system();
        }
        if cmd_id == "painter.layer.copySvg"
            && let Some(svg) = output.as_ref().and_then(|d| d.get("svg")).and_then(serde_json::Value::as_str)
        {
            self.system_clipboard.write_text(svg.to_string());
            self.status_message = self.session.lock().ok().and_then(|g| {
                g.slot::<photon_painter_engine::UiState>()
                    .ok()
                    .map(|ui| ui.i18n.tr(ui.locale, "painter.layers.copied_svg"))
            });
        }
        self.sync_gradient_stop_picker_command(&cmd_id);
        self.refresh_snapshot();
        output
    }

    /// Reads the OS system clipboard outside the `Session` lock and updates `PainterState::clipboard`
    /// only when the pixel payload differs from our existing internal buffer (preserving `offset_x/y`
    /// on internal copy/paste roundtrips).
    fn pull_system_clipboard_into_session(&self) {
        let Some(img) = self.system_clipboard.read_rgba8() else {
            return;
        };
        let incoming_hash = hash_rgba8_payload(img.width, img.height, &img.rgba);
        if let Ok(mut guard) = self.session.lock()
            && let Ok(ws) = guard.slot_mut::<PainterState>()
        {
            let same_as_internal = ws.clipboard.as_ref().is_some_and(|c| c.content_hash == incoming_hash);
            if !same_as_internal {
                ws.clipboard = Some(ClipboardBuffer::new(img.width, img.height, 0, 0, img.rgba, true));
            }
        }
    }

    /// Pushes the active `PainterState::clipboard` buffer asynchronously to the persistent OS clipboard worker.
    fn push_session_clipboard_to_system(&self) {
        let payload = self.session.lock().ok().and_then(|guard| {
            guard
                .slot::<PainterState>()
                .ok()
                .and_then(|ws| ws.clipboard.as_ref().map(|c| (c.width, c.height, Arc::clone(&c.rgba))))
        });
        if let Some((w, h, rgba)) = payload {
            self.system_clipboard.write_rgba8(w, h, rgba);
        }
    }

    /// Hot-path command execution for interactive stroke/retouch moves: updates only dirty GPU tiles
    /// without rebuilding menus, sidebar, layer thumbnails, or histogram on every pointer event.
    pub(crate) fn exec_stroke_move(&mut self, control_id: &str, cmd: CommandInvocation) {
        let mut rev_changed = false;
        if let Ok(mut guard) = self.session.lock() {
            let rev_before =
                guard.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision));
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            if let Err(err) = guard.execute_from(src, cmd) {
                self.status_message = Some(err.to_string());
            } else {
                self.status_message = None;
            }
            let rev_after =
                guard.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision));
            rev_changed = rev_before != rev_after || rev_after.is_none();
            if let (Ok(ws), Ok(docs)) = (guard.slot::<PainterState>(), guard.slot::<PainterDocumentSlot>()) {
                self.snapshot.stabilizer_tether = crate::snapshot::active_stabilizer_tether_uv(ws, docs.active_doc());
            }
        }
        if rev_changed {
            crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
        }
    }

    /// Hot-path command execution for continuous view gestures (pan, zoom, scroll-zoom, rotate):
    /// updates only the active document's view transform (and options bar for Zoom/Hand/RotateView
    /// tools) without rebuilding MenuBar, Sidebar, thumbnails, histogram, or GPU caches.
    pub(crate) fn exec_view_only(&mut self, control_id: &str, cmd: CommandInvocation) {
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            match guard.execute_from(src, cmd) {
                Ok(_) => self.status_message = None,
                Err(err) => self.status_message = Some(err.to_string()),
            }
            self.snapshot.status_message = self.status_message.clone();
            if let Ok(docs) = guard.slot::<PainterDocumentSlot>()
                && let Some(doc) = docs.active_doc()
            {
                if let Some(summary) = self.snapshot.active_doc.as_mut()
                    && summary.id == doc.id
                {
                    let zoom_changed = summary.zoom_override != doc.zoom_override;
                    summary.zoom_override = doc.zoom_override;
                    summary.pan = doc.pan;
                    summary.view_rotation_deg = doc.view_rotation_deg;
                    summary.view_rotation_rad = doc.view_rotation_rad();
                    summary.view_mirror_h = doc.view_mirror_h;
                    if zoom_changed && let Some(tab) = self.snapshot.doc_tabs.tabs.iter_mut().find(|t| t.id == doc.id) {
                        let zoom_text = match doc.zoom_override {
                            Some(z) => format!("{:.0}%", z * 100.0),
                            None => self.snapshot.fit_label.clone(),
                        };
                        tab.zoom_label = format!("{zoom_text} · {}", doc.color_mode.short_tag());
                    }
                }
                if matches!(
                    self.snapshot.active_tool,
                    photon_painter_engine::PainterTool::Zoom
                        | photon_painter_engine::PainterTool::Hand
                        | photon_painter_engine::PainterTool::RotateView
                ) && let Ok(ws) = guard.slot::<photon_painter_engine::PainterState>()
                {
                    let ui = guard.slot::<photon_painter_engine::UiState>().ok();
                    let tr = |k: &str| ui.map_or_else(|| k.to_string(), |u| u.i18n.tr(u.locale, k));
                    let default_retouch;
                    let retouch = match guard.slot::<photon_painter_engine::painter::RetouchState>() {
                        Ok(r) => r,
                        Err(_) => {
                            default_retouch = photon_painter_engine::painter::RetouchState::default();
                            &default_retouch
                        }
                    };
                    self.snapshot.options_bar = crate::options_snapshot::build_options_bar(
                        ws,
                        retouch,
                        self.snapshot.active_doc.as_ref(),
                        &docs.fonts.active_family,
                        docs.right_flyout.as_deref(),
                        &tr,
                    );
                }
            }
        }
    }

    /// Hot-path selection-outline step: executes the deferred drag command and updates only the
    /// GPU marching-ants offset + guide snap flags, skipping a full `PainterSnapshot` rebuild.
    pub(crate) fn exec_selection_outline_step(&mut self, control_id: &str, cmd: CommandInvocation) {
        let mut info = None;
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            match guard.execute_from(src, cmd) {
                Ok(_) => self.status_message = None,
                Err(err) => self.status_message = Some(err.to_string()),
            }
            if let (Ok(ws), Ok(docs)) =
                (guard.slot::<photon_painter_engine::PainterState>(), guard.slot::<PainterDocumentSlot>())
                && let (Some(mv), Some(doc)) = (ws.active_selection_move.as_ref(), docs.active_doc())
            {
                info = Some((mv.last_ix, mv.last_iy, mv.start_bbox, doc.size, ws.snap_enabled && ws.show_guides));
            }
        }
        let Some((ix, iy, start_bbox, size, snap_active)) = info else {
            return;
        };
        let width = size.width.max(1) as f32;
        let height = size.height.max(1) as f32;
        let offset = [ix as f32 / width, iy as f32 / height];
        if self.snapshot.selection_offset_uv != offset {
            self.snapshot.selection_offset_uv = offset;
        }
        for guide in &mut self.snapshot.guides {
            guide.snapped = snap_active
                && start_bbox.is_some_and(|bounds| {
                    let bounds = bounds.translate(ix, iy);
                    let (start, end) = if guide.horizontal { (bounds.y0, bounds.y1) } else { (bounds.x0, bounds.x1) };
                    let guide_pos = f64::from(guide.pos_px);
                    let edges = [f64::from(start), (f64::from(start) + f64::from(end)) * 0.5, f64::from(end)];
                    edges.into_iter().any(|edge| (edge - guide_pos).abs() <= 0.5)
                });
        }
    }

    /// Hot-path path-node drag step: executes the node move preview and updates only the vector
    /// overlay knots and wire segments, skipping a full `PainterSnapshot` rebuild.
    pub(crate) fn exec_path_hot_step(&mut self, control_id: &str, cmd: CommandInvocation) {
        let mut overlay = None;
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            match guard.execute_from(src, cmd) {
                Ok(_) => self.status_message = None,
                Err(err) => self.status_message = Some(err.to_string()),
            }
            if let (Ok(ws), Ok(docs)) =
                (guard.slot::<photon_painter_engine::PainterState>(), guard.slot::<PainterDocumentSlot>())
                && let Some(doc) = docs.active_doc()
            {
                overlay = Some(crate::snapshot::project_vector_overlay(doc, ws));
            }
        }
        crate::gpu_cache::sync_path_edit_preview(&self.session, &mut self.gpu_cache, &mut self.snapshot);
        if let Some((knots, wires, hovered)) = overlay {
            self.snapshot.vector_knots = knots;
            self.snapshot.vector_wire_segments = wires;
            self.snapshot.hovered_vector_segments = hovered;
        }
    }

    pub(crate) fn exec_path_node_step(&mut self, control_id: &str, cmd: CommandInvocation) {
        self.exec_path_hot_step(control_id, cmd);
    }

    /// Hot-path pen edit (`addPoint`, `dragHandle`, `popPoint`): updates only `snapshot.pen_knots`
    /// and the projected vector overlay knots/wireframes, skipping a full `PainterSnapshot` rebuild.
    pub(crate) fn exec_pen_hot_path(&mut self, control_id: &str, cmd: CommandInvocation) {
        let mut pen_knots = None;
        let mut overlay = None;
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            match guard.execute_from(src, cmd) {
                Ok(_) => self.status_message = None,
                Err(err) => self.status_message = Some(err.to_string()),
            }
            if let (Ok(ws), Ok(docs)) =
                (guard.slot::<photon_painter_engine::PainterState>(), guard.slot::<PainterDocumentSlot>())
            {
                let active_id = docs.active_id;
                pen_knots = Some(
                    ws.active_pen
                        .as_ref()
                        .filter(|p| active_id == Some(p.doc_id))
                        .map_or_else(Vec::new, |p| p.knots.clone()),
                );
                if let Some(doc) = docs.active_doc() {
                    overlay = Some(crate::snapshot::project_vector_overlay(doc, ws));
                }
            }
        }
        if let Some(knots) = pen_knots {
            self.snapshot.pen_knots = knots;
        }
        if let Some((knots, wires, hovered)) = overlay {
            self.snapshot.vector_knots = knots;
            self.snapshot.vector_wire_segments = wires;
            self.snapshot.hovered_vector_segments = hovered;
        }
    }

    fn sync_inactive_gpu_cache(&mut self) {
        let Some((target_id, live_ids)) = self.session.lock().ok().and_then(|guard| {
            let docs = guard.slot::<PainterDocumentSlot>().ok()?;
            let live_ids: Vec<u64> = docs.documents.iter().map(|d| d.id).collect();
            let target_id = (!docs.splash_open).then_some(docs.active_id).flatten();
            Some((target_id, live_ids))
        }) else {
            return;
        };
        self.inactive_gpu_cache.retain_live(&live_ids);
        if self.gpu_cache.as_ref().is_some_and(|c| Some(c.doc_id) != target_id)
            && let Some(prev) = self.gpu_cache.take()
            && live_ids.contains(&prev.doc_id)
        {
            self.inactive_gpu_cache.insert(prev, 0);
        }
        if self.gpu_cache.is_none()
            && let Some(tid) = target_id
        {
            self.gpu_cache = self.inactive_gpu_cache.take(tid);
        }
        let active_bytes = self.gpu_cache.as_ref().map_or(0, crate::gpu_cache::lru::cached_doc_bytes);
        self.inactive_gpu_cache.evict_for_active(active_bytes);
    }

    pub(crate) fn import_brush_image(
        &mut self,
        target: &'static str,
        mode: &'static str,
        title: String,
    ) -> Task<PainterMsg> {
        use photon_painter_system_dialog::{FileFilterSpec, run_open_file_async};
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        let Some(id) = self.system_dialogs.begin(SystemDialogKind::OpenFile) else { return Task::none() };
        let spec = SystemDialogSpec {
            title: Some(title),
            filters: vec![FileFilterSpec { name: "Brush / Image", extensions: &["png", "gbr", "gih", "abr"] }],
            ..Default::default()
        };
        Task::perform(
            async move {
                let res = run_open_file_async(id, spec).await;
                res.path.map(photon_painter_engine::painter::brush_material::PreparedPng::decode)
            },
            move |png| PainterMsg::BrushImageFinished(target, mode, id, png),
        )
    }

    pub(crate) fn open_swatches_gpl_dialog(&mut self, import: bool, title: String) -> Task<PainterMsg> {
        use photon_painter_system_dialog::{FileFilterSpec, run_open_file_async};
        let kind = if import { SystemDialogKind::OpenFile } else { SystemDialogKind::SaveFile };
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        let Some(id) = self.system_dialogs.begin(kind) else { return Task::none() };
        let mut spec = SystemDialogSpec {
            title: Some(title),
            filters: vec![FileFilterSpec { name: "GIMP Palette", extensions: &["gpl"] }],
            ..Default::default()
        };
        if !import {
            spec.default_file_name = Some("palette.gpl".to_string());
        }
        Task::perform(
            async move {
                let res =
                    if import { run_open_file_async(id, spec).await } else { run_save_file_async(id, spec).await };
                res.path
            },
            move |path| PainterMsg::SwatchesGplFinished { import, id, path },
        )
    }

    pub(crate) fn handle_swatches_gpl_finished(
        &mut self,
        import: bool,
        id: u64,
        path: Option<std::path::PathBuf>,
    ) -> Task<PainterMsg> {
        if self.system_dialogs.complete(id)
            && let Some(path) = path
        {
            let cmd = if import { "painter.swatches.import" } else { "painter.swatches.export" };
            let tag = if import { "swatches.import" } else { "swatches.export" };
            self.exec(tag, CommandInvocation::new(cmd, serde_json::json!({ "path": path.to_string_lossy() })));
        }
        Task::none()
    }

    pub(crate) fn try_intercept_file_dialog_command(
        &mut self,
        command_id: &str,
        params: &serde_json::Value,
    ) -> Option<Task<PainterMsg>> {
        match command_id {
            "painter.dialog.open" => Some(self.open_system_file_dialog(SystemDialogKind::OpenFile)),
            "painter.dialog.export" => Some(self.open_system_file_dialog(SystemDialogKind::SaveFile)),
            "painter.doc.save" if self.active_doc_has_no_path() => {
                Some(self.open_system_file_dialog(SystemDialogKind::SaveFile))
            }
            "painter.recorder.start" if params.get("dir").is_none() => Some(self.open_recorder_folder_dialog()),
            "painter.layer.addFile" if params.get("path").is_none() => Some(self.open_file_layer_dialog()),
            _ => None,
        }
    }

    pub(crate) fn open_recorder_folder_dialog(&mut self) -> Task<PainterMsg> {
        use photon_painter_system_dialog::run_pick_folder_async;
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        let Some(id) = self.system_dialogs.begin(SystemDialogKind::PickFolder) else { return Task::none() };
        Task::perform(async move { run_pick_folder_async(id, SystemDialogSpec::default()).await.path }, move |path| {
            PainterMsg::RecorderFolderFinished(id, path)
        })
    }

    pub(crate) fn handle_recorder_folder_finished(
        &mut self,
        id: u64,
        path: Option<std::path::PathBuf>,
    ) -> Task<PainterMsg> {
        if self.system_dialogs.complete(id)
            && let Some(path) = path
        {
            self.exec(
                "recorder.start",
                CommandInvocation::new("painter.recorder.start", serde_json::json!({ "dir": path.to_string_lossy() })),
            );
        }
        Task::none()
    }

    pub(crate) fn open_file_layer_dialog(&mut self) -> Task<PainterMsg> {
        use photon_painter_system_dialog::{FileFilterSpec, run_open_file_async};
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        let Some(id) = self.system_dialogs.begin(SystemDialogKind::OpenFile) else { return Task::none() };
        let spec = SystemDialogSpec {
            filters: vec![FileFilterSpec {
                name: "Images",
                extensions: &["png", "jpg", "jpeg", "webp", "bmp", "tiff"],
            }],
            ..Default::default()
        };
        Task::perform(async move { run_open_file_async(id, spec).await.path }, move |path| {
            PainterMsg::FileLayerOpenFinished(id, path)
        })
    }

    pub(crate) fn handle_file_layer_open_finished(
        &mut self,
        id: u64,
        path: Option<std::path::PathBuf>,
    ) -> Task<PainterMsg> {
        if self.system_dialogs.complete(id)
            && let Some(path) = path
        {
            self.exec(
                "layer.addFile",
                CommandInvocation::new("painter.layer.addFile", serde_json::json!({ "path": path.to_string_lossy() })),
            );
        }
        Task::none()
    }

    fn refresh_brush_preview(&mut self) {
        use photon_painter_engine::painter::{
            brush_material::BrushPreview,
            scratchpad::{HEIGHT, WIDTH},
        };
        if self.scratch_handle.is_some()
            || self.snapshot.right_sidebar.active_flyout_id.as_deref()
                != Some(photon_painter_ui_kit::BRUSH_SETTINGS_FLYOUT_ID)
        {
            self.brush_preview = None;
            return;
        }
        let next = self.session.lock().ok().and_then(|s| s.slot::<PainterState>().ok().map(BrushPreview::new));
        if self.brush_preview.as_ref().map(|(key, _)| key) != next.as_ref() {
            self.brush_preview = next.map(|key| {
                let handle = iced::widget::image::Handle::from_rgba(WIDTH, HEIGHT, key.render());
                (key, handle)
            });
        }
    }

    fn sync_crop_ui_from_session(&mut self, prev_tool: photon_painter_engine::PainterTool) {
        if self.snapshot.active_tool != photon_painter_engine::PainterTool::Crop {
            self.crop_draft = None;
            self.crop_drag = None;
            self.last_crop_click = None;
            return;
        }
        let Some(doc_id) = self.snapshot.active_doc.as_ref().map(|d| d.id) else {
            self.crop_draft = None;
            self.crop_drag = None;
            return;
        };
        let mut engine_rect = self.session.lock().ok().and_then(|g| {
            let ws = g.slot::<PainterState>().ok()?;
            photon_painter_engine::painter::crop::active_rect_for_doc(ws, doc_id)
        });
        // Entering Crop via shortcut (`C`) while a selection is active seeds the crop frame from selection bounds.
        if prev_tool != photon_painter_engine::PainterTool::Crop
            && engine_rect.is_none()
            && let Ok(mut g) = self.session.lock()
        {
            let sel_rect = g
                .slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|slot| slot.active_doc())
                .and_then(|doc| doc.selection.as_ref()?.bounds())
                .filter(|b| !b.is_empty())
                .map(|b| [f64::from(b.x0), f64::from(b.y0), f64::from(b.x1), f64::from(b.y1)]);
            if let Some(r) = sel_rect
                && let Ok(ws) = g.slot_mut::<PainterState>()
            {
                ws.crop_rect = Some(r);
                ws.crop_rect_doc_id = Some(doc_id);
                engine_rect = Some(r);
            }
        }
        if self.crop_drag.is_none() {
            self.crop_draft = engine_rect;
        }
    }

    pub(crate) fn refresh_snapshot(&mut self) {
        if let Ok(guard) = self.session.lock() {
            use photon_painter_engine::painter::scratchpad::{HEIGHT, Scratchpad, WIDTH};
            if let Ok(pad) = guard.slot::<Scratchpad>()
                && self.scratch_handle.as_ref().is_none_or(|(rev, _)| *rev != pad.revision)
            {
                self.scratch_handle = (!pad.surface.is_empty()).then(|| {
                    (
                        pad.revision,
                        iced::widget::image::Handle::from_rgba(WIDTH, HEIGHT, pad.surface.to_rgba8(WIDTH, HEIGHT)),
                    )
                });
            }
            self.last_synced_session_rev = guard.revision();
        }
        self.sync_inactive_gpu_cache();
        let prev_geometry = (self.snapshot.active_tool, self.snapshot.geometry);
        let prev_active = self.snapshot.active_doc.as_ref().map(|d| d.id);
        let was_object_finder = self.object_tool_active() && self.snapshot.object_finder;
        let was_showing_all = self.snapshot.object_show_all;
        let previous_refine = self.snapshot.refine_image.take();
        let had_refine = self.snapshot.refine_controls.is_some();
        self.snapshot = sync_snapshot_with_cache(
            &self.session,
            &mut self.gpu_cache,
            self.open_menu_id.clone(),
            self.hovered_submenu_id.clone(),
            self.open_tool_flyout_id.clone(),
            self.status_message.clone(),
        );
        self.refresh_brush_preview();
        if prev_geometry != (self.snapshot.active_tool, self.snapshot.geometry)
            || prev_active != self.snapshot.active_doc.as_ref().map(|d| d.id)
            || self.snapshot.splash_open
        {
            self.geometry_points.clear();
        }
        let modal_open = self.system_dialogs.is_open()
            || self.snapshot.new_doc_dialog.is_some()
            || self.snapshot.ui_dialog.is_some()
            || self.snapshot.color_picker.is_some();
        if modal_open {
            self.active_toolbar_popover = None;
        }
        self.snapshot.recovery_banner = if self.recovery_count > 0
            && let Ok(guard) = self.session.lock()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            let tr = |k: &str| ui.i18n.tr(ui.locale, k);
            crate::snapshot::RecoveryBannerSpec::for_count(self.recovery_count, &tr)
        } else {
            None
        };
        self.sync_toolbar_popover_state();
        self.sync_liquify_ui_from_session();
        self.sync_camera_raw_ui_from_session();
        self.sync_ai_studio_ui_from_session();
        self.sync_ai_models_ui_from_session();
        self.option_text_drafts.clear();
        self.sync_size_dialog_from_session();
        self.sync_crop_ui_from_session(prev_geometry.0);
        if let Some(draft) = self.gradient_editor.as_ref()
            && let Ok(guard) = self.session.lock()
            && let Ok(ws) = guard.slot::<photon_painter_engine::PainterState>()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            let tr = |k: &str| ui.i18n.tr(ui.locale, k);
            self.snapshot.gradient_editor = Some(draft.to_spec(ws, &tr));
        } else {
            self.snapshot.gradient_editor = None;
        }
        self.sync_gradient_stop_picker_live();
        self.sync_tone_dialogs();
        let next_dialog_id = self
            .snapshot
            .new_doc_dialog
            .as_ref()
            .map(|_| u64::MAX)
            .or_else(|| self.snapshot.color_picker.as_ref().map(|picker| picker.dialog_id))
            .or_else(|| self.snapshot.gradient_editor.as_ref().map(|_| u64::MAX - 1))
            .or_else(|| self.snapshot.ui_dialog.as_ref().map(|dialog| dialog.id));
        if next_dialog_id != self.last_dialog_id {
            self.last_dialog_id = next_dialog_id;
            self.dialog_dragging = false;
            self.dialog_drag_cursor = None;
            self.dialog_resizing = false;
            self.dialog_resize_cursor = None;
            self.dialog_size = None;
            self.dialog_pos = next_dialog_id.map(|id| {
                let tokens = ThemeTokens::from_appearance(self.snapshot.theme, self.snapshot.appearance);
                let metrics = DialogMetrics::from_tokens(&tokens.raw);
                let avail = [self.window_size.width.max(200.0), self.window_size.height.max(160.0)];
                let [cap_w, cap_h] = metrics.max_viewport_size(avail);
                let card_size = if id == u64::MAX {
                    photon_painter_ui_iced_kit::new_document::new_document_default_size(self.window_size)
                } else {
                    let height = self
                        .snapshot
                        .ui_dialog
                        .as_ref()
                        .and_then(|model| model.compact_form_height(metrics))
                        .unwrap_or(440.0);
                    [metrics.card_width.min(cap_w), cap_h.min(height)]
                };
                metrics.initial_top_left(avail, card_size)
            });
        }
        self.snapshot.dialog_pos = self.dialog_pos;
        self.snapshot.dialog_size = self.dialog_size;
        if self.snapshot.refine_controls.is_none() {
            self.refine_gesture = Default::default();
        } else if had_refine && prev_active == self.snapshot.active_doc.as_ref().map(|doc| doc.id) {
            self.snapshot.refine_image = previous_refine;
        }
        let next_active = self.snapshot.active_doc.as_ref().map(|d| d.id);
        self.sync_object_finder(was_object_finder && prev_active == next_active, was_showing_all);
        if self.snapshot.active_tool != photon_painter_engine::PainterTool::Lasso
            || self.snapshot.lasso_mode != photon_painter_engine::LassoMode::Magnetic
            || prev_active != next_active
        {
            self.magnetic_lasso = Default::default();
        }
        if prev_active != next_active {
            if let Some(active_id) = next_active {
                let tabs = &self.snapshot.doc_tabs.tabs;
                if let Some(idx) = tabs.iter().position(|t| t.id == active_id) {
                    let rel_x = if tabs.len() <= 1 { 0.0 } else { (idx as f32) / ((tabs.len() - 1) as f32) };
                    self.pending_tab_bar_scroll = Some(rel_x.clamp(0.0, 1.0));
                }
            }
            self.move_start_doc_pos = None;
            self.moving_layer = false;
            self.moving_selection_float = false;
            self.move_float_copy = false;
            self.temp_move_cmd = false;
            self.lasso_draft.clear();
            self.quick_select_draft.clear();
            self.selection_outline_start_doc_pos = None;
            self.moving_selection_outline = false;
            self.transform_drag = None;
            self.transform_interactive_cpu = false;
            if self.drag_box.is_some_and(|b| {
                matches!(
                    b.tool,
                    photon_painter_engine::PainterTool::Move | photon_painter_engine::PainterTool::MarqueeRect
                )
            }) {
                self.drag_box = None;
            }
            self.tab_context_menu = None;
            self.layer_context_menu = None;
            self.brush_picker_anchor = None;
            self.last_stroke_doc_pos = None;
            self.renaming_layer = None;
        }
        let rename_ref = self.renaming_layer.as_ref().map(|(id, s)| (*id, s.as_str()));
        self.snapshot.apply_layer_ui_state(
            self.layer_filter_open,
            &self.layer_filter_query,
            rename_ref,
            self.bg_popup_open,
        );
        self.snapshot.brush_panel_section = self.brush_panel_section;
        self.snapshot.apply_tab_context(self.tab_context_menu);
        self.tab_context_menu = self.snapshot.tab_context_menu;
        self.snapshot.apply_layer_context(self.layer_context_menu);
        self.layer_context_menu = self.snapshot.layer_context_menu;
        self.snapshot.brush_picker_anchor = self.brush_picker_anchor;
        self.snapshot.open_tool_flyout_anchor = self.open_tool_flyout_anchor;
        self.snapshot.system_dialog_open = self.system_dialogs.is_open();
        let stage_sz = self.last_stage_size.unwrap_or_else(|| {
            iced::Size::new((self.window_size.width - 390.0).max(200.0), (self.window_size.height - 120.0).max(200.0))
        });
        if let Ok(guard) = self.session.lock() {
            self.snapshot.apply_fit_zoom(stage_sz, &guard);
        }
        self.sync_new_doc_text_buffers();
        self.sync_inline_text_buffer();
    }

    fn sync_inline_text_buffer(&mut self) {
        if let Some(spec) = self.snapshot.inline_text.as_ref() {
            if self.inline_text_layer_id != Some(spec.layer_id) {
                let body = self.snapshot.inline_text_body.as_deref().unwrap_or("");
                self.inline_text_content = iced::widget::text_editor::Content::with_text(body);
                self.inline_text_layer_id = Some(spec.layer_id);
            }
        } else if self.inline_text_layer_id.is_some() {
            self.inline_text_layer_id = None;
            self.inline_text_content = iced::widget::text_editor::Content::new();
        }
    }

    pub(crate) fn open_system_file_dialog(&mut self, kind: SystemDialogKind) -> Task<PainterMsg> {
        self.open_menu_id = None;
        self.hovered_submenu_id = None;
        self.tab_context_menu = None;
        self.layer_context_menu = None;
        self.open_tool_flyout_id = None;
        self.open_tool_flyout_anchor = None;
        if self.block_system_dialog_if_virtual() {
            return Task::none();
        }
        let Some(id) = self.system_dialogs.begin(kind) else {
            self.refresh_snapshot();
            return Task::none();
        };
        self.refresh_snapshot();
        match kind {
            SystemDialogKind::OpenFile => Task::perform(
                run_open_files_async(id, SystemDialogSpec::painter_open()),
                PainterMsg::OpenFilesDialogFinished,
            ),
            SystemDialogKind::SaveFile => {
                let mut spec = SystemDialogSpec::painter_export();
                if let Some(title) = self.snapshot.active_doc.as_ref().map(|d| d.title.as_str()) {
                    let stem = std::path::Path::new(title).file_stem().and_then(|s| s.to_str()).unwrap_or(title);
                    if !stem.trim().is_empty() {
                        spec.default_file_name = Some(format!("{stem}.pcz"));
                    }
                }
                Task::perform(run_save_file_async(id, spec), PainterMsg::SystemDialogFinished)
            }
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

/// Schedules a non-blocking 135 ms one-shot debounce tick for live dialog slider previews.
impl PainterApp {
    pub(crate) fn visible_doc_viewport(&self) -> Option<photon_painter_engine::PixelRect> {
        let stage_size = self.last_stage_size?;
        let doc = self.snapshot.active_doc.as_ref()?;
        let zoom = doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(stage_size)).max(0.05);
        let space = photon_painter_ui_iced_kit::StageCoordSpace {
            stage_size,
            draw_w: doc.width.max(1) as f32 * zoom,
            draw_h: doc.height.max(1) as f32 * zoom,
            pan: doc.pan,
            rad: doc.view_rotation_deg.to_radians(),
            mirror_h: doc.view_mirror_h,
            doc_width: doc.width,
            doc_height: doc.height,
        };
        let corners = [
            space.to_doc(iced::Point::new(0.0, 0.0)),
            space.to_doc(iced::Point::new(stage_size.width, 0.0)),
            space.to_doc(iced::Point::new(stage_size.width, stage_size.height)),
            space.to_doc(iced::Point::new(0.0, stage_size.height)),
        ];
        let mut x0 = i32::MAX;
        let mut y0 = i32::MAX;
        let mut x1 = i32::MIN;
        let mut y1 = i32::MIN;
        for [px, py] in corners {
            x0 = x0.min(px.floor() as i32);
            y0 = y0.min(py.floor() as i32);
            x1 = x1.max(px.ceil() as i32);
            y1 = y1.max(py.ceil() as i32);
        }
        let rect = photon_painter_engine::PixelRect::new(x0, y0, x1, y1)
            .intersect(&photon_painter_engine::PixelRect::new(0, 0, doc.width as i32, doc.height as i32));
        (!rect.is_empty()).then_some(rect)
    }

    fn sync_size_dialog_from_session(&mut self) {
        let Ok(guard) = self.session.lock() else {
            return;
        };
        let Ok(ui) = guard.slot::<photon_painter_engine::UiState>() else {
            return;
        };
        let active = ui
            .dialogs
            .last()
            .filter(|d| d.kind == "painter.image_size" || d.kind == "painter.canvas_size")
            .map(|d| (d.id, d.kind == "painter.image_size"));
        let Some((dlg_id, is_img)) = active else {
            self.size_dialog = None;
            return;
        };
        let needs_new = self.size_dialog.as_ref().is_none_or(|s| s.dialog_id != dlg_id);
        if needs_new {
            let Some((w, h, dpi, bg)) = guard
                .slot::<PainterDocumentSlot>()
                .ok()
                .and_then(|s| s.active_doc().map(|d| (d.size.width, d.size.height, d.dpi, d.background_rgba)))
            else {
                return;
            };
            self.size_dialog =
                Some(crate::components::size_dialog::SizeDialogState::new(dlg_id, is_img, w, h, dpi, bg));
        }
        if let Some(dlg) = self.size_dialog.as_mut() {
            dlg.sync_labels(|k| ui.i18n.tr(ui.locale, k));
        }
    }

    pub(crate) fn handle_size_dialog_event(
        &mut self,
        ev: crate::components::size_dialog::SizeDialogMsg,
    ) -> Task<PainterMsg> {
        use crate::components::size_dialog::SizeDialogMsg;
        match ev {
            SizeDialogMsg::Cancel => {
                self.size_dialog = None;
                self.exec("size_dialog.cancel", CommandInvocation::new("ui.dialog.cancel", serde_json::json!({})));
            }
            SizeDialogMsg::Apply | SizeDialogMsg::Ok => {
                let close_after = matches!(ev, SizeDialogMsg::Ok);
                let Some(dlg) = self.size_dialog.as_ref() else {
                    return Task::none();
                };
                if let Some(err_msg) = dlg.validate_inputs() {
                    if let Some(d) = self.size_dialog.as_mut() {
                        d.error = Some(err_msg);
                    }
                    return Task::none();
                }
                let [w, h] = dlg.binding.pixel_size();
                let dpi = dlg.binding.dpi.round().clamp(1.0, 2400.0) as u16;
                let (cmd_id, params) = if dlg.is_image_size {
                    (
                        "painter.doc.resize",
                        serde_json::json!({
                            "width": w,
                            "height": h,
                            "dpi": dpi,
                            "mode": dlg.mode.id(),
                            "filter": dlg.filter.id(),
                            "bg_choice": dlg.bg_choice.id(),
                            "bg_color": dlg.bg_color,
                        }),
                    )
                } else {
                    (
                        "painter.doc.canvasSize",
                        serde_json::json!({
                            "width": w,
                            "height": h,
                            "anchor": dlg.anchor.id(),
                            "bg_choice": dlg.bg_choice.id(),
                            "bg_color": dlg.bg_color,
                        }),
                    )
                };
                let exec_res = self.session.lock().ok().map(|mut g| g.execute(CommandInvocation::new(cmd_id, params)));
                match exec_res {
                    Some(Ok(_)) => {
                        self.refresh_snapshot();
                        let new_bg = self
                            .session
                            .lock()
                            .ok()
                            .and_then(|g| {
                                g.slot::<photon_painter_engine::PainterDocumentSlot>()
                                    .ok()
                                    .and_then(|s| s.active_doc().map(|d| d.background_rgba))
                            })
                            .unwrap_or([255, 255, 255, 255]);
                        if close_after {
                            self.size_dialog = None;
                            self.exec(
                                "size_dialog.close",
                                CommandInvocation::new("ui.dialog.cancel", serde_json::json!({})),
                            );
                        } else if let Some(d) = self.size_dialog.as_mut() {
                            d.refresh_after_apply(w, h, dpi, new_bg);
                        }
                    }
                    Some(Err(err)) => {
                        if let Some(d) = self.size_dialog.as_mut() {
                            d.error = Some(err.to_string());
                        }
                    }
                    None => {}
                }
            }
            other => {
                if let Some(dlg) = self.size_dialog.as_mut() {
                    dlg.apply_event(&other);
                }
            }
        }
        Task::none()
    }
}

fn schedule_dialog_preview_debounce(dialog_id: u64, seq: u64) -> Task<PainterMsg> {
    Task::perform(
        async move {
            let (tx, rx) = iced::futures::channel::oneshot::channel();
            let _ = std::thread::Builder::new().name("painter-preview-debounce".to_string()).spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(135));
                let _ = tx.send(());
            });
            let _ = rx.await;
        },
        move |_| PainterMsg::DialogPreviewDebounceTick { dialog_id, seq },
    )
}
