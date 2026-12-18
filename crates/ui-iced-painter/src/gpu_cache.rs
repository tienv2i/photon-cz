//! GPU image caching and composite texture updates.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use iced::widget::image::Handle;
use photon_painter_engine::painter::RetouchState;
use photon_painter_engine::painter::float_selection::FloatingSelection;
use photon_painter_engine::painter::surface::TILE_SIZE;
use photon_painter_engine::painter::transform::warp_src_point;
use photon_painter_engine::painter::{GradientLayerData, PixelSize};
use photon_painter_engine::{
    ActiveTransformSession, BlendMode, ChannelMask, ChannelTarget, CommandInvocation, DIRTY_TILE_SIZE,
    GradientToolMode, LayerKind, LayerMask, LayerNode, MipLevel, PainterDocument, PainterDocumentSlot, PainterState,
    PixelRect, RgbHistogram256, TiledSurface, TransformMatrix, TransformResample, TransformTarget, TransformTargetKind,
    UiState, alpha_display_signature, build_document_composite, compose_channel_display_pixel, flatten_slice,
    update_composite_dirty_tiles,
};
use photon_painter_ui_iced_kit::{
    ActiveGpuPreview, LayerThumbMap, StageAnchorMarker, StageLayerQuad, StageTransformQuad, StageWarpGrid,
    mask_thumb_key,
};

use crate::SharedSession;
use crate::components::workspace::TileHandleMap;
use crate::options_snapshot::build_options_bar;
use crate::snapshot::{PainterSnapshot, SnapshotCacheHints, build_transform_overlay_snapshot, build_warp_overlay_spec};

mod lod;
pub(crate) mod lru;
mod quick_mask;
mod tint;
pub(crate) mod tone_preview;
pub(crate) use tint::object_tint;
#[cfg(test)]
mod tests;
use photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay;

pub(crate) const MAX_LIVE_PREVIEW_EDGE: u32 = 2048;

pub(crate) struct MoveGpuPreview {
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) below_overview: Handle,
    pub(crate) below_tiles: TileHandleMap,
    pub(crate) moving_quads: Vec<(PixelRect, Handle)>,
    pub(crate) above_quads: Vec<StageLayerQuad>,
    pub(crate) offset_px: [i32; 2],
    /// `true` when the moving quads come from a floating selection piece instead of a layer.
    pub(crate) float: bool,
}

pub(crate) struct TransformGpuPreview {
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) target_kind: TransformTargetKind,
    pub(crate) src_bounds: [f64; 4],
    pub(crate) source_id: u64,
    pub(crate) below_overview: Handle,
    pub(crate) below_tiles: TileHandleMap,
    pub(crate) moving_width: u32,
    pub(crate) moving_height: u32,
    pub(crate) moving_rgba: Arc<Vec<u8>>,
    pub(crate) tex_uv_rect: [f32; 4],
    pub(crate) above_quads: Vec<StageLayerQuad>,
    pub(crate) corners_uv: [[f32; 2]; 4],
    pub(crate) warp_grid: Option<StageWarpGrid>,
    pub(crate) opacity: f32,
    pub(crate) nearest: bool,
}

pub(crate) struct VectorEditGpuPreview {
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) below_overview: Handle,
    pub(crate) below_tiles: TileHandleMap,
    pub(crate) above_quads: Vec<StageLayerQuad>,
    pub(crate) layer_quad: Option<StageLayerQuad>,
}

struct CachedColorRangeHandles {
    doc_id: u64,
    gray: Arc<Vec<u8>>,
    overlay: Handle,
    thumbnail: Handle,
}

pub(crate) struct CachedGpuDocument {
    pub(crate) doc_id: u64,
    pub(crate) revision: u64,
    preview_key: u64,
    pub(crate) doc_width: u32,
    pub(crate) doc_height: u32,
    pub(crate) overview_width: u32,
    pub(crate) overview_height: u32,
    pub(crate) flat_rgba: Vec<u8>,
    pub(crate) checker_rgba: Vec<u8>,
    pub(crate) overview: Handle,
    pub(crate) mirrored_overview: Option<(u64, Handle)>,
    pub(crate) selection_outline: Option<Handle>,
    pub(crate) selection_edges_uv: Arc<SelectionEdges>,
    pub(crate) quick_mask_active: bool,
    pub(crate) quick_mask_tiles: Option<Arc<SparseMaskOverlay>>,
    selection_tint: Option<tint::CachedSelectionTint>,
    pixel_revision: u64,
    pub(crate) channel_mask: ChannelMask,
    pub(crate) alpha_display_sig: u64,
    pub(crate) mip_levels: Option<Vec<MipLevel>>,
    tiles_mirrored: bool,
    pub(crate) tile_handles: TileHandleMap,
    pub(crate) layer_thumbs: LayerThumbMap,
    pub(crate) channel_thumbs: LayerThumbMap,
    pub(crate) move_preview: Option<MoveGpuPreview>,
    pub(crate) transform_preview: Option<TransformGpuPreview>,
    pub(crate) vector_edit_preview: Option<VectorEditGpuPreview>,
    pub(crate) gradient_preview_quad: Option<StageLayerQuad>,
    pub(crate) active_preview: Option<ActiveGpuPreview>,
    pub(crate) tone_proxy: Option<tone_preview::ToneProxyBackdrop>,
    pub(crate) transform_sel_runs: Option<Vec<([f32; 2], [f32; 2])>>,
    pub(crate) histogram: Option<(u64, u64, RgbHistogram256)>,
    color_range_handles: Option<CachedColorRangeHandles>,
    reference_handles: BTreeMap<u64, (usize, Handle)>,
    thumbs_dirty: bool,
}

fn maybe_run_color_picker_preview(guard: &mut photon_painter_engine::Session) {
    let picker_open = guard
        .slot::<UiState>()
        .is_ok_and(|ui| ui.dialogs.iter().any(|d| d.kind == crate::color_picker_snapshot::PICKER_KIND));
    if picker_open {
        let _ = guard.execute(CommandInvocation::new("painter.colorPicker.preview", serde_json::json!({})));
    }
}

fn ensure_cached_histogram<'a>(c: &'a mut CachedGpuDocument, doc: &PainterDocument) -> Option<&'a RgbHistogram256> {
    if !c.histogram.as_ref().is_some_and(|(id, rev, _)| *id == doc.id && *rev == doc.revision) {
        let mip_rgba = c.mip_levels.as_ref().and_then(|levels| {
            levels
                .iter()
                .find(|m| m.width <= 512 && m.height <= 512)
                .or_else(|| levels.last())
                .map(|m| m.rgba8.as_slice())
        });
        let hist = if let Some(rgba) = mip_rgba {
            RgbHistogram256::from_rgba8(rgba)
        } else if !c.flat_rgba.is_empty() {
            RgbHistogram256::from_rgba8(&c.flat_rgba)
        } else {
            let rgba = photon_painter_engine::flatten_document(doc);
            RgbHistogram256::from_rgba8(&rgba)
        };
        c.histogram = Some((doc.id, doc.revision, hist));
    }
    c.histogram.as_ref().map(|(_, _, h)| h)
}

fn sync_color_range_handles(
    c: &mut CachedGpuDocument,
    preview: Option<&photon_painter_engine::painter::ColorRangePreview>,
    doc_id: u64,
) -> (Option<Handle>, Option<Handle>) {
    let Some(preview) = preview.filter(|p| p.doc_id == doc_id) else {
        c.color_range_handles = None;
        return (None, None);
    };
    if let Some(cached) = c.color_range_handles.as_ref()
        && cached.doc_id == doc_id
        && Arc::ptr_eq(&cached.gray, &preview.gray)
    {
        return (Some(cached.overlay.clone()), Some(cached.thumbnail.clone()));
    }
    let (overlay, thumbnail) = color_range_handles(Some(preview), Some(doc_id));
    if let (Some(ov), Some(th)) = (overlay.as_ref(), thumbnail.as_ref()) {
        c.color_range_handles = Some(CachedColorRangeHandles {
            doc_id,
            gray: Arc::clone(&preview.gray),
            overlay: ov.clone(),
            thumbnail: th.clone(),
        });
    } else {
        c.color_range_handles = None;
    }
    (overlay, thumbnail)
}

