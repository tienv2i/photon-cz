//! Event dispatch, hot-path preview, Alt-clipping, Eyedropper sampling, and On-Image TAT
//! handlers for the floating **Levels** (`Ctrl+L`) and **Curves** (`Ctrl+M`) dialogs (`L6`).

use iced::{Task, keyboard, mouse};
use photon_painter_engine::painter::{AutoLevelsKind, CurvesParams, LevelsParams, auto_levels_analyze};
use photon_painter_engine::{CommandInvocation, PainterDocumentSlot, PainterState, UiState};
use photon_painter_ui_iced_kit::{CurvesDialogEvent, LevelsDialogEvent, StagePointerEvent};
use serde_json::{Value, json};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::tone_dialog_state::{
    CurvesDialogState, CustomCurvePreset, LevelsDialogState, auto_curves_from_surface, render_levels_clipping_preview,
};

/// Returns `true` for standard modal adjustment dialogs that render via zero-mutation GPU proxy preview.
pub(crate) fn is_gpu_tone_modal_kind(kind: &str) -> bool {
    matches!(
        kind,
        "painter.adjust.bc"
            | "painter.adjust.exposure"
            | "painter.adjust.colorBalance"
            | "painter.adjust.posterize"
            | "painter.adjust.threshold"
    )
}

impl PainterApp {
    pub(crate) fn tr_key(&self, key: &str) -> String {
        self.session
            .lock()
            .ok()
            .and_then(|g| g.slot::<UiState>().ok().map(|ui| ui.i18n.tr(ui.locale, key)))
            .unwrap_or_else(|| key.to_string())
    }

