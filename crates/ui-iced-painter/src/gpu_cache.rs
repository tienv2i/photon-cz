//! GPU image caching and composite texture updates.

use std::collections::BTreeMap;
use std::sync::Arc;

use iced::widget::image::Handle;
use photon_cz_engine::{
    ChannelMask, CompositeOutput, DIRTY_TILE_SIZE, LayerKind, LayerNode, MipLevel, PainterDocument,
    PainterDocumentSlot, PainterState, PixelRect, SelectionMask, TileRect, alpha_display_signature,
    build_document_composite, compose_channel_display_pixel, update_composite_dirty_tiles,
    update_document_composite_incremental,
};
use photon_cz_ui_iced_kit::{LayerThumbMap, StageAnchorMarker};

use crate::SharedSession;
use crate::components::workspace::TileHandleMap;
use crate::snapshot::PainterSnapshot;

pub(crate) struct CachedGpuDocument {
    pub(crate) doc_id: u64,
    pub(crate) revision: u64,
    pub(crate) doc_width: u32,
    pub(crate) doc_height: u32,
    pub(crate) overview_width: u32,
    pub(crate) overview_height: u32,
    pub(crate) flat_rgba: Vec<u8>,
    pub(crate) checker_rgba: Vec<u8>,
    pub(crate) overview: Handle,
    pub(crate) mirrored_overview: Option<(u64, Handle)>,
    pub(crate) selection_outline: Option<Handle>,
    pub(crate) selection_edges_uv: Vec<([f32; 2], [f32; 2])>,
    pub(crate) quick_mask_active: bool,
    pub(crate) quick_mask_overlay: Option<Handle>,
    pub(crate) channel_mask: ChannelMask,
    pub(crate) alpha_display_sig: u64,
    pub(crate) mip_levels: Option<Arc<Vec<MipLevel>>>,
    pub(crate) tile_handles: TileHandleMap,
    pub(crate) layer_thumbs: LayerThumbMap,
    pub(crate) channel_thumbs: LayerThumbMap,
    thumbs_dirty: bool,
}