pub(crate) fn sync_snapshot_with_cache(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    open_menu_id: Option<String>,
    hovered_submenu_id: Option<String>,
    open_tool_flyout_id: Option<String>,
    status_message: Option<String>,
) -> PainterSnapshot {
    let Ok(mut guard) = session.lock() else {
        return PainterSnapshot::default();
    };
    maybe_run_color_picker_preview(&mut guard);

    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        *gpu_cache = None;
        return PainterSnapshot::from_session(
            &guard,
            open_menu_id,
            hovered_submenu_id,
            open_tool_flyout_id,
            status_message,
        );
    };
    let Some(active_doc) = (!docs.splash_open).then(|| docs.active_doc()).flatten() else {
        *gpu_cache = None;
        return PainterSnapshot::from_session(
            &guard,
            open_menu_id,
            hovered_submenu_id,
            open_tool_flyout_id,
            status_message,
        );
    };
    let ws_state = guard.slot::<PainterState>().ok();
    let preview = ws_state
        .and_then(|ws| ws.color_picker_preview.as_ref())
        .filter(|p| p.doc_id == active_doc.id && p.revision == active_doc.revision && p.key != 0);
    let preview_key = preview.map_or(0, |p| p.key);
    let preview_damage = preview.map(|p| p.damage);
    let doc = preview.map_or(active_doc, |p| &p.doc);
    let quick_mask_active = ws_state.is_some_and(|ws| ws.quick_mask);
    let ws_dirty = ws_state
        .filter(|ws| ws.last_dirty_doc_id == doc.id && ws.last_dirty_revision == doc.revision)
        .and_then(|ws| ws.last_dirty_rect);

    let live_preview = ws_state.is_none_or(|ws| ws.transform_live_preview);
    let alpha_sig = alpha_display_signature(doc);
    let has_active_move = ws_state.is_some_and(|ws| ws.active_move.as_ref().is_some_and(|m| m.doc_id == doc.id));
    let active_float = ws_state.and_then(|ws| ws.active_float.as_ref().filter(|f| f.doc_id == doc.id));
    let float_previewing = active_float.is_some_and(|fl| fl.deferred && can_gpu_float_preview(doc, fl));
    let active_transform = ws_state.and_then(|ws| ws.active_transform.as_ref().filter(|t| t.doc_id == doc.id));
    if !has_active_move
        && !float_previewing
        && let Some(c) = gpu_cache.as_mut()
    {
        c.move_preview = None;
    }
    if (!live_preview || active_transform.is_none_or(|t| !t.deferred))
        && let Some(c) = gpu_cache.as_mut()
    {
        c.transform_preview = None;
    }
    if active_transform.is_none()
        && let Some(c) = gpu_cache.as_mut()
    {
        c.transform_sel_runs = None;
    }
    if ws_state.is_none_or(|ws| ws.active_path_edit.as_ref().is_none_or(|s| s.doc_id != doc.id))
        && let Some(c) = gpu_cache.as_mut()
    {
        c.vector_edit_preview = None;
    }
    let cache_hit = gpu_cache.as_ref().is_some_and(|c| {
        c.doc_id == doc.id
            && c.revision == doc.revision
            && c.preview_key == preview_key
            && c.channel_mask == doc.channel_mask
            && c.alpha_display_sig == alpha_sig
            && c.tiles_mirrored == doc.view_mirror_h
    });
    if !cache_hit
        && let Some(c) = gpu_cache.as_mut().filter(|c| {
            c.doc_id == doc.id
                && c.preview_key == preview_key
                && c.pixel_revision == doc.pixel_revision()
                && c.tiles_mirrored == doc.view_mirror_h
                && c.channel_mask == doc.channel_mask
                && c.alpha_display_sig == alpha_sig
                && c.quick_mask_active == quick_mask_active
        })
    {
        c.revision = doc.revision;
        if !quick_mask_active {
            (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
        } else if let (Some(overlay), Some(rect)) = (c.quick_mask_tiles.as_mut(), ws_dirty) {
            patch_quick_mask(doc, Arc::make_mut(overlay), rect, ws_state);
        } else {
            c.quick_mask_tiles = Some(Arc::new(quick_mask::build(doc)));
        }
    } else if !cache_hit {
        let expected_len = (doc.size.width as usize).saturating_mul(doc.size.height as usize).saturating_mul(4);
        let same_dims = gpu_cache.as_ref().is_some_and(|c| {
            c.doc_id == doc.id
                && c.doc_width == doc.size.width
                && c.doc_height == doc.size.height
                && c.flat_rgba.len() == expected_len
                && c.tiles_mirrored == doc.view_mirror_h
                && c.channel_mask == doc.channel_mask
                && c.alpha_display_sig == alpha_sig
        });
        let preview_patch = preview_damage.filter(|_| same_dims);
        let single_rev_step = gpu_cache.as_ref().is_some_and(|c| c.revision.saturating_add(1) == doc.revision);
        let can_patch = same_dims && single_rev_step && ws_dirty.is_some();
        if let (Some(rect), Some(c)) = (preview_patch, gpu_cache.as_mut()) {
            // The clone is transient: canvas tiles follow it, thumbnails stay on the
            // committed document until OK (or Cancel) refreshes them once.
            patch_cached_gpu_doc(c, doc, rect, quick_mask_active, false);
            c.preview_key = preview_key;
        } else if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
            patch_cached_gpu_doc(c, doc, rect, quick_mask_active, true);
            c.preview_key = preview_key;
        } else {
            *gpu_cache = Some(build_cached_gpu_doc(doc, quick_mask_active));
            if let Some(c) = gpu_cache.as_mut() {
                c.preview_key = preview_key;
            }
        }
    } else if let Some(c) = gpu_cache.as_mut()
        && c.quick_mask_active != quick_mask_active
    {
        c.quick_mask_active = quick_mask_active;
        c.quick_mask_tiles = quick_mask_active.then(|| Arc::new(quick_mask::build(doc)));
    }

    let histogram_open = docs.right_flyout.as_deref() == Some("histogram");
    let color_range_active = guard
        .slot::<UiState>()
        .is_ok_and(|ui| ui.dialogs.last().is_some_and(|d| d.kind == "painter.select.colorRange"));
    let has_gpu_cache = gpu_cache.is_some();
    let (cached_histogram, cached_color_range) = if let Some(c) = gpu_cache.as_mut() {
        if c.selection_tint.is_some()
            && ws_state.is_none_or(|ws| ws.active_tool != photon_painter_engine::PainterTool::SelectionBrush)
        {
            (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
        }
        tint::sync(c, doc, ws_state, ws_dirty);
        if c.thumbs_dirty {
            update_thumbs(c, doc);
        }
        let color_range = if color_range_active {
            Some(sync_color_range_handles(c, ws_state.and_then(|ws| ws.color_range_preview.as_ref()), active_doc.id))
        } else {
            c.color_range_handles = None;
            None
        };
        let hist = if histogram_open { ensure_cached_histogram(c, doc) } else { None };
        (hist, color_range)
    } else {
        (None, None)
    };

    let mut snap = PainterSnapshot::from_session_with_cache(
        &guard,
        open_menu_id,
        hovered_submenu_id,
        open_tool_flyout_id,
        status_message,
        SnapshotCacheHints {
            histogram: cached_histogram,
            color_range_handles: cached_color_range,
            skip_reference_images: has_gpu_cache,
        },
    );

    if let Some(c) = gpu_cache.as_mut() {
        sync_reference_image_handles(c, doc, &mut snap);
        snap.selection_tint = c.selection_tint.as_ref().map(|tint| tint.overlay.clone());
        if let Some(sess) = active_transform
            && live_preview
            && sess.deferred
            && can_gpu_transform_preview(doc, sess)
        {
            sync_transform_gpu_preview(c, doc, sess, &mut snap);
            sync_transform_selection_edges(c, doc, sess, &mut snap);
            snap.overview_width = c.overview_width;
            snap.overview_height = c.overview_height;
            snap.quick_mask_tiles = c.quick_mask_tiles.clone();
            return snap;
        }
        if let Some(mv) = ws_state.and_then(|ws| ws.active_move.as_ref().filter(|m| m.doc_id == doc.id))
            && mv.deferred
            && !mv.layers.is_empty()
        {
            let moving_ids: Vec<u64> = mv.layers.iter().map(|l| l.id).collect();
            if can_gpu_move_preview_ids(doc, &moving_ids) {
                let needs_build = c
                    .move_preview
                    .as_ref()
                    .is_none_or(|mp| mp.doc_id != doc.id || mp.layer_id != mv.layer_id || mp.float);
                if needs_build {
                    c.move_preview = build_move_gpu_preview_multi(doc, &moving_ids);
                }
                if let Some(mp) = c.move_preview.as_mut() {
                    mp.offset_px = [mv.last_ix, mv.last_iy];
                    snap.overview_handle = Some(mp.below_overview.clone());
                }
                snap.overview_width = c.overview_width;
                snap.overview_height = c.overview_height;
                snap.selection_outline = c.selection_outline.clone();
                snap.selection_edges_uv = c.selection_edges_uv.clone();
                snap.quick_mask_tiles = c.quick_mask_tiles.clone();
                c.revision = doc.revision;
                return snap;
            }
        }
        if let Some(fl) = active_float
            && fl.deferred
            && can_gpu_float_preview(doc, fl)
        {
            let snap_active = ws_state.is_some_and(|ws| ws.snap_enabled && ws.show_guides);
            sync_float_gpu_preview(c, doc, fl, &mut snap, snap_active);
            c.revision = doc.revision;
            return snap;
        }
        let overview_handle = if doc.view_mirror_h {
            if c.mirrored_overview.as_ref().is_none_or(|(rev, _)| c.tile_handles.is_empty() && *rev != c.revision) {
                let flipped = flip_rgba_horizontal(c.overview_width, c.overview_height, &c.checker_rgba);
                let handle = make_sync_handle(c.overview_width, c.overview_height, &flipped);
                c.mirrored_overview = Some((c.revision, handle));
            }
            c.mirrored_overview.as_ref().map_or_else(|| c.overview.clone(), |(_, h)| h.clone())
        } else {
            c.overview.clone()
        };
        snap.overview_handle = Some(overview_handle);
        snap.overview_width = c.overview_width;
        snap.overview_height = c.overview_height;
        snap.selection_outline = c.selection_outline.clone();
        snap.selection_edges_uv = c.selection_edges_uv.clone();
        if let Some(sess) = active_transform
            && sess.deferred
        {
            sync_transform_selection_edges(c, doc, sess, &mut snap);
        }
        snap.quick_mask_tiles = c.quick_mask_tiles.clone();
    }
    snap
}

pub(crate) fn refresh_options_bar_from_session(
    guard: &photon_painter_engine::Session,
    docs: &PainterDocumentSlot,
    ws: &PainterState,
    snap: &mut PainterSnapshot,
) {
    let ui = guard.slot::<UiState>().ok();
    let tr = |k: &str| ui.map_or_else(|| k.to_string(), |u| u.i18n.tr(u.locale, k));
    let default_retouch;
    let retouch = match guard.slot::<RetouchState>() {
        Ok(r) => r,
        Err(_) => {
            default_retouch = RetouchState::default();
            &default_retouch
        }
    };
    snap.options_bar = build_options_bar(
        ws,
        retouch,
        snap.active_doc.as_ref(),
        &docs.fonts.active_family,
        docs.right_flyout.as_deref(),
        &tr,
    );
}

/// Fast-path snapshot sync during interactive brush resize: updates only `brush_cursor`
/// and `options_bar` without rebuilding menus, sidebar panels, layer thumbnails, or GPU tiles.
pub(crate) fn sync_brush_resize_snapshot(session: &SharedSession, snap: &mut PainterSnapshot) {
    let Ok(guard) = session.lock() else {
        return;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return;
    };
    let Ok(ws) = guard.slot::<PainterState>() else {
        return;
    };
    if let Some(cursor) = snap.brush_cursor.as_mut() {
        cursor.diameter_px = ws.brush_size;
    }
    refresh_options_bar_from_session(&guard, docs, ws, snap);
}

/// Fast-path GPU canvas patch during an active brush/retouch stroke: skips rebuilding menus,
/// sidebar panels, layer thumbnails, and histogram until `stroke.end`.
pub(crate) fn sync_stroke_canvas_only(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
) {
    let Ok(guard) = session.lock() else {
        return;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return;
    };
    let Some(doc) = docs.active_doc() else {
        return;
    };
    let ws_state = guard.slot::<PainterState>().ok();
    let quick_mask_active = ws_state.is_some_and(|ws| ws.quick_mask);
    let ws_dirty = ws_state
        .filter(|ws| ws.last_dirty_doc_id == doc.id && ws.last_dirty_revision == doc.revision)
        .and_then(|ws| ws.last_dirty_rect);

    let active_move = ws_state.and_then(|ws| ws.active_move.as_ref().filter(|mv| mv.doc_id == doc.id));
    let active_float = ws_state.and_then(|ws| ws.active_float.as_ref().filter(|fl| fl.doc_id == doc.id));
    let active_transform = ws_state.and_then(|ws| ws.active_transform.as_ref().filter(|t| t.doc_id == doc.id));
    if (active_move.is_some() || active_transform.is_some())
        && let Some(ws) = ws_state
    {
        refresh_options_bar_from_session(&guard, docs, ws, snap);
    }
    if let Some(ws) = ws_state
        && let Some(mv) = active_move
    {
        if ws.active_tool == photon_painter_engine::PainterTool::Move {
            let box_uv =
                mv.last_bounds.map(|bounds| photon_painter_engine::painter::move_ops::layer_bounds_uv(doc, bounds));
            snap.move_selection_box_uv = box_uv;
            if ws.move_show_transform {
                snap.move_show_transform_box_uv = box_uv;
            }
        }
        for guide in &mut snap.guides {
            guide.snapped = ws.snap_enabled
                && mv.last_bounds.is_some_and(|bounds| {
                    let (start, end) = if guide.horizontal { (bounds.y0, bounds.y1) } else { (bounds.x0, bounds.x1) };
                    let guide_pos = f64::from(guide.pos_px);
                    let edges = [f64::from(start), (f64::from(start) + f64::from(end)) * 0.5, f64::from(end)];
                    edges.into_iter().any(|edge| (edge - guide_pos).abs() <= 0.5)
                });
        }
    }

    if let Some(mv) = active_move
        && mv.deferred
        && !mv.layers.is_empty()
    {
        let moving_ids: Vec<u64> = mv.layers.iter().map(|l| l.id).collect();
        if can_gpu_move_preview_ids(doc, &moving_ids) {
            let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, quick_mask_active));
            let needs_build =
                c.move_preview.as_ref().is_none_or(|mp| mp.doc_id != doc.id || mp.layer_id != mv.layer_id || mp.float);
            if needs_build {
                c.move_preview = build_move_gpu_preview_multi(doc, &moving_ids);
            }
            if let Some(mp) = c.move_preview.as_mut() {
                mp.offset_px = [mv.last_ix, mv.last_iy];
                snap.overview_handle = Some(mp.below_overview.clone());
            }
            c.revision = doc.revision;
            return;
        }
    }

    if let Some(fl) = active_float
        && fl.deferred
        && can_gpu_float_preview(doc, fl)
    {
        let snap_active = ws_state.is_some_and(|ws| ws.snap_enabled && ws.show_guides);
        let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, quick_mask_active));
        sync_float_gpu_preview(c, doc, fl, snap, snap_active);
        c.revision = doc.revision;
        return;
    }

    if let Some(c) = gpu_cache.as_mut() {
        c.move_preview = None;
        c.vector_edit_preview = None;
    }
    if let Some(sess) = active_transform {
        let live_preview = ws_state.is_none_or(|ws| ws.transform_live_preview);
        let zoom = doc.zoom_override.unwrap_or(snap.fit_zoom_hint).max(0.1);
        snap.transform_overlay = Some(build_transform_overlay_snapshot(sess, doc.size.width, doc.size.height, zoom));
        snap.warp_overlay = build_warp_overlay_spec(sess, doc.size.width, doc.size.height);
        if live_preview && sess.deferred && can_gpu_transform_preview(doc, sess) {
            let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, quick_mask_active));
            sync_transform_gpu_preview(c, doc, sess, snap);
            sync_transform_selection_edges(c, doc, sess, snap);
            c.revision = doc.revision;
            return;
        }
        if !live_preview
            && sess.deferred
            && let Some(c) = gpu_cache.as_mut().filter(|c| c.doc_id == doc.id)
        {
            // Wireframe mode (`Live == false`): keep existing cached composite untouched and only update overlays.
            c.transform_preview = None;
            sync_transform_selection_edges(c, doc, sess, snap);
            c.revision = doc.revision;
            return;
        }
    }
    if let Some(c) = gpu_cache.as_mut() {
        c.transform_preview = None;
        if active_transform.is_none() {
            c.transform_sel_runs = None;
        }
    }
    let alpha_sig = alpha_display_signature(doc);
    let already_fresh = gpu_cache.as_ref().is_some_and(|c| {
        c.doc_id == doc.id
            && c.revision == doc.revision
            && c.channel_mask == doc.channel_mask
            && c.alpha_display_sig == alpha_sig
            && c.quick_mask_active == quick_mask_active
    });
    if already_fresh {
        return;
    }

    if ws_state.is_some_and(|ws| ws.active_tool == photon_painter_engine::PainterTool::SelectionBrush)
        && let Some(cache) = gpu_cache.as_mut().filter(|cache| cache.doc_id == doc.id)
        && cache.pixel_revision == doc.pixel_revision()
    {
        tint::sync(cache, doc, ws_state, ws_dirty);
        cache.revision = doc.revision;
        cache.thumbs_dirty = true;
        snap.selection_tint = cache.selection_tint.as_ref().map(|tint| tint.overlay.clone());
        return;
    }

    if quick_mask_active
        && let Some(cache) = gpu_cache.as_mut()
        && cache.doc_id == doc.id
        && cache.pixel_revision == doc.pixel_revision()
    {
        // Release the snapshot's Arc clone first so `Arc::make_mut` mutates in-place without cloning tiles.
        snap.quick_mask_tiles = None;
        if let (Some(overlay), Some(rect)) = (cache.quick_mask_tiles.as_mut(), ws_dirty) {
            patch_quick_mask(doc, Arc::make_mut(overlay), rect, ws_state);
        } else {
            cache.quick_mask_tiles = Some(Arc::new(quick_mask::build(doc)));
        }
        cache.quick_mask_active = true;
        cache.revision = doc.revision;
        cache.thumbs_dirty = true;
        snap.quick_mask_tiles = cache.quick_mask_tiles.clone();
        return;
    }

    let expected_len = (doc.size.width as usize).saturating_mul(doc.size.height as usize).saturating_mul(4);
    let can_patch = matches!(
        (gpu_cache.as_ref(), ws_dirty),
        (Some(c), Some(_))
            if c.doc_id == doc.id
                && c.revision.saturating_add(1) == doc.revision
                && c.doc_width == doc.size.width
                && c.doc_height == doc.size.height
                && c.flat_rgba.len() == expected_len
                && c.tiles_mirrored == doc.view_mirror_h
    );
    if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
        patch_cached_gpu_doc(c, doc, rect, quick_mask_active, false);
    } else if gpu_cache.as_ref().is_none_or(|c| c.doc_id != doc.id || c.revision != doc.revision) {
        *gpu_cache = Some(build_cached_gpu_doc(doc, quick_mask_active));
    }
    if let Some(c) = gpu_cache.as_mut() {
        let overview_handle = if doc.view_mirror_h {
            if c.mirrored_overview.as_ref().is_none_or(|(rev, _)| c.tile_handles.is_empty() && *rev != c.revision) {
                let flipped = flip_rgba_horizontal(c.overview_width, c.overview_height, &c.checker_rgba);
                let handle = make_sync_handle(c.overview_width, c.overview_height, &flipped);
                c.mirrored_overview = Some((c.revision, handle));
            }
            c.mirrored_overview.as_ref().map_or_else(|| c.overview.clone(), |(_, h)| h.clone())
        } else {
            c.overview.clone()
        };
        if let Some(sess) = active_transform
            && sess.deferred
        {
            sync_transform_selection_edges(c, doc, sess, snap);
        } else if active_transform.is_some()
            || ws_state.is_some_and(|ws| ws.active_float.as_ref().is_some_and(|f| f.doc_id == doc.id))
        {
            (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
            snap.selection_outline = c.selection_outline.clone();
            snap.selection_edges_uv = c.selection_edges_uv.clone();
        }
        snap.overview_handle = Some(overview_handle);
        snap.quick_mask_tiles = c.quick_mask_tiles.clone();
    }
}

