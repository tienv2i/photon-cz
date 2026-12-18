//! Command handlers for CPU adjustments, Gaussian Blur / Sharpen filters, Histogram,
//! and Live Preview dialog sessions (`L2`, zero GUI).

use std::sync::Arc;

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogFieldKind, DialogFieldSpec, UiState,
};
use serde_json::{Value, json};

use crate::adjustments::{
    brightness_contrast, color_balance, desaturate, exposure, hue_saturation, invert, posterize, threshold, vibrance,
};
use crate::adjustments_pack::{
    BlackWhiteParams, ChannelMixerParams, black_and_white, channel_mixer, gradient_map, photo_filter,
    shadows_highlights,
};
use crate::channels::ChannelWriteMask;
use crate::compose::flatten_document;
use crate::doc::PainterDocumentSlot;
use crate::filters::{
    RgbHistogram256, box_blur_3pass_surface, downsample_region_box, gaussian_blur_surface, preview_proxy_scale,
    target_region, upsample_region_into_surface,
};
use crate::filters_pack::{
    add_noise_surface, box_blur_surface, high_pass_surface, median_surface, min_max_surface, motion_blur_surface,
    offset_surface, radial_blur_surface, surface_blur_surface, unsharp_mask_surface,
};
use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;
use crate::tone::{AutoLevelsKind, CurvesParams, LevelsParams, apply_rgb_luts_surface, auto_levels_analyze};
use crate::tools::{ActiveFilterOp, ActiveFilterSession, CachedFilterProxy, PainterState};

fn arg_f32(args: &Value, key: &str, default: f32, min: f32, max: f32) -> f32 {
    args.get(key)
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
        .map_or(default, |v| (v as f32).clamp(min, max))
}

