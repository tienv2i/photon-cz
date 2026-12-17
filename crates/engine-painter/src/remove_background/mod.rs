//! Remove Background algorithm & non-blocking async dialog (`L2`, zero GUI).
//!
//! Ported from PhotoCraft `layer.removeBackground` (`cutout_cmds.rs`, v0.24.4):
//! Select Subject (scoped to the layer's content bounds with opaque-object-on-transparency
//! fallback) + guided edge refinement, applied non-destructively as a `LayerMask`.

mod worker;

use std::sync::Arc;

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogFieldKind, DialogFieldSpec, UiState,
};
use serde_json::{Value, json};

use crate::channels::ChannelTarget;
use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::{LayerEditTarget, LayerMask};
use crate::selection::SelectionMask;
use crate::selection_magnetic::sample_pixel;
use crate::selection_matting::{QuickRefineOptions, refine_subject_mask};
use crate::selection_segment::{Interrupt, Region, Sampler, select_subject_with};
use crate::surface::TiledSurface;
use crate::tools::PainterState;

pub(crate) use worker::PreviewWorker;
use worker::{RemoveBgJob, RemoveBgProgress};

pub const DIALOG_KIND: &str = "painter.layer.removeBackground";

/// Active Remove Background dialog session: holds pre-dialog state for lossless Cancel/Undo
/// and caches the detected subject mask so edge-refinement sliders preview smoothly.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveRemoveBgSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub orig_mask: Option<LayerMask>,
    pub orig_edit_target: LayerEditTarget,
    pub orig_channel_target: ChannelTarget,
    pub orig_selection: Option<SelectionMask>,
    /// Cached `(sample_all_layers, Option<(subject_mask, exact_alpha_edge)>)`.
    pub subject_cache: Option<(bool, Option<(SelectionMask, bool)>)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RemoveBgParams {
    pub(crate) sample_all_layers: bool,
    pub(crate) refine: bool,
    pub(crate) radius: f32,
    pub(crate) smart_radius: bool,
    pub(crate) smooth: f32,
    pub(crate) feather: f32,
    pub(crate) contrast: f32,
    pub(crate) shift_edge: f32,
}

impl Default for RemoveBgParams {
    fn default() -> Self {
        Self {
            sample_all_layers: false,
            refine: true,
            radius: 2.0,
            smart_radius: true,
            smooth: 10.0,
            feather: 0.5,
            contrast: 10.0,
            shift_edge: 0.0,
        }
    }
}

impl RemoveBgParams {
    fn from_value(v: &Value) -> Self {
        let d = Self::default();
        let num = |k: &str, def: f32, lo: f32, hi: f32| {
            v.get(k).and_then(Value::as_f64).map_or(def, |x| (x as f32).clamp(lo, hi))
        };
        let flag = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        Self {
            sample_all_layers: flag("sample_all_layers", flag("sampleAllLayers", d.sample_all_layers)),
            refine: flag("refine", d.refine),
            radius: num("radius", d.radius, 0.0, 16.0),
            smart_radius: flag("smart_radius", d.smart_radius),
            smooth: num("smooth", d.smooth, 0.0, 100.0),
            feather: num("feather", d.feather, 0.0, 50.0),
            contrast: num("contrast", d.contrast, 0.0, 100.0),
            shift_edge: num("shift_edge", d.shift_edge, -100.0, 100.0),
        }
    }
}

struct LayerOrDocSampler<'a> {
    doc: &'a PainterDocument,
    layer_surface: Option<&'a TiledSurface>,
    sample_all: bool,
}

impl LayerOrDocSampler<'_> {
    fn read_rgba8(&self, x: i32, y: i32) -> [u8; 4] {
        if self.sample_all {
            sample_pixel(self.doc, x, y, true)
        } else if let Some(surf) = self.layer_surface {
            surf.read_pixel(x, y)
        } else {
            sample_pixel(self.doc, x, y, false)
        }
    }
}