pub(crate) const GPU_TILE_PX: u32 = DIRTY_TILE_SIZE;
pub(crate) const MAX_SYNC_HANDLE_BYTES: usize = 1_500_000;

fn patch_quick_mask(
    doc: &PainterDocument,
    overlay: &mut SparseMaskOverlay,
    rect: PixelRect,
    state: Option<&PainterState>,
) {
    if doc.selection.is_none()
        && state.and_then(|ws| ws.active_mask_stroke.as_ref()).is_some_and(|stroke| !stroke.select)
    {
        *overlay = SparseMaskOverlay::new(GPU_TILE_PX, true);
    } else {
        quick_mask::patch(doc, overlay, rect);
    }
}

fn patch_cached_gpu_doc(
    c: &mut CachedGpuDocument,
    doc: &PainterDocument,
    rect: PixelRect,
    quick_mask_active: bool,
    rebuild_thumbs: bool,
) {
    let dirty_tiles = update_composite_dirty_tiles(doc, rect, &mut c.flat_rgba);
    if c.mip_levels.is_none() {
        for tile in &dirty_tiles {
            blend_checker_channel_region(
                doc,
                &c.flat_rgba,
                c.overview_width,
                c.overview_height,
                tile.bounds,
                &mut c.checker_rgba,
            );
        }
    }
    if c.tile_handles.is_empty() {
        c.overview = make_sync_handle(c.overview_width, c.overview_height, &c.checker_rgba);
    } else {
        lod::patch_tiles(c, doc, &dirty_tiles);
    }
    c.revision = doc.revision;
    c.pixel_revision = doc.pixel_revision();
    c.channel_mask = doc.channel_mask;
    c.alpha_display_sig = alpha_display_signature(doc);
    c.histogram = None;
    if c.tile_handles.is_empty() {
        c.mirrored_overview = None;
    }
    if rebuild_thumbs {
        update_thumbs(c, doc);
        (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
    } else {
        c.thumbs_dirty = true;
    }
    if c.quick_mask_active != quick_mask_active {
        c.quick_mask_active = quick_mask_active;
        c.quick_mask_tiles = quick_mask_active.then(|| Arc::new(quick_mask::build(doc)));
    } else if quick_mask_active {
        if let Some(overlay) = c.quick_mask_tiles.as_mut() {
            patch_quick_mask(doc, Arc::make_mut(overlay), rect, None);
        } else {
            c.quick_mask_tiles = Some(Arc::new(quick_mask::build(doc)));
        }
    }
}

fn update_thumbs(cache: &mut CachedGpuDocument, doc: &PainterDocument) {
    cache.layer_thumbs = build_layer_thumbs(doc);
    cache.channel_thumbs = build_channel_thumbs(doc, &cache.flat_rgba);
    cache.thumbs_dirty = false;
}

fn flip_rgba_horizontal(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let w_us = w.max(1) as usize;
    let h_us = h.max(1) as usize;
    let row_bytes = w_us * 4;
    if rgba.len() < row_bytes * h_us {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; row_bytes * h_us];
    for y in 0..h_us {
        let row_off = y * row_bytes;
        for x in 0..w_us {
            let src = row_off + (w_us - 1 - x) * 4;
            let dst = row_off + x * 4;
            out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    out
}

/// Creates an `iced` RGBA handle strictly `< 2 MB` (`MAX_SYNC_SIZE` in `iced_wgpu`) so upload is always synchronous.
pub(crate) fn make_sync_handle(w: u32, h: u32, rgba: &[u8]) -> Handle {
    let w = w.max(1);
    let h = h.max(1);
    if rgba.len() <= MAX_SYNC_HANDLE_BYTES {
        return Handle::from_rgba(w, h, rgba.to_vec());
    }
    let scale = (512.0 / (w.max(h) as f32)).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).clamp(1, 512);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, 512);
    let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
    for ny in 0..nh {
        let sy = ((ny as u64) * u64::from(h) / u64::from(nh)).min(u64::from(h - 1)) as usize;
        for nx in 0..nw {
            let sx = ((nx as u64) * u64::from(w) / u64::from(nw)).min(u64::from(w - 1)) as usize;
            let si = (sy * (w as usize) + sx) * 4;
            let di = ((ny as usize) * (nw as usize) + (nx as usize)) * 4;
            if si + 4 <= rgba.len() {
                out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
            }
        }
    }
    Handle::from_rgba(nw, nh, out)
}

pub(crate) fn slice_gpu_tile(checker: &[u8], doc_w: u32, doc_h: u32, tx: u32, ty: u32) -> Option<(u32, u32, Handle)> {
    let x0 = tx.saturating_mul(GPU_TILE_PX);
    let y0 = ty.saturating_mul(GPU_TILE_PX);
    if x0 >= doc_w || y0 >= doc_h {
        return None;
    }
    let cw = (doc_w - x0).min(GPU_TILE_PX);
    let ch = (doc_h - y0).min(GPU_TILE_PX);
    let mut buf = vec![0u8; (cw as usize) * (ch as usize) * 4];
    let doc_stride = (doc_w as usize) * 4;
    let row_bytes = (cw as usize) * 4;
    for ry in 0..ch as usize {
        let src_off = ((y0 as usize) + ry) * doc_stride + (x0 as usize) * 4;
        let dst_off = ry * row_bytes;
        if src_off + row_bytes <= checker.len() {
            buf[dst_off..dst_off + row_bytes].copy_from_slice(&checker[src_off..src_off + row_bytes]);
        }
    }
    Some((cw, ch, Handle::from_rgba(cw, ch, buf)))
}

pub(crate) fn build_cached_gpu_doc(doc: &PainterDocument, quick_mask_active: bool) -> CachedGpuDocument {
    let composed = build_document_composite(doc);
    let mut checker = vec![0u8; composed.overview_rgba8.len()];
    let full = PixelRect { x0: 0, y0: 0, x1: composed.overview_width as i32, y1: composed.overview_height as i32 };
    blend_checker_channel_region(
        doc,
        &composed.overview_rgba8,
        composed.overview_width,
        composed.overview_height,
        full,
        &mut checker,
    );
    let overview = make_sync_handle(composed.overview_width, composed.overview_height, &checker);
    let mip_levels = composed.pyramid.as_ref().map(|levels| levels.iter().skip(1).cloned().collect::<Vec<_>>());
    let tile_handles = lod::build_tiles(doc, &composed.rgba8, mip_levels.as_deref().unwrap_or_default());
    let (selection_outline, selection_edges_uv) = selection_preview(doc);
    let quick_mask_tiles = quick_mask_active.then(|| Arc::new(quick_mask::build(doc)));
    let channel_thumbs = build_channel_thumbs(doc, &composed.rgba8);
    drop(composed.pyramid);
    drop(composed.overview_rgba8);
    let flat_rgba = Arc::try_unwrap(composed.rgba8).unwrap_or_else(|rgba| rgba.as_ref().clone());
    CachedGpuDocument {
        doc_id: doc.id,
        revision: doc.revision,
        preview_key: 0,
        pixel_revision: doc.pixel_revision(),
        doc_width: doc.size.width,
        doc_height: doc.size.height,
        overview_width: composed.overview_width,
        overview_height: composed.overview_height,
        flat_rgba,
        checker_rgba: checker,
        overview,
        mirrored_overview: None,
        selection_outline,
        selection_edges_uv,
        quick_mask_active,
        quick_mask_tiles,
        selection_tint: None,
        channel_mask: doc.channel_mask,
        alpha_display_sig: alpha_display_signature(doc),
        mip_levels,
        tiles_mirrored: doc.view_mirror_h,
        tile_handles,
        layer_thumbs: build_layer_thumbs(doc),
        channel_thumbs,
        move_preview: None,
        transform_preview: None,
        vector_edit_preview: None,
        gradient_preview_quad: None,
        active_preview: None,
        tone_proxy: None,
        transform_sel_runs: None,
        histogram: None,
        color_range_handles: None,
        reference_handles: BTreeMap::new(),
        thumbs_dirty: false,
    }
}

fn sync_reference_image_handles(c: &mut CachedGpuDocument, doc: &PainterDocument, snap: &mut PainterSnapshot) {
    if snap.splash_open || doc.reference_images.is_empty() {
        c.reference_handles.clear();
        snap.reference_images.clear();
        return;
    }
    let live_ids: std::collections::BTreeSet<u64> = doc.reference_images.iter().map(|r| r.id).collect();
    c.reference_handles.retain(|id, _| live_ids.contains(id));
    let mut out = Vec::with_capacity(doc.reference_images.len());
    for r in doc.reference_images.iter().filter(|r| r.visible && !r.rgba.is_empty()) {
        let ptr = Arc::as_ptr(&r.rgba) as usize;
        let handle = match c.reference_handles.get(&r.id) {
            Some((cached_ptr, h)) if *cached_ptr == ptr => h.clone(),
            _ => {
                let h = Handle::from_rgba(r.width, r.height, r.rgba.as_ref().clone());
                c.reference_handles.insert(r.id, (ptr, h.clone()));
                h
            }
        };
        out.push(photon_painter_ui_iced_kit::StageReferenceImage {
            handle,
            rect_uv: r.rect_uv(doc.size.width, doc.size.height),
            opacity: r.opacity,
        });
    }
    snap.reference_images = out;
}

/// Renders compact 24×24 thumbnails for Composite, R/G/B, active Layer Mask, Quick Mask, and Alpha channels.
type SelectionEdges = Vec<([f32; 2], [f32; 2])>;

fn selection_preview(doc: &PainterDocument) -> (Option<Handle>, Arc<SelectionEdges>) {
    let runs = doc.selection.as_ref().map_or_else(Default::default, |mask| mask.outline_uv(doc.size));
    (None, runs)
}

fn build_channel_thumbs(doc: &PainterDocument, flat_rgba: &[u8]) -> LayerThumbMap {
    const S: u32 = 24;
    let mut map = LayerThumbMap::new();
    let dw = doc.size.width.max(1);
    let dh = doc.size.height.max(1);
    let expected = (dw as usize).saturating_mul(dh as usize).saturating_mul(4);
    if flat_rgba.len() >= expected {
        let mut comp = vec![0u8; (S * S * 4) as usize];
        let mut r_buf = vec![0u8; (S * S * 4) as usize];
        let mut g_buf = vec![0u8; (S * S * 4) as usize];
        let mut b_buf = vec![0u8; (S * S * 4) as usize];
        for ty in 0..S {
            let sy = ((u64::from(ty) * u64::from(dh)) / u64::from(S)) as usize;
            for tx in 0..S {
                let sx = ((u64::from(tx) * u64::from(dw)) / u64::from(S)) as usize;
                let si = (sy * dw as usize + sx) * 4;
                let px = [flat_rgba[si], flat_rgba[si + 1], flat_rgba[si + 2], flat_rgba[si + 3]];
                let dark = ((tx / 4) + (ty / 4)) % 2 == 0;
                let bg = if dark { 72u16 } else { 104u16 };
                let a = u16::from(px[3]);
                let inv = 255 - a;
                let idx = ((ty * S + tx) * 4) as usize;
                comp[idx] = ((u16::from(px[0]) * a + bg * inv) / 255) as u8;
                comp[idx + 1] = ((u16::from(px[1]) * a + bg * inv) / 255) as u8;
                comp[idx + 2] = ((u16::from(px[2]) * a + bg * inv) / 255) as u8;
                comp[idx + 3] = 255;
                let put_gray = |buf: &mut Vec<u8>, v: u8| {
                    buf[idx] = v;
                    buf[idx + 1] = v;
                    buf[idx + 2] = v;
                    buf[idx + 3] = 255;
                };
                put_gray(&mut r_buf, px[0]);
                put_gray(&mut g_buf, px[1]);
                put_gray(&mut b_buf, px[2]);
            }
        }
        map.insert(0, Handle::from_rgba(S, S, comp));
        map.insert(1, Handle::from_rgba(S, S, r_buf));
        map.insert(2, Handle::from_rgba(S, S, g_buf));
        map.insert(3, Handle::from_rgba(S, S, b_buf));
    }

    let sample_gray = |read_fn: &dyn Fn(i32, i32) -> u8| -> Handle {
        let mut buf = vec![0u8; (S * S * 4) as usize];
        for ty in 0..S {
            let sy = ((u64::from(ty) * u64::from(dh)) / u64::from(S)) as i32;
            for tx in 0..S {
                let sx = ((u64::from(tx) * u64::from(dw)) / u64::from(S)) as i32;
                let v = read_fn(sx, sy);
                let idx = ((ty * S + tx) * 4) as usize;
                buf[idx] = v;
                buf[idx + 1] = v;
                buf[idx + 2] = v;
                buf[idx + 3] = 255;
            }
        }
        Handle::from_rgba(S, S, buf)
    };

    if let Some(layer) = doc.active_layer()
        && let Some(mask) = layer.mask.as_ref()
    {
        map.insert(10, sample_gray(&|x, y| mask.raw_byte_at(x, y)));
    }
    if let Some(sel) = doc.selection.as_ref() {
        map.insert(11, sample_gray(&|x, y| sel.byte_at(x, y)));
    }
    for ch in &doc.alpha_channels {
        map.insert(1000u64.saturating_add(ch.id), sample_gray(&|x, y| ch.surface.raw_byte_at(x, y)));
    }
    map
}

/// Renders compact 24×24 checkerboard-composited thumbnails for raster layers (ephemeral GPU cache in `L6`).
fn build_layer_thumbs(doc: &PainterDocument) -> LayerThumbMap {
    let mut map = LayerThumbMap::new();
    let doc_w = doc.size.width.max(1);
    let doc_h = doc.size.height.max(1);
    collect_layer_thumbs(&doc.layers, doc_w, doc_h, &mut map);
    map
}

const THUMB_SIDE: u32 = 24;
/// Maximum source samples per thumbnail texel along each axis (bounded to keep 8K+ thumbs fast).
const THUMB_SAMPLES: u32 = 4;

fn thumb_sample_coords(len: u32, count: u32, n: u32) -> Vec<i32> {
    let total = u64::from(count) * u64::from(n);
    let len_u = u64::from(len.max(1));
    (0..total).map(|s| (((2 * s + 1) * len_u) / (2 * total)).min(len_u - 1) as i32).collect()
}

fn thumb_samples_per_axis(doc_w: u32, doc_h: u32) -> u32 {
    let side = u64::from(THUMB_SIDE);
    let sx = u64::from(doc_w.max(1)).div_ceil(side);
    let sy = u64::from(doc_h.max(1)).div_ceil(side);
    sx.max(sy).clamp(1, u64::from(THUMB_SAMPLES)) as u32
}

fn sample_surface_thumb_rgba(surface: &photon_painter_engine::TiledSurface, doc_w: u32, doc_h: u32) -> Vec<u8> {
    let n = thumb_samples_per_axis(doc_w, doc_h);
    let nu = n as usize;
    let denom = u32::from(n as u16 * n as u16);
    let xs = thumb_sample_coords(doc_w, THUMB_SIDE, n);
    let ys = thumb_sample_coords(doc_h, THUMB_SIDE, n);
    let mut rgba = vec![0u8; (THUMB_SIDE * THUMB_SIDE * 4) as usize];
    for (ty, rows) in ys.chunks_exact(nu).enumerate() {
        for (tx, cols) in xs.chunks_exact(nu).enumerate() {
            let (mut sr, mut sg, mut sb, mut sa) = (0u32, 0u32, 0u32, 0u32);
            for &sy in rows {
                for &sx in cols {
                    let px = surface.read_pixel(sx, sy);
                    let a = u32::from(px[3]);
                    if a > 0 {
                        sr += u32::from(px[0]) * a;
                        sg += u32::from(px[1]) * a;
                        sb += u32::from(px[2]) * a;
                        sa += a;
                    }
                }
            }
            let dark = ((tx / 4) + (ty / 4)) % 2 == 0;
            let bg = if dark { 72u32 } else { 104u32 };
            let avg_a = (sa + denom / 2) / denom;
            let half = sa / 2;
            let (r, g, b) = (
                (sr + half).checked_div(sa).unwrap_or(0),
                (sg + half).checked_div(sa).unwrap_or(0),
                (sb + half).checked_div(sa).unwrap_or(0),
            );
            let inv = 255 - avg_a;
            let idx = (ty * THUMB_SIDE as usize + tx) * 4;
            rgba[idx] = ((r * avg_a + bg * inv) / 255) as u8;
            rgba[idx + 1] = ((g * avg_a + bg * inv) / 255) as u8;
            rgba[idx + 2] = ((b * avg_a + bg * inv) / 255) as u8;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn sample_surface_thumb(surface: &photon_painter_engine::TiledSurface, doc_w: u32, doc_h: u32) -> Handle {
    Handle::from_rgba(THUMB_SIDE, THUMB_SIDE, sample_surface_thumb_rgba(surface, doc_w, doc_h))
}

fn sample_mask_thumb_rgba(mask: &LayerMask, doc_w: u32, doc_h: u32) -> Vec<u8> {
    let n = thumb_samples_per_axis(doc_w, doc_h);
    let nu = n as usize;
    let denom = u32::from(n as u16 * n as u16);
    let xs = thumb_sample_coords(doc_w, THUMB_SIDE, n);
    let ys = thumb_sample_coords(doc_h, THUMB_SIDE, n);
    let mut rgba = vec![0u8; (THUMB_SIDE * THUMB_SIDE * 4) as usize];
    for (ty, rows) in ys.chunks_exact(nu).enumerate() {
        for (tx, cols) in xs.chunks_exact(nu).enumerate() {
            let mut sum = 0u32;
            for &sy in rows {
                for &sx in cols {
                    let raw = mask.raw_byte_at(sx, sy);
                    sum += u32::from(if mask.inverted { 255 - raw } else { raw });
                }
            }
            let v = ((sum + denom / 2) / denom) as u8;
            let idx = (ty * THUMB_SIDE as usize + tx) * 4;
            rgba[idx] = v;
            rgba[idx + 1] = v;
            rgba[idx + 2] = v;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn sample_mask_thumb(mask: &LayerMask, doc_w: u32, doc_h: u32) -> Handle {
    Handle::from_rgba(THUMB_SIDE, THUMB_SIDE, sample_mask_thumb_rgba(mask, doc_w, doc_h))
}

fn collect_layer_thumbs(layers: &[LayerNode], doc_w: u32, doc_h: u32, out: &mut LayerThumbMap) {
    for layer in layers {
        if let Some(mask) = layer.mask.as_ref() {
            out.insert(mask_thumb_key(layer.id), sample_mask_thumb(mask, doc_w, doc_h));
        }
        match &layer.kind {
            LayerKind::Raster(surface) => {
                out.insert(layer.id, sample_surface_thumb(surface, doc_w, doc_h));
            }
            LayerKind::Vector(v) if !v.cache.tiles().is_empty() => {
                out.insert(layer.id, sample_surface_thumb(&v.cache, doc_w, doc_h));
            }
            LayerKind::Text(_) => {}
            LayerKind::Group { children, .. } => {
                collect_layer_thumbs(children, doc_w, doc_h, out);
            }
            LayerKind::Blend(blend) => {
                if !blend.cache.tiles().is_empty() {
                    out.insert(layer.id, sample_surface_thumb(&blend.cache, doc_w, doc_h));
                }
                collect_layer_thumbs(&blend.keys, doc_w, doc_h, out);
            }
            _ => {}
        }
    }
}

pub(crate) type UvSegmentList = Vec<([f32; 2], [f32; 2])>;
pub(crate) fn build_vector_overlay_uv(
    knots: &[crate::snapshot::VectorOverlayKnot],
    wire_segments: &[([f64; 2], [f64; 2])],
    doc_w: f32,
    doc_h: f32,
) -> (UvSegmentList, UvSegmentList, Vec<StageAnchorMarker>) {
    let mut lines = Vec::with_capacity(wire_segments.len() + 4);
    let mut handle_arms = Vec::new();
    let mut markers = Vec::new();
    let to_uv = |p: [f64; 2]| [(p[0] as f32) / doc_w, (p[1] as f32) / doc_h];
    for &(a, b) in wire_segments {
        lines.push((to_uv(a), to_uv(b)));
    }
    for k in knots {
        let a_uv = to_uv(k.anchor);
        markers.push(StageAnchorMarker { pos_uv: a_uv, selected: k.selected, is_handle: false, smooth: k.smooth });
        if k.selected {
            let in_dist = (k.in_ctrl[0] - k.anchor[0]).hypot(k.in_ctrl[1] - k.anchor[1]);
            if in_dist > 1.5 {
                let h_uv = to_uv(k.in_ctrl);
                handle_arms.push((a_uv, h_uv));
                markers.push(StageAnchorMarker { pos_uv: h_uv, selected: false, is_handle: true, smooth: false });
            }
            let out_dist = (k.out_ctrl[0] - k.anchor[0]).hypot(k.out_ctrl[1] - k.anchor[1]);
            if out_dist > 1.5 {
                let h_uv = to_uv(k.out_ctrl);
                handle_arms.push((a_uv, h_uv));
                markers.push(StageAnchorMarker { pos_uv: h_uv, selected: false, is_handle: true, smooth: false });
            }
        }
    }
    (lines, handle_arms, markers)
}

fn downsample_rgba_box2x(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let mut out = vec![0u8; (nw as usize).saturating_mul(nh as usize).saturating_mul(4)];
    if w == 0 || h == 0 || src.len() < expected {
        return (out, nw, nh);
    }
    let stride = w as usize;
    let max_x = stride - 1;
    let max_y = (h as usize) - 1;
    for y in 0..nh as usize {
        let sy0 = (y * 2).min(max_y);
        let sy1 = (y * 2 + 1).min(max_y);
        let row0 = sy0 * stride;
        let row1 = sy1 * stride;
        for x in 0..nw as usize {
            let sx0 = (x * 2).min(max_x);
            let sx1 = (x * 2 + 1).min(max_x);
            let idxs = [(row0 + sx0) * 4, (row0 + sx1) * 4, (row1 + sx0) * 4, (row1 + sx1) * 4];
            let mut sum_a: u32 = 0;
            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            for i in idxs {
                let a = u32::from(src[i + 3]);
                sum_a += a;
                sum_r += u32::from(src[i]) * a;
                sum_g += u32::from(src[i + 1]) * a;
                sum_b += u32::from(src[i + 2]) * a;
            }
            let dst = (y * nw as usize + x) * 4;
            if let Some(denom) = std::num::NonZeroU32::new(sum_a) {
                let half = denom.get() / 2;
                out[dst] = ((sum_r + half) / denom).min(255) as u8;
                out[dst + 1] = ((sum_g + half) / denom).min(255) as u8;
                out[dst + 2] = ((sum_b + half) / denom).min(255) as u8;
                out[dst + 3] = ((denom.get() + 2) / 4).min(255) as u8;
            }
        }
    }
    (out, nw, nh)
}

fn downsample_rgba_to_max_edge(mut rgba: Vec<u8>, mut w: u32, mut h: u32, max_edge: u32) -> (Vec<u8>, u32, u32) {
    while (w > max_edge || h > max_edge) && (w >= 2 || h >= 2) {
        let (next, nw, nh) = downsample_rgba_box2x(&rgba, w, h);
        rgba = next;
        w = nw;
        h = nh;
    }
    (rgba, w, h)
}

fn layer_allowed_for_gpu_preview(layer: &LayerNode) -> bool {
    !layer.clip_to_below
        && !layer.inherit_alpha
        && layer.blend == BlendMode::Normal
        && !layer.effects.has_any_enabled()
        && !matches!(layer.kind, LayerKind::SolidFill { .. } | LayerKind::GradientFill(_) | LayerKind::Adjustment(_))
}

fn check_layer_tree_for_gpu_preview(
    layers: &[LayerNode],
    layer_id: u64,
    ancestor_ok: bool,
    found: &mut bool,
    valid: &mut bool,
) {
    for (idx, layer) in layers.iter().enumerate() {
        if *found {
            if layer.visible && matches!(layer.kind, LayerKind::Adjustment(_)) {
                *valid = false;
            }
            if let LayerKind::Group { children, .. } = &layer.kind
                && layer.visible
            {
                check_layer_tree_for_gpu_preview(children, layer_id, false, found, valid);
            }
            continue;
        }
        if layer.id == layer_id {
            *found = true;
            let next_clips = layers.get(idx + 1).is_some_and(|n| n.clip_to_below)
                || layers[idx + 1..].iter().any(|n| n.visible && n.inherit_alpha);
            *valid = ancestor_ok && !next_clips && layer_allowed_for_gpu_preview(layer);
            continue;
        }
        if let LayerKind::Group { children, .. } = &layer.kind {
            let group_ok = ancestor_ok
                && layer.visible
                && !layer.clip_to_below
                && !layer.inherit_alpha
                && !layer.effects.has_any_enabled()
                && matches!(layer.blend, BlendMode::Normal | BlendMode::PassThrough)
                && !layers.get(idx + 1).is_some_and(|n| n.clip_to_below)
                && !layers[idx + 1..].iter().any(|n| n.visible && n.inherit_alpha);
            check_layer_tree_for_gpu_preview(children, layer_id, group_ok, found, valid);
        }
    }
}

fn can_gpu_layer_preview_base(doc: &PainterDocument, layer_id: u64) -> bool {
    if doc.view_mirror_h
        || doc.channel_mask != ChannelMask::all()
        || doc.is_editing_mask()
        || doc.channel_target != ChannelTarget::Composite
        || doc.alpha_channels.iter().any(|c| c.visible && c.spot.is_some())
    {
        return false;
    }
    let mut found = false;
    let mut valid = false;
    check_layer_tree_for_gpu_preview(&doc.layers, layer_id, true, &mut found, &mut valid);
    found && valid
}

pub(crate) fn can_gpu_move_preview(doc: &PainterDocument, layer_id: u64) -> bool {
    if !can_gpu_layer_preview_base(doc, layer_id) {
        return false;
    }
    let Some(layer) = doc.layer(layer_id) else {
        return false;
    };
    let bounds = photon_painter_engine::painter::selection_handlers::layer_content_bounds(layer, false);
    bounds.is_none_or(|b| b.x0 >= 0 && b.y0 >= 0 && b.x1 <= doc.size.width as i32 && b.y1 <= doc.size.height as i32)
}

pub(crate) fn can_gpu_move_preview_ids(doc: &PainterDocument, ids: &[u64]) -> bool {
    !ids.is_empty() && ids.iter().all(|&id| can_gpu_move_preview(doc, id))
}

/// Gates the GPU floating-selection preview (raster pieces only; masks keep the CPU path).
pub(crate) fn can_gpu_float_preview(doc: &PainterDocument, fl: &FloatingSelection) -> bool {
    !fl.mask_only
        && fl.piece_surface.as_ref().is_some_and(|s| !s.is_empty())
        && fl.rest_surface.is_some()
        && can_gpu_layer_preview_base(doc, fl.layer_id)
}

/// Gates starting a deferred float drag before the [`FloatingSelection`] exists.
pub(crate) fn can_gpu_float_preview_doc(doc: &PainterDocument) -> bool {
    let Some(layer_id) = doc.active_layer_id else {
        return false;
    };
    doc.selection.as_ref().is_some_and(|s| !s.is_empty())
        && doc.active_layer().is_some_and(|l| matches!(l.kind, LayerKind::Raster(_)))
        && !doc.is_editing_mask()
        && can_gpu_layer_preview_base(doc, layer_id)
}

pub(crate) fn can_gpu_transform_preview(doc: &PainterDocument, sess: &ActiveTransformSession) -> bool {
    let layer_id = match sess.target {
        TransformTarget::RasterLayer { layer_id, .. }
        | TransformTarget::RasterSelection { layer_id, .. }
        | TransformTarget::VectorLayer { layer_id, .. }
        | TransformTarget::TextLayer { layer_id, .. } => layer_id,
        TransformTarget::SelectionOnly { .. } => return false,
    };
    if !can_gpu_layer_preview_base(doc, layer_id) {
        return false;
    }
    doc.layer(layer_id).is_some_and(|l| !l.mask.as_ref().is_some_and(|m| m.enabled && !m.linked))
}

fn slice_non_empty_quads(
    rgba: &[u8],
    doc_w: u32,
    doc_h: u32,
    as_uv: bool,
) -> (Vec<(PixelRect, Handle)>, Vec<StageLayerQuad>) {
    let mut rects = Vec::new();
    let mut uvs = Vec::new();
    let nx = doc_w.div_ceil(GPU_TILE_PX);
    let ny = doc_h.div_ceil(GPU_TILE_PX);
    let dw = doc_w.max(1) as f32;
    let dh = doc_h.max(1) as f32;
    let stride = (doc_w as usize) * 4;
    for ty in 0..ny {
        let y0 = ty.saturating_mul(GPU_TILE_PX);
        let ch = (doc_h - y0).min(GPU_TILE_PX);
        for tx in 0..nx {
            let x0 = tx.saturating_mul(GPU_TILE_PX);
            let cw = (doc_w - x0).min(GPU_TILE_PX);
            let row_bytes = (cw as usize) * 4;
            let mut buf = vec![0u8; (cw as usize) * (ch as usize) * 4];
            let mut non_empty = false;
            for ry in 0..ch as usize {
                let src_off = ((y0 as usize) + ry) * stride + (x0 as usize) * 4;
                let dst_off = ry * row_bytes;
                let src_row = &rgba[src_off..src_off + row_bytes];
                buf[dst_off..dst_off + row_bytes].copy_from_slice(src_row);
                if !non_empty && src_row.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
                    non_empty = true;
                }
            }
            if !non_empty {
                continue;
            }
            let handle = Handle::from_rgba(cw, ch, buf);
            let rect = PixelRect::new(x0 as i32, y0 as i32, (x0 + cw) as i32, (y0 + ch) as i32);
            if as_uv {
                uvs.push(StageLayerQuad {
                    handle,
                    rect_uv: [rect.x0 as f32 / dw, rect.y0 as f32 / dh, rect.x1 as f32 / dw, rect.y1 as f32 / dh],
                    opacity: 1.0,
                });
            } else {
                rects.push((rect, handle));
            }
        }
    }
    (rects, uvs)
}

fn tree_contains_any(layer: &LayerNode, ids: &[u64]) -> bool {
    if ids.contains(&layer.id) {
        return true;
    }
    if let LayerKind::Group { children, .. } = &layer.kind {
        return children.iter().any(|c| tree_contains_any(c, ids));
    }
    false
}

fn wrap_group_shell(template: &LayerNode, children: Vec<LayerNode>) -> LayerNode {
    let mut node = template.clone();
    if let LayerKind::Group { children: ref mut slot, .. } = node.kind {
        *slot = children;
    }
    node
}

fn split_layers_rec(
    layers: &[LayerNode],
    target_ids: &[u64],
    cleared_base: Option<(u64, &TiledSurface)>,
    seen_target: &mut bool,
    below: &mut Vec<LayerNode>,
    moving: &mut Vec<LayerNode>,
    above: &mut Vec<LayerNode>,
) {
    let last_target_pos = layers.iter().rposition(|l| tree_contains_any(l, target_ids));
    for (idx, layer) in layers.iter().enumerate() {
        if target_ids.contains(&layer.id) {
            *seen_target = true;
            if let Some((cid, cleared)) = cleared_base
                && cid == layer.id
            {
                let mut rest_node = layer.clone();
                rest_node.kind = LayerKind::Raster(cleared.clone());
                below.push(rest_node);
            }
            moving.push(layer.clone());
        } else if let LayerKind::Group { children, .. } = &layer.kind
            && tree_contains_any(layer, target_ids)
        {
            let mut g_below = Vec::new();
            let mut g_moving = Vec::new();
            let mut g_above = Vec::new();
            split_layers_rec(
                children,
                target_ids,
                cleared_base,
                seen_target,
                &mut g_below,
                &mut g_moving,
                &mut g_above,
            );
            if !g_below.is_empty() {
                below.push(wrap_group_shell(layer, g_below));
            }
            if !g_moving.is_empty() {
                moving.push(wrap_group_shell(layer, g_moving));
            }
            if !g_above.is_empty() {
                above.push(wrap_group_shell(layer, g_above));
            }
        } else if !*seen_target || last_target_pos.is_some_and(|last| idx < last) {
            below.push(layer.clone());
        } else {
            above.push(layer.clone());
        }
    }
}

fn has_visible_layer(layers: &[LayerNode]) -> bool {
    layers.iter().any(|l| {
        l.visible
            && l.opacity > 0.0
            && match &l.kind {
                LayerKind::Group { children, .. } => has_visible_layer(children),
                _ => true,
            }
    })
}

fn build_below_above_preview_for_ids(
    doc: &PainterDocument,
    target_ids: &[u64],
    cleared_base: Option<(u64, &TiledSurface)>,
) -> Option<(Handle, TileHandleMap, Vec<StageLayerQuad>, Vec<LayerNode>)> {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let mut below_layers = Vec::new();
    let mut moving_layers = Vec::new();
    let mut above_layers = Vec::new();
    let mut seen_target = false;
    split_layers_rec(
        &doc.layers,
        target_ids,
        cleared_base,
        &mut seen_target,
        &mut below_layers,
        &mut moving_layers,
        &mut above_layers,
    );
    if !seen_target {
        return None;
    }
    let below_rgba = flatten_slice(doc.size, &below_layers);
    let (below_ds, bw, bh) = downsample_rgba_to_max_edge(below_rgba, w, h, MAX_LIVE_PREVIEW_EDGE);
    let mut below_checker = vec![0u8; below_ds.len()];
    blend_checker_channel_region(
        doc,
        &below_ds,
        bw,
        bh,
        PixelRect { x0: 0, y0: 0, x1: bw as i32, y1: bh as i32 },
        &mut below_checker,
    );
    let below_overview = make_sync_handle(bw, bh, &below_checker);
    let mut below_tiles = BTreeMap::new();
    if w <= MAX_LIVE_PREVIEW_EDGE && h <= MAX_LIVE_PREVIEW_EDGE && (bw > GPU_TILE_PX || bh > GPU_TILE_PX) {
        let nx = bw.div_ceil(GPU_TILE_PX);
        let ny = bh.div_ceil(GPU_TILE_PX);
        for ty in 0..ny {
            for tx in 0..nx {
                if let Some(entry) = slice_gpu_tile(&below_checker, bw, bh, tx, ty) {
                    below_tiles.insert((0, tx, ty), entry);
                }
            }
        }
    }
    let above_quads = if has_visible_layer(&above_layers) {
        let above_rgba = flatten_slice(doc.size, &above_layers);
        let (above_ds, aw, ah) = downsample_rgba_to_max_edge(above_rgba, w, h, MAX_LIVE_PREVIEW_EDGE);
        slice_non_empty_quads(&above_ds, aw, ah, true).1
    } else {
        Vec::new()
    };
    Some((below_overview, below_tiles, above_quads, moving_layers))
}

/// Hot-path live GPU proxy quad for `PathSelect` node dragging (`<= 384 px` single quad).
pub(crate) fn sync_path_edit_preview(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
) {
    let Ok(guard) = session.lock() else {
        return;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return;
    };
    let Some(doc) = docs.active_doc() else {
        return;
    };
    let Ok(ws) = guard.slot::<PainterState>() else {
        return;
    };
    let Some(sess) = ws.active_path_edit.as_ref().filter(|s| s.doc_id == doc.id) else {
        if let Some(c) = gpu_cache.as_mut() {
            c.vector_edit_preview = None;
        }
        return;
    };
    let Some(layer) = doc.layer(sess.layer_id) else {
        return;
    };
    let LayerKind::Vector(ref vec_data) = layer.kind else {
        return;
    };
    let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, ws.quick_mask));
    let needs_build =
        c.vector_edit_preview.as_ref().is_none_or(|vp| vp.doc_id != doc.id || vp.layer_id != sess.layer_id);
    if needs_build {
        let Some((below_overview, below_tiles, above_quads, _)) =
            build_below_above_preview_for_ids(doc, &[sess.layer_id], None)
        else {
            return;
        };
        c.vector_edit_preview = Some(VectorEditGpuPreview {
            doc_id: doc.id,
            layer_id: sess.layer_id,
            below_overview,
            below_tiles,
            above_quads,
            layer_quad: None,
        });
    }
    if let Some(vp) = c.vector_edit_preview.as_mut() {
        let bounds = PixelRect::from_size(doc.size);
        let dw = doc.size.width.max(1) as f32;
        let dh = doc.size.height.max(1) as f32;
        vp.layer_quad = vec_data.rasterize_proxy_rgba(bounds, 384).map(|(rect, pw, ph, rgba)| {
            let handle = Handle::from_rgba(pw, ph, rgba);
            let rect_uv = if doc.view_mirror_h {
                [1.0 - (rect.x1 as f32 / dw), rect.y0 as f32 / dh, 1.0 - (rect.x0 as f32 / dw), rect.y1 as f32 / dh]
            } else {
                [rect.x0 as f32 / dw, rect.y0 as f32 / dh, rect.x1 as f32 / dw, rect.y1 as f32 / dh]
            };
            StageLayerQuad { handle, rect_uv, opacity: layer.opacity }
        });
        snap.overview_handle = Some(vp.below_overview.clone());
    }
}

fn build_move_gpu_preview_multi(doc: &PainterDocument, ids: &[u64]) -> Option<MoveGpuPreview> {
    let primary_id = *ids.first()?;
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let (below_overview, below_tiles, above_quads, moving_layers) = build_below_above_preview_for_ids(doc, ids, None)?;
    let moving_rgba = flatten_slice(doc.size, &moving_layers);
    let (moving_ds, mw, mh) = downsample_rgba_to_max_edge(moving_rgba, w, h, MAX_LIVE_PREVIEW_EDGE);
    let (mut moving_quads, _) = slice_non_empty_quads(&moving_ds, mw, mh, false);
    if mw != w || mh != h {
        let mw_u = u64::from(mw.max(1));
        let mh_u = u64::from(mh.max(1));
        for (rect, _) in &mut moving_quads {
            rect.x0 = ((u64::from(rect.x0.max(0) as u32) * u64::from(w)) / mw_u) as i32;
            rect.y0 = ((u64::from(rect.y0.max(0) as u32) * u64::from(h)) / mh_u) as i32;
            rect.x1 = (u64::from(rect.x1.max(0) as u32) * u64::from(w)).div_ceil(mw_u) as i32;
            rect.y1 = (u64::from(rect.y1.max(0) as u32) * u64::from(h)).div_ceil(mh_u) as i32;
        }
    }
    Some(MoveGpuPreview {
        doc_id: doc.id,
        layer_id: primary_id,
        below_overview,
        below_tiles,
        moving_quads,
        above_quads,
        offset_px: [0, 0],
        float: false,
    })
}

/// Builds the GPU preview for a deferred floating selection: the active layer rendered from the
/// hole (`rest_surface`) below, the floating piece as offset quads, and layers above on top.
fn build_float_gpu_preview(doc: &PainterDocument, fl: &FloatingSelection) -> Option<MoveGpuPreview> {
    let rest = fl.rest_surface.as_ref()?;
    let piece = fl.piece_surface.as_ref()?;
    let (below_overview, below_tiles, above_quads, _) =
        build_below_above_preview_for_ids(doc, &[fl.layer_id], Some((fl.layer_id, rest)))?;
    let bounds = piece.content_bounds()?;
    let rw = bounds.width().max(1);
    let rh = bounds.height().max(1);
    let raw = piece.copy_rect_rgba8(bounds, None);
    let (ds, dw, dh) = downsample_rgba_to_max_edge(raw, rw, rh, MAX_LIVE_PREVIEW_EDGE);
    let (mut moving_quads, _) = slice_non_empty_quads(&ds, dw, dh, false);
    if dw != rw || dh != rh {
        let sx = f64::from(rw) / f64::from(dw.max(1));
        let sy = f64::from(rh) / f64::from(dh.max(1));
        let bx = f64::from(bounds.x0);
        let by = f64::from(bounds.y0);
        for (rect, _) in &mut moving_quads {
            *rect = PixelRect::new(
                (bx + f64::from(rect.x0) * sx).round() as i32,
                (by + f64::from(rect.y0) * sy).round() as i32,
                (bx + f64::from(rect.x1) * sx).round() as i32,
                (by + f64::from(rect.y1) * sy).round() as i32,
            );
        }
    } else {
        for (rect, _) in &mut moving_quads {
            *rect = rect.translate(bounds.x0, bounds.y0);
        }
    }
    Some(MoveGpuPreview {
        doc_id: doc.id,
        layer_id: fl.layer_id,
        below_overview,
        below_tiles,
        moving_quads,
        above_quads,
        offset_px: [fl.offset_x, fl.offset_y],
        float: true,
    })
}

/// Hot-path float drag sync: rebuilds the below/piece/above preview once per drag, then only moves
/// the quad offset and marching-ants UV offset on subsequent steps.
fn sync_float_gpu_preview(
    c: &mut CachedGpuDocument,
    doc: &PainterDocument,
    fl: &FloatingSelection,
    snap: &mut PainterSnapshot,
    snap_active: bool,
) {
    let needs_build =
        c.move_preview.as_ref().is_none_or(|mp| mp.doc_id != doc.id || mp.layer_id != fl.layer_id || !mp.float);
    if needs_build {
        c.move_preview = build_float_gpu_preview(doc, fl);
    }
    let w = doc.size.width.max(1) as f32;
    let h = doc.size.height.max(1) as f32;
    if let Some(mp) = c.move_preview.as_mut() {
        mp.offset_px = [fl.offset_x, fl.offset_y];
        snap.overview_handle = Some(mp.below_overview.clone());
    }
    snap.overview_width = c.overview_width;
    snap.overview_height = c.overview_height;
    snap.selection_offset_uv = [fl.offset_x as f32 / w, fl.offset_y as f32 / h];
    snap.selection_edges_uv = fl.outline_selection.outline_uv(doc.size);
    snap.selection_outline = None;
    snap.quick_mask_tiles = c.quick_mask_tiles.clone();
    snap.has_floating_selection = true;
    let bounds = fl.start_bbox.map(|b| b.translate(fl.offset_x, fl.offset_y));
    if snap.active_tool == photon_painter_engine::PainterTool::Move {
        let box_uv = bounds.map(|b| photon_painter_engine::painter::move_ops::layer_bounds_uv(doc, b));
        snap.move_selection_box_uv = box_uv;
        if snap.move_show_transform_box_uv.is_some() {
            snap.move_show_transform_box_uv = box_uv;
        }
    }
    for guide in &mut snap.guides {
        guide.snapped = snap_active
            && bounds.is_some_and(|bounds| {
                let (start, end) = if guide.horizontal { (bounds.y0, bounds.y1) } else { (bounds.x0, bounds.x1) };
                let guide_pos = f64::from(guide.pos_px);
                let edges = [f64::from(start), (f64::from(start) + f64::from(end)) * 0.5, f64::from(end)];
                edges.into_iter().any(|edge| (edge - guide_pos).abs() <= 0.5)
            });
    }
}

fn bake_linked_mask_alpha(rgba: &mut [u8], rx0: i32, ry0: i32, rw: u32, rh: u32, mask: &LayerMask) {
    if !mask.enabled || !mask.linked {
        return;
    }
    if mask.tiles.is_empty() && !mask.inverted && mask.default_value == 255 && (mask.density - 1.0).abs() < 1e-4 {
        return;
    }
    let side = TILE_SIZE as i32;
    let inverted = mask.inverted;
    let density = mask.density.clamp(0.0, 1.0);
    let full_density = (density - 1.0).abs() < 1e-4;
    let def = mask.default_value;
    for y in 0..rh as i32 {
        let wy = ry0 + y;
        let ty = wy.div_euclid(side);
        let ly = wy.rem_euclid(side) as usize;
        let row_off = (y as usize) * (rw as usize);
        let mut x = 0i32;
        while x < rw as i32 {
            let wx = rx0 + x;
            let tx = wx.div_euclid(side);
            let lx_start = wx.rem_euclid(side);
            let chunk = (side - lx_start).min(rw as i32 - x);
            let tile = mask.tiles.get(&(tx, ty)).map(|a| a.as_slice());
            for dx in 0..chunk {
                let raw = tile.map_or(def, |t| t[ly * TILE_SIZE + (lx_start + dx) as usize]);
                let v = if inverted { 255 - raw } else { raw };
                let ma = if full_density {
                    v
                } else {
                    let hidden = f32::from(255 - v) * density;
                    (255.0 - hidden).round().clamp(0.0, 255.0) as u8
                };
                let idx = (row_off + (x + dx) as usize) * 4 + 3;
                rgba[idx] = ((u16::from(rgba[idx]) * u16::from(ma) + 127) / 255) as u8;
            }
            x += chunk;
        }
    }
}

static NEXT_TRANSFORM_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

fn build_transform_gpu_preview(doc: &PainterDocument, sess: &ActiveTransformSession) -> Option<TransformGpuPreview> {
    let (layer_id, surf, cleared_base) = match &sess.target {
        TransformTarget::RasterLayer { layer_id, base } => (*layer_id, base, None),
        TransformTarget::RasterSelection { layer_id, cleared_base, floating, .. } => {
            (*layer_id, floating, Some(cleared_base))
        }
        TransformTarget::VectorLayer { layer_id, base } => (*layer_id, &base.cache, None),
        TransformTarget::TextLayer { layer_id, base } => (*layer_id, &base.cache, None),
        TransformTarget::SelectionOnly { .. } => return None,
    };
    let layer = doc.layer(layer_id)?;
    let (below_overview, below_tiles, above_quads, _) =
        build_below_above_preview_for_ids(doc, &[layer_id], cleared_base.map(|s| (layer_id, s)))?;

    let rx0 = sess.src_bounds[0].floor() as i32;
    let ry0 = sess.src_bounds[1].floor() as i32;
    let rx1 = sess.src_bounds[2].ceil().max(f64::from(rx0 + 1)) as i32;
    let ry1 = sess.src_bounds[3].ceil().max(f64::from(ry0 + 1)) as i32;
    let rw = (rx1 - rx0).max(1) as u32;
    let rh = (ry1 - ry0).max(1) as u32;
    let mut raw = surf.copy_rect_rgba8(PixelRect::new(rx0, ry0, rx1, ry1), None);
    if let Some(mask) = layer.mask.as_ref() {
        bake_linked_mask_alpha(&mut raw, rx0, ry0, rw, rh, mask);
    }
    let (moving_ds, dw, dh) = downsample_rgba_to_max_edge(raw, rw, rh, MAX_LIVE_PREVIEW_EDGE);
    let pw = dw + 2;
    let ph = dh + 2;
    let mut padded = vec![0u8; (pw as usize).saturating_mul(ph as usize).saturating_mul(4)];
    let src_row_bytes = (dw as usize) * 4;
    let dst_stride = (pw as usize) * 4;
    for y in 0..dh as usize {
        let src_off = y * src_row_bytes;
        let dst_off = (y + 1) * dst_stride + 4;
        padded[dst_off..dst_off + src_row_bytes].copy_from_slice(&moving_ds[src_off..src_off + src_row_bytes]);
    }
    let sx = f64::from(dw) / f64::from(rw);
    let sy = f64::from(dh) / f64::from(rh);
    let pw_f = pw as f32;
    let ph_f = ph as f32;
    let tex_uv_rect = [
        (1.0 + (sess.src_bounds[0] - f64::from(rx0)) * sx) as f32 / pw_f,
        (1.0 + (sess.src_bounds[1] - f64::from(ry0)) * sy) as f32 / ph_f,
        (1.0 + (sess.src_bounds[2] - f64::from(rx0)) * sx) as f32 / pw_f,
        (1.0 + (sess.src_bounds[3] - f64::from(ry0)) * sy) as f32 / ph_f,
    ];
    let corners_uv = transform_corners_uv(doc, sess);
    let warp_grid = build_warp_grid(doc, sess);
    Some(TransformGpuPreview {
        doc_id: doc.id,
        layer_id,
        target_kind: sess.target.kind(),
        src_bounds: sess.src_bounds,
        source_id: NEXT_TRANSFORM_SOURCE_ID.fetch_add(1, Ordering::Relaxed),
        below_overview,
        below_tiles,
        moving_width: pw,
        moving_height: ph,
        moving_rgba: Arc::new(padded),
        tex_uv_rect,
        above_quads,
        corners_uv,
        warp_grid,
        opacity: if layer.visible { layer.opacity } else { 0.0 },
        nearest: sess.params.resample == TransformResample::Nearest,
    })
}

fn build_warp_grid(doc: &PainterDocument, sess: &ActiveTransformSession) -> Option<StageWarpGrid> {
    if !sess.params.has_warp() {
        return None;
    }
    const COLS: u32 = 24;
    const ROWS: u32 = 24;
    let mesh = sess.params.warp_mesh.unwrap_or_default();
    let matrix = sess.effective_matrix().unwrap_or_else(|| TransformMatrix::Affine(sess.params.to_affine()));
    let [sx0, sy0, sx1, sy1] = sess.src_bounds;
    let sw = sx1 - sx0;
    let sh = sy1 - sy0;
    let dw = f64::from(doc.size.width.max(1));
    let dh = f64::from(doc.size.height.max(1));
    let count = ((COLS + 1) * (ROWS + 1)) as usize;
    let mut pos_doc_uv = Vec::with_capacity(count);
    let mut src_uv = Vec::with_capacity(count);
    for r in 0..=ROWS {
        let v = f64::from(r) / f64::from(ROWS);
        for c in 0..=COLS {
            let u = f64::from(c) / f64::from(COLS);
            let wuv = mesh.eval_uv(u, v);
            let src_pt = [sx0 + sw * wuv[0], sy0 + sh * wuv[1]];
            let doc_pt = matrix.apply_point(src_pt).unwrap_or(src_pt);
            pos_doc_uv.push([(doc_pt[0] / dw) as f32, (doc_pt[1] / dh) as f32]);
            src_uv.push([u as f32, v as f32]);
        }
    }
    Some(StageWarpGrid { cols: COLS, rows: ROWS, pos_doc_uv, src_uv })
}

fn transform_corners_uv(doc: &PainterDocument, sess: &ActiveTransformSession) -> [[f32; 2]; 4] {
    let dw = f64::from(doc.size.width.max(1));
    let dh = f64::from(doc.size.height.max(1));
    sess.transformed_corners().map(|[x, y]| [(x / dw) as f32, (y / dh) as f32])
}

fn sync_transform_gpu_preview(
    c: &mut CachedGpuDocument,
    doc: &PainterDocument,
    sess: &ActiveTransformSession,
    snap: &mut PainterSnapshot,
) {
    let layer_id = sess.target.layer_id().unwrap_or(0);
    let kind = sess.target.kind();
    let needs_build = c.transform_preview.as_ref().is_none_or(|tp| {
        tp.doc_id != doc.id || tp.layer_id != layer_id || tp.target_kind != kind || tp.src_bounds != sess.src_bounds
    });
    if needs_build {
        c.transform_preview = build_transform_gpu_preview(doc, sess);
    }
    if let Some(tp) = c.transform_preview.as_mut() {
        tp.corners_uv = transform_corners_uv(doc, sess);
        tp.warp_grid = build_warp_grid(doc, sess);
        tp.nearest = sess.params.resample == TransformResample::Nearest;
        snap.overview_handle = Some(tp.below_overview.clone());
    }
}

fn sync_transform_selection_edges(
    c: &mut CachedGpuDocument,
    doc: &PainterDocument,
    sess: &ActiveTransformSession,
    snap: &mut PainterSnapshot,
) {
    let base_sel = match &sess.target {
        TransformTarget::RasterSelection { start_selection, .. } => Some(start_selection),
        TransformTarget::SelectionOnly { base } => Some(base),
        _ => None,
    };
    let Some(sel) = base_sel else {
        snap.selection_edges_uv = c.selection_edges_uv.clone();
        snap.selection_outline = c.selection_outline.clone();
        return;
    };
    let runs = c.transform_sel_runs.get_or_insert_with(|| sel.extract_outline_runs(doc.size).unwrap_or_default());
    if runs.is_empty() {
        snap.selection_edges_uv = Arc::default();
        snap.selection_outline = c.selection_outline.clone();
        return;
    }
    let matrix = sess.effective_matrix().unwrap_or_else(|| TransformMatrix::Affine(sess.params.to_affine()));
    let warp = sess.params.warp_mesh.as_ref();
    let dw = f64::from(doc.size.width.max(1));
    let dh = f64::from(doc.size.height.max(1));
    let map_pt = |pt: [f64; 2]| {
        let mapped = warp_src_point(sess.src_bounds, matrix, warp, pt).unwrap_or(pt);
        [(mapped[0] / dw) as f32, (mapped[1] / dh) as f32]
    };
    let mut out = Vec::with_capacity(runs.len());
    for &(a, b) in runs.iter() {
        let pa = [f64::from(a[0]), f64::from(a[1])];
        let pb = [f64::from(b[0]), f64::from(b[1])];
        if warp.is_some() {
            let len = (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
            let steps = (len / 24.0).ceil().clamp(1.0, 16.0) as usize;
            let mut prev = map_pt(pa);
            for i in 1..=steps {
                let t = (i as f64) / (steps as f64);
                let cur = map_pt([pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t]);
                out.push((prev, cur));
                prev = cur;
            }
        } else {
            out.push((map_pt(pa), map_pt(pb)));
        }
    }
    snap.selection_edges_uv = Arc::new(out);
    snap.selection_outline = None;
}

impl CachedGpuDocument {
    pub(crate) fn active_stage_view(
        &self,
        doc_w: u32,
        doc_h: u32,
    ) -> (&TileHandleMap, Vec<StageLayerQuad>, Vec<StageLayerQuad>, Option<StageTransformQuad>) {
        if let Some(ap) = &self.active_preview {
            match ap {
                ActiveGpuPreview::ProxyLayer { backdrop, quad } => {
                    return (&backdrop.below_tiles, vec![quad.clone()], backdrop.above_quads.clone(), None);
                }
                ActiveGpuPreview::OverlayMask { .. } => {
                    let frame = ap.project_quads(doc_w, doc_h);
                    return (&self.tile_handles, Vec::new(), frame.top_overlay_quads, None);
                }
                ActiveGpuPreview::OffsetQuads { backdrop, .. } => {
                    let frame = ap.project_quads(doc_w, doc_h);
                    return (&backdrop.below_tiles, frame.move_quads, frame.above_quads, None);
                }
                ActiveGpuPreview::QuadTransform { backdrop, quad } => {
                    return (&backdrop.below_tiles, Vec::new(), backdrop.above_quads.clone(), Some(quad.clone()));
                }
            }
        }
        if let Some(tp) = &self.transform_preview {
            let quad = StageTransformQuad {
                source_id: tp.source_id,
                width: tp.moving_width,
                height: tp.moving_height,
                rgba: Arc::clone(&tp.moving_rgba),
                tex_uv_rect: tp.tex_uv_rect,
                corners_uv: tp.corners_uv,
                warp_grid: tp.warp_grid.clone(),
                opacity: tp.opacity,
                nearest: tp.nearest,
            };
            return (&tp.below_tiles, Vec::new(), tp.above_quads.clone(), Some(quad));
        }
        if let Some(vp) = &self.vector_edit_preview {
            return (&vp.below_tiles, vp.layer_quad.clone().into_iter().collect(), vp.above_quads.clone(), None);
        }
        let Some(mp) = &self.move_preview else {
            let above = self.gradient_preview_quad.iter().cloned().collect();
            return (&self.tile_handles, Vec::new(), above, None);
        };
        let dw = doc_w.max(1) as f32;
        let dh = doc_h.max(1) as f32;
        let [ox, oy] = mp.offset_px;
        let move_quads = mp
            .moving_quads
            .iter()
            .map(|(r, handle)| StageLayerQuad {
                handle: handle.clone(),
                rect_uv: [
                    (r.x0 + ox) as f32 / dw,
                    (r.y0 + oy) as f32 / dh,
                    (r.x1 + ox) as f32 / dw,
                    (r.y1 + oy) as f32 / dh,
                ],
                opacity: 1.0,
            })
            .collect();
        (&mp.below_tiles, move_quads, mp.above_quads.clone(), None)
    }
}

/// Updates the shared [`ActiveGpuPreview::ProxyLayer`] for Levels/Curves/LUT dialogs without mutating
/// `doc.raster_surface` or flattening the document. Returns `false` if the layer requires CPU fallback.
pub(crate) fn sync_tone_lut_gpu_preview(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
    luts: &[[u8; 256]; 3],
) -> bool {
    let Ok(guard) = session.lock() else {
        return false;
    };
    let Ok(ws) = guard.slot::<PainterState>() else {
        return false;
    };
    let Some(sess) = ws.active_filter.as_ref() else {
        return false;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return false;
    };
    let Some(doc) = docs.active_doc().filter(|d| d.id == sess.doc_id) else {
        return false;
    };
    let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, ws.quick_mask));
    let needs_build = c.tone_proxy.as_ref().is_none_or(|tp| tp.doc_id != doc.id || tp.layer_id != sess.layer_id);
    if needs_build {
        c.tone_proxy = tone_preview::ToneProxyBackdrop::build(doc, sess.layer_id, &sess.base_surface);
    }
    let Some(proxy) = c.tone_proxy.as_ref() else {
        return false;
    };
    let preview = proxy.render_lut_preview(luts, doc.view_mirror_h);
    if let ActiveGpuPreview::ProxyLayer { ref backdrop, .. } = preview {
        snap.overview_handle = Some(backdrop.below_overview.clone());
    }
    c.active_preview = Some(preview);
    true
}

/// Renders a zero-mutation per-pixel GPU proxy preview (e.g. Threshold) without mutating `doc.raster_surface`.
pub(crate) fn sync_tone_pixel_gpu_preview(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
    op: impl FnMut([u8; 4]) -> [u8; 4],
) -> bool {
    let Ok(guard) = session.lock() else {
        return false;
    };
    let Ok(ws) = guard.slot::<PainterState>() else {
        return false;
    };
    let Some(sess) = ws.active_filter.as_ref() else {
        return false;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return false;
    };
    let Some(doc) = docs.active_doc().filter(|d| d.id == sess.doc_id) else {
        return false;
    };
    let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, ws.quick_mask));
    let needs_build = c.tone_proxy.as_ref().is_none_or(|tp| tp.doc_id != doc.id || tp.layer_id != sess.layer_id);
    if needs_build {
        c.tone_proxy = tone_preview::ToneProxyBackdrop::build(doc, sess.layer_id, &sess.base_surface);
    }
    let Some(proxy) = c.tone_proxy.as_ref() else {
        return false;
    };
    let preview = proxy.render_pixel_preview(doc.view_mirror_h, op);
    if let ActiveGpuPreview::ProxyLayer { ref backdrop, .. } = preview {
        snap.overview_handle = Some(backdrop.below_overview.clone());
    }
    c.active_preview = Some(preview);
    true
}

/// Renders Levels Alt-drag Clipping Preview as a top-most [`ActiveGpuPreview::OverlayMask`]
/// without mutating `doc.raster_surface`.
pub(crate) fn sync_levels_clipping_gpu_overlay(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
    params: photon_painter_engine::painter::LevelsParams,
    handle: photon_painter_ui_kit::LevelsHandle,
) -> bool {
    let Ok(guard) = session.lock() else {
        return false;
    };
    let Ok(ws) = guard.slot::<PainterState>() else {
        return false;
    };
    let Some(sess) = ws.active_filter.as_ref() else {
        return false;
    };
    let Ok(docs) = guard.slot::<PainterDocumentSlot>() else {
        return false;
    };
    let Some(doc) = docs.active_doc().filter(|d| d.id == sess.doc_id) else {
        return false;
    };
    let c = gpu_cache.get_or_insert_with(|| build_cached_gpu_doc(doc, ws.quick_mask));
    let needs_build = c.tone_proxy.as_ref().is_none_or(|tp| tp.doc_id != doc.id || tp.layer_id != sess.layer_id);
    if needs_build {
        c.tone_proxy = tone_preview::ToneProxyBackdrop::build(doc, sess.layer_id, &sess.base_surface);
    }
    let Some(proxy) = c.tone_proxy.as_ref() else {
        return false;
    };
    c.active_preview = Some(proxy.render_clipping_overlay(params, handle, doc.view_mirror_h));
    snap.overview_handle = Some(c.overview.clone());
    true
}

/// Clears the active tone GPU preview (restoring normal overview in 0 ms).
pub(crate) fn clear_tone_gpu_preview(
    gpu_cache: &mut Option<CachedGpuDocument>,
    snap: &mut PainterSnapshot,
    drop_proxy: bool,
) {
    if let Some(c) = gpu_cache.as_mut() {
        c.active_preview = None;
        if drop_proxy {
            c.tone_proxy = None;
        }
        snap.overview_handle = Some(c.overview.clone());
    }
}

/// Blends transparent alpha over a subtle neutral Studio checkerboard ONLY for GPU preview,
/// applying non-destructive [`ChannelMask`] solo grayscale, Spot ink overprint, and Alpha rubylith overlays.
pub(crate) fn blend_checker_channel_region(
    doc: &PainterDocument,
    rgba: &[u8],
    width: u32,
    height: u32,
    region: PixelRect,
    out: &mut [u8],
) {
    let clipped = region.intersect(&PixelRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 });
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if clipped.is_empty() || rgba.len() < expected || out.len() < expected {
        return;
    }
    let size = photon_painter_engine::painter::PixelSize { width, height };
    let channel_display = requires_channel_display(doc);
    for y in clipped.y0..clipped.y1 {
        for x in clipped.x0..clipped.x1 {
            let i = (y as usize * width as usize + x as usize) * 4;
            let pixel = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
            out[i..i + 4].copy_from_slice(&display_pixel(doc, size, [x, y], pixel, channel_display));
        }
    }
}