pub(crate) fn eval_filter_surface(
    op: ActiveFilterOp,
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    args: &Value,
) -> TiledSurface {
    match op {
        ActiveFilterOp::BrightnessContrast => {
            let b = arg_f32(args, "brightness", 0.0, -100.0, 100.0);
            let c = arg_f32(args, "contrast", 0.0, -100.0, 100.0);
            brightness_contrast(base, size, mask, b, c)
        }
        ActiveFilterOp::Levels => {
            let luts = LevelsParams::from_json(args).compile_rgb_luts();
            apply_rgb_luts_surface(base, size, mask, &luts)
        }
        ActiveFilterOp::Curves => {
            let luts = CurvesParams::from_json(args).compile_rgb_luts();
            apply_rgb_luts_surface(base, size, mask, &luts)
        }
        ActiveFilterOp::HueSaturation => {
            let h = arg_f32(args, "hue", 0.0, -180.0, 180.0);
            let s = arg_f32(args, "saturation", 0.0, -100.0, 100.0);
            let l = arg_f32(args, "lightness", 0.0, -100.0, 100.0);
            hue_saturation(base, size, mask, h, s, l)
        }
        ActiveFilterOp::Vibrance => {
            let v = arg_f32(args, "vibrance", 0.0, -100.0, 100.0);
            let s = arg_f32(args, "saturation", 0.0, -100.0, 100.0);
            let t = arg_f32(args, "temperature", 0.0, -100.0, 100.0);
            let ti = arg_f32(args, "tint", 0.0, -100.0, 100.0);
            vibrance(base, size, mask, v, s, t, ti)
        }
        ActiveFilterOp::Exposure => {
            let e = arg_f32(args, "exposure", 0.0, -20.0, 20.0);
            let o = arg_f32(args, "offset", 0.0, -0.5, 0.5);
            let g = arg_f32(args, "gamma", 1.0, 0.01, 9.99);
            exposure(base, size, mask, e, o, g)
        }
        ActiveFilterOp::ColorBalance => {
            let sh = [
                arg_f32(args, "shadows_r", 0.0, -100.0, 100.0),
                arg_f32(args, "shadows_g", 0.0, -100.0, 100.0),
                arg_f32(args, "shadows_b", 0.0, -100.0, 100.0),
            ];
            let md = [
                arg_f32(args, "midtones_r", 0.0, -100.0, 100.0),
                arg_f32(args, "midtones_g", 0.0, -100.0, 100.0),
                arg_f32(args, "midtones_b", 0.0, -100.0, 100.0),
            ];
            let hi = [
                arg_f32(args, "highlights_r", 0.0, -100.0, 100.0),
                arg_f32(args, "highlights_g", 0.0, -100.0, 100.0),
                arg_f32(args, "highlights_b", 0.0, -100.0, 100.0),
            ];
            let preserve = args.get("preserve_luminosity").and_then(Value::as_bool).unwrap_or(true);
            color_balance(base, size, mask, sh, md, hi, preserve)
        }
        ActiveFilterOp::Posterize => {
            let levels = arg_f32(args, "levels", 4.0, 2.0, 255.0).round() as u32;
            posterize(base, size, mask, levels)
        }
        ActiveFilterOp::Threshold => {
            let level = arg_f32(args, "level", 128.0, 1.0, 255.0).round() as u8;
            threshold(base, size, mask, level)
        }
        ActiveFilterOp::BlackAndWhite => {
            let mut p = BlackWhiteParams {
                reds: arg_f32(args, "reds", 40.0, -200.0, 300.0),
                yellows: arg_f32(args, "yellows", 60.0, -200.0, 300.0),
                greens: arg_f32(args, "greens", 40.0, -200.0, 300.0),
                cyans: arg_f32(args, "cyans", 60.0, -200.0, 300.0),
                blues: arg_f32(args, "blues", 20.0, -200.0, 300.0),
                magentas: arg_f32(args, "magentas", 80.0, -200.0, 300.0),
                tint_enabled: args.get("tint_enabled").and_then(Value::as_bool).unwrap_or(false),
                tint_color: [225, 200, 160],
            };
            if let Some(c) = args.get("tint_color").and_then(crate::paint_handlers::parse_rgba) {
                p.tint_color = [c.r, c.g, c.b];
            }
            black_and_white(base, size, mask, p)
        }
        ActiveFilterOp::PhotoFilter => {
            let col = args
                .get("color")
                .and_then(crate::paint_handlers::parse_rgba)
                .map_or([236, 138, 0], |c| [c.r, c.g, c.b]);
            let density = arg_f32(args, "density", 25.0, 0.0, 100.0);
            let preserve = args.get("preserve_luminosity").and_then(Value::as_bool).unwrap_or(true);
            photo_filter(base, size, mask, col, density, preserve)
        }
        ActiveFilterOp::GradientMap => {
            let shadow = args
                .get("shadow_color")
                .and_then(crate::paint_handlers::parse_rgba)
                .map_or([0, 0, 0], |c| [c.r, c.g, c.b]);
            let highlight = args
                .get("highlight_color")
                .and_then(crate::paint_handlers::parse_rgba)
                .map_or([255, 255, 255], |c| [c.r, c.g, c.b]);
            let reverse = args.get("reverse").and_then(Value::as_bool).unwrap_or(false);
            gradient_map(base, size, mask, shadow, highlight, reverse)
        }
        ActiveFilterOp::ChannelMixer => {
            let p = ChannelMixerParams {
                red: [
                    arg_f32(args, "red_r", 100.0, -200.0, 200.0),
                    arg_f32(args, "red_g", 0.0, -200.0, 200.0),
                    arg_f32(args, "red_b", 0.0, -200.0, 200.0),
                    arg_f32(args, "red_c", 0.0, -200.0, 200.0),
                ],
                green: [
                    arg_f32(args, "green_r", 0.0, -200.0, 200.0),
                    arg_f32(args, "green_g", 100.0, -200.0, 200.0),
                    arg_f32(args, "green_b", 0.0, -200.0, 200.0),
                    arg_f32(args, "green_c", 0.0, -200.0, 200.0),
                ],
                blue: [
                    arg_f32(args, "blue_r", 0.0, -200.0, 200.0),
                    arg_f32(args, "blue_g", 0.0, -200.0, 200.0),
                    arg_f32(args, "blue_b", 100.0, -200.0, 200.0),
                    arg_f32(args, "blue_c", 0.0, -200.0, 200.0),
                ],
                monochrome: args.get("monochrome").and_then(Value::as_bool).unwrap_or(false),
            };
            channel_mixer(base, size, mask, p)
        }
        ActiveFilterOp::ShadowsHighlights => {
            let sh = arg_f32(args, "shadows", 35.0, 0.0, 100.0);
            let hi = arg_f32(args, "highlights", 0.0, 0.0, 100.0);
            shadows_highlights(base, size, mask, sh, hi)
        }
        ActiveFilterOp::GaussianBlur => {
            let r = arg_f32(args, "radius", 3.0, 0.0, 64.0);
            gaussian_blur_surface(base, size, mask, r)
        }
        ActiveFilterOp::BoxBlur => {
            let r = arg_f32(args, "radius", 3.0, 0.0, 100.0).round() as u32;
            box_blur_surface(base, size, mask, r)
        }
        ActiveFilterOp::MotionBlur => {
            let angle = arg_f32(args, "angle", 0.0, -180.0, 180.0);
            let dist = arg_f32(args, "distance", 12.0, 0.0, 200.0);
            motion_blur_surface(base, size, mask, angle, dist)
        }
        ActiveFilterOp::RadialBlur => {
            let amt = arg_f32(args, "amount", 15.0, 0.0, 100.0);
            let is_zoom = args.get("mode").and_then(Value::as_str).is_some_and(|m| m.eq_ignore_ascii_case("zoom"));
            radial_blur_surface(base, size, mask, amt, is_zoom)
        }
        ActiveFilterOp::SurfaceBlur => {
            let r = arg_f32(args, "radius", 5.0, 1.0, 32.0).round() as u32;
            let thr = arg_f32(args, "threshold", 15.0, 1.0, 255.0).round() as u8;
            surface_blur_surface(base, size, mask, r, thr)
        }
        ActiveFilterOp::Sharpen => {
            let amt = arg_f32(args, "amount", 80.0, 0.0, 500.0);
            let r = arg_f32(args, "radius", 1.2, 0.1, 64.0);
            let thr = arg_f32(args, "threshold", 0.0, 0.0, 255.0).round() as u8;
            unsharp_mask_surface(base, size, mask, amt, r, thr)
        }
        ActiveFilterOp::HighPass => {
            let r = arg_f32(args, "radius", 3.0, 0.1, 64.0);
            high_pass_surface(base, size, mask, r)
        }
        ActiveFilterOp::AddNoise => {
            let amt = arg_f32(args, "amount", 12.0, 0.0, 400.0);
            let gaussian =
                args.get("distribution").and_then(Value::as_str).is_some_and(|d| d.eq_ignore_ascii_case("gaussian"))
                    || args.get("gaussian").and_then(Value::as_bool).unwrap_or(false);
            let mono = args.get("monochromatic").and_then(Value::as_bool).unwrap_or(false);
            let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(1337);
            add_noise_surface(base, size, mask, amt, gaussian, mono, seed)
        }
        ActiveFilterOp::Median => {
            let r = arg_f32(args, "radius", 2.0, 1.0, 16.0).round() as u32;
            median_surface(base, size, mask, r)
        }
        ActiveFilterOp::Minimum => {
            let r = arg_f32(args, "radius", 2.0, 0.5, 32.0);
            min_max_surface(base, size, mask, r, false)
        }
        ActiveFilterOp::Maximum => {
            let r = arg_f32(args, "radius", 2.0, 0.5, 32.0);
            min_max_surface(base, size, mask, r, true)
        }
        ActiveFilterOp::Offset => {
            let dx = arg_f32(args, "dx", 0.0, -4096.0, 4096.0).round() as i32;
            let dy = arg_f32(args, "dy", 0.0, -4096.0, 4096.0).round() as i32;
            let wrap = args.get("wrap").and_then(Value::as_bool).unwrap_or(true);
            offset_surface(base, size, mask, dx, dy, wrap)
        }
    }
}

fn selection_dirty_rect(size: PixelSize, mask: Option<&SelectionMask>) -> Option<PixelRect> {
    let canvas = PixelRect::from_size(size);
    let rect = mask.and_then(SelectionMask::bounds)?.intersect(&canvas);
    (!rect.is_empty()).then_some(rect)
}