impl Sampler for LayerOrDocSampler<'_> {
    fn rgba(&self, rect: PixelRect) -> Vec<[f32; 4]> {
        let mut out = Vec::with_capacity((rect.width() as usize).saturating_mul(rect.height() as usize));
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let p = self.read_rgba8(x, y);
                out.push([
                    f32::from(p[0]) / 255.0,
                    f32::from(p[1]) / 255.0,
                    f32::from(p[2]) / 255.0,
                    f32::from(p[3]) / 255.0,
                ]);
            }
        }
        out
    }
}

fn validate_raster_layer(doc: &PainterDocument, layer_id: u64) -> Result<&TiledSurface> {
    let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer selected".into()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer \"{}\" is locked", layer.name)));
    }
    match &layer.kind {
        LayerKind::Raster(surf) => Ok(surf),
        _ => Err(EngineError::Failed("Remove Background requires a raster pixel layer".into())),
    }
}

fn subject_area(surface: &TiledSurface, canvas: PixelRect, sample_all: bool) -> PixelRect {
    if sample_all {
        return canvas;
    }
    match surface.content_bounds().map(|b| b.intersect(&canvas)) {
        Some(b) if !b.is_empty() => b,
        _ => canvas,
    }
}

fn fills_opaque(surface: &TiledSurface, area: PixelRect) -> bool {
    if area.is_empty() {
        return false;
    }
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            if surface.read_pixel(x, y)[3] < 255 {
                return false;
            }
        }
    }
    true
}