fn requires_channel_display(doc: &PainterDocument) -> bool {
    doc.channel_mask != ChannelMask::all()
        || doc.is_editing_mask()
        || doc.channel_target != ChannelTarget::Composite
        || doc.alpha_channels.iter().any(|c| c.visible && c.spot.is_some())
}

fn display_pixel(
    doc: &PainterDocument,
    size: photon_painter_engine::painter::PixelSize,
    [x, y]: [i32; 2],
    rgba: [u8; 4],
    channel_display: bool,
) -> [u8; 4] {
    let disp = if channel_display {
        let dx = (x as u64 * u64::from(doc.size.width) / u64::from(size.width.max(1))) as i32;
        let dy = (y as u64 * u64::from(doc.size.height) / u64::from(size.height.max(1))) as i32;
        compose_channel_display_pixel(doc, dx, dy, rgba)
    } else {
        rgba
    };
    if disp[3] == 255 {
        return disp;
    }
    let background: u16 = if (x / 12 + y / 12) % 2 == 0 { 46 } else { 58 };
    let alpha = u16::from(disp[3]);
    let channel = |v: u8| ((u16::from(v) * alpha + background * (255 - alpha) + 127) / 255) as u8;
    [channel(disp[0]), channel(disp[1]), channel(disp[2]), 255]
}