fn scale_filter_args_for_proxy(op: ActiveFilterOp, args: &Value, scale: u32) -> Value {
    if scale <= 1 {
        return args.clone();
    }
    let inv = 1.0 / scale as f32;
    let mut obj = args.as_object().cloned().unwrap_or_default();
    match op {
        ActiveFilterOp::GaussianBlur | ActiveFilterOp::HighPass => {
            let r = (arg_f32(args, "radius", 3.0, 0.1, 64.0) * inv).max(0.1);
            obj.insert("radius".to_string(), json!(r));
        }
        ActiveFilterOp::BoxBlur => {
            let r = (arg_f32(args, "radius", 3.0, 1.0, 100.0) * inv).round().max(1.0);
            obj.insert("radius".to_string(), json!(r));
        }
        ActiveFilterOp::MotionBlur => {
            let d = (arg_f32(args, "distance", 12.0, 1.0, 200.0) * inv).max(1.0);
            obj.insert("distance".to_string(), json!(d));
        }
        ActiveFilterOp::SurfaceBlur | ActiveFilterOp::Median => {
            let r = (arg_f32(args, "radius", 3.0, 1.0, 32.0) * inv).round().max(1.0);
            obj.insert("radius".to_string(), json!(r));
        }
        ActiveFilterOp::Minimum | ActiveFilterOp::Maximum => {
            let r = (arg_f32(args, "radius", 2.0, 0.5, 32.0) * inv).max(0.5);
            obj.insert("radius".to_string(), json!(r));
        }
        ActiveFilterOp::Offset => {
            let dx = (arg_f32(args, "dx", 0.0, -4096.0, 4096.0) * inv).round();
            let dy = (arg_f32(args, "dy", 0.0, -4096.0, 4096.0) * inv).round();
            obj.insert("dx".to_string(), json!(dx));
            obj.insert("dy".to_string(), json!(dy));
        }
        ActiveFilterOp::Sharpen => {
            let r = (arg_f32(args, "radius", 1.2, 0.1, 64.0) * inv).max(0.1);
            obj.insert("radius".to_string(), json!(r));
        }
        ActiveFilterOp::RadialBlur
        | ActiveFilterOp::AddNoise
        | ActiveFilterOp::BrightnessContrast
        | ActiveFilterOp::Levels
        | ActiveFilterOp::Curves
        | ActiveFilterOp::HueSaturation
        | ActiveFilterOp::Vibrance
        | ActiveFilterOp::Exposure
        | ActiveFilterOp::ColorBalance
        | ActiveFilterOp::Posterize
        | ActiveFilterOp::Threshold
        | ActiveFilterOp::BlackAndWhite
        | ActiveFilterOp::PhotoFilter
        | ActiveFilterOp::GradientMap
        | ActiveFilterOp::ChannelMixer
        | ActiveFilterOp::ShadowsHighlights => {}
    }
    Value::Object(obj)
}

fn eval_filter_surface_for_preview(
    op: ActiveFilterOp,
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    args: &Value,
) -> TiledSurface {
    if op == ActiveFilterOp::GaussianBlur {
        let r = arg_f32(args, "radius", 3.0, 0.0, 64.0);
        if r >= 4.0 {
            return box_blur_3pass_surface(base, size, mask, r);
        }
    }
    eval_filter_surface(op, base, size, mask, args)
}

fn is_per_pixel_adjustment(op: ActiveFilterOp) -> bool {
    matches!(
        op,
        ActiveFilterOp::BrightnessContrast
            | ActiveFilterOp::Levels
            | ActiveFilterOp::Curves
            | ActiveFilterOp::HueSaturation
            | ActiveFilterOp::Vibrance
            | ActiveFilterOp::Exposure
            | ActiveFilterOp::ColorBalance
            | ActiveFilterOp::Posterize
            | ActiveFilterOp::Threshold
            | ActiveFilterOp::BlackAndWhite
            | ActiveFilterOp::PhotoFilter
            | ActiveFilterOp::GradientMap
            | ActiveFilterOp::ChannelMixer
            | ActiveFilterOp::AddNoise
    )
}

fn filter_padding_px(op: ActiveFilterOp, args: &Value) -> i32 {
    match op {
        ActiveFilterOp::GaussianBlur | ActiveFilterOp::HighPass => {
            (arg_f32(args, "radius", 3.0, 0.1, 64.0) * 3.0).ceil() as i32
        }
        ActiveFilterOp::BoxBlur
        | ActiveFilterOp::SurfaceBlur
        | ActiveFilterOp::Median
        | ActiveFilterOp::Minimum
        | ActiveFilterOp::Maximum => arg_f32(args, "radius", 3.0, 0.5, 100.0).ceil() as i32 + 2,
        ActiveFilterOp::MotionBlur => arg_f32(args, "distance", 12.0, 0.0, 200.0).ceil() as i32 + 2,
        ActiveFilterOp::Sharpen => (arg_f32(args, "radius", 1.2, 0.1, 64.0) * 3.0).ceil() as i32,
        ActiveFilterOp::ShadowsHighlights => 32,
        _ => 0,
    }
}

fn eval_filter_viewport_exact(
    sess: &ActiveFilterSession,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    vp_region: PixelRect,
    args: &Value,
) -> TiledSurface {
    let pad = filter_padding_px(sess.op, args).max(0);
    let canvas = PixelRect::from_size(size);
    let padded = PixelRect::new(
        vp_region.x0.saturating_sub(pad),
        vp_region.y0.saturating_sub(pad),
        vp_region.x1.saturating_add(pad),
        vp_region.y1.saturating_add(pad),
    )
    .intersect(&canvas);
    if padded.is_empty() {
        return (*sess.base_surface).clone();
    }
    let pw = padded.width();
    let ph = padded.height();
    let padded_size = PixelSize { width: pw, height: ph };
    let sub_rgba = sess.base_surface.copy_rect_rgba8(padded, None);
    let sub_base = TiledSurface::from_rgba8(pw, ph, &sub_rgba);
    let sub_mask = mask.map(|m| {
        let mut cov = vec![0.0f32; (pw as usize) * (ph as usize)];
        for y in 0..ph as i32 {
            let row = (y as usize) * (pw as usize);
            for x in 0..pw as i32 {
                cov[row + x as usize] = m.coverage_at(padded.x0 + x, padded.y0 + y);
            }
        }
        SelectionMask::from_coverage(&cov, padded_size)
    });
    let sub_out = eval_filter_surface_for_preview(sess.op, &sub_base, padded_size, sub_mask.as_ref(), args);
    let mut out = (*sess.base_surface).clone();
    let ox = vp_region.x0 - padded.x0;
    let oy = vp_region.y0 - padded.y0;
    let vw = vp_region.width() as i32;
    let vh = vp_region.height() as i32;
    for ry in 0..vh {
        for rx in 0..vw {
            let px = sub_out.read_pixel(ox + rx, oy + ry);
            out.write_pixel(vp_region.x0 + rx, vp_region.y0 + ry, px);
        }
    }
    out
}