pub(crate) fn find_subject_cancellable(
    doc: &PainterDocument,
    layer_id: u64,
    sample_all: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<(SelectionMask, bool)>> {
    let surface = validate_raster_layer(doc, layer_id)?;
    let canvas = PixelRect::from_size(doc.size);
    let area = subject_area(surface, canvas, sample_all);
    let sampler = LayerOrDocSampler { doc, layer_surface: Some(surface), sample_all };
    let ctl = Interrupt { cancel: cancelled };
    if let Ok(Some(region)) = select_subject_with(&sampler, area, &ctl) {
        return Ok(Some((region.to_mask(false), false)));
    }
    if cancelled() {
        return Ok(None);
    }
    if area != canvas
        && fills_opaque(surface, area)
        && let Ok(Some(found)) = select_subject_with(&sampler, canvas, &ctl)
    {
        let found_mask = found.to_mask(false);
        let near = found.bbox.intersect(&area);
        let touches = (near.y0..near.y1).any(|y| (near.x0..near.x1).any(|x| found_mask.byte_at(x, y) >= 128));
        if touches {
            let len = (area.width() as usize).saturating_mul(area.height() as usize);
            let exact = Region { bbox: area, mask: vec![255; len] };
            return Ok(Some((exact.to_mask(true), true)));
        }
    }
    Ok(None)
}

pub(crate) fn refine_if_needed_cancellable(
    doc: &PainterDocument,
    layer_id: u64,
    base: &SelectionMask,
    exact: bool,
    params: RemoveBgParams,
    cancelled: &dyn Fn() -> bool,
) -> Result<SelectionMask> {
    if !params.refine || exact {
        return Ok(base.clone());
    }
    let surface = validate_raster_layer(doc, layer_id)?;
    let sampler = LayerOrDocSampler { doc, layer_surface: Some(surface), sample_all: params.sample_all_layers };
    let read = |x: i32, y: i32| sampler.read_rgba8(x, y);
    refine_subject_mask(
        base,
        doc.size,
        &read,
        QuickRefineOptions {
            radius: params.radius,
            smart_radius: params.smart_radius,
            smooth: params.smooth,
            feather: params.feather,
            contrast: params.contrast,
            shift_edge: params.shift_edge,
        },
        cancelled,
    )
    .ok_or_else(|| EngineError::Failed("cancelled".into()))
}

fn doc_by_id(slot: &PainterDocumentSlot, id: u64) -> Option<&PainterDocument> {
    slot.documents.iter().find(|d| d.id == id)
}

fn doc_by_id_mut(slot: &mut PainterDocumentSlot, id: u64) -> Option<&mut PainterDocument> {
    slot.documents.iter_mut().find(|d| d.id == id)
}

fn set_dialog_progress(session: &mut Session, progress: Option<photon_painter_engine_ui::DialogProgress>) {
    if let Ok(ui) = session.slot_mut::<UiState>()
        && let Some(dlg) = ui.dialogs.iter_mut().rev().find(|d| d.kind == DIALOG_KIND)
        && dlg.progress != progress
    {
        dlg.progress = progress;
        ui.bump_revision();
    }
}

fn restore_active_session(session: &mut Session, clear_state: bool) {
    if let Ok(worker) = session.slot_mut::<PreviewWorker>() {
        worker.cancel();
    }
    set_dialog_progress(session, None);
    let active = {
        let Ok(ws) = session.slot_mut::<PainterState>() else { return };
        if clear_state { ws.active_remove_bg.take() } else { ws.active_remove_bg.clone() }
    };
    let Some(st) = active else { return };
    if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = doc_by_id_mut(slot, st.doc_id)
    {
        if let Some(layer) = doc.layer_mut(st.layer_id) {
            layer.mask = st.orig_mask;
        }
        doc.edit_target = st.orig_edit_target;
        doc.channel_target = st.orig_channel_target;
        doc.selection = st.orig_selection;
        doc.touch();
    }
}

fn dialog_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "reset".into(),
            label: "Reset".into(),
            label_key: Some("ui.button.reset".into()),
            command_id: "ui.dialog.reset".into(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "cancel".into(),
            label: "Cancel".into(),
            label_key: Some("ui.button.cancel".into()),
            command_id: "ui.dialog.cancel".into(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "confirm".into(),
            label: "OK".into(),
            label_key: Some("ui.button.ok".into()),
            command_id: DIALOG_KIND.into(),
            params: Value::Null,
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
    ]
}

fn field_spec(key: &str, label_key: &str, kind: DialogFieldKind) -> DialogFieldSpec {
    DialogFieldSpec { key: key.into(), label: String::new(), label_key: Some(label_key.into()), kind, disabled: false }
}

/// Opens the Remove Background modal dialog and starts an async background preview job.
pub fn handle_dialog_open(session: &mut Session, _args: &Value) -> Result<Value> {
    restore_active_session(session, true);
    let active_session = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".into()))?;
        let _ = validate_raster_layer(doc, lid)?;
        let orig_mask = doc.layer(lid).and_then(|l| l.mask.clone());
        ActiveRemoveBgSession {
            doc_id: doc.id,
            layer_id: lid,
            orig_mask,
            orig_edit_target: doc.edit_target,
            orig_channel_target: doc.channel_target,
            orig_selection: doc.selection.clone(),
            subject_cache: None,
        }
    };
    session.slot_mut::<PainterState>()?.active_remove_bg = Some(active_session);

    let d = RemoveBgParams::default();
    let fields = json!({
        "sample_all_layers": d.sample_all_layers,
        "refine": d.refine,
        "radius": d.radius,
        "smart_radius": d.smart_radius,
        "smooth": d.smooth,
        "feather": d.feather,
        "contrast": d.contrast,
        "shift_edge": d.shift_edge,
    });
    let specs = vec![
        field_spec("sample_all_layers", "painter.remove_bg.sample_all", DialogFieldKind::Toggle),
        field_spec("refine", "painter.remove_bg.refine", DialogFieldKind::Toggle),
        field_spec("radius", "painter.refine.radius", DialogFieldKind::Number { min: 0.0, max: 16.0, step: 0.5 }),
        field_spec("smart_radius", "painter.refine.smart_radius", DialogFieldKind::Toggle),
        field_spec("smooth", "painter.refine.smooth", DialogFieldKind::Number { min: 0.0, max: 100.0, step: 1.0 }),
        field_spec("feather", "painter.select.feather", DialogFieldKind::Number { min: 0.0, max: 50.0, step: 0.5 }),
        field_spec(
            "contrast",
            "painter.select.magnetic.contrast",
            DialogFieldKind::Number { min: 0.0, max: 100.0, step: 1.0 },
        ),
        field_spec(
            "shift_edge",
            "painter.refine.shift_edge",
            DialogFieldKind::Number { min: -100.0, max: 100.0, step: 1.0 },
        ),
    ];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": DIALOG_KIND,
            "title": "Remove Background",
            "title_key": "painter.remove_bg.title",
            "confirm_command": DIALOG_KIND,
            "preview_command": "painter.layer.removeBackground.preview",
            "cancel_command": "painter.layer.removeBackground.cancel",
            "show_live_preview": true,
            "live_preview": true,
            "fields": fields.clone(),
            "field_specs": specs,
            "buttons": dialog_buttons(),
        }),
    ))?;
    let _ = handle_preview(session, &fields);
    Ok(json!({ "opened": DIALOG_KIND }))
}

