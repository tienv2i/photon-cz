//! GPU image caching and composite texture updates.

use std::collections::BTreeMap;
use std::sync::Arc;

use iced::widget::image::Handle;
use photon_cz_engine::{
    MipLevel, PainterDocument, PainterDocumentSlot, PainterState, PixelRect, SelectionMask, build_document_composite,
    flatten_document_region,
};
use photon_cz_ui_iced_kit::StageAnchorMarker;

use crate::SharedSession;
use crate::components::workspace::TileHandleMap;
use crate::snapshot::PainterSnapshot;

pub(crate) struct CachedGpuDocument {
    pub(crate) doc_id: u64,
    pub(crate) revision: u64,
    pub(crate) overview_width: u32,
    pub(crate) overview_height: u32,
    pub(crate) flat_rgba: Vec<u8>,
    pub(crate) checker_rgba: Vec<u8>,
    pub(crate) overview: Handle,
    pub(crate) selection_outline: Option<Handle>,
    pub(crate) selection_edges_uv: Vec<([f32; 2], [f32; 2])>,
    pub(crate) quick_mask_active: bool,
    pub(crate) quick_mask_overlay: Option<Handle>,
    pub(crate) mip_levels: Option<Arc<Vec<MipLevel>>>,
    pub(crate) tile_handles: TileHandleMap,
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

        let cache_hit = gpu_cache.as_ref().is_some_and(|c| c.doc_id == doc.id && c.revision == doc.revision);
        if !cache_hit {
            let can_patch = matches!(
                (gpu_cache.as_mut(), ws_dirty),
                (Some(c), Some(_))
                    if c.doc_id == doc.id
                        && c.mip_levels.is_none()
                        && c.overview_width == doc.size.width
                        && c.overview_height == doc.size.height
            );
            if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
                flatten_document_region(doc, rect, &mut c.flat_rgba);
                blend_checker_region(&c.flat_rgba, c.overview_width, c.overview_height, rect, &mut c.checker_rgba);
                if c.tile_handles.is_empty() {
                    c.overview = make_sync_handle(c.overview_width, c.overview_height, &c.checker_rgba);
                } else {
                    update_dirty_gpu_tiles(
                        &c.checker_rgba,
                        c.overview_width,
                        c.overview_height,
                        rect,
                        &mut c.tile_handles,
                    );
                }
                c.revision = doc.revision;
                if c.quick_mask_active != quick_mask_active {
                    c.quick_mask_active = quick_mask_active;
                    c.quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
                }
            } else {
                *gpu_cache = Some(build_cached_gpu_doc(doc, quick_mask_active));
            }
        } else if let Some(c) = gpu_cache.as_mut()
            && c.quick_mask_active != quick_mask_active
        {
            c.quick_mask_active = quick_mask_active;
            c.quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
        }
        if let Some(c) = gpu_cache.as_ref() {
            snap.overview_handle = Some(c.overview.clone());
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

pub(crate) const GPU_TILE_PX: u32 = 256;
pub(crate) const MAX_SYNC_HANDLE_BYTES: usize = 1_500_000;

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
    rect: PixelRect,
    tile_handles: &mut TileHandleMap,
) {
    let clipped = rect.intersect(&PixelRect { x0: 0, y0: 0, x1: doc_w as i32, y1: doc_h as i32 });
    if clipped.is_empty() {
        return;
    }
    let tx0 = (clipped.x0 as u32) / GPU_TILE_PX;
    let ty0 = (clipped.y0 as u32) / GPU_TILE_PX;
    let tx1 = ((clipped.x1 - 1) as u32) / GPU_TILE_PX;
    let ty1 = ((clipped.y1 - 1) as u32) / GPU_TILE_PX;
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            if let Some(entry) = slice_gpu_tile(checker, doc_w, doc_h, tx, ty) {
                tile_handles.insert((0, tx, ty), entry);
            }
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
    blend_checker_region(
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
    let quick_mask_overlay = quick_mask_active.then(|| build_quick_mask_handle(doc));
    CachedGpuDocument {
        doc_id: doc.id,
        revision: doc.revision,
        overview_width: composed.overview_width,
        overview_height: composed.overview_height,
        flat_rgba: composed.rgba8.as_ref().clone(),
        checker_rgba: checker,
        overview,
        selection_outline,
        selection_edges_uv,
        quick_mask_active,
        quick_mask_overlay,
        mip_levels: composed.pyramid,
        tile_handles,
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

/// Blends transparent alpha over a subtle neutral Studio checkerboard ONLY for GPU preview.
pub(crate) fn blend_checker_region(rgba: &[u8], width: u32, height: u32, region: PixelRect, out: &mut [u8]) {
    let clipped = region.intersect(&PixelRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 });
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if clipped.is_empty() || rgba.len() < expected || out.len() < expected {
        return;
    }
    for wy in clipped.y0..clipped.y1 {
        let row = (wy as usize) * (width as usize);
        let cy = ((wy as u32) / 12) & 1;
        for wx in clipped.x0..clipped.x1 {
            let i = (row + wx as usize) * 4;
            let a = rgba[i + 3];
            if a == 255 {
                out[i..i + 4].copy_from_slice(&rgba[i..i + 4]);
                continue;
            }
            let bg: u16 = if (((wx as u32) / 12) & 1) == cy { 46 } else { 58 };
            let alpha = u16::from(a);
            let inv = 255 - alpha;
            out[i] = ((u16::from(rgba[i]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 1] = ((u16::from(rgba[i + 1]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 2] = ((u16::from(rgba[i + 2]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 3] = 255;
        }
    }
}