fn eval_filter_preview_cached(
    sess: &ActiveFilterSession,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    viewport: Option<PixelRect>,
    args: &Value,
) -> (TiledSurface, u32) {
    const EXACT_BUDGET_PX: u64 = 4_200_000;
    let region = target_region(size, mask);
    if region.is_empty() {
        return ((*sess.base_surface).clone(), 1);
    }
    if let Some(vp) = viewport
        && !matches!(sess.op, ActiveFilterOp::RadialBlur | ActiveFilterOp::Offset)
    {
        let vp_region = vp.intersect(&region);
        if !vp_region.is_empty() && u64::from(vp_region.width()) * u64::from(vp_region.height()) <= EXACT_BUDGET_PX {
            return (eval_filter_viewport_exact(sess, size, mask, vp_region, args), 1);
        }
    }
    if is_per_pixel_adjustment(sess.op) && u64::from(region.width()) * u64::from(region.height()) <= EXACT_BUDGET_PX {
        return (eval_filter_surface_for_preview(sess.op, &sess.base_surface, size, mask, args), 1);
    }
    let scale = preview_proxy_scale(region.width(), region.height());
    if scale <= 1 {
        return (eval_filter_surface_for_preview(sess.op, &sess.base_surface, size, mask, args), 1);
    }
    if let Some(cache) = sess.proxy_cache.as_ref().filter(|c| c.region == region && c.scale == scale) {
        let proxy_args = scale_filter_args_for_proxy(sess.op, args, scale);
        let proxy_out = eval_filter_surface_for_preview(sess.op, &cache.proxy_in, cache.proxy_size, None, &proxy_args);
        let preview = upsample_region_into_surface(&sess.base_surface, &proxy_out, cache.proxy_size, region, mask);
        return (preview, scale);
    }
    let (proxy_in, proxy_size) = downsample_region_box(&sess.base_surface, region, scale);
    let proxy_args = scale_filter_args_for_proxy(sess.op, args, scale);
    let proxy_out = eval_filter_surface_for_preview(sess.op, &proxy_in, proxy_size, None, &proxy_args);
    let preview = upsample_region_into_surface(&sess.base_surface, &proxy_out, proxy_size, region, mask);
    (preview, scale)
}

pub(crate) fn apply_direct_raster(
    session: &mut Session,
    op: impl FnOnce(&TiledSurface, PixelSize, Option<&SelectionMask>) -> TiledSurface,
) -> Result<(u64, u64)> {
    apply_direct_raster_layer(session, None, op)
}

fn apply_direct_raster_layer(
    session: &mut Session,
    layer_id_override: Option<u64>,
    op: impl FnOnce(&TiledSurface, PixelSize, Option<&SelectionMask>) -> TiledSurface,
) -> Result<(u64, u64)> {
    let (doc_id, lid, rev, dirty) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = layer_id_override
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let size = doc.size;
        let mask = doc.selection.clone();
        let dirty = selection_dirty_rect(size, mask.as_ref());
        let ch_mask = doc.channel_write_mask();
        let next = {
            let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
            let raw = op(surf, size, mask.as_ref());
            ChannelWriteMask::apply_surface_mask(surf, size, raw, ch_mask)
        };
        let surf_mut = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        *surf_mut = next;
        doc.touch();
        (doc.id, lid, doc.revision, dirty)
    };
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.record_dirty(doc_id, rev, dirty);
    }
    Ok((doc_id, lid))
}

fn restore_active_filter_surface(session: &mut Session, drop_session: bool) -> bool {
    let snapshot_opt = {
        let Ok(ws) = session.slot_mut::<PainterState>() else {
            return false;
        };
        if drop_session { ws.active_filter.take() } else { ws.active_filter.clone() }
    };
    let Some(sess) = snapshot_opt else {
        return false;
    };
    let restored_meta = if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
        && let Ok(surf) = doc.raster_surface_mut(sess.layer_id)
    {
        *surf = (*sess.base_surface).clone();
        doc.touch();
        let dirty = selection_dirty_rect(doc.size, doc.selection.as_ref());
        Some((doc.id, doc.revision, dirty))
    } else {
        None
    };
    if let Some((doc_id, rev, dirty)) = restored_meta {
        if let Ok(ws) = session.slot_mut::<PainterState>() {
            ws.record_dirty(doc_id, rev, dirty);
        }
        return true;
    }
    false
}

pub(crate) fn num_spec(key: &str, label: &str, label_key: &str, min: f64, max: f64, step: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min, max, step },
        disabled: false,
    }
}

fn live_filter_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "reset".to_string(),
            label: "Reset".to_string(),
            label_key: Some("ui.button.reset".to_string()),
            command_id: "ui.dialog.reset".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "confirm".to_string(),
            label: "OK".to_string(),
            label_key: Some("ui.button.ok".to_string()),
            command_id: "painter.filter.commit".to_string(),
            params: Value::Null,
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
    ]
}