/// Submits a non-blocking async Remove Background preview job on the worker thread.
pub fn handle_preview(session: &mut Session, args: &Value) -> Result<Value> {
    if args.get("live_preview").and_then(Value::as_bool) == Some(false) {
        restore_active_session(session, false);
        return Ok(json!({ "preview": false }));
    }
    let Some(st) = session.slot::<PainterState>()?.active_remove_bg.clone() else {
        return Ok(json!({ "preview": false }));
    };
    let params = RemoveBgParams::from_value(args);
    let cached_subject = match &st.subject_cache {
        Some((cached_all, Some(pair))) if *cached_all == params.sample_all_layers => Some(pair.clone()),
        _ => None,
    };
    let doc_clone = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = doc_by_id(slot, st.doc_id).ok_or_else(|| EngineError::Failed("no active document".into()))?;
        doc.clone()
    };
    let progress = {
        let worker = session.slot_mut::<PreviewWorker>()?;
        let _ = worker.submit(RemoveBgJob {
            doc: doc_clone,
            doc_id: st.doc_id,
            layer_id: st.layer_id,
            params,
            cached_subject,
            progress: Arc::new(RemoveBgProgress::default()),
        });
        worker.progress()
    };
    set_dialog_progress(session, progress);
    Ok(json!({ "preview": true, "queued": true }))
}

/// Polls the background Remove Background worker, syncing dialog progress and applying finished masks.
/// Returns `(mask_applied, progress_changed)`.
pub fn poll_remove_bg_preview(session: &mut Session) -> (bool, bool) {
    let completed = session.slot::<PreviewWorker>().ok().and_then(PreviewWorker::poll);
    if let Some(res) = completed {
        if let Ok(ws) = session.slot_mut::<PainterState>()
            && let Some(active) = ws.active_remove_bg.as_mut()
            && active.doc_id == res.doc_id
            && active.layer_id == res.layer_id
        {
            active.subject_cache = Some((res.sample_all_layers, res.subject));
        }
        if let Some(refined) = res.refined {
            let mask = LayerMask::from_selection(&refined);
            if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
                && let Some(doc) = doc_by_id_mut(slot, res.doc_id)
            {
                if let Some(layer) = doc.layer_mut(res.layer_id) {
                    layer.mask = Some(mask);
                }
                doc.touch();
            }
            set_dialog_progress(session, None);
            return (true, true);
        }
        restore_active_session(session, false);
        return (true, true);
    }
    let progress = session.slot::<PreviewWorker>().ok().and_then(PreviewWorker::progress);
    let changed = session.slot::<UiState>().ok().is_some_and(|ui| {
        ui.dialogs.iter().rev().find(|d| d.kind == DIALOG_KIND).is_some_and(|d| d.progress != progress)
    });
    if changed {
        set_dialog_progress(session, progress);
    }
    (false, changed)
}

