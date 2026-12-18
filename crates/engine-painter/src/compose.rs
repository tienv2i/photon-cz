//! Bottom-to-top CPU multi-layer compositor and mip-pyramid generator (`L2`, zero GUI).
//!
//! Supports `LayerMask`, `Clipping Mask` (`clip_to_below`), non-destructive
//! `LayerKind::Adjustment`, and `LayerEffects` (`Drop Shadow`, `Stroke`, `Color Overlay`, `Outer Glow`).

use std::sync::Arc;

use photon_painter_codecs::{DecodeBudget, MipLevel, build_mip_pyramid};
use photon_painter_engine_ui::Rgba8;

use crate::adjustment_layer::AdjustmentData;
use crate::color::{BlendMode, composite_pixel, f32_to_rgba8, rgba8_to_f32};
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::effects::{BlendIfRamp, GradientOverlayEffect, LayerEffects, StrokePosition, blur_alpha_u8, morph_alpha_u8};
use crate::geom::PixelRect;
use crate::mask::LayerMask;
use crate::surface::{TILE_SIZE, TiledSurface};

/// Composited RGBA8 image together with optional LOD pyramid for tiled GPU upload.
#[derive(Clone, Debug)]
pub struct CompositeOutput {
    pub width: u32,
    pub height: u32,
    pub rgba8: Arc<Vec<u8>>,
    pub overview_width: u32,
    pub overview_height: u32,
    pub overview_rgba8: Arc<Vec<u8>>,
    pub pyramid: Option<Arc<Vec<MipLevel>>>,
}

/// Shared canvas/region context passed through compositor helpers (keeps argument counts low).
#[derive(Clone, Copy)]
struct RegionCtx<'a> {
    doc_width: u32,
    doc_height: u32,
    region: PixelRect,
    /// Top-left world coordinate corresponding to pixel `(0, 0)` of `backdrop`.
    dst_x0: i32,
    dst_y0: i32,
    /// Row stride of `backdrop` in pixels.
    dst_stride: usize,
    clip_alpha: Option<&'a [u8]>,
    root_layers: &'a [LayerNode],
    clone_depth: u8,
    in_nd_mask: bool,
}

const MAX_CLONE_DEPTH: u8 = 8;

impl<'a> RegionCtx<'a> {
    #[inline]
    fn full_backdrop(doc_width: u32, doc_height: u32, region: PixelRect, root_layers: &'a [LayerNode]) -> Self {
        Self {
            doc_width,
            doc_height,
            region,
            dst_x0: 0,
            dst_y0: 0,
            dst_stride: doc_width as usize,
            clip_alpha: None,
            root_layers,
            clone_depth: 0,
            in_nd_mask: false,
        }
    }

    #[inline]
    fn isolated_region(
        doc_width: u32,
        doc_height: u32,
        region: PixelRect,
        root_layers: &'a [LayerNode],
        clone_depth: u8,
    ) -> Self {
        Self {
            doc_width,
            doc_height,
            region,
            dst_x0: region.x0,
            dst_y0: region.y0,
            dst_stride: region.width() as usize,
            clip_alpha: None,
            root_layers,
            clone_depth,
            in_nd_mask: false,
        }
    }

    #[inline]
    fn backdrop_row_base(&self, wy: i32) -> usize {
        ((wy - self.dst_y0) as usize) * self.dst_stride
    }

    #[inline]
    fn clip_at(&self, wx: i32, wy: i32) -> u8 {
        let Some(buf) = self.clip_alpha else {
            return 255;
        };
        let rw = self.region.width() as usize;
        let lx = (wx - self.region.x0) as usize;
        let ly = (wy - self.region.y0) as usize;
        buf.get(ly * rw + lx).copied().unwrap_or(0)
    }
}

/// Flattens an arbitrary slice of layers bottom-to-top into straight-alpha `size` RGBA8 bytes.
pub fn flatten_slice(size: crate::geom::PixelSize, layers: &[LayerNode]) -> Vec<u8> {
    let w = size.width;
    let h = size.height;
    let mut canvas = vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)];
    let full = PixelRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
    let ctx = RegionCtx::full_backdrop(w, h, full, layers);
    composite_stack_region(layers, ctx, &mut canvas);
    canvas
}

/// Flattens `layers` over ONLY `region` into a tight `region.width() x region.height()` straight-RGBA8 buffer.
pub fn flatten_slice_region(size: crate::geom::PixelSize, layers: &[LayerNode], region: PixelRect) -> Vec<u8> {
    let w = region.width() as usize;
    let h = region.height() as usize;
    let mut out = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
    if w == 0 || h == 0 {
        return out;
    }
    let ctx = RegionCtx::isolated_region(size.width, size.height, region, layers, 0);
    composite_stack_region(layers, ctx, &mut out);
    out
}

/// Flattens `doc` layers bottom-to-top over `doc.background_rgba` into straight-alpha `width x height` RGBA8 bytes.
pub fn flatten_document(doc: &PainterDocument) -> Vec<u8> {
    let w = doc.size.width;
    let h = doc.size.height;
    let total = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let mut canvas = vec![0u8; total];
    if doc.background_rgba[3] > 0 {
        for px in canvas.as_chunks_mut::<4>().0 {
            *px = doc.background_rgba;
        }
    }
    let full = PixelRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
    let ctx = RegionCtx::full_backdrop(w, h, full, &doc.layers);
    composite_stack_region(&doc.layers, ctx, &mut canvas);
    canvas
}

/// Re-composites ONLY `region` into an existing full-canvas `backdrop` (`width x height` RGBA8).
pub fn flatten_document_region(doc: &PainterDocument, region: PixelRect, backdrop: &mut [u8]) {
    let w = doc.size.width;
    let h = doc.size.height;
    let clipped = region.intersect(&PixelRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
    if clipped.is_empty() || backdrop.len() < (w as usize).saturating_mul(h as usize).saturating_mul(4) {
        return;
    }
    let bg = doc.background_rgba;
    for wy in clipped.y0..clipped.y1 {
        let row_start = (wy as usize * w as usize + clipped.x0 as usize) * 4;
        let row_end = (wy as usize * w as usize + clipped.x1 as usize) * 4;
        if bg[3] == 0 {
            backdrop[row_start..row_end].fill(0);
        } else {
            for px in backdrop[row_start..row_end].as_chunks_mut::<4>().0 {
                *px = bg;
            }
        }
    }
    let ctx = RegionCtx::full_backdrop(w, h, clipped, &doc.layers);
    composite_stack_region(&doc.layers, ctx, backdrop);
}

/// Evaluates a single composited pixel `(x, y)` bottom-to-top without allocating a full buffer.
pub fn sample_document_pixel(doc: &PainterDocument, x: i32, y: i32) -> [u8; 4] {
    if x < 0 || y < 0 || x >= doc.size.width as i32 || y >= doc.size.height as i32 {
        return [0, 0, 0, 0];
    }
    let mut dst = if doc.background_rgba[3] > 0 { doc.background_rgba } else { [0, 0, 0, 0] };
    sample_stack_pixel(&doc.layers, &doc.layers, 0, x, y, &mut dst);
    dst
}

fn has_inherit_alpha_child(children: &[LayerNode]) -> bool {
    children.iter().any(|c| c.visible && c.inherit_alpha)
}

fn extract_backdrop_alpha(ctx: RegionCtx<'_>, backdrop: &[u8]) -> Vec<u8> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    let mut out = vec![0u8; rw * rh];
    for wy in ctx.region.y0..ctx.region.y1 {
        let ly = (wy - ctx.region.y0) as usize;
        let row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let lx = (wx - ctx.region.x0) as usize;
            let di = (row + (wx - ctx.dst_x0) as usize) * 4;
            let a = backdrop[di + 3];
            let ca = ctx.clip_at(wx, wy);
            out[ly * rw + lx] = scale_u8_u8(a, ca);
        }
    }
    out
}

fn sample_stack_pixel(layers: &[LayerNode], root: &[LayerNode], depth: u8, x: i32, y: i32, dst: &mut [u8; 4]) {
    let mut i = 0;
    while i < layers.len() {
        let layer = &layers[i];
        let mut end = i + 1;
        while end < layers.len() && layers[end].clip_to_below {
            end += 1;
        }
        if !layer.visible || layer.opacity <= 0.0 {
            i = end;
            continue;
        }
        let base_clip = if layer.inherit_alpha { dst[3] } else { 255 };
        let base_alpha = sample_layer_pixel(layer, root, depth, x, y, base_clip, dst);
        for clipped in &layers[i + 1..end] {
            if !clipped.visible || clipped.opacity <= 0.0 || base_alpha == 0 {
                continue;
            }
            let clip_a = if clipped.inherit_alpha { scale_u8_u8(base_alpha, dst[3]) } else { base_alpha };
            let _ = sample_layer_pixel(clipped, root, depth, x, y, clip_a, dst);
        }
        i = end;
    }
}