pub(crate) fn open_filter_modal(
    session: &mut Session,
    op: ActiveFilterOp,
    kind: &str,
    title_key: &str,
    fields: Value,
    specs: Vec<DialogFieldSpec>,
) -> Result<Value> {
    restore_active_filter_surface(session, true);
    let (doc_id, layer_id, base_surface, proxy_cache) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let doc_id = doc.id;
        let size = doc.size;
        let region = target_region(size, doc.selection.as_ref());
        let base = Arc::new(doc.raster_surface_mut(lid).map_err(EngineError::Failed)?.clone());
        let scale = if region.is_empty() { 1 } else { preview_proxy_scale(region.width(), region.height()) };
        let proxy_cache = if scale > 1 {
            let (proxy_in, proxy_size) = downsample_region_box(&base, region, scale);
            Some(CachedFilterProxy { region, scale, proxy_size, proxy_in: Arc::new(proxy_in) })
        } else {
            None
        };
        (doc_id, lid, base, proxy_cache)
    };
    session.slot_mut::<PainterState>()?.active_filter =
        Some(ActiveFilterSession { op, doc_id, layer_id, base_surface, proxy_cache });

    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": kind,
            "title": kind,
            "title_key": title_key,
            "confirm_command": "painter.filter.commit",
            "preview_command": "painter.filter.preview",
            "cancel_command": "painter.filter.cancel",
            "show_live_preview": true,
            "live_preview": true,
            "fields": fields,
            "field_specs": specs,
            "buttons": live_filter_buttons(),
        }),
    ))?;

    if !matches!(
        op,
        ActiveFilterOp::Levels
            | ActiveFilterOp::Curves
            | ActiveFilterOp::BrightnessContrast
            | ActiveFilterOp::Exposure
            | ActiveFilterOp::ColorBalance
            | ActiveFilterOp::Posterize
            | ActiveFilterOp::Threshold
    ) {
        let _ = handle_filter_preview(session, &fields);
    }
    Ok(json!({ "opened": kind }))
}

pub fn handle_filter_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let (sess, viewport) = {
        let ws = session.slot::<PainterState>()?;
        let sess = ws
            .active_filter
            .clone()
            .ok_or_else(|| EngineError::Failed("no active filter preview session".to_string()))?;
        (sess, ws.preview_viewport)
    };
    let (doc_id, rev, dirty, proxy_scale) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot
            .active_doc_mut()
            .filter(|d| d.id == sess.doc_id)
            .ok_or_else(|| EngineError::Failed("target document no longer active".to_string()))?;
        let ch_mask = doc.channel_write_mask();
        let dirty = selection_dirty_rect(doc.size, doc.selection.as_ref());
        let (raw, proxy_scale) = eval_filter_preview_cached(&sess, doc.size, doc.selection.as_ref(), viewport, args);
        let next = ChannelWriteMask::apply_surface_mask(&sess.base_surface, doc.size, raw, ch_mask);
        let surf = doc.raster_surface_mut(sess.layer_id).map_err(EngineError::Failed)?;
        *surf = next;
        doc.touch();
        (doc.id, doc.revision, dirty, proxy_scale)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "previewed": true, "proxy_scale": proxy_scale }))
}

pub fn handle_filter_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    // Keep base snapshot if dialog stays open (Live Preview toggled off); drop on dialog cancel.
    let drop_session = session.slot::<UiState>().is_ok_and(|u| u.dialogs.is_empty());
    let restored = restore_active_filter_surface(session, drop_session);
    Ok(json!({ "restored": restored, "dropped": drop_session }))
}

pub fn handle_filter_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_filter
        .take()
        .ok_or_else(|| EngineError::Failed("no active filter session to commit".to_string()))?;
    // Restore base surface first so the upcoming undoable `applyCommit` captures pristine pre-filter state.
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
        && let Ok(surf) = doc.raster_surface_mut(sess.layer_id)
    {
        *surf = (*sess.base_surface).clone();
        doc.touch();
    }
    let op_key = sess.op.key();
    let mut payload = args.as_object().cloned().unwrap_or_default();
    payload.insert("op".to_string(), json!(op_key));
    payload.insert("layer_id".to_string(), json!(sess.layer_id));
    session.execute(CommandInvocation::new("painter.filter.applyCommit", Value::Object(payload)))?;
    Ok(json!({ "committed": op_key }))
}

pub fn handle_filter_apply_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let raw_op = args.get("op").and_then(Value::as_str).unwrap_or("");
    let op =
        ActiveFilterOp::from_key(raw_op).ok_or_else(|| EngineError::Failed(format!("unknown filter op `{raw_op}`")))?;
    let layer_id_override = args.get("layer_id").and_then(Value::as_u64);
    let (doc_id, lid) = apply_direct_raster_layer(session, layer_id_override, |surf, size, mask| {
        eval_filter_surface(op, surf, size, mask, args)
    })?;
    if op.is_repeatable_filter() {
        session.slot_mut::<PainterState>()?.last_filter = Some((op, args.clone()));
    }
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_dialog_brightness_contrast(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::BrightnessContrast,
        "painter.adjust.bc",
        "painter.menu.image.adj_bc",
        json!({ "brightness": 0, "contrast": 0 }),
        vec![
            num_spec("brightness", "Brightness", "painter.adjust.brightness", -100.0, 100.0, 1.0),
            num_spec("contrast", "Contrast", "painter.adjust.contrast", -100.0, 100.0, 1.0),
        ],
    )
}

pub fn handle_dialog_levels(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Levels,
        "painter.adjust.levels",
        "painter.menu.image.adj_levels",
        LevelsParams::default().to_json(),
        vec![
            num_spec("black_in", "Black Point", "painter.adjust.black_in", 0.0, 253.0, 1.0),
            num_spec("gamma", "Gamma", "painter.adjust.gamma", 0.1, 9.99, 0.05),
            num_spec("white_in", "White Point", "painter.adjust.white_in", 2.0, 255.0, 1.0),
            num_spec("black_out", "Output Black", "painter.adjust.black_out", 0.0, 255.0, 1.0),
            num_spec("white_out", "Output White", "painter.adjust.white_out", 0.0, 255.0, 1.0),
        ],
    )
}

pub fn handle_dialog_curves(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Curves,
        "painter.adjust.curves",
        "painter.menu.image.adj_curves",
        CurvesParams::default().to_json(),
        vec![],
    )
}