/// Cancels an open Remove Background dialog, aborts any in-flight worker job, and restores the mask.
/// When invoked while the dialog is still open (e.g. toggling Live Preview OFF), preserves `active_remove_bg`.
pub fn handle_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let dialog_still_open =
        session.slot::<UiState>().ok().is_some_and(|ui| ui.dialogs.iter().any(|d| d.kind == DIALOG_KIND));
    restore_active_session(session, !dialog_still_open);
    Ok(json!({ "cancelled": true }))
}

/// Commits Remove Background as a single undoable step (works from both dialog OK and headless CLI/MCP).
pub fn handle_apply(session: &mut Session, args: &Value) -> Result<Value> {
    if let Ok(worker) = session.slot_mut::<PreviewWorker>() {
        worker.cancel();
    }
    set_dialog_progress(session, None);
    let cached = session.slot_mut::<PainterState>()?.active_remove_bg.take();
    let params = RemoveBgParams::from_value(args);
    let (doc_id, layer_id, pre_subject) = if let Some(st) = cached {
        if let Some(doc) = doc_by_id_mut(session.slot_mut::<PainterDocumentSlot>()?, st.doc_id) {
            if let Some(layer) = doc.layer_mut(st.layer_id) {
                layer.mask = st.orig_mask;
            }
            doc.edit_target = st.orig_edit_target;
            doc.channel_target = st.orig_channel_target;
            doc.selection = st.orig_selection;
        }
        let sub = st.subject_cache.and_then(|(all, f)| (all == params.sample_all_layers).then_some(f)).flatten();
        (st.doc_id, st.layer_id, sub)
    } else {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".into()))?;
        let lid = args
            .get("layer_id")
            .and_then(Value::as_u64)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer selected".into()))?;
        (doc.id, lid, None)
    };

    let (refined, bounds) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = doc_by_id(slot, doc_id).ok_or_else(|| EngineError::Failed("no active document".into()))?;
        let _ = validate_raster_layer(doc, layer_id)?;
        let (base, exact) = match pre_subject {
            Some(pair) => pair,
            None => find_subject_cancellable(doc, layer_id, params.sample_all_layers, &|| false)?
                .ok_or_else(|| EngineError::Failed("no subject found".into()))?,
        };
        let refined = refine_if_needed_cancellable(doc, layer_id, &base, exact, params, &|| false)?;
        let bounds = refined.bounds().map_or([0, 0, 0, 0], |b| [b.x0, b.y0, b.width() as i32, b.height() as i32]);
        (refined, bounds)
    };

    let mask = LayerMask::from_selection(&refined);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = doc_by_id_mut(slot, doc_id).ok_or_else(|| EngineError::Failed("no active document".into()))?;
    if let Some(layer) = doc.layer_mut(layer_id) {
        layer.mask = Some(mask);
    }
    doc.selection = None;
    if doc.active_layer_id == Some(layer_id) {
        doc.edit_target = LayerEditTarget::Mask;
        doc.channel_target = ChannelTarget::LayerMask;
    }
    doc.touch();
    Ok(json!({ "layer_id": layer_id, "bounds": bounds }))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use photon_painter_engine_core::registry::Install;
    use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
    use photon_painter_engine_ui::{Locale, UiState};
    use serde_json::json;

    use crate::doc::PainterDocumentSlot;
    use crate::mask::LayerEditTarget;

    fn test_session() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        Session::from_install(install)
    }

    fn paint_disc_scene(session: &mut Session, w: u32, h: u32) -> Result<u64> {
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": w, "height": h })))?;
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no layer".into()))?;
        let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        let (cx, cy, r2) = (w as f32 * 0.5, h as f32 * 0.5, (w.min(h) as f32 * 0.28).powi(2));
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let d2 = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
                let c = if d2 <= r2 { [220, 48, 36, 255] } else { [42, 110, 185, 255] };
                surf.write_pixel(x, y, c);
            }
        }
        doc.touch();
        Ok(lid)
    }

    fn wait_for_preview(session: &mut Session) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let (applied, _) = super::poll_remove_bg_preview(session);
            if applied {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn remove_background_async_dialog_previews_cancels_confirms_and_undoes() -> Result<()> {
        let mut session = test_session();
        let lid = paint_disc_scene(&mut session, 120, 96)?;

        // Open dialog: returns immediately with progress and finishes asynchronously on worker.
        session.execute(CommandInvocation::new("painter.dialog.removeBackground", json!({})))?;
        {
            let ui = session.slot::<UiState>()?;
            let dlg = ui.dialogs.last().ok_or_else(|| EngineError::Failed("dialog not open".into()))?;
            assert_eq!(dlg.kind, super::DIALOG_KIND);
            assert!(dlg.live_preview);
            for locale in [Locale::En, Locale::Vi] {
                if let Some(tk) = dlg.title_key.as_deref() {
                    let t = ui.i18n.tr(locale, tk);
                    assert!(!t.is_empty() && !t.contains('.'), "raw title key {tk} in {locale:?}");
                }
                for spec in &dlg.field_specs {
                    if let Some(lk) = spec.label_key.as_deref() {
                        let l = ui.i18n.tr(locale, lk);
                        assert!(!l.is_empty() && !l.contains('.'), "raw field key {lk} in {locale:?}");
                    }
                }
            }
        }
        assert!(wait_for_preview(&mut session), "async remove background preview must complete");
        {
            let doc = session
                .slot::<PainterDocumentSlot>()?
                .active_doc()
                .ok_or_else(|| EngineError::Failed("no doc".into()))?;
            assert!(doc.layer(lid).and_then(|l| l.mask.as_ref()).is_some(), "async preview must attach mask");
            let ui = session.slot::<UiState>()?;
            assert!(ui.dialogs.last().and_then(|d| d.progress.as_ref()).is_none(), "progress clears when ready");
        }

        // Cancel restores pre-dialog mask (None).
        session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        {
            let doc = session
                .slot::<PainterDocumentSlot>()?
                .active_doc()
                .ok_or_else(|| EngineError::Failed("no doc".into()))?;
            assert!(doc.layer(lid).and_then(|l| l.mask.as_ref()).is_none(), "cancel must restore no mask");
        }

        // Re-open, tweak slider, and confirm -> subject revealed, background hidden, mask targeted.
        session.execute(CommandInvocation::new("painter.dialog.removeBackground", json!({})))?;
        assert!(wait_for_preview(&mut session));
        session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "smooth", "value": 15.0 })))?;
        assert!(wait_for_preview(&mut session));
        session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})))?;
        {
            let doc = session
                .slot::<PainterDocumentSlot>()?
                .active_doc()
                .ok_or_else(|| EngineError::Failed("no doc".into()))?;
            assert_eq!(doc.edit_target, LayerEditTarget::Mask);
            let mask = doc
                .layer(lid)
                .and_then(|l| l.mask.as_ref())
                .ok_or_else(|| EngineError::Failed("expected mask after confirm".into()))?;
            assert!(
                mask.effective_alpha(60, 48) > 200,
                "center subject must be revealed, got {}",
                mask.effective_alpha(60, 48)
            );
            assert!(
                mask.effective_alpha(6, 6) < 40,
                "corner background must be hidden, got {}",
                mask.effective_alpha(6, 6)
            );
        }

        // Undo removes the mask cleanly in one step.
        session.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        assert!(doc.layer(lid).and_then(|l| l.mask.as_ref()).is_none(), "undo must remove the mask");
        Ok(())
    }

    #[test]
    fn remove_background_rejects_locked_layer() -> Result<()> {
        let mut session = test_session();
        let _ = paint_disc_scene(&mut session, 64, 64)?;
        session.execute(CommandInvocation::new("painter.layer.toggleLock", json!({})))?;
        assert!(session.execute(CommandInvocation::new("painter.dialog.removeBackground", json!({}))).is_err());
        Ok(())
    }
}