/// Proxy max edge for live interactive gradient drag previews (`384x384x4 < 600 KB`, zero downscale).
const GRADIENT_PREVIEW_MAX_DIM: u32 = 384;

/// Renders a proxy-resolution live gradient preview quad during drag (0 Undo entries; committed on release).
pub(crate) fn sync_live_gradient_preview(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    line: Option<([f64; 2], [f64; 2])>,
) {
    let Some((a, b)) = line else {
        if let Some(c) = gpu_cache.as_mut() {
            c.gradient_preview_quad = None;
        }
        return;
    };
    let payload = session.lock().ok().and_then(|guard| {
        let ws = guard.slot::<PainterState>().ok()?;
        let docs = guard.slot::<PainterDocumentSlot>().ok()?;
        let doc = docs.active_doc()?;
        let max_dim = doc.size.width.max(doc.size.height).max(1);
        let scale = (f64::from(GRADIENT_PREVIEW_MAX_DIM) / f64::from(max_dim)).min(1.0);
        let pw = ((f64::from(doc.size.width) * scale).round() as u32).clamp(1, GRADIENT_PREVIEW_MAX_DIM);
        let ph = ((f64::from(doc.size.height) * scale).round() as u32).clamp(1, GRADIENT_PREVIEW_MAX_DIM);
        let is_classic = ws.gradient_mode == GradientToolMode::Classic;
        let opacity = if is_classic { (ws.gradient_opacity / 100.0).clamp(0.01, 1.0) } else { 1.0 };
        let preview_size = PixelSize { width: pw, height: ph };
        let data =
            GradientLayerData::from_state(ws, [a[0] * scale, a[1] * scale], [b[0] * scale, b[1] * scale], preview_size);
        let mut rgba = data.cache.to_rgba8(pw, ph);
        if is_classic && let Some(sel) = doc.selection.as_ref() {
            for y in 0..ph {
                let sy = (f64::from(y) / scale).floor() as i32;
                for x in 0..pw {
                    let sx = (f64::from(x) / scale).floor() as i32;
                    let m = u16::from(sel.byte_at(sx, sy));
                    let idx = ((y * pw + x) * 4) as usize + 3;
                    rgba[idx] = ((u16::from(rgba[idx]) * m + 127) / 255) as u8;
                }
            }
        }
        Some((doc.id, pw, ph, opacity, rgba))
    });
    let Some((doc_id, pw, ph, opacity, rgba)) = payload else {
        return;
    };
    if let Some(c) = gpu_cache.as_mut().filter(|c| c.doc_id == doc_id) {
        c.gradient_preview_quad =
            Some(StageLayerQuad { handle: Handle::from_rgba(pw, ph, rgba), rect_uv: [0.0, 0.0, 1.0, 1.0], opacity });
    }
}