pub fn handle_dialog_hue_saturation(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::HueSaturation,
        "painter.adjust.hsl",
        "painter.menu.image.adj_hsl",
        json!({ "hue": 0, "saturation": 0, "lightness": 0 }),
        vec![
            num_spec("hue", "Hue", "painter.adjust.hue", -180.0, 180.0, 1.0),
            num_spec("saturation", "Saturation", "painter.adjust.saturation", -100.0, 100.0, 1.0),
            num_spec("lightness", "Lightness", "painter.adjust.lightness", -100.0, 100.0, 1.0),
        ],
    )
}

pub fn handle_dialog_vibrance(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Vibrance,
        "painter.adjust.vibrance",
        "painter.menu.image.adj_vibrance",
        json!({ "vibrance": 0, "saturation": 0, "temperature": 0, "tint": 0 }),
        vec![
            num_spec("vibrance", "Vibrance", "painter.adjust.vibrance", -100.0, 100.0, 1.0),
            num_spec("saturation", "Saturation", "painter.adjust.saturation", -100.0, 100.0, 1.0),
            num_spec("temperature", "Temperature", "painter.adjust.temperature", -100.0, 100.0, 1.0),
            num_spec("tint", "Tint", "painter.adjust.tint", -100.0, 100.0, 1.0),
        ],
    )
}

pub fn handle_dialog_exposure(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Exposure,
        "painter.adjust.exposure",
        "painter.menu.image.adj_exposure",
        json!({ "exposure": 0.0, "offset": 0.0, "gamma": 1.0 }),
        vec![
            num_spec("exposure", "Exposure", "painter.adjust.exposure", -20.0, 20.0, 0.05),
            num_spec("offset", "Offset", "painter.adjust.offset", -0.5, 0.5, 0.01),
            num_spec("gamma", "Gamma Correction", "painter.adjust.gamma", 0.01, 9.99, 0.02),
        ],
    )
}

pub fn handle_dialog_color_balance(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::ColorBalance,
        "painter.adjust.colorBalance",
        "painter.menu.image.adj_color_balance",
        json!({
            "shadows_r": 0, "shadows_g": 0, "shadows_b": 0,
            "midtones_r": 0, "midtones_g": 0, "midtones_b": 0,
            "highlights_r": 0, "highlights_g": 0, "highlights_b": 0,
            "preserve_luminosity": true,
        }),
        vec![
            num_spec("midtones_r", "Midtones Cyan-Red", "painter.adjust.cb_mid_r", -100.0, 100.0, 1.0),
            num_spec("midtones_g", "Midtones Magenta-Green", "painter.adjust.cb_mid_g", -100.0, 100.0, 1.0),
            num_spec("midtones_b", "Midtones Yellow-Blue", "painter.adjust.cb_mid_b", -100.0, 100.0, 1.0),
            num_spec("shadows_r", "Shadows Cyan-Red", "painter.adjust.cb_sh_r", -100.0, 100.0, 1.0),
            num_spec("shadows_g", "Shadows Magenta-Green", "painter.adjust.cb_sh_g", -100.0, 100.0, 1.0),
            num_spec("shadows_b", "Shadows Yellow-Blue", "painter.adjust.cb_sh_b", -100.0, 100.0, 1.0),
            num_spec("highlights_r", "Highlights Cyan-Red", "painter.adjust.cb_hi_r", -100.0, 100.0, 1.0),
            num_spec("highlights_g", "Highlights Magenta-Green", "painter.adjust.cb_hi_g", -100.0, 100.0, 1.0),
            num_spec("highlights_b", "Highlights Yellow-Blue", "painter.adjust.cb_hi_b", -100.0, 100.0, 1.0),
            DialogFieldSpec {
                key: "preserve_luminosity".to_string(),
                label: "Preserve Luminosity".to_string(),
                label_key: Some("painter.adjust.preserve_luma".to_string()),
                kind: DialogFieldKind::Toggle,
                disabled: false,
            },
        ],
    )
}

pub fn handle_dialog_posterize(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Posterize,
        "painter.adjust.posterize",
        "painter.menu.image.adj_posterize",
        json!({ "levels": 4 }),
        vec![num_spec("levels", "Levels", "painter.adjust.posterize_levels", 2.0, 255.0, 1.0)],
    )
}

pub fn handle_dialog_threshold(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Threshold,
        "painter.adjust.threshold",
        "painter.menu.image.adj_threshold",
        json!({ "level": 128 }),
        vec![num_spec("level", "Threshold Level", "painter.adjust.threshold_level", 1.0, 255.0, 1.0)],
    )
}

pub fn handle_dialog_gaussian_blur(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::GaussianBlur,
        "painter.filter.blur",
        "painter.menu.filter.blur",
        json!({ "radius": 3.0 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 0.0, 32.0, 0.25)],
    )
}

pub fn handle_dialog_sharpen(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Sharpen,
        "painter.filter.sharpen",
        "painter.menu.filter.sharpen",
        json!({ "amount": 80, "radius": 1.2, "threshold": 0 }),
        vec![
            num_spec("amount", "Amount (%)", "painter.filter.amount", 0.0, 500.0, 5.0),
            num_spec("radius", "Radius (px)", "painter.filter.radius", 0.1, 64.0, 0.1),
            num_spec("threshold", "Threshold", "painter.filter.threshold", 0.0, 255.0, 1.0),
        ],
    )
}

pub fn handle_adjust_brightness_contrast(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::BrightnessContrast, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_levels(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Levels, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_curves(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Curves, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

fn run_auto_levels(session: &mut Session, kind: AutoLevelsKind) -> Result<Value> {
    let mut computed = LevelsParams::default();
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        computed = auto_levels_analyze(surf, size, mask, kind);
        let luts = computed.compile_rgb_luts();
        apply_rgb_luts_surface(surf, size, mask, &luts)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid, "levels": computed.to_json() }))
}

pub fn handle_adjust_auto_tone(session: &mut Session, _args: &Value) -> Result<Value> {
    run_auto_levels(session, AutoLevelsKind::Tone)
}

pub fn handle_adjust_auto_contrast(session: &mut Session, _args: &Value) -> Result<Value> {
    run_auto_levels(session, AutoLevelsKind::Contrast)
}