pub(crate) fn sync_snapshot_with_cache(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    open_menu_id: Option<String>,
    hovered_submenu_id: Option<String>,
    open_tool_flyout_id: Option<String>,
    status_message: Option<String>,
) -> PainterSnapshot {
    let Ok(guard) = session.lock() else {
        return PainterSnapshot::default();
    };
    let mut snap =
        PainterSnapshot::from_session(&guard, open_menu_id, hovered_submenu_id, open_tool_flyout_id, status_message);
    if snap.splash_open {
        *gpu_cache = None;
        return snap;
    }
    if let Ok(docs) = guard.slot::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc()
    {
        let ws_state = guard.slot::<PainterState>().ok();
        let quick_mask_active = ws_state.is_some_and(|ws| ws.quick_mask);
        let ws_dirty = ws_state
            .filter(|ws| ws.last_dirty_doc_id == doc.id && ws.last_dirty_revision == doc.revision)
            .and_then(|ws| ws.last_dirty_rect);

        let alpha_sig = alpha_display_signature(doc);
        let cache_hit = gpu_cache.as_ref().is_some_and(|c| {
            c.doc_id == doc.id
                && c.revision == doc.revision
                && c.channel_mask == doc.channel_mask
                && c.alpha_display_sig == alpha_sig
        });
        if !cache_hit {
            let expected_len = (doc.size.width as usize).saturating_mul(doc.size.height as usize).saturating_mul(4);
            let can_patch = matches!(
                (gpu_cache.as_ref(), ws_dirty),
                (Some(c), Some(_))
                    if c.doc_id == doc.id
                        && c.doc_width == doc.size.width
                        && c.doc_height == doc.size.height
                        && c.flat_rgba.len() == expected_len
            );
            if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
                patch_cached_gpu_doc(c, doc, rect, quick_mask_active, true);
            } else {
                *gpu_cache = Some(build_cached_gpu_doc(doc, quick_mask_active));
            }
        } else if let Some(c) = gpu_cache.as_mut()
            && c.quick_mask_active != quick_mask_active
        {
            c.quick_mask_active = quick_mask_active;
            c.quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
        }
        if let Some(c) = gpu_cache.as_mut() {
            if c.thumbs_dirty {
                update_thumbs(c, doc);
            }
            let overview_handle = if doc.view_mirror_h {
                if !c.mirrored_overview.as_ref().is_some_and(|(rev, _)| *rev == c.revision) {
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
            snap.quick_mask_overlay = c.quick_mask_overlay.clone();
        }
    } else {
        *gpu_cache = None;
    }
    snap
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

    if let Some(ws) = ws_state
        && let Some(mv) = ws.active_move.as_ref().filter(|mv| mv.doc_id == doc.id)
    {
        if ws.move_show_transform && ws.active_tool == photon_cz_engine::PainterTool::Move {
            snap.move_show_transform_box_uv =
                mv.last_bounds.map(|bounds| photon_cz_engine::painter::move_ops::layer_bounds_uv(doc, bounds));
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

    let expected_len = (doc.size.width as usize).saturating_mul(doc.size.height as usize).saturating_mul(4);
    let can_patch = matches!(
        (gpu_cache.as_ref(), ws_dirty),
        (Some(c), Some(_))
            if c.doc_id == doc.id
                && c.doc_width == doc.size.width
                && c.doc_height == doc.size.height
                && c.flat_rgba.len() == expected_len
    );
    if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
        patch_cached_gpu_doc(c, doc, rect, quick_mask_active, false);
        if quick_mask_active {
            c.quick_mask_overlay = Some(build_quick_mask_handle(doc));
        }
    } else if gpu_cache.as_ref().is_none_or(|c| c.doc_id != doc.id || c.revision != doc.revision) {
        *gpu_cache = Some(build_cached_gpu_doc(doc, quick_mask_active));
    }
    if let Some(c) = gpu_cache.as_mut() {
        let overview_handle = if doc.view_mirror_h {
            if !c.mirrored_overview.as_ref().is_some_and(|(rev, _)| *rev == c.revision) {
                let flipped = flip_rgba_horizontal(c.overview_width, c.overview_height, &c.checker_rgba);
                let handle = make_sync_handle(c.overview_width, c.overview_height, &flipped);
                c.mirrored_overview = Some((c.revision, handle));
            }
            c.mirrored_overview.as_ref().map_or_else(|| c.overview.clone(), |(_, h)| h.clone())
        } else {
            c.overview.clone()
        };
        if ws_state.is_some_and(|ws| ws.active_float.as_ref().is_some_and(|f| f.doc_id == doc.id)) {
            (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
            snap.selection_outline = c.selection_outline.clone();
            snap.selection_edges_uv = c.selection_edges_uv.clone();
        }
        snap.overview_handle = Some(overview_handle);
        snap.quick_mask_overlay = c.quick_mask_overlay.clone();
    }
}

pub(crate) const GPU_TILE_PX: u32 = DIRTY_TILE_SIZE;
pub(crate) const MAX_SYNC_HANDLE_BYTES: usize = 1_500_000;

fn patch_cached_gpu_doc(
    c: &mut CachedGpuDocument,
    doc: &PainterDocument,
    rect: PixelRect,
    quick_mask_active: bool,
    rebuild_thumbs: bool,
) {
    if c.mip_levels.is_none() && c.overview_width == doc.size.width && c.overview_height == doc.size.height {
        let dirty_tiles = update_composite_dirty_tiles(doc, rect, &mut c.flat_rgba);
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
        if c.tile_handles.is_empty() {
            c.overview = make_sync_handle(c.overview_width, c.overview_height, &c.checker_rgba);
        } else {
            update_dirty_gpu_tiles(
                &c.checker_rgba,
                c.overview_width,
                c.overview_height,
                &dirty_tiles,
                &mut c.tile_handles,
            );
        }
    } else {
        let prev = CompositeOutput {
            width: c.doc_width,
            height: c.doc_height,
            rgba8: Arc::new(std::mem::take(&mut c.flat_rgba)),
            overview_width: c.overview_width,
            overview_height: c.overview_height,
            overview_rgba8: Arc::new(Vec::new()),
            pyramid: c.mip_levels.clone(),
        };
        let updated = update_document_composite_incremental(doc, rect, &prev);
        let mut checker = vec![0u8; updated.overview_rgba8.len()];
        let full = PixelRect { x0: 0, y0: 0, x1: updated.overview_width as i32, y1: updated.overview_height as i32 };
        blend_checker_channel_region(
            doc,
            &updated.overview_rgba8,
            updated.overview_width,
            updated.overview_height,
            full,
            &mut checker,
        );
        c.overview_width = updated.overview_width;
        c.overview_height = updated.overview_height;
        c.overview = make_sync_handle(updated.overview_width, updated.overview_height, &checker);
        c.checker_rgba = checker;
        c.flat_rgba = Arc::try_unwrap(updated.rgba8).unwrap_or_else(|a| (*a).clone());
        c.mip_levels = updated.pyramid;
        c.tile_handles.clear();
    }
    c.revision = doc.revision;
    c.channel_mask = doc.channel_mask;
    c.alpha_display_sig = alpha_display_signature(doc);
    c.mirrored_overview = None;
    if rebuild_thumbs {
        update_thumbs(c, doc);
        (c.selection_outline, c.selection_edges_uv) = selection_preview(doc);
    } else {
        c.thumbs_dirty = true;
    }
    if c.quick_mask_active != quick_mask_active {
        c.quick_mask_active = quick_mask_active;
        c.quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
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

pub(crate) fn update_dirty_gpu_tiles(
    checker: &[u8],
    doc_w: u32,
    doc_h: u32,
    dirty_tiles: &[TileRect],
    tile_handles: &mut TileHandleMap,
) {
    for tile in dirty_tiles {
        if let Some(entry) = slice_gpu_tile(checker, doc_w, doc_h, tile.tx, tile.ty) {
            tile_handles.insert((0, tile.tx, tile.ty), entry);
        }
    }
}

fn build_quick_mask_handle(doc: &PainterDocument) -> Handle {
    let rgba = SelectionMask::quick_mask_overlay_rgba8(doc.selection.as_ref(), doc.size);
    make_sync_handle(doc.size.width, doc.size.height, &rgba)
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
    let mut tile_handles = BTreeMap::new();
    if composed.pyramid.is_none() && (composed.overview_width > GPU_TILE_PX || composed.overview_height > GPU_TILE_PX) {
        let nx = composed.overview_width.div_ceil(GPU_TILE_PX);
        let ny = composed.overview_height.div_ceil(GPU_TILE_PX);
        for ty in 0..ny {
            for tx in 0..nx {
                if let Some(entry) = slice_gpu_tile(&checker, composed.overview_width, composed.overview_height, tx, ty)
                {
                    tile_handles.insert((0, tx, ty), entry);
                }
            }
        }
    }
    let (selection_outline, selection_edges_uv) = selection_preview(doc);
    let quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
    let channel_thumbs = build_channel_thumbs(doc, &composed.rgba8);
    CachedGpuDocument {
        doc_id: doc.id,
        revision: doc.revision,
        doc_width: doc.size.width,
        doc_height: doc.size.height,
        overview_width: composed.overview_width,
        overview_height: composed.overview_height,
        flat_rgba: composed.rgba8.as_ref().clone(),
        checker_rgba: checker,
        overview,
        mirrored_overview: None,
        selection_outline,
        selection_edges_uv,
        quick_mask_active,
        quick_mask_overlay,
        channel_mask: doc.channel_mask,
        alpha_display_sig: alpha_display_signature(doc),
        mip_levels: composed.pyramid,
        tile_handles,
        layer_thumbs: build_layer_thumbs(doc),
        channel_thumbs,
        thumbs_dirty: false,
    }
}

/// Renders compact 24×24 thumbnails for Composite, R/G/B, active Layer Mask, Quick Mask, and Alpha channels.
type SelectionEdges = Vec<([f32; 2], [f32; 2])>;

fn selection_preview(doc: &PainterDocument) -> (Option<Handle>, SelectionEdges) {
    let selection_edges_uv: Vec<([f32; 2], [f32; 2])> = doc
        .selection
        .as_ref()
        .and_then(|sel| sel.extract_outline_runs(doc.size))
        .map(|runs| {
            let dw = doc.size.width.max(1) as f32;
            let dh = doc.size.height.max(1) as f32;
            runs.into_iter().map(|([x0, y0], [x1, y1])| ([x0 / dw, y0 / dh], [x1 / dw, y1 / dh])).collect()
        })
        .unwrap_or_default();
    let selection_outline = if selection_edges_uv.is_empty() {
        doc.selection
            .as_ref()
            .and_then(|sel| sel.build_outline_rgba8(doc.size))
            .map(|buf| make_sync_handle(doc.size.width, doc.size.height, &buf))
    } else {
        None
    };
    (selection_outline, selection_edges_uv)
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

fn collect_layer_thumbs(layers: &[LayerNode], doc_w: u32, doc_h: u32, out: &mut LayerThumbMap) {
    const THUMB_SIDE: u32 = 24;
    for layer in layers {
        match &layer.kind {
            LayerKind::Raster(surface) => {
                let mut rgba = vec![0u8; (THUMB_SIDE * THUMB_SIDE * 4) as usize];
                for ty in 0..THUMB_SIDE {
                    let sy = ((u64::from(ty) * u64::from(doc_h)) / u64::from(THUMB_SIDE)) as i32;
                    for tx in 0..THUMB_SIDE {
                        let sx = ((u64::from(tx) * u64::from(doc_w)) / u64::from(THUMB_SIDE)) as i32;
                        let px = surface.read_pixel(sx, sy);
                        let dark = ((tx / 4) + (ty / 4)) % 2 == 0;
                        let bg = if dark { 72u16 } else { 104u16 };
                        let a = u16::from(px[3]);
                        let inv = 255 - a;
                        let idx = ((ty * THUMB_SIDE + tx) * 4) as usize;
                        rgba[idx] = ((u16::from(px[0]) * a + bg * inv) / 255) as u8;
                        rgba[idx + 1] = ((u16::from(px[1]) * a + bg * inv) / 255) as u8;
                        rgba[idx + 2] = ((u16::from(px[2]) * a + bg * inv) / 255) as u8;
                        rgba[idx + 3] = 255;
                    }
                }
                out.insert(layer.id, Handle::from_rgba(THUMB_SIDE, THUMB_SIDE, rgba));
            }
            LayerKind::Group { children, .. } => {
                collect_layer_thumbs(children, doc_w, doc_h, out);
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
) -> (UvSegmentList, Vec<StageAnchorMarker>) {
    let mut lines = Vec::with_capacity(wire_segments.len() + 4);
    let mut markers = Vec::new();
    let to_uv = |p: [f64; 2]| [(p[0] as f32) / doc_w, (p[1] as f32) / doc_h];
    for &(a, b) in wire_segments {
        lines.push((to_uv(a), to_uv(b)));
    }
    for k in knots {
        let a_uv = to_uv(k.anchor);
        markers.push(StageAnchorMarker { pos_uv: a_uv, selected: k.selected, is_handle: false });
        if k.selected {
            let in_dist = (k.in_ctrl[0] - k.anchor[0]).hypot(k.in_ctrl[1] - k.anchor[1]);
            if in_dist > 1.5 {
                let h_uv = to_uv(k.in_ctrl);
                lines.push((a_uv, h_uv));
                markers.push(StageAnchorMarker { pos_uv: h_uv, selected: false, is_handle: true });
            }
            let out_dist = (k.out_ctrl[0] - k.anchor[0]).hypot(k.out_ctrl[1] - k.anchor[1]);
            if out_dist > 1.5 {
                let h_uv = to_uv(k.out_ctrl);
                lines.push((a_uv, h_uv));
                markers.push(StageAnchorMarker { pos_uv: h_uv, selected: false, is_handle: true });
            }
        }
    }
    (lines, markers)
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
    let scale_x = doc.size.width != width || doc.size.height != height;
    let doc_w = doc.size.width.max(1);
    let doc_h = doc.size.height.max(1);
    let ov_w = width.max(1);
    let ov_h = height.max(1);
    for wy in clipped.y0..clipped.y1 {
        let row = (wy as usize) * (width as usize);
        let cy = ((wy as u32) / 12) & 1;
        let dy = if scale_x { ((wy as u64 * u64::from(doc_h)) / u64::from(ov_h)) as i32 } else { wy };
        for wx in clipped.x0..clipped.x1 {
            let i = (row + wx as usize) * 4;
            let dx = if scale_x { ((wx as u64 * u64::from(doc_w)) / u64::from(ov_w)) as i32 } else { wx };
            let disp = compose_channel_display_pixel(doc, dx, dy, [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]);
            let a = disp[3];
            if a == 255 {
                out[i..i + 4].copy_from_slice(&disp);
                continue;
            }
            let bg: u16 = if (((wx as u32) / 12) & 1) == cy { 46 } else { 58 };
            let alpha = u16::from(a);
            let inv = 255 - alpha;
            out[i] = ((u16::from(disp[0]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 1] = ((u16::from(disp[1]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 2] = ((u16::from(disp[2]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 3] = 255;
        }
    }
}