/// Renders a proxy-resolution GPU preview quad while dragging an existing `GradientFill` layer's
/// handles or redrawing its axis — avoids full-resolution CPU rasterize & tile re-upload per move.
pub(crate) fn sync_live_gradient_layer_preview(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    layer_id: u64,
    start: [f64; 2],
    end: [f64; 2],
    stops_override: Option<&[photon_painter_engine::painter::GradientStop]>,
) {
    let payload = session.lock().ok().and_then(|guard| {
        let docs = guard.slot::<PainterDocumentSlot>().ok()?;
        let doc = docs.active_doc()?;
        let layer = doc.layer(layer_id)?;
        let photon_painter_engine::LayerKind::GradientFill(gd) = &layer.kind else {
            return None;
        };
        let max_dim = doc.size.width.max(doc.size.height).max(1);
        let scale = (f64::from(GRADIENT_PREVIEW_MAX_DIM) / f64::from(max_dim)).min(1.0);
        let pw = ((f64::from(doc.size.width) * scale).round() as u32).clamp(1, GRADIENT_PREVIEW_MAX_DIM);
        let ph = ((f64::from(doc.size.height) * scale).round() as u32).clamp(1, GRADIENT_PREVIEW_MAX_DIM);
        let mut preview = gd.clone();
        preview.start = [start[0] * scale, start[1] * scale];
        preview.end = [end[0] * scale, end[1] * scale];
        if let Some(stops) = stops_override {
            preview.stops = stops.to_vec();
        }
        preview.rebuild_cache(PixelSize { width: pw, height: ph });
        let rgba = preview.cache.to_rgba8(pw, ph);
        Some((doc.id, pw, ph, layer.opacity.clamp(0.01, 1.0), rgba))
    });
    let Some((doc_id, pw, ph, opacity, rgba)) = payload else {
        return;
    };
    if let Some(c) = gpu_cache.as_mut().filter(|c| c.doc_id == doc_id) {
        c.gradient_preview_quad =
            Some(StageLayerQuad { handle: Handle::from_rgba(pw, ph, rgba), rect_uv: [0.0, 0.0, 1.0, 1.0], opacity });
    }
}