    /// Synchronizes floating Levels & Curves dialog state with `UiState::dialog`.
    pub(crate) fn sync_tone_dialogs(&mut self) {
        let (levels_id, curves_id, gpu_modal_live) = self
            .session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<UiState>()
                    .ok()
                    .and_then(|ui| ui.dialogs.last().map(|d| (d.kind.clone(), d.id, d.live_preview)))
            })
            .map_or((None, None, false), |(kind, id, live)| {
                (
                    (kind == "painter.adjust.levels").then_some(id),
                    (kind == "painter.adjust.curves").then_some(id),
                    is_gpu_tone_modal_kind(&kind) && live,
                )
            });

        if levels_id.is_none() && curves_id.is_none() && !gpu_modal_live {
            crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, true);
        } else if gpu_modal_live {
            let _ = self.sync_modal_tone_gpu_preview_if_active();
        }

        if let Some(id) = levels_id {
            if self.levels_dialog.as_ref().is_none_or(|s| s.dialog_id != id) {
                let hist = self.compute_active_filter_histogram();
                self.levels_dialog = Some(LevelsDialogState::new(id, hist));
            }
        } else {
            self.levels_dialog = None;
        }

        if let Some(id) = curves_id {
            if self.curves_dialog.as_ref().is_none_or(|s| s.dialog_id != id) {
                let hist = self.compute_active_filter_histogram();
                self.curves_dialog = Some(CurvesDialogState::new(id, hist));
            }
        } else {
            self.curves_dialog = None;
        }

        self.refresh_tone_dialog_specs();
    }

    /// Re-syncs or clears the GPU proxy preview for modal tone adjustments (`bc`, `exposure`, `colorBalance`,
    /// `posterize`, `threshold`) without mutating CPU `doc.raster_surface`.
    pub(crate) fn sync_modal_tone_gpu_preview_if_active(&mut self) -> bool {
        let modal = self.session.lock().ok().and_then(|g| {
            let ui = g.slot::<UiState>().ok()?;
            let dlg = ui.dialogs.last().filter(|d| is_gpu_tone_modal_kind(&d.kind))?;
            Some((dlg.kind.clone(), dlg.live_preview, dlg.fields.clone()))
        });
        let Some((kind, live, fields)) = modal else {
            return false;
        };
        if !live {
            crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, false);
            return true;
        }
        let f = |k: &str, def: f32| fields.get(k).and_then(Value::as_f64).map_or(def, |v| v as f32);
        match kind.as_str() {
            "painter.adjust.bc" => {
                let luts =
                    crate::gpu_cache::tone_preview::brightness_contrast_luts(f("brightness", 0.0), f("contrast", 0.0));
                crate::gpu_cache::sync_tone_lut_gpu_preview(
                    &self.session,
                    &mut self.gpu_cache,
                    &mut self.snapshot,
                    &luts,
                )
            }
            "painter.adjust.exposure" => {
                let lut = photon_painter_engine::painter::adjustments::exposure_lut(
                    f("exposure", 0.0),
                    f("offset", 0.0),
                    f("gamma", 1.0),
                );
                crate::gpu_cache::sync_tone_lut_gpu_preview(
                    &self.session,
                    &mut self.gpu_cache,
                    &mut self.snapshot,
                    &[lut, lut, lut],
                )
            }
            "painter.adjust.colorBalance" => {
                let sh = [f("shadows_r", 0.0), f("shadows_g", 0.0), f("shadows_b", 0.0)];
                let md = [f("midtones_r", 0.0), f("midtones_g", 0.0), f("midtones_b", 0.0)];
                let hi = [f("highlights_r", 0.0), f("highlights_g", 0.0), f("highlights_b", 0.0)];
                let preserve = fields.get("preserve_luminosity").and_then(Value::as_bool).unwrap_or(true);
                let luts = photon_painter_engine::painter::adjustments::color_balance_luts(sh, md, hi, preserve);
                crate::gpu_cache::sync_tone_lut_gpu_preview(
                    &self.session,
                    &mut self.gpu_cache,
                    &mut self.snapshot,
                    &luts,
                )
            }
            "painter.adjust.posterize" => {
                let levels = f("levels", 4.0).round().clamp(2.0, 255.0) as u32;
                let lut = photon_painter_engine::painter::adjustments::posterize_lut(levels);
                crate::gpu_cache::sync_tone_lut_gpu_preview(
                    &self.session,
                    &mut self.gpu_cache,
                    &mut self.snapshot,
                    &[lut, lut, lut],
                )
            }
            "painter.adjust.threshold" => {
                let level = f("level", 128.0).round().clamp(1.0, 255.0) as u8;
                crate::gpu_cache::sync_tone_pixel_gpu_preview(
                    &self.session,
                    &mut self.gpu_cache,
                    &mut self.snapshot,
                    move |px| photon_painter_engine::painter::adjustments::threshold_pixel(px, level),
                )
            }
            _ => false,
        }
    }

    pub(crate) fn refresh_tone_dialog_specs(&mut self) {
        let hist = self.gpu_cache.as_ref().and_then(|c| c.histogram.as_ref().map(|(_, _, h)| h));
        let Ok(guard) = self.session.lock() else {
            return;
        };
        let Ok(ui) = guard.slot::<UiState>() else {
            return;
        };
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);
        self.snapshot.levels_dialog = self.levels_dialog.as_ref().map(|s| s.to_spec(hist, &tr));
        self.snapshot.curves_dialog =
            self.curves_dialog.as_ref().map(|s| s.to_spec(hist, &self.custom_curve_presets, &tr));
    }

    pub(crate) fn handle_levels_dialog_event(&mut self, ev: LevelsDialogEvent) -> Task<PainterMsg> {
        match ev {
            LevelsDialogEvent::StartDrag => {
                self.dialog_dragging = true;
                self.dialog_drag_cursor = None;
                Task::none()
            }
            LevelsDialogEvent::Confirm => {
                let payload = self
                    .levels_dialog
                    .as_ref()
                    .map_or_else(|| LevelsParams::default().to_json(), |s| s.params.to_json());
                let dialog_id = self.levels_dialog.as_ref().map(|s| s.dialog_id);
                self.levels_dialog = None;
                self.snapshot.levels_dialog = None;
                crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, true);
                self.exec("levels.commit", CommandInvocation::new("painter.filter.commit", payload));
                if let Some(id) = dialog_id {
                    self.exec("levels.close", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })));
                }
                Task::none()
            }
            LevelsDialogEvent::Cancel => {
                let dialog_id = self.levels_dialog.as_ref().map(|s| s.dialog_id);
                self.levels_dialog = None;
                self.snapshot.levels_dialog = None;
                crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, true);
                if let Some(id) = dialog_id {
                    self.exec("levels.cancel", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })));
                }
                Task::none()
            }
            LevelsDialogEvent::Auto => {
                if let Some(computed) = self.compute_auto_levels_for_active_session()
                    && let Some(st) = self.levels_dialog.as_mut()
                {
                    st.params = computed;
                    st.clipping = None;
                    let live = st.live_preview;
                    let luts = st.params.compile_rgb_luts();
                    let payload = st.params.to_json();
                    self.refresh_tone_dialog_specs();
                    self.dispatch_tone_lut_preview(live, luts, payload);
                }
                Task::none()
            }
            other => {
                let Some(st) = self.levels_dialog.as_mut() else {
                    return Task::none();
                };
                let (needs_preview, _immediate) = st.apply_event(other);
                let clipping = st.clipping;
                let live = st.live_preview;
                let params = st.params;
                self.refresh_tone_dialog_specs();
                if needs_preview {
                    if let Some(handle) = clipping {
                        self.apply_levels_clipping_overlay(params, handle);
                    } else {
                        self.dispatch_tone_lut_preview(live, params.compile_rgb_luts(), params.to_json());
                    }
                }
                Task::none()
            }
        }
    }

    pub(crate) fn handle_curves_dialog_event(&mut self, ev: CurvesDialogEvent) -> Task<PainterMsg> {
        match ev {
            CurvesDialogEvent::StartDrag => {
                self.dialog_dragging = true;
                self.dialog_drag_cursor = None;
                Task::none()
            }
            CurvesDialogEvent::Confirm => {
                let payload = self
                    .curves_dialog
                    .as_ref()
                    .map_or_else(|| CurvesParams::default().to_json(), |s| s.params.to_json());
                let dialog_id = self.curves_dialog.as_ref().map(|s| s.dialog_id);
                self.curves_dialog = None;
                self.snapshot.curves_dialog = None;
                crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, true);
                self.exec("curves.commit", CommandInvocation::new("painter.filter.commit", payload));
                if let Some(id) = dialog_id {
                    self.exec("curves.close", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })));
                }
                Task::none()
            }
            CurvesDialogEvent::Cancel => {
                let dialog_id = self.curves_dialog.as_ref().map(|s| s.dialog_id);
                self.curves_dialog = None;
                self.snapshot.curves_dialog = None;
                crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, true);
                if let Some(id) = dialog_id {
                    self.exec("curves.cancel", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })));
                }
                Task::none()
            }
            CurvesDialogEvent::Auto => {
                if let Some(computed) = self.compute_auto_curves_for_active_session()
                    && let Some(st) = self.curves_dialog.as_mut()
                {
                    st.params = computed;
                    st.selected_idx = None;
                    st.active_preset_id = "custom".to_string();
                    let live = st.live_preview;
                    let luts = st.params.compile_rgb_luts();
                    let payload = st.params.to_json();
                    self.refresh_tone_dialog_specs();
                    self.dispatch_tone_lut_preview(live, luts, payload);
                }
                Task::none()
            }
            CurvesDialogEvent::SavePreset => {
                let prefix = self.tr_key("painter.curves.custom_preset");
                if let Some(st) = self.curves_dialog.as_mut() {
                    let n = self.custom_curve_presets.len() + 1;
                    let id = format!("custom_{n}");
                    let name = format!("{prefix} {n}");
                    self.custom_curve_presets.push(CustomCurvePreset {
                        id: id.clone(),
                        name,
                        params: st.params.clone(),
                    });
                    st.active_preset_id = id;
                    self.refresh_tone_dialog_specs();
                }
                Task::none()
            }
            CurvesDialogEvent::DeletePreset => {
                if let Some(st) = self.curves_dialog.as_mut() {
                    let target = st.active_preset_id.clone();
                    self.custom_curve_presets.retain(|p| p.id != target);
                    st.active_preset_id = "default".to_string();
                    self.refresh_tone_dialog_specs();
                }
                Task::none()
            }
            other => {
                let Some(st) = self.curves_dialog.as_mut() else {
                    return Task::none();
                };
                let (needs_preview, _immediate) = st.apply_event(other, &self.custom_curve_presets);
                let live = st.live_preview;
                let luts = st.params.compile_rgb_luts();
                let payload = st.params.to_json();
                self.refresh_tone_dialog_specs();
                if needs_preview {
                    self.dispatch_tone_lut_preview(live, luts, payload);
                }
                Task::none()
            }
        }
    }

    /// Intercepts canvas press for Levels/Curves Eyedropper sampling or Curves On-Image TAT drag.
    pub(crate) fn try_tone_dialog_canvas_press(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> bool {
        if btn != mouse::Button::Left {
            return false;
        }
        let Some(rgb) = self.sample_pre_filter_pixel(ev.doc_pos[0], ev.doc_pos[1]) else {
            return false;
        };
        if let Some(st) = self.levels_dialog.as_mut()
            && st.apply_eyedropper_sample(rgb)
        {
            let live = st.live_preview;
            let luts = st.params.compile_rgb_luts();
            let payload = st.params.to_json();
            self.refresh_tone_dialog_specs();
            self.dispatch_tone_lut_preview(live, luts, payload);
            return true;
        }
        if let Some(st) = self.curves_dialog.as_mut() {
            if st.apply_eyedropper_sample(rgb) {
                let live = st.live_preview;
                let luts = st.params.compile_rgb_luts();
                let payload = st.params.to_json();
                self.refresh_tone_dialog_specs();
                self.dispatch_tone_lut_preview(live, luts, payload);
                return true;
            }
            if st.tat_active && st.begin_tat_drag(rgb, ev.stage_pos.y) {
                let live = st.live_preview;
                let luts = st.params.compile_rgb_luts();
                let payload = st.params.to_json();
                self.refresh_tone_dialog_specs();
                self.dispatch_tone_lut_preview(live, luts, payload);
                return true;
            }
        }
        false
    }

    /// Updates Curves On-Image TAT vertical drag on canvas pointer move.
    pub(crate) fn try_tone_dialog_canvas_move(&mut self, ev: StagePointerEvent) -> bool {
        let Some(st) = self.curves_dialog.as_mut() else {
            return false;
        };
        if !st.update_tat_drag(ev.stage_pos.y) {
            return false;
        }
        let live = st.live_preview;
        let luts = st.params.compile_rgb_luts();
        let payload = st.params.to_json();
        self.refresh_tone_dialog_specs();
        self.dispatch_tone_lut_preview(live, luts, payload);
        true
    }

    /// Finishes Curves On-Image TAT drag on pointer release.
    pub(crate) fn try_tone_dialog_canvas_release(&mut self) -> bool {
        if let Some(st) = self.curves_dialog.as_mut()
            && st.tat_drag.take().is_some()
        {
            return true;
        }
        false
    }

    /// Handles Arrow / Delete keys for the selected Curves control point.
    pub(crate) fn try_curves_dialog_key(&mut self, key: &keyboard::Key, mods: keyboard::Modifiers) -> bool {
        let Some(st) = self.curves_dialog.as_mut() else {
            return false;
        };
        let step = if mods.shift() { 10 } else { 1 };
        let changed = match key.as_ref() {
            keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => st.handle_key(-step, 0, false),
            keyboard::Key::Named(keyboard::key::Named::ArrowRight) => st.handle_key(step, 0, false),
            keyboard::Key::Named(keyboard::key::Named::ArrowUp) => st.handle_key(0, step, false),
            keyboard::Key::Named(keyboard::key::Named::ArrowDown) => st.handle_key(0, -step, false),
            keyboard::Key::Named(keyboard::key::Named::Delete | keyboard::key::Named::Backspace) => {
                st.handle_key(0, 0, true)
            }
            _ => return false,
        };
        if changed {
            let live = st.live_preview;
            let luts = st.params.compile_rgb_luts();
            let payload = st.params.to_json();
            self.refresh_tone_dialog_specs();
            self.dispatch_tone_lut_preview(live, luts, payload);
        }
        changed
    }

    fn dispatch_tone_lut_preview(&mut self, live_preview: bool, luts: [[u8; 256]; 3], fallback_payload: Value) {
        if !live_preview {
            let had_gpu = self.gpu_cache.as_ref().is_some_and(|c| c.tone_proxy.is_some());
            crate::gpu_cache::clear_tone_gpu_preview(&mut self.gpu_cache, &mut self.snapshot, false);
            if !had_gpu {
                self.restore_filter_base_for_preview_off();
            }
            return;
        }
        if crate::gpu_cache::sync_tone_lut_gpu_preview(&self.session, &mut self.gpu_cache, &mut self.snapshot, &luts) {
            return;
        }
        let cmd = CommandInvocation::new("painter.filter.preview", fallback_payload);
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(cmd);
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    fn restore_filter_base_for_preview_off(&mut self) {
        if let Ok(mut guard) = self.session.lock() {
            let base = guard.slot::<PainterState>().ok().and_then(|ws| ws.active_filter.clone());
            if let Some(sess) = base
                && let Ok(docs) = guard.slot_mut::<PainterDocumentSlot>()
                && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
                && let Ok(surf) = doc.raster_surface_mut(sess.layer_id)
            {
                *surf = (*sess.base_surface).clone();
                doc.touch();
            }
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    fn apply_levels_clipping_overlay(&mut self, params: LevelsParams, handle: photon_painter_ui_kit::LevelsHandle) {
        if crate::gpu_cache::sync_levels_clipping_gpu_overlay(
            &self.session,
            &mut self.gpu_cache,
            &mut self.snapshot,
            params,
            handle,
        ) {
            return;
        }
        if let Ok(mut guard) = self.session.lock() {
            let sess = guard.slot::<PainterState>().ok().and_then(|ws| ws.active_filter.clone());
            if let Some(sess) = sess
                && let Ok(docs) = guard.slot_mut::<PainterDocumentSlot>()
                && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
            {
                let size = doc.size;
                let mask = doc.selection.clone();
                let clipped = render_levels_clipping_preview(&sess.base_surface, size, mask.as_ref(), params, handle);
                if let Ok(surf) = doc.raster_surface_mut(sess.layer_id) {
                    *surf = clipped;
                    doc.touch();
                }
            }
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    fn sample_pre_filter_pixel(&self, doc_x: f64, doc_y: f64) -> Option<[u8; 3]> {
        let guard = self.session.lock().ok()?;
        let sess = guard.slot::<PainterState>().ok()?.active_filter.as_ref()?;
        let px = sess.base_surface.read_pixel(doc_x.floor() as i32, doc_y.floor() as i32);
        Some([px[0], px[1], px[2]])
    }

    fn compute_auto_levels_for_active_session(&self) -> Option<LevelsParams> {
        let guard = self.session.lock().ok()?;
        let sess = guard.slot::<PainterState>().ok()?.active_filter.as_ref()?;
        let docs = guard.slot::<PainterDocumentSlot>().ok()?;
        let doc = docs.active_doc().filter(|d| d.id == sess.doc_id)?;
        Some(auto_levels_analyze(&sess.base_surface, doc.size, doc.selection.as_ref(), AutoLevelsKind::Tone))
    }

    fn compute_active_filter_histogram(&self) -> Option<photon_painter_engine::RgbHistogram256> {
        let guard = self.session.lock().ok()?;
        let sess = guard.slot::<PainterState>().ok()?.active_filter.as_ref()?;
        let docs = guard.slot::<PainterDocumentSlot>().ok()?;
        let doc = docs.active_doc().filter(|d| d.id == sess.doc_id)?;
        let rect = photon_painter_engine::painter::PixelRect::from_size(doc.size);
        let max_dim = doc.size.width.max(doc.size.height);
        let scale = (max_dim / 512).max(1);
        let rgba = if scale > 1 {
            let (small, small_size) =
                photon_painter_engine::painter::filters::downsample_region_box(&sess.base_surface, rect, scale);
            small.copy_rect_rgba8(photon_painter_engine::painter::PixelRect::from_size(small_size), None)
        } else {
            sess.base_surface.copy_rect_rgba8(rect, None)
        };
        Some(photon_painter_engine::RgbHistogram256::from_rgba8(&rgba))
    }

    fn compute_auto_curves_for_active_session(&self) -> Option<CurvesParams> {
        let guard = self.session.lock().ok()?;
        let sess = guard.slot::<PainterState>().ok()?.active_filter.as_ref()?;
        let docs = guard.slot::<PainterDocumentSlot>().ok()?;
        let doc = docs.active_doc().filter(|d| d.id == sess.doc_id)?;
        Some(auto_curves_from_surface(&sess.base_surface, doc.size, doc.selection.as_ref()))
    }
}