pub fn handle_adjust_auto_color(session: &mut Session, _args: &Value) -> Result<Value> {
    run_auto_levels(session, AutoLevelsKind::Color)
}

pub fn handle_adjust_hue_saturation(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::HueSaturation, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_vibrance(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Vibrance, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_exposure(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Exposure, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_color_balance(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::ColorBalance, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_posterize(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Posterize, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_threshold(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Threshold, surf, size, mask, args)
    })?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_desaturate(session: &mut Session, _args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, desaturate)?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_adjust_invert(session: &mut Session, _args: &Value) -> Result<Value> {
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        if let Some(ch) = doc.active_alpha_channel_mut() {
            ch.surface.invert_pixels();
            let id = ch.id;
            doc.touch();
            return Ok(json!({ "doc_id": doc.id, "alpha_channel_id": id }));
        }
    }
    let (doc_id, lid) = apply_direct_raster(session, invert)?;
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_filter_gaussian_blur(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::GaussianBlur, surf, size, mask, args)
    })?;
    session.slot_mut::<PainterState>()?.last_filter = Some((ActiveFilterOp::GaussianBlur, args.clone()));
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_filter_sharpen(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, lid) = apply_direct_raster(session, |surf, size, mask| {
        eval_filter_surface(ActiveFilterOp::Sharpen, surf, size, mask, args)
    })?;
    session.slot_mut::<PainterState>()?.last_filter = Some((ActiveFilterOp::Sharpen, args.clone()));
    Ok(json!({ "doc_id": doc_id, "layer_id": lid }))
}