pub(crate) fn color_range_handles(
    preview: Option<&photon_painter_engine::painter::ColorRangePreview>,
    doc_id: Option<u64>,
) -> (Option<Handle>, Option<Handle>) {
    let Some(preview) = preview.filter(|p| Some(p.doc_id) == doc_id) else { return (None, None) };
    let color: Vec<_> = preview.gray.iter().flat_map(|&v| [248, 32, 60, (255 - v) / 2]).collect();
    let gray: Vec<_> = preview.gray.iter().flat_map(|&v| [v, v, v, 255]).collect();
    (
        Some(Handle::from_rgba(preview.size.width, preview.size.height, color)),
        Some(Handle::from_rgba(preview.size.width, preview.size.height, gray)),
    )
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    #[test]
    fn surface_and_mask_thumbs_average_subpixels_instead_of_dropping_thin_lines() {
        // 96x96 -> 24x24 (4x4 block per texel). Paint only a 1px vertical stripe at x=1 (missed by old x=0 top-left).
        let (w, h) = (96u32, 96u32);
        let mut src = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let i = ((y * w + 1) * 4) as usize;
            src[i] = 255;
            src[i + 3] = 255;
        }
        let surf = photon_painter_engine::TiledSurface::from_rgba8(w, h, &src);
        let thumb = sample_surface_thumb_rgba(&surf, w, h);
        // Texel (0, 0) covers x=0..4; 1/4 red over dark checker (72) -> R noticeably above 72.
        assert!(thumb[0] > 105, "expected averaged red contribution, got {}", thumb[0]);
        assert!(thumb[1] < 72, "expected green dimmed by red coverage, got {}", thumb[1]);

        let mut gray = vec![0u8; (w * h) as usize];
        for y in 0..h {
            gray[(y * w + 1) as usize] = 255;
        }
        let mask = LayerMask::from_gray_offset(0, 0, w, h, &gray, 0);
        let mthumb = sample_mask_thumb_rgba(&mask, w, h);
        assert!(mthumb[0] >= 60 && mthumb[0] <= 68, "expected ~64 mask avg, got {}", mthumb[0]);
    }
}