fn sample_layer_pixel(
    layer: &LayerNode,
    root: &[LayerNode],
    depth: u8,
    x: i32,
    y: i32,
    clip_a: u8,
    dst: &mut [u8; 4],
) -> u8 {
    let opacity = layer.opacity.clamp(0.0, 1.0);
    let mask_a = layer.mask.as_ref().map_or(255u8, |m| m.effective_alpha(x, y));
    if mask_a == 0 || clip_a == 0 {
        return 0;
    }
    match &layer.kind {
        LayerKind::Adjustment(adj) => {
            if dst[3] == 0 {
                return 0;
            }
            let eff_op = opacity * (f32::from(mask_a) / 255.0) * (f32::from(clip_a) / 255.0);
            let adjusted = adj.compile().eval_pixel(*dst);
            let mut blended = composite_u8(layer.blend, *dst, adjusted, eff_op, x as u32, y as u32);
            blended[3] = dst[3];
            *dst = blended;
            ((f32::from(dst[3]) * eff_op).round().clamp(0.0, 255.0)) as u8
        }
        LayerKind::Group { children, pass_through, .. } => {
            if (*pass_through || layer.blend == BlendMode::PassThrough)
                && !has_inherit_alpha_child(children)
                && (opacity - 1.0).abs() < 1e-4
                && layer.mask.is_none()
                && clip_a == 255
            {
                sample_stack_pixel(children, root, depth, x, y, dst);
                255
            } else {
                let mut isolated = [0u8; 4];
                sample_stack_pixel(children, root, depth, x, y, &mut isolated);
                let src = apply_alpha_scales(isolated, mask_a, clip_a);
                if src[3] > 0 {
                    *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
                }
                ((f32::from(src[3]) * opacity).round().clamp(0.0, 255.0)) as u8
            }
        }
        LayerKind::Clone { source_id } => {
            if depth >= MAX_CLONE_DEPTH {
                return 0;
            }
            let Some(src_node) = crate::doc::find_layer_in_slice(root, *source_id) else { return 0 };
            let mut isolated = [0u8; 4];
            let _ = sample_layer_pixel(src_node, root, depth + 1, x, y, 255, &mut isolated);
            let src = apply_alpha_scales(isolated, mask_a, clip_a);
            if src[3] > 0 {
                *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
            }
            ((f32::from(src[3]) * opacity).round().clamp(0.0, 255.0)) as u8
        }
        _ => {
            let raw = match &layer.kind {
                LayerKind::Raster(s) => s.read_pixel(x, y),
                LayerKind::File(f) => f.surface.read_pixel(x, y),
                LayerKind::Vector(v) => v.cache.read_pixel(x, y),
                LayerKind::Blend(b) => b.cache.read_pixel(x, y),
                LayerKind::Text(t) => t.cache.read_pixel(x, y),
                LayerKind::GradientFill(g) => g.cache.read_pixel(x, y),
                LayerKind::SolidFill { color } => [color.r, color.g, color.b, color.a],
                LayerKind::Group { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => [0, 0, 0, 0],
            };
            let src = apply_alpha_scales(raw, mask_a, clip_a);
            if src[3] > 0 {
                *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
            }
            ((f32::from(src[3]) * opacity).round().clamp(0.0, 255.0)) as u8
        }
    }
}

/// Flattens `doc` and constructs overview/LOD pyramid matching `DecodeBudget`.
pub fn build_document_composite(doc: &PainterDocument) -> CompositeOutput {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let flat = Arc::new(flatten_document(doc));
    let budget = DecodeBudget::default();
    let total_bytes = (w as u64).saturating_mul(h as u64).saturating_mul(4);

    if w > budget.single_tex_max_edge || h > budget.single_tex_max_edge || total_bytes > budget.single_tex_max_bytes {
        let levels = build_mip_pyramid(w, h, Arc::clone(&flat), budget.overview_max_edge);
        let ov = levels.last().map_or_else(|| (w, h, Arc::clone(&flat)), |m| (m.width, m.height, Arc::clone(&m.rgba8)));
        CompositeOutput {
            width: w,
            height: h,
            rgba8: flat,
            overview_width: ov.0,
            overview_height: ov.1,
            overview_rgba8: ov.2,
            pyramid: Some(Arc::new(levels)),
        }
    } else {
        CompositeOutput {
            width: w,
            height: h,
            rgba8: Arc::clone(&flat),
            overview_width: w,
            overview_height: h,
            overview_rgba8: flat,
            pyramid: None,
        }
    }
}

fn composite_stack_region(layers: &[LayerNode], ctx: RegionCtx<'_>, backdrop: &mut [u8]) {
    let mut i = 0;
    while i < layers.len() {
        let base = &layers[i];
        let mut end = i + 1;
        while end < layers.len() && layers[end].clip_to_below {
            end += 1;
        }
        if !base.visible || base.opacity <= 0.0 {
            i = end;
            continue;
        }
        let inherited = if base.inherit_alpha { Some(extract_backdrop_alpha(ctx, backdrop)) } else { None };
        let base_ctx = match inherited.as_deref() {
            Some(buf) => RegionCtx { clip_alpha: Some(buf), ..ctx },
            None => ctx,
        };
        if end == i + 1 {
            composite_single_layer(base, base_ctx, backdrop);
        } else {
            let base_alpha = compute_layer_region_alpha(base, base_ctx);
            composite_single_layer(base, base_ctx, backdrop);
            let clipped_ctx = RegionCtx { clip_alpha: Some(&base_alpha), ..ctx };
            for child in &layers[i + 1..end] {
                if !child.visible || child.opacity <= 0.0 {
                    continue;
                }
                if child.inherit_alpha {
                    let child_inherited = extract_backdrop_alpha(clipped_ctx, backdrop);
                    let child_ctx = RegionCtx { clip_alpha: Some(&child_inherited), ..ctx };
                    composite_single_layer(child, child_ctx, backdrop);
                } else {
                    composite_single_layer(child, clipped_ctx, backdrop);
                }
            }
        }
        i = end;
    }
}

fn compute_layer_region_alpha(layer: &LayerNode, ctx: RegionCtx<'_>) -> Vec<u8> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    let mut out = vec![0u8; rw * rh];
    let opacity = layer.opacity.clamp(0.0, 1.0);
    let mask = layer.mask.as_ref();

    if let LayerKind::Group { children, .. } = &layer.kind {
        let mut isolated = vec![0u8; rw * rh * 4];
        let iso_ctx =
            RegionCtx::isolated_region(ctx.doc_width, ctx.doc_height, ctx.region, ctx.root_layers, ctx.clone_depth);
        composite_stack_region(children, iso_ctx, &mut isolated);
        for wy in ctx.region.y0..ctx.region.y1 {
            let ly = (wy - ctx.region.y0) as usize;
            let iso_row = ly * rw;
            for wx in ctx.region.x0..ctx.region.x1 {
                let lx = (wx - ctx.region.x0) as usize;
                let a = isolated[(iso_row + lx) * 4 + 3];
                let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
                let ca = ctx.clip_at(wx, wy);
                let combined = scale_u8_u8(scale_u8_u8(a, ma), ca);
                out[ly * rw + lx] = (f32::from(combined) * opacity).round().clamp(0.0, 255.0) as u8;
            }
        }
        return out;
    }

    for wy in ctx.region.y0..ctx.region.y1 {
        let ly = (wy - ctx.region.y0) as usize;
        for wx in ctx.region.x0..ctx.region.x1 {
            let lx = (wx - ctx.region.x0) as usize;
            let raw_a = match &layer.kind {
                LayerKind::Raster(s) => s.read_pixel(wx, wy)[3],
                LayerKind::File(f) => f.surface.read_pixel(wx, wy)[3],
                LayerKind::Vector(v) => v.cache.read_pixel(wx, wy)[3],
                LayerKind::Blend(b) => b.cache.read_pixel(wx, wy)[3],
                LayerKind::Text(t) => t.cache.read_pixel(wx, wy)[3],
                LayerKind::GradientFill(g) => g.cache.read_pixel(wx, wy)[3],
                LayerKind::SolidFill { color } => color.a,
                LayerKind::Adjustment(_) => 255,
                LayerKind::Group { .. } => 0,
                LayerKind::Clone { source_id } => {
                    if ctx.clone_depth >= MAX_CLONE_DEPTH {
                        0
                    } else if let Some(src_node) = crate::doc::find_layer_in_slice(ctx.root_layers, *source_id) {
                        let mut px = [0u8; 4];
                        let _ =
                            sample_layer_pixel(src_node, ctx.root_layers, ctx.clone_depth + 1, wx, wy, 255, &mut px);
                        px[3]
                    } else {
                        0
                    }
                }
            };
            if raw_a == 0 {
                continue;
            }
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let ca = ctx.clip_at(wx, wy);
            let combined = scale_u8_u8(scale_u8_u8(raw_a, ma), ca);
            out[ly * rw + lx] = (f32::from(combined) * opacity).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn composite_single_layer(layer: &LayerNode, ctx: RegionCtx<'_>, backdrop: &mut [u8]) {
    let opacity = layer.opacity.clamp(0.0, 1.0);
    let has_nd_filter = layer.filter_mask.as_ref().is_some_and(|fm| fm.enabled && fm.opacity > 0.0);
    let has_nd_transform = layer.transform_mask.as_ref().is_some_and(|tm| tm.enabled && !tm.is_identity());
    if !ctx.in_nd_mask && (has_nd_filter || has_nd_transform) && !matches!(layer.kind, LayerKind::Adjustment(_)) {
        composite_layer_with_nd_masks(layer, opacity, ctx, backdrop);
        return;
    }
    composite_layer_core(layer, layer.blend, opacity, layer.mask.as_ref(), ctx, backdrop);
}

fn sample_buf_bilinear(buf: &[u8], w: usize, h: usize, fx: f32, fy: f32) -> [u8; 4] {
    if w == 0 || h == 0 || fx < -0.5 || fy < -0.5 || fx > w as f32 - 0.5 || fy > h as f32 - 0.5 {
        return [0, 0, 0, 0];
    }
    let x0 = (fx.floor() as isize).clamp(0, w as isize - 1) as usize;
    let y0 = (fy.floor() as isize).clamp(0, h as isize - 1) as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = (fx - fx.floor()).clamp(0.0, 1.0);
    let ty = (fy - fy.floor()).clamp(0.0, 1.0);
    let at = |x, y| {
        let i = (y * w + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    let (c00, c10, c01, c11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    let mut out = [0u8; 4];
    for ch in 0..4 {
        let top = f32::from(c00[ch]) * (1.0 - tx) + f32::from(c10[ch]) * tx;
        let bot = f32::from(c01[ch]) * (1.0 - tx) + f32::from(c11[ch]) * tx;
        out[ch] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn composite_layer_with_nd_masks(layer: &LayerNode, opacity: f32, ctx: RegionCtx<'_>, backdrop: &mut [u8]) {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    if rw == 0 || rh == 0 {
        return;
    }
    let mut iso_ctx =
        RegionCtx::isolated_region(ctx.doc_width, ctx.doc_height, ctx.region, ctx.root_layers, ctx.clone_depth);
    iso_ctx.in_nd_mask = true;
    let mut iso_buf = vec![0u8; rw * rh * 4];

    if let Some(tm) = layer.transform_mask.filter(|t| t.enabled && !t.is_identity()) {
        let cx = ctx.doc_width as f32 * 0.5;
        let cy = ctx.doc_height as f32 * 0.5;
        let corners = [
            (ctx.region.x0 as f32, ctx.region.y0 as f32),
            (ctx.region.x1 as f32, ctx.region.y0 as f32),
            (ctx.region.x0 as f32, ctx.region.y1 as f32),
            (ctx.region.x1 as f32, ctx.region.y1 as f32),
        ];
        let (mut min_x, mut min_y, mut max_x, mut max_y) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for (px, py) in corners {
            let (sx, sy) = tm.inverse_map(px, py, cx, cy);
            min_x = min_x.min(sx);
            min_y = min_y.min(sy);
            max_x = max_x.max(sx);
            max_y = max_y.max(sy);
        }
        let src_region = PixelRect {
            x0: (min_x.floor() as i32 - 1).max(0),
            y0: (min_y.floor() as i32 - 1).max(0),
            x1: (max_x.ceil() as i32 + 2).min(ctx.doc_width as i32),
            y1: (max_y.ceil() as i32 + 2).min(ctx.doc_height as i32),
        };
        if !src_region.is_empty() {
            let sw = src_region.width() as usize;
            let sh = src_region.height() as usize;
            let mut src_ctx =
                RegionCtx::isolated_region(ctx.doc_width, ctx.doc_height, src_region, ctx.root_layers, ctx.clone_depth);
            src_ctx.in_nd_mask = true;
            let mut src_buf = vec![0u8; sw * sh * 4];
            composite_layer_core(layer, BlendMode::Normal, 1.0, None, src_ctx, &mut src_buf);
            for wy in ctx.region.y0..ctx.region.y1 {
                let ly = (wy - ctx.region.y0) as usize;
                for wx in ctx.region.x0..ctx.region.x1 {
                    let lx = (wx - ctx.region.x0) as usize;
                    let (sx, sy) = tm.inverse_map(wx as f32 + 0.5, wy as f32 + 0.5, cx, cy);
                    let px = sample_buf_bilinear(
                        &src_buf,
                        sw,
                        sh,
                        sx - src_region.x0 as f32 - 0.5,
                        sy - src_region.y0 as f32 - 0.5,
                    );
                    let di = (ly * rw + lx) * 4;
                    iso_buf[di..di + 4].copy_from_slice(&px);
                }
            }
        }
    } else {
        composite_layer_core(layer, BlendMode::Normal, 1.0, None, iso_ctx, &mut iso_buf);
    }

    if let Some(fm) = layer.filter_mask.as_ref().filter(|f| f.enabled && f.opacity > 0.0) {
        composite_adjustment_region(
            &fm.filter,
            BlendMode::Normal,
            fm.opacity.clamp(0.0, 1.0),
            fm.mask.as_ref(),
            iso_ctx,
            &mut iso_buf,
        );
    }
    composite_buffer_region(&iso_buf, layer.blend, opacity, layer.mask.as_ref(), ctx, backdrop);
}

fn composite_layer_core(
    layer: &LayerNode,
    blend: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let has_fx_or_blending = layer.effects.has_any_enabled()
        || layer.effects.blend_if.is_active()
        || (layer.fill_opacity - 1.0).abs() > 1e-4;
    if has_fx_or_blending && !matches!(layer.kind, LayerKind::Adjustment(_)) {
        composite_layer_with_effects(layer, ctx, backdrop);
        return;
    }
    match &layer.kind {
        LayerKind::Raster(surface) => {
            composite_surface_region(surface, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::File(file_data) => {
            composite_surface_region(&file_data.surface, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Clone { source_id } => {
            if ctx.clone_depth >= MAX_CLONE_DEPTH {
                return;
            }
            let Some(src_node) = crate::doc::find_layer_in_slice(ctx.root_layers, *source_id) else { return };
            let rw = ctx.region.width() as usize;
            let rh = ctx.region.height() as usize;
            let mut isolated = vec![0u8; rw * rh * 4];
            let iso_ctx = RegionCtx::isolated_region(
                ctx.doc_width,
                ctx.doc_height,
                ctx.region,
                ctx.root_layers,
                ctx.clone_depth + 1,
            );
            composite_single_layer(src_node, iso_ctx, &mut isolated);
            composite_buffer_region(&isolated, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Vector(vec_data) => {
            composite_surface_region(&vec_data.cache, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Blend(blend_data) => {
            composite_surface_region(&blend_data.cache, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Text(text_data) => {
            composite_surface_region(&text_data.cache, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::GradientFill(grad_data) => {
            composite_surface_region(&grad_data.cache, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::SolidFill { color } => {
            composite_solid_region(*color, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Adjustment(adj) => {
            composite_adjustment_region(adj, blend, opacity, mask, ctx, backdrop);
        }
        LayerKind::Group { children, pass_through, .. } => {
            if (*pass_through || blend == BlendMode::PassThrough)
                && !has_inherit_alpha_child(children)
                && (opacity - 1.0).abs() < 1e-4
                && mask.is_none()
                && ctx.clip_alpha.is_none()
            {
                composite_stack_region(children, ctx, backdrop);
            } else {
                let rw = ctx.region.width() as usize;
                let rh = ctx.region.height() as usize;
                let mut isolated = vec![0u8; rw * rh * 4];
                let iso_ctx = RegionCtx::isolated_region(
                    ctx.doc_width,
                    ctx.doc_height,
                    ctx.region,
                    ctx.root_layers,
                    ctx.clone_depth,
                );
                composite_stack_region(children, iso_ctx, &mut isolated);
                composite_buffer_region(&isolated, blend, opacity, mask, ctx, backdrop);
            }
        }
    }
}

fn composite_adjustment_region(
    adj: &AdjustmentData,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    if matches!(
        adj,
        AdjustmentData::GaussianBlur { .. } | AdjustmentData::Sharpen { .. } | AdjustmentData::Pixelate { .. }
    ) {
        composite_spatial_filter_region(adj, mode, opacity, mask, ctx, backdrop);
        return;
    }
    let compiled = adj.compile();
    for wy in ctx.region.y0..ctx.region.y1 {
        let row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let di = (row + (wx - ctx.dst_x0) as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            if dst[3] == 0 {
                continue;
            }
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let ca = ctx.clip_at(wx, wy);
            if ma == 0 || ca == 0 {
                continue;
            }
            let eff_op = opacity * (f32::from(ma) / 255.0) * (f32::from(ca) / 255.0);
            let adjusted = compiled.eval_pixel(dst);
            let mut blended = composite_u8(mode, dst, adjusted, eff_op, wx as u32, wy as u32);
            blended[3] = dst[3];
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

fn eval_spatial_filter_region(adj: &AdjustmentData, ctx: RegionCtx<'_>, backdrop: &[u8]) -> Option<Vec<u8>> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    if rw == 0 || rh == 0 {
        return None;
    }
    match *adj {
        AdjustmentData::GaussianBlur { radius } if radius > 0.05 => {
            Some(blur_backdrop_region(ctx, backdrop, radius.clamp(0.1, 64.0)))
        }
        AdjustmentData::Sharpen { amount, radius } if amount > 0.05 => {
            Some(sharpen_backdrop_region(ctx, backdrop, amount.clamp(0.0, 300.0) / 100.0, radius.clamp(0.2, 16.0)))
        }
        AdjustmentData::Pixelate { cell_size } => {
            Some(pixelate_backdrop_region(ctx, backdrop, cell_size.clamp(2, 128)))
        }
        _ => None,
    }
}

fn composite_spatial_filter_region(
    adj: &AdjustmentData,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let Some(filtered) = eval_spatial_filter_region(adj, ctx, backdrop) else {
        return;
    };
    let rw = ctx.region.width() as usize;
    let keep_dst_alpha = matches!(adj, AdjustmentData::Sharpen { .. });
    for wy in ctx.region.y0..ctx.region.y1 {
        let ly = (wy - ctx.region.y0) as usize;
        let row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let lx = (wx - ctx.region.x0) as usize;
            let di = (row + (wx - ctx.dst_x0) as usize) * 4;
            let oi = (ly * rw + lx) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let src = [filtered[oi], filtered[oi + 1], filtered[oi + 2], filtered[oi + 3]];
            if dst[3] == 0 && src[3] == 0 {
                continue;
            }
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let ca = ctx.clip_at(wx, wy);
            if ma == 0 || ca == 0 {
                continue;
            }
            let eff_op = opacity * (f32::from(ma) / 255.0) * (f32::from(ca) / 255.0);
            let mut blended = composite_u8(mode, dst, src, eff_op, wx as u32, wy as u32);
            if keep_dst_alpha {
                blended[3] = dst[3];
            }
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

fn sharpen_backdrop_region(ctx: RegionCtx<'_>, backdrop: &[u8], amount: f32, radius: f32) -> Vec<u8> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    let blurred = blur_backdrop_region(ctx, backdrop, radius);
    let mut out = vec![0u8; rw * rh * 4];
    for ly in 0..rh {
        let wy = ctx.region.y0 + ly as i32;
        let row = ctx.backdrop_row_base(wy);
        for lx in 0..rw {
            let wx = ctx.region.x0 + lx as i32;
            let di = (row + (wx - ctx.dst_x0) as usize) * 4;
            let oi = (ly * rw + lx) * 4;
            for c in 0..3 {
                let s = f32::from(backdrop[di + c]);
                let b = f32::from(blurred[oi + c]);
                out[oi + c] = (s + (s - b) * amount).round().clamp(0.0, 255.0) as u8;
            }
            out[oi + 3] = backdrop[di + 3];
        }
    }
    out
}

fn pixelate_backdrop_region(ctx: RegionCtx<'_>, backdrop: &[u8], cell_size: u32) -> Vec<u8> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    let cell = cell_size as i32;
    let bd_w = ctx.dst_stride as i32;
    let bd_h = (backdrop.len() / 4).checked_div(ctx.dst_stride).unwrap_or(0) as i32;
    let mut out = vec![0u8; rw * rh * 4];
    for ly in 0..rh {
        let wy = ctx.region.y0 + ly as i32;
        let sy = ((wy.div_euclid(cell) * cell + cell / 2) - ctx.dst_y0).clamp(0, (bd_h - 1).max(0)) as usize;
        for lx in 0..rw {
            let wx = ctx.region.x0 + lx as i32;
            let sx = ((wx.div_euclid(cell) * cell + cell / 2) - ctx.dst_x0).clamp(0, (bd_w - 1).max(0)) as usize;
            let si = (sy * ctx.dst_stride + sx) * 4;
            let oi = (ly * rw + lx) * 4;
            if si + 4 <= backdrop.len() {
                out[oi..oi + 4].copy_from_slice(&backdrop[si..si + 4]);
            }
        }
    }
    out
}

fn build_gaussian_kernel_1d(radius: f32) -> (Vec<f32>, usize) {
    let sigma = (radius * 0.5).max(0.35);
    let k_half = (sigma * 2.5).ceil().clamp(1.0, 48.0) as usize;
    let mut kernel = Vec::with_capacity(k_half * 2 + 1);
    let mut k_sum = 0.0f32;
    for i in -(k_half as i32)..=(k_half as i32) {
        let w = (-(i as f32 * i as f32) / (2.0 * sigma * sigma)).exp();
        kernel.push(w);
        k_sum += w;
    }
    for w in &mut kernel {
        *w /= k_sum;
    }
    (kernel, k_half)
}

fn blur_backdrop_region(ctx: RegionCtx<'_>, backdrop: &[u8], radius: f32) -> Vec<u8> {
    let rw = ctx.region.width() as usize;
    let rh = ctx.region.height() as usize;
    let pad = (radius * 2.5).ceil().clamp(1.0, 64.0) as i32;
    let bd_w = ctx.dst_stride as i32;
    let bd_h = (backdrop.len() / 4).checked_div(ctx.dst_stride).unwrap_or(0) as i32;
    let x0 = (ctx.region.x0 - pad).max(ctx.dst_x0);
    let y0 = (ctx.region.y0 - pad).max(ctx.dst_y0);
    let x1 = (ctx.region.x1 + pad).min(ctx.dst_x0 + bd_w);
    let y1 = (ctx.region.y1 + pad).min(ctx.dst_y0 + bd_h);
    let pw = (x1 - x0).max(0) as usize;
    let ph = (y1 - y0).max(0) as usize;
    if pw == 0 || ph == 0 {
        return vec![0u8; rw * rh * 4];
    }

    let mut src = vec![0.0f32; pw * ph * 4];
    for py in 0..ph {
        let row = ctx.backdrop_row_base(y0 + py as i32);
        for px in 0..pw {
            let di = (row + (x0 + px as i32 - ctx.dst_x0) as usize) * 4;
            let si = (py * pw + px) * 4;
            let a = f32::from(backdrop[di + 3]) / 255.0;
            src[si] = f32::from(backdrop[di]) * a;
            src[si + 1] = f32::from(backdrop[di + 1]) * a;
            src[si + 2] = f32::from(backdrop[di + 2]) * a;
            src[si + 3] = a * 255.0;
        }
    }

    let (kernel, k_half) = build_gaussian_kernel_1d(radius);
    let mut tmp = vec![0.0f32; pw * ph * 4];
    for py in 0..ph {
        for px in 0..pw {
            let mut acc = [0.0f32; 4];
            for (ki, &kw) in kernel.iter().enumerate() {
                let sx = (px as i32 + ki as i32 - k_half as i32).clamp(0, (pw - 1) as i32) as usize;
                let si = (py * pw + sx) * 4;
                for c in 0..4 {
                    acc[c] += src[si + c] * kw;
                }
            }
            let ti = (py * pw + px) * 4;
            tmp[ti..ti + 4].copy_from_slice(&acc);
        }
    }

    let off_x = (ctx.region.x0 - x0) as usize;
    let off_y = (ctx.region.y0 - y0) as usize;
    let mut out = vec![0u8; rw * rh * 4];
    for ly in 0..rh {
        let py = off_y + ly;
        for lx in 0..rw {
            let px = off_x + lx;
            let mut acc = [0.0f32; 4];
            for (ki, &kw) in kernel.iter().enumerate() {
                let sy = (py as i32 + ki as i32 - k_half as i32).clamp(0, (ph - 1) as i32) as usize;
                let ti = (sy * pw + px) * 4;
                for c in 0..4 {
                    acc[c] += tmp[ti + c] * kw;
                }
            }
            let oi = (ly * rw + lx) * 4;
            let a = (acc[3] / 255.0).clamp(0.0, 1.0);
            if a > 1e-4 {
                out[oi] = (acc[0] / a).round().clamp(0.0, 255.0) as u8;
                out[oi + 1] = (acc[1] / a).round().clamp(0.0, 255.0) as u8;
                out[oi + 2] = (acc[2] / a).round().clamp(0.0, 255.0) as u8;
                out[oi + 3] = acc[3].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn composite_layer_with_effects(layer: &LayerNode, ctx: RegionCtx<'_>, backdrop: &mut [u8]) {
    let fx = &layer.effects;
    let pad = fx.max_pad();
    let padded = PixelRect {
        x0: (ctx.region.x0 - pad).max(0),
        y0: (ctx.region.y0 - pad).max(0),
        x1: (ctx.region.x1 + pad).min(ctx.doc_width as i32),
        y1: (ctx.region.y1 + pad).min(ctx.doc_height as i32),
    };
    let pw = padded.width() as usize;
    let ph = padded.height() as usize;
    if pw == 0 || ph == 0 {
        return;
    }

    let mut layer_rgba = vec![0u8; pw * ph * 4];
    let mut src_alpha = vec![0u8; pw * ph];
    rasterize_layer_to_local(layer, padded, ctx, &mut layer_rgba, &mut src_alpha);

    let layer_op = layer.opacity.clamp(0.0, 1.0);

    // 1. Drop Shadow (behind layer)
    if fx.enabled && fx.drop_shadow.enabled && fx.drop_shadow.opacity > 0.0 {
        let ds = fx.drop_shadow;
        let rad = ds.angle_deg.to_radians();
        let ox = (-rad.cos() * ds.distance).round() as isize;
        let oy = (rad.sin() * ds.distance).round() as isize;
        let mut shifted = vec![0u8; pw * ph];
        for y in 0..ph {
            let sy = y as isize - oy;
            if sy < 0 || sy >= ph as isize {
                continue;
            }
            for x in 0..pw {
                let sx = x as isize - ox;
                if sx >= 0 && sx < pw as isize {
                    shifted[y * pw + x] = src_alpha[sy as usize * pw + sx as usize];
                }
            }
        }
        let blurred = blur_alpha_u8(&shifted, pw, ph, ds.blur_radius);
        composite_effect_alpha(&blurred, padded, ds.color, ds.blend, ds.opacity * layer_op, ctx, backdrop);
    }

    // 2. Outer Glow (behind layer)
    if fx.enabled && fx.outer_glow.enabled && fx.outer_glow.opacity > 0.0 {
        let og = fx.outer_glow;
        let spread =
            if og.spread > 0.5 { morph_alpha_u8(&src_alpha, pw, ph, og.spread, true) } else { src_alpha.clone() };
        let mut glow = blur_alpha_u8(&spread, pw, ph, og.blur_radius);
        for (g, &sa) in glow.iter_mut().zip(src_alpha.iter()) {
            *g = ((u16::from(*g) * u16::from(255 - sa) + 127) / 255) as u8;
        }
        composite_effect_alpha(&glow, padded, og.color, og.blend, og.opacity * layer_op, ctx, backdrop);
    }

    // 3. Layer Content (+ Color Overlay + Gradient Overlay) with Fill Opacity & Blend If.
    let fill_op = layer.fill_opacity.clamp(0.0, 1.0);
    if fill_op > 0.0 {
        if fx.enabled && fx.color_overlay.enabled && fx.color_overlay.opacity > 0.0 {
            let co = fx.color_overlay;
            let co_px = [co.color.r, co.color.g, co.color.b, 255];
            for py in 0..ph {
                let wy = (padded.y0 + py as i32) as u32;
                for px in 0..pw {
                    let idx = (py * pw + px) * 4;
                    if layer_rgba[idx + 3] == 0 {
                        continue;
                    }
                    let wx = (padded.x0 + px as i32) as u32;
                    let base_px = [layer_rgba[idx], layer_rgba[idx + 1], layer_rgba[idx + 2], 255];
                    let over = composite_u8(co.blend, base_px, co_px, co.opacity, wx, wy);
                    layer_rgba[idx] = over[0];
                    layer_rgba[idx + 1] = over[1];
                    layer_rgba[idx + 2] = over[2];
                }
            }
        }
        if fx.enabled && fx.gradient_overlay.enabled && fx.gradient_overlay.opacity > 0.0 {
            apply_gradient_overlay_in_place(&mut layer_rgba, padded, pw, ph, fx.gradient_overlay);
        }
        composite_local_rgba_blend_if(
            &layer_rgba,
            padded,
            (layer.blend, layer_op * fill_op),
            &fx.blend_if,
            ctx,
            backdrop,
        );
    }

    // 3b. Interior effects (Inner Shadow, Inner Glow, Bevel & Emboss) — unaffected by Fill Opacity.
    if fx.enabled {
        composite_inner_effects(&src_alpha, padded, fx, layer_op, ctx, backdrop);
    }

    // 4. Stroke (on top)
    if fx.enabled && fx.stroke.enabled && fx.stroke.opacity > 0.0 && fx.stroke.size >= 0.5 {
        let st = fx.stroke;
        let stroke_a = match st.position {
            StrokePosition::Outside => {
                let dil = morph_alpha_u8(&src_alpha, pw, ph, st.size, true);
                dil.iter().zip(src_alpha.iter()).map(|(&d, &s)| d.saturating_sub(s)).collect::<Vec<u8>>()
            }
            StrokePosition::Inside => {
                let ero = morph_alpha_u8(&src_alpha, pw, ph, st.size, false);
                src_alpha.iter().zip(ero.iter()).map(|(&s, &e)| s.saturating_sub(e)).collect::<Vec<u8>>()
            }
            StrokePosition::Center => {
                let half = (st.size * 0.5).max(0.5);
                let dil = morph_alpha_u8(&src_alpha, pw, ph, half, true);
                let ero = morph_alpha_u8(&src_alpha, pw, ph, half, false);
                dil.iter().zip(ero.iter()).map(|(&d, &e)| d.saturating_sub(e)).collect::<Vec<u8>>()
            }
        };
        composite_effect_alpha(&stroke_a, padded, st.color, st.blend, st.opacity * layer_op, ctx, backdrop);
    }
}

fn rasterize_layer_to_local(
    layer: &LayerNode,
    padded: PixelRect,
    ctx: RegionCtx<'_>,
    out_rgba: &mut [u8],
    out_alpha: &mut [u8],
) {
    let pw = padded.width() as usize;
    let mask = layer.mask.as_ref();
    if let LayerKind::Group { children, .. } = &layer.kind {
        let iso_ctx =
            RegionCtx::isolated_region(ctx.doc_width, ctx.doc_height, padded, ctx.root_layers, ctx.clone_depth);
        composite_stack_region(children, iso_ctx, out_rgba);
        for wy in padded.y0..padded.y1 {
            let ly = (wy - padded.y0) as usize;
            let local_row = ly * pw;
            for wx in padded.x0..padded.x1 {
                let lx = (wx - padded.x0) as usize;
                let di = (local_row + lx) * 4;
                let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
                let a = scale_u8_u8(out_rgba[di + 3], ma);
                out_rgba[di + 3] = a;
                out_alpha[local_row + lx] = a;
            }
        }
        return;
    }

    for wy in padded.y0..padded.y1 {
        let ly = (wy - padded.y0) as usize;
        for wx in padded.x0..padded.x1 {
            let lx = (wx - padded.x0) as usize;
            let raw = match &layer.kind {
                LayerKind::Raster(s) => s.read_pixel(wx, wy),
                LayerKind::File(f) => f.surface.read_pixel(wx, wy),
                LayerKind::Vector(v) => v.cache.read_pixel(wx, wy),
                LayerKind::Blend(b) => b.cache.read_pixel(wx, wy),
                LayerKind::Text(t) => t.cache.read_pixel(wx, wy),
                LayerKind::GradientFill(g) => g.cache.read_pixel(wx, wy),
                LayerKind::SolidFill { color } => [color.r, color.g, color.b, color.a],
                LayerKind::Clone { source_id } => {
                    if ctx.clone_depth >= MAX_CLONE_DEPTH {
                        [0, 0, 0, 0]
                    } else if let Some(src_node) = crate::doc::find_layer_in_slice(ctx.root_layers, *source_id) {
                        let mut px = [0u8; 4];
                        let _ =
                            sample_layer_pixel(src_node, ctx.root_layers, ctx.clone_depth + 1, wx, wy, 255, &mut px);
                        px
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                LayerKind::Group { .. } | LayerKind::Adjustment(_) => [0, 0, 0, 0],
            };
            if raw[3] == 0 {
                continue;
            }
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let a = scale_u8_u8(raw[3], ma);
            let di = (ly * pw + lx) * 4;
            out_rgba[di..di + 4].copy_from_slice(&[raw[0], raw[1], raw[2], a]);
            out_alpha[ly * pw + lx] = a;
        }
    }
}

fn composite_effect_alpha(
    alpha_buf: &[u8],
    padded: PixelRect,
    color: Rgba8,
    mode: BlendMode,
    opacity: f32,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let pw = padded.width() as usize;
    for wy in ctx.region.y0..ctx.region.y1 {
        let py = (wy - padded.y0) as usize;
        let dst_row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let px = (wx - padded.x0) as usize;
            let a = alpha_buf[py * pw + px];
            if a == 0 {
                continue;
            }
            let ca = ctx.clip_at(wx, wy);
            let eff_a = scale_u8_u8(a, ca);
            if eff_a == 0 {
                continue;
            }
            let src = [color.r, color.g, color.b, eff_a];
            let di = (dst_row + (wx - ctx.dst_x0) as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

fn apply_gradient_overlay_in_place(
    layer_rgba: &mut [u8],
    padded: PixelRect,
    pw: usize,
    ph: usize,
    go: GradientOverlayEffect,
) {
    let rad = go.angle_deg.to_radians();
    let dx = rad.cos();
    let dy = -rad.sin();
    let cx = (pw as f32 - 1.0) * 0.5;
    let cy = (ph as f32 - 1.0) * 0.5;
    let half_span = (cx.abs() * dx.abs() + cy.abs() * dy.abs()).max(1.0);
    for py in 0..ph {
        let wy = (padded.y0 + py as i32) as u32;
        for px in 0..pw {
            let idx = (py * pw + px) * 4;
            if layer_rgba[idx + 3] == 0 {
                continue;
            }
            let proj = (px as f32 - cx) * dx + (py as f32 - cy) * dy;
            let t = ((proj / (2.0 * half_span)) + 0.5).clamp(0.0, 1.0);
            let gr = (f32::from(go.start_color.r) * (1.0 - t) + f32::from(go.end_color.r) * t).round() as u8;
            let gg = (f32::from(go.start_color.g) * (1.0 - t) + f32::from(go.end_color.g) * t).round() as u8;
            let gb = (f32::from(go.start_color.b) * (1.0 - t) + f32::from(go.end_color.b) * t).round() as u8;
            let wx = (padded.x0 + px as i32) as u32;
            let base_px = [layer_rgba[idx], layer_rgba[idx + 1], layer_rgba[idx + 2], 255];
            let over = composite_u8(go.blend, base_px, [gr, gg, gb, 255], go.opacity, wx, wy);
            layer_rgba[idx] = over[0];
            layer_rgba[idx + 1] = over[1];
            layer_rgba[idx + 2] = over[2];
        }
    }
}

fn composite_inner_effects(
    src_alpha: &[u8],
    padded: PixelRect,
    fx: &LayerEffects,
    layer_op: f32,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let pw = padded.width() as usize;
    let ph = padded.height() as usize;
    if fx.inner_shadow.enabled && fx.inner_shadow.opacity > 0.0 {
        let is = fx.inner_shadow;
        let rad = is.angle_deg.to_radians();
        let ox = (-rad.cos() * is.distance).round() as isize;
        let oy = (rad.sin() * is.distance).round() as isize;
        let mut inv_shifted = vec![255u8; pw * ph];
        for y in 0..ph {
            let sy = y as isize - oy;
            if sy < 0 || sy >= ph as isize {
                continue;
            }
            for x in 0..pw {
                let sx = x as isize - ox;
                if sx >= 0 && sx < pw as isize {
                    inv_shifted[y * pw + x] = 255 - src_alpha[sy as usize * pw + sx as usize];
                }
            }
        }
        let mut blurred = blur_alpha_u8(&inv_shifted, pw, ph, is.blur_radius);
        for (b, &sa) in blurred.iter_mut().zip(src_alpha.iter()) {
            *b = scale_u8_u8(*b, sa);
        }
        composite_effect_alpha(&blurred, padded, is.color, is.blend, is.opacity * layer_op, ctx, backdrop);
    }

    if fx.inner_glow.enabled && fx.inner_glow.opacity > 0.0 {
        let ig = fx.inner_glow;
        let inv: Vec<u8> = src_alpha.iter().map(|&a| 255 - a).collect();
        let choked = if ig.choke > 0.5 { morph_alpha_u8(&inv, pw, ph, ig.choke, true) } else { inv };
        let mut glow = blur_alpha_u8(&choked, pw, ph, ig.blur_radius);
        for (g, &sa) in glow.iter_mut().zip(src_alpha.iter()) {
            *g = scale_u8_u8(*g, sa);
        }
        composite_effect_alpha(&glow, padded, ig.color, ig.blend, ig.opacity * layer_op, ctx, backdrop);
    }

    if fx.bevel_emboss.enabled && (fx.bevel_emboss.highlight_opacity > 0.0 || fx.bevel_emboss.shadow_opacity > 0.0) {
        let bev = fx.bevel_emboss;
        let height = blur_alpha_u8(src_alpha, pw, ph, bev.size.clamp(1.0, 32.0));
        let az = bev.angle_deg.to_radians();
        let el = bev.altitude_deg.clamp(5.0, 85.0).to_radians();
        let lx = az.cos() * el.cos();
        let ly = -az.sin() * el.cos();
        let depth_scale = (bev.depth / 100.0).clamp(0.05, 5.0) * 2.5;
        let mut hi_buf = vec![0u8; pw * ph];
        let mut sh_buf = vec![0u8; pw * ph];
        for y in 0..ph {
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(ph - 1);
            for x in 0..pw {
                let sa = src_alpha[y * pw + x];
                if sa == 0 {
                    continue;
                }
                let xm = x.saturating_sub(1);
                let xp = (x + 1).min(pw - 1);
                let gx = (f32::from(height[y * pw + xp]) - f32::from(height[y * pw + xm])) / 255.0;
                let gy = (f32::from(height[yp * pw + x]) - f32::from(height[ym * pw + x])) / 255.0;
                let dot = (gx * lx + gy * ly) * depth_scale;
                if dot > 0.0 {
                    hi_buf[y * pw + x] = scale_u8_u8((dot.min(1.0) * 255.0).round() as u8, sa);
                } else if dot < 0.0 {
                    sh_buf[y * pw + x] = scale_u8_u8(((-dot).min(1.0) * 255.0).round() as u8, sa);
                }
            }
        }
        if bev.highlight_opacity > 0.0 {
            composite_effect_alpha(
                &hi_buf,
                padded,
                bev.highlight_color,
                BlendMode::Screen,
                bev.highlight_opacity * layer_op,
                ctx,
                backdrop,
            );
        }
        if bev.shadow_opacity > 0.0 {
            composite_effect_alpha(
                &sh_buf,
                padded,
                bev.shadow_color,
                BlendMode::Multiply,
                bev.shadow_opacity * layer_op,
                ctx,
                backdrop,
            );
        }
    }
}

fn composite_local_rgba_blend_if(
    local: &[u8],
    padded: PixelRect,
    mode_op: (BlendMode, f32),
    blend_if: &BlendIfRamp,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let (mode, opacity) = mode_op;
    let pw = padded.width() as usize;
    let bif_active = blend_if.is_active();
    let ch_mask = blend_if.channel_mask;
    for wy in ctx.region.y0..ctx.region.y1 {
        let py = (wy - padded.y0) as usize;
        let dst_row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let px = (wx - padded.x0) as usize;
            let si = (py * pw + px) * 4;
            let sa = local[si + 3];
            if sa == 0 {
                continue;
            }
            let eff_a = scale_u8_u8(sa, ctx.clip_at(wx, wy));
            if eff_a == 0 {
                continue;
            }
            let src = [local[si], local[si + 1], local[si + 2], eff_a];
            let di = (dst_row + (wx - ctx.dst_x0) as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let eff_op = if bif_active { opacity * blend_if.eval_factor(src, dst) } else { opacity };
            if eff_op <= 1e-4 {
                continue;
            }
            let mut blended = composite_u8(mode, dst, src, eff_op, wx as u32, wy as u32);
            if !ch_mask[0] {
                blended[0] = dst[0];
            }
            if !ch_mask[1] {
                blended[1] = dst[1];
            }
            if !ch_mask[2] {
                blended[2] = dst[2];
            }
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn composite_tile_normal_opaque(
    tile: &[u8],
    tile_left: i32,
    tile_top: i32,
    ix0: i32,
    iy0: i32,
    ix1: i32,
    iy1: i32,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    for wy in iy0..iy1 {
        let row_tile = (wy - tile_top) as usize * TILE_SIZE;
        let row_dst = ctx.backdrop_row_base(wy);
        for wx in ix0..ix1 {
            let si = (row_tile + (wx - tile_left) as usize) * 4;
            let sa = tile[si + 3];
            if sa == 0 {
                continue;
            }
            let di = (row_dst + (wx - ctx.dst_x0) as usize) * 4;
            if sa == 255 {
                backdrop[di..di + 4].copy_from_slice(&tile[si..si + 4]);
            } else {
                let src = [tile[si], tile[si + 1], tile[si + 2], sa];
                let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
                let blended = composite_u8(BlendMode::Normal, dst, src, 1.0, wx as u32, wy as u32);
                backdrop[di..di + 4].copy_from_slice(&blended);
            }
        }
    }
}

fn composite_surface_region(
    surface: &TiledSurface,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let tile_side = TILE_SIZE as i32;
    let fast_normal = mode == BlendMode::Normal && opacity >= 1.0 - 1e-6 && mask.is_none() && ctx.clip_alpha.is_none();
    let tx0 = ctx.region.x0.div_euclid(tile_side);
    let ty0 = ctx.region.y0.div_euclid(tile_side);
    let tx1 = (ctx.region.x1 - 1).div_euclid(tile_side);
    let ty1 = (ctx.region.y1 - 1).div_euclid(tile_side);
    if tx0 > tx1 || ty0 > ty1 {
        return;
    }
    for ty in ty0..=ty1 {
        let tile_top = ty * tile_side;
        let iy0 = tile_top.max(ctx.region.y0);
        let iy1 = (tile_top + tile_side).min(ctx.region.y1);
        for tx in tx0..=tx1 {
            let Some(tile) = surface.tile(tx, ty) else {
                continue;
            };
            let tile_left = tx * tile_side;
            let ix0 = tile_left.max(ctx.region.x0);
            let ix1 = (tile_left + tile_side).min(ctx.region.x1);
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }
            if fast_normal {
                composite_tile_normal_opaque(tile, tile_left, tile_top, ix0, iy0, ix1, iy1, ctx, backdrop);
                continue;
            }
            for wy in iy0..iy1 {
                let row_tile = (wy - tile_top) as usize * TILE_SIZE;
                let row_dst = ctx.backdrop_row_base(wy);
                for wx in ix0..ix1 {
                    let si = (row_tile + (wx - tile_left) as usize) * 4;
                    let sa = tile[si + 3];
                    if sa == 0 {
                        continue;
                    }
                    let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
                    let ca = ctx.clip_at(wx, wy);
                    let eff_a = scale_u8_u8(scale_u8_u8(sa, ma), ca);
                    if eff_a == 0 {
                        continue;
                    }
                    let src = [tile[si], tile[si + 1], tile[si + 2], eff_a];
                    let di = (row_dst + (wx - ctx.dst_x0) as usize) * 4;
                    let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
                    let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
                    backdrop[di..di + 4].copy_from_slice(&blended);
                }
            }
        }
    }
}

fn composite_solid_region(
    color: Rgba8,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    if color.a == 0 {
        return;
    }
    for wy in ctx.region.y0..ctx.region.y1 {
        let row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let ca = ctx.clip_at(wx, wy);
            let eff_a = scale_u8_u8(scale_u8_u8(color.a, ma), ca);
            if eff_a == 0 {
                continue;
            }
            let src = [color.r, color.g, color.b, eff_a];
            let di = (row + (wx - ctx.dst_x0) as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

fn composite_buffer_region(
    src_buf: &[u8],
    mode: BlendMode,
    opacity: f32,
    mask: Option<&LayerMask>,
    ctx: RegionCtx<'_>,
    backdrop: &mut [u8],
) {
    let rw = ctx.region.width() as usize;
    for wy in ctx.region.y0..ctx.region.y1 {
        let src_row = (wy - ctx.region.y0) as usize * rw;
        let dst_row = ctx.backdrop_row_base(wy);
        for wx in ctx.region.x0..ctx.region.x1 {
            let si = (src_row + (wx - ctx.region.x0) as usize) * 4;
            let sa = src_buf[si + 3];
            if sa == 0 {
                continue;
            }
            let ma = mask.map_or(255u8, |m| m.effective_alpha(wx, wy));
            let ca = ctx.clip_at(wx, wy);
            let eff_a = scale_u8_u8(scale_u8_u8(sa, ma), ca);
            if eff_a == 0 {
                continue;
            }
            let src = [src_buf[si], src_buf[si + 1], src_buf[si + 2], eff_a];
            let di = (dst_row + (wx - ctx.dst_x0) as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

#[inline]
fn scale_u8_u8(a: u8, b: u8) -> u8 {
    if b == 255 {
        return a;
    }
    if b == 0 || a == 0 {
        return 0;
    }
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

#[inline]
fn apply_alpha_scales(mut px: [u8; 4], mask_a: u8, clip_a: u8) -> [u8; 4] {
    px[3] = scale_u8_u8(scale_u8_u8(px[3], mask_a), clip_a);
    px
}

#[inline]
pub(crate) fn composite_u8(mode: BlendMode, dst: [u8; 4], src: [u8; 4], opacity: f32, x: u32, y: u32) -> [u8; 4] {
    if mode == BlendMode::Normal && opacity >= 1.0 - 1e-6 && src[3] == 255 {
        return src;
    }
    f32_to_rgba8(composite_pixel(mode, rgba8_to_f32(dst), rgba8_to_f32(src), opacity, x, y))
}

#[cfg(test)]
mod tests {
    use super::{flatten_document, flatten_document_region};
    use crate::color::BlendMode;
    use crate::doc::{LayerKind, LayerNode, PainterDocument};
    use crate::geom::{PixelRect, PixelSize};
    use crate::mask::LayerMask;
    use crate::surface::{TILE_SIZE, TiledSurface};
    use photon_painter_engine_ui::Rgba8;

    #[test]
    fn multi_layer_blend_and_visibility_work() {
        let mut doc = PainterDocument::new(1, "Test", PixelSize { width: 4, height: 4 }, 72, Rgba8::rgb(255, 255, 255));
        let red_surface =
            TiledSurface::solid_rect(PixelRect { x0: 0, y0: 0, x1: 4, y1: 4 }, Rgba8::rgba(255, 0, 0, 255));
        let mut red_layer = LayerNode::new(2, "Multiply Red", LayerKind::Raster(red_surface));
        red_layer.blend = BlendMode::Multiply;
        doc.layers.push(red_layer);
        let flat = flatten_document(&doc);
        assert_eq!(&flat[0..4], &[255, 0, 0, 255]);

        // Semi-transparent layer over white
        doc.layers[1].blend = BlendMode::Normal;
        doc.layers[1].opacity = 0.5;
        let flat_half = flatten_document(&doc);
        assert_eq!(flat_half[0], 255);
        assert!((i16::from(flat_half[1]) - 128).abs() <= 1);
        assert!((i16::from(flat_half[2]) - 128).abs() <= 1);
        assert_eq!(flat_half[3], 255);

        // Hidden layer restores background
        doc.layers[1].visible = false;
        let flat_hidden = flatten_document(&doc);
        assert_eq!(&flat_hidden[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn group_region_compositing_matches_full_document_per_tile() {
        let width = 320u32;
        let height = 300u32;
        let mut doc = PainterDocument::new(1, "GroupTiles", PixelSize { width, height }, 72, Rgba8::rgb(240, 235, 220));

        // Build a group spanning all 2x2 tiles with opacity < 1, mask, nested group, and blend modes.
        let child_a_surface =
            TiledSurface::solid_rect(PixelRect { x0: 40, y0: 30, x1: 300, y1: 280 }, Rgba8::rgba(220, 60, 40, 255));
        let child_a = LayerNode::new(2, "Child A", LayerKind::Raster(child_a_surface));

        let child_b_surface =
            TiledSurface::solid_rect(PixelRect { x0: 180, y0: 150, x1: 310, y1: 290 }, Rgba8::rgba(40, 120, 230, 200));
        let mut child_b = LayerNode::new(3, "Child B", LayerKind::Raster(child_b_surface));
        child_b.blend = BlendMode::Multiply;

        let mut nested_solid =
            LayerNode::new(4, "Nested Solid", LayerKind::SolidFill { color: Rgba8::rgba(80, 200, 100, 180) });
        nested_solid.opacity = 0.7;
        let mut nested_group = LayerNode::new(
            5,
            "Nested Group",
            LayerKind::Group { children: vec![nested_solid], pass_through: false, vector_layer: false },
        );
        nested_group.opacity = 0.8;

        let mask_w = 240u32;
        let mask_h = 220u32;
        let mut mask_gray = vec![0u8; (mask_w * mask_h) as usize];
        for y in 0..mask_h {
            for x in 0..mask_w {
                mask_gray[(y * mask_w + x) as usize] = ((x + y) % 256) as u8;
            }
        }
        let group_mask = LayerMask::from_gray_offset(60, 50, mask_w, mask_h, &mask_gray, 0);

        let mut group = LayerNode::new(
            6,
            "Main Group",
            LayerKind::Group {
                children: vec![child_a, child_b, nested_group],
                pass_through: false,
                vector_layer: false,
            },
        );
        group.opacity = 0.65;
        group.blend = BlendMode::Normal;
        group.mask = Some(group_mask);
        doc.layers.push(group);

        // Clipped sibling on top of the group (exercises `compute_layer_region_alpha` for `LayerKind::Group`).
        let clip_surface = TiledSurface::solid_rect(
            PixelRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 },
            Rgba8::rgba(255, 220, 30, 255),
        );
        let mut clipped_sibling = LayerNode::new(7, "Clipped Sibling", LayerKind::Raster(clip_surface));
        clipped_sibling.clip_to_below = true;
        clipped_sibling.opacity = 0.5;
        clipped_sibling.blend = BlendMode::Screen;
        doc.layers.push(clipped_sibling);

        // Second group with LayerEffects (exercises `rasterize_layer_to_local` for `LayerKind::Group`).
        let fx_child_surface =
            TiledSurface::solid_rect(PixelRect { x0: 230, y0: 230, x1: 280, y1: 280 }, Rgba8::rgba(30, 180, 200, 255));
        let fx_child = LayerNode::new(8, "FX Child", LayerKind::Raster(fx_child_surface));
        let mut fx_group = LayerNode::new(
            9,
            "FX Group",
            LayerKind::Group { children: vec![fx_child], pass_through: false, vector_layer: false },
        );
        fx_group.opacity = 0.85;
        fx_group.effects.drop_shadow.enabled = true;
        fx_group.effects.drop_shadow.distance = 4.0;
        fx_group.effects.drop_shadow.blur_radius = 3.0;
        fx_group.effects.stroke.enabled = true;
        fx_group.effects.stroke.size = 2.0;
        doc.layers.push(fx_group);

        let full = flatten_document(&doc);

        // Composite every 256x256 tile independently via `flatten_document_region`.
        let mut tiled = vec![0xAAu8; (width as usize) * (height as usize) * 4];
        let tile_side = TILE_SIZE as i32;
        let mut y = 0i32;
        while y < height as i32 {
            let mut x = 0i32;
            while x < width as i32 {
                let rect = PixelRect {
                    x0: x,
                    y0: y,
                    x1: (x + tile_side).min(width as i32),
                    y1: (y + tile_side).min(height as i32),
                };
                flatten_document_region(&doc, rect, &mut tiled);
                x += tile_side;
            }
            y += tile_side;
        }

        assert_eq!(tiled, full, "tile-by-tile group compositing must match full-document compositing pixel-for-pixel");
    }

    #[test]
    fn krita_alpha_inheritance_clips_to_union_of_lower_group_siblings() {
        let mut doc =
            PainterDocument::new(1, "AlphaInherit", PixelSize::new(64, 64), 72, Rgba8::rgba(255, 255, 255, 255));
        doc.background_rgba = [255, 255, 255, 255];
        doc.layers.clear();

        let left = TiledSurface::solid_rect(PixelRect { x0: 4, y0: 4, x1: 24, y1: 24 }, Rgba8::rgba(220, 40, 40, 255));
        let right =
            TiledSurface::solid_rect(PixelRect { x0: 36, y0: 4, x1: 56, y1: 24 }, Rgba8::rgba(40, 80, 220, 255));
        let shade =
            TiledSurface::solid_rect(PixelRect { x0: 0, y0: 0, x1: 64, y1: 64 }, Rgba8::rgba(250, 220, 40, 255));
        let mut shade_layer = LayerNode::new(3, "Shade", LayerKind::Raster(shade));
        shade_layer.inherit_alpha = true;

        let group = LayerNode::new(
            10,
            "Character",
            LayerKind::Group {
                children: vec![
                    LayerNode::new(1, "Left", LayerKind::Raster(left)),
                    LayerNode::new(2, "Right", LayerKind::Raster(right)),
                    shade_layer,
                ],
                pass_through: true,
                vector_layer: false,
            },
        );
        doc.layers.push(group);

        let flat = flatten_document(&doc);
        let px = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 64 + x) * 4;
            [flat[i], flat[i + 1], flat[i + 2], flat[i + 3]]
        };
        // Both lower siblings receive the yellow shading layer:
        assert_eq!(px(10, 10), [250, 220, 40, 255]);
        assert_eq!(px(46, 10), [250, 220, 40, 255]);
        // Outside both siblings stays white document background (NOT yellow):
        assert_eq!(px(30, 10), [255, 255, 255, 255]);
        assert_eq!(px(10, 50), [255, 255, 255, 255]);
        // Single-pixel sampler matches full compositor:
        assert_eq!(super::sample_document_pixel(&doc, 10, 10), px(10, 10));
        assert_eq!(super::sample_document_pixel(&doc, 46, 10), px(46, 10));
        assert_eq!(super::sample_document_pixel(&doc, 30, 10), px(30, 10));
    }

    #[test]
    fn non_destructive_spatial_filter_layers_blur_and_pixelate() {
        let mut doc =
            PainterDocument::new(1, "FilterLayers", PixelSize::new(32, 32), 72, Rgba8::rgba(255, 255, 255, 255));
        doc.background_rgba = [255, 255, 255, 255];
        doc.layers.clear();

        let red = TiledSurface::solid_rect(PixelRect { x0: 8, y0: 8, x1: 24, y1: 24 }, Rgba8::rgba(220, 20, 20, 255));
        doc.layers.push(LayerNode::new(1, "Red", LayerKind::Raster(red)));
        let base_flat = flatten_document(&doc);

        doc.layers.push(LayerNode::new(
            2,
            "Blur",
            LayerKind::Adjustment(super::AdjustmentData::GaussianBlur { radius: 4.0 }),
        ));
        let blurred = flatten_document(&doc);
        let edge_idx = (16 * 32 + 7) * 4;
        assert!(blurred[edge_idx + 1] < 245, "gaussian blur filter layer must soften crisp edge");

        doc.layers[1].visible = false;
        assert_eq!(flatten_document(&doc), base_flat);

        doc.layers[1] =
            LayerNode::new(2, "Pixelate", LayerKind::Adjustment(super::AdjustmentData::Pixelate { cell_size: 8 }));
        let pix = flatten_document(&doc);
        let p0 = &pix[(8 * 32 + 8) * 4..(8 * 32 + 8) * 4 + 4];
        let p1 = &pix[(15 * 32 + 15) * 4..(15 * 32 + 15) * 4 + 4];
        assert_eq!(p0, p1);
    }

    #[test]
    fn outside_stroke_is_continuous_across_256px_tile_border() {
        let size = PixelSize::new(512, 64);
        let fill =
            TiledSurface::solid_rect(PixelRect { x0: 248, y0: 24, x1: 256, y1: 40 }, Rgba8::rgba(255, 0, 0, 255));
        let mut layer = LayerNode::new(1, "Box", LayerKind::Raster(fill));
        layer.effects.enabled = true;
        layer.effects.stroke.enabled = true;
        layer.effects.stroke.position = super::StrokePosition::Outside;
        layer.effects.stroke.size = 6.0;
        layer.effects.stroke.color = Rgba8::rgba(0, 0, 255, 255);
        layer.effects.stroke.opacity = 1.0;

        let layers = [layer];
        let full = super::flatten_slice_region(size, &layers, PixelRect { x0: 0, y0: 0, x1: 512, y1: 64 });
        let right_tile = super::flatten_slice_region(size, &layers, PixelRect { x0: 256, y0: 0, x1: 512, y1: 64 });
        // Pixel at (258, 32) is in the right tile, 2px past the box edge -> must receive full blue stroke.
        let full_px = &full[(32 * 512 + 258) * 4..(32 * 512 + 258) * 4 + 4];
        let tile_px = &right_tile[(32 * 256 + 2) * 4..(32 * 256 + 2) * 4 + 4];
        assert_eq!(full_px, [0, 0, 255, 255]);
        assert_eq!(tile_px, full_px, "outside stroke must not clip at 256px tile border");
    }
}