pub fn handle_panel_histogram(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let rgba = flatten_document(doc);
    let hist = RgbHistogram256::from_rgba8(&rgba);
    let bars = hist.normalized_luma_bars(32);
    Ok(json!({
        "sample_count": hist.sample_count,
        "transparent_count": hist.transparent_count,
        "mean_luma": hist.mean_luma,
        "shadow_clip_pct": hist.shadow_clip_pct,
        "highlight_clip_pct": hist.highlight_clip_pct,
        "luma_bars_32": bars,
        "bins_luma": hist.bins_luma,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_painter_engine_core::registry::Install;
    use photon_painter_engine_ui::Rgba8;

    fn boot_test_session() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        Session::from_install(install)
    }

    fn active_surface_clone(session: &mut Session) -> Result<TiledSurface> {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("missing layer".into()))?;
        Ok(doc.raster_surface_mut(lid).map_err(EngineError::Failed)?.clone())
    }

    #[test]
    fn large_canvas_live_preview_uses_proxy_cancel_restores_and_ok_commits_full_res() -> Result<()> {
        let mut session = boot_test_session();
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 1280, "height": 1280, "title": "LargeProxy" }),
        ))?;

        // Paint a high-contrast 200x200 red square on a white background so Gaussian Blur is observable.
        let (orig_surface, size) = {
            let slot = session.slot_mut::<PainterDocumentSlot>()?;
            let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
            let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("missing layer".into()))?;
            let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
            for y in 500..700 {
                for x in 500..700 {
                    surf.write_pixel(x, y, [220, 40, 40, 255]);
                }
            }
            (surf.clone(), doc.size)
        };
        assert_eq!(preview_proxy_scale(size.width, size.height), 2);

        // Open Gaussian Blur modal (initial preview uses 2x proxy) and update radius to 4.0.
        session.execute(CommandInvocation::new("painter.dialog.gaussianBlur", json!({})))?;
        let preview_res = handle_filter_preview(&mut session, &json!({ "radius": 4.0 }))?;
        assert_eq!(preview_res.get("proxy_scale").and_then(Value::as_u64), Some(2));

        // Verify preview blurred the boundary without corrupting interior/exterior uniform pixels.
        let preview_surf = active_surface_clone(&mut session)?;
        assert_eq!(preview_surf.read_pixel(10, 10), [255, 255, 255, 255]);
        assert_eq!(preview_surf.read_pixel(600, 600), [220, 40, 40, 255]);
        let edge_px = preview_surf.read_pixel(500, 600);
        assert!(edge_px[0] > 220 && edge_px[1] > 40 && edge_px[1] < 255, "expected blurred edge, got {edge_px:?}");

        // Cancel dialog -> exact original pixels restored.
        session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        let restored_surf = active_surface_clone(&mut session)?;
        assert_eq!(restored_surf, orig_surface, "Cancel must restore exact pre-filter surface");

        // Re-open, preview, then Commit (OK) -> must match exact full-resolution eval_filter_surface.
        let params = json!({ "radius": 4.0 });
        session.execute(CommandInvocation::new("painter.dialog.gaussianBlur", json!({})))?;
        handle_filter_preview(&mut session, &params)?;
        session.execute(CommandInvocation::new("painter.filter.commit", params.clone()))?;

        let expected_full_res = eval_filter_surface(ActiveFilterOp::GaussianBlur, &orig_surface, size, None, &params);
        let committed_surf = active_surface_clone(&mut session)?;
        assert_eq!(committed_surf, expected_full_res, "OK commit must match exact full-resolution filter output");
        Ok(())
    }

    #[test]
    fn filter_preview_and_commit_record_selection_dirty_rect() -> Result<()> {
        let mut session = boot_test_session();
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 512, "height": 512, "title": "SelDirty" }),
        ))?;

        let sel_bbox = PixelRect::new(64, 64, 192, 192);
        {
            let slot = session.slot_mut::<PainterDocumentSlot>()?;
            let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
            let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("missing layer".into()))?;
            let size = doc.size;
            let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
            *surf = TiledSurface::solid_rect(PixelRect::from_size(size), Rgba8::rgb(100, 100, 100));
            doc.selection = Some(SelectionMask::rect(sel_bbox, size));
        }

        session.execute(CommandInvocation::new("painter.dialog.brightnessContrast", json!({})))?;
        handle_filter_preview(&mut session, &json!({ "brightness": 40, "contrast": 0 }))?;
        {
            let rev = session
                .slot::<PainterDocumentSlot>()?
                .active_doc()
                .ok_or_else(|| EngineError::Failed("missing doc".into()))?
                .revision;
            let ws = session.slot::<PainterState>()?;
            assert_eq!(ws.last_dirty_rect, Some(sel_bbox));
            assert_eq!(ws.last_dirty_revision, rev);
        }

        session.execute(CommandInvocation::new("painter.filter.commit", json!({ "brightness": 40, "contrast": 0 })))?;
        let surf = active_surface_clone(&mut session)?;
        assert_eq!(surf.read_pixel(10, 10), [100, 100, 100, 255]);
        assert!(surf.read_pixel(128, 128)[0] > 100);
        let rev = session
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing doc".into()))?
            .revision;
        let ws = session.slot::<PainterState>()?;
        assert_eq!(ws.last_dirty_rect, Some(sel_bbox));
        assert_eq!(ws.last_dirty_revision, rev);
        Ok(())
    }

    #[test]
    fn phase4_2048_filter_proxy_cached_preview_cancel_commit_and_undo_redo() -> Result<()> {
        let mut session = boot_test_session();
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 2048, "height": 2048, "title": "HugeFilter2048" }),
        ))?;

        session.execute(CommandInvocation::new(
            "painter.tool.fill",
            json!({ "x": 10.0, "y": 10.0, "color": [120, 80, 200, 255] }),
        ))?;
        let orig = active_surface_clone(&mut session)?;

        // 1. GaussianBlur r=32 builds proxy cache once when opening modal and previews fast.
        session.execute(CommandInvocation::new("painter.dialog.gaussianBlur", json!({})))?;
        {
            let ws = session.slot::<PainterState>()?;
            let sess = ws.active_filter.as_ref().ok_or_else(|| EngineError::Failed("missing session".into()))?;
            let cache = sess.proxy_cache.as_ref().ok_or_else(|| EngineError::Failed("expected proxy_cache".into()))?;
            assert!(cache.scale >= 2, "2048px doc must downsample proxy (>= 2x), got {}", cache.scale);
        }
        let prev = handle_filter_preview(&mut session, &json!({ "radius": 32.0 }))?;
        assert!(prev["proxy_scale"].as_u64().unwrap_or(0) >= 2);

        // 1b. With viewport_rect set, GaussianBlur evaluates at crisp 1:1 (`proxy_scale == 1`) inside viewport.
        session.slot_mut::<PainterState>()?.preview_viewport = Some(PixelRect::new(0, 0, 512, 512));
        let vp_prev = handle_filter_preview(&mut session, &json!({ "radius": 8.0 }))?;
        assert_eq!(vp_prev["proxy_scale"].as_u64(), Some(1));
        session.slot_mut::<PainterState>()?.preview_viewport = None;

        // Cancel restores exact original pixels.
        session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        assert_eq!(active_surface_clone(&mut session)?, orig, "Cancel must restore exact 2048x2048 surface");

        // 2. BrightnessContrast LUT + Vibrance + Commit + Undo/Redo.
        session.execute(CommandInvocation::new("painter.dialog.brightnessContrast", json!({})))?;
        handle_filter_preview(&mut session, &json!({ "brightness": 35.0, "contrast": 20.0 }))?;
        session.execute(CommandInvocation::new(
            "painter.filter.commit",
            json!({ "brightness": 35.0, "contrast": 20.0 }),
        ))?;
        let after_commit = active_surface_clone(&mut session)?;
        let expected = eval_filter_surface(
            ActiveFilterOp::BrightnessContrast,
            &orig,
            PixelSize { width: 2048, height: 2048 },
            None,
            &json!({ "brightness": 35.0, "contrast": 20.0 }),
        );
        assert_eq!(after_commit, expected, "OK commit must match exact full-res BrightnessContrast LUT");

        assert!(session.undo().is_ok());
        assert_eq!(active_surface_clone(&mut session)?, orig, "Undo must restore original surface");
        assert!(session.redo().is_ok());
        assert_eq!(active_surface_clone(&mut session)?, after_commit, "Redo must restore committed surface");
        Ok(())
    }

    #[test]
    fn wave1_curves_dialog_per_channel_levels_and_auto_commands_work_headlessly() -> Result<()> {
        let mut session = boot_test_session();
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 16 })))?;
        // Seed a compressed RGB ramp via an undoable command so Session history records the baseline.
        session.execute(CommandInvocation::new(
            "painter.tool.gradient",
            json!({
                "x0": 0.0, "y0": 8.0, "x1": 32.0, "y1": 8.0,
                "stops": [
                    { "pos": 0.0, "color": [40, 50, 60, 255], "midpoint": 0.5 },
                    { "pos": 1.0, "color": [190, 200, 210, 255], "midpoint": 0.5 }
                ]
            }),
        ))?;
        let orig = active_surface_clone(&mut session)?;

        // Curves dialog open -> live preview -> cancel restores original -> reopen & commit -> undo.
        session.execute(CommandInvocation::new("painter.dialog.curves", json!({})))?;
        let curve_args = json!({
            "master": { "points": [[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]], "pencil": false },
            "red": { "points": [[0.0, 0.1], [1.0, 0.9]], "pencil": false },
        });
        handle_filter_preview(&mut session, &curve_args)?;
        assert_ne!(active_surface_clone(&mut session)?, orig);
        session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        assert_eq!(active_surface_clone(&mut session)?, orig);

        session.execute(CommandInvocation::new("painter.dialog.curves", json!({})))?;
        session.execute(CommandInvocation::new("painter.filter.commit", curve_args))?;
        assert_ne!(active_surface_clone(&mut session)?, orig);
        assert!(session.undo().is_ok());
        assert_eq!(active_surface_clone(&mut session)?, orig);

        // Auto Tone / Contrast / Color commands execute & undo cleanly.
        for cmd_id in ["painter.adjust.autoTone", "painter.adjust.autoContrast", "painter.adjust.autoColor"] {
            session.execute(CommandInvocation::new(cmd_id, json!({})))?;
            assert_ne!(active_surface_clone(&mut session)?, orig, "{cmd_id} should stretch compressed range");
            assert!(session.undo().is_ok());
            assert_eq!(active_surface_clone(&mut session)?, orig);
        }
        Ok(())
    }
}
