//! Document ColorMode pixel conversion, CMYK gamut soft-proofing, and channel separation (`L2`, zero GUI).

use photon_painter_engine_ui::Rgba8;

use crate::doc::{ColorMode, LayerKind, LayerNode, PainterDocument};

/// Rec.709 luminance in `0..=255` from sRGB bytes.
#[inline]
#[must_use]
pub fn rgb_luma_u8(r: u8, g: u8, b: u8) -> u8 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round().clamp(0.0, 255.0) as u8
}

/// Converts sRGB `[r, g, b]` into naive CMYK channels `[c, m, y, k]` in `0..=255` (255 = 100% ink).
#[inline]
#[must_use]
pub fn rgb_to_cmyk_u8(r: u8, g: u8, b: u8) -> [u8; 4] {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let k = 1.0 - rf.max(gf).max(bf);
    if k >= 0.9999 {
        return [0, 0, 0, 255];
    }
    let inv = 1.0 - k;
    let c = ((1.0 - rf - k) / inv).clamp(0.0, 1.0);
    let m = ((1.0 - gf - k) / inv).clamp(0.0, 1.0);
    let y = ((1.0 - bf - k) / inv).clamp(0.0, 1.0);
    [(c * 255.0).round() as u8, (m * 255.0).round() as u8, (y * 255.0).round() as u8, (k * 255.0).round() as u8]
}

/// Soft-proofs sRGB `[r, g, b]` into a printable SWOP-like CMYK gamut and back to display sRGB.
///
/// Highly saturated out-of-gamut blues, cyans, and greens are softly desaturated & shifted into
/// printable CMYK ink primaries while neutral grays and whites remain neutral.
#[inline]
#[must_use]
pub fn cmyk_soft_proof_rgb(r: u8, g: u8, b: u8) -> [u8; 3] {
    let [cu, mu, yu, ku] = rgb_to_cmyk_u8(r, g, b);
    let c = f32::from(cu) / 255.0;
    let m = f32::from(mu) / 255.0;
    let y = f32::from(yu) / 255.0;
    let k = f32::from(ku) / 255.0;

    // Printable ink-response matrix (models paper dot-gain & impure cyan/magenta/yellow inks).
    let inv_k = 1.0 - k * 0.94;
    let pr = ((1.0 - c * 0.86 - m * 0.10 - y * 0.02) * inv_k).clamp(0.0, 1.0);
    let pg = ((1.0 - c * 0.22 - m * 0.78 - y * 0.06) * inv_k).clamp(0.0, 1.0);
    let pb = ((1.0 - c * 0.08 - m * 0.26 - y * 0.78) * inv_k).clamp(0.0, 1.0);
    [(pr * 255.0).round() as u8, (pg * 255.0).round() as u8, (pb * 255.0).round() as u8]
}

/// Constrains an incoming RGBA8 color to the active document's [`ColorMode`].
#[inline]
#[must_use]
pub fn constrain_rgba_for_mode(color: Rgba8, mode: ColorMode) -> Rgba8 {
    if color.a == 0 {
        return Rgba8::rgba(0, 0, 0, 0);
    }
    match mode {
        ColorMode::Grayscale8 => {
            let luma = rgb_luma_u8(color.r, color.g, color.b);
            Rgba8::rgba(luma, luma, luma, color.a)
        }
        ColorMode::Cmyk8 => {
            let [r, g, b] = cmyk_soft_proof_rgb(color.r, color.g, color.b);
            Rgba8::rgba(r, g, b, color.a)
        }
        ColorMode::Rgb8 | ColorMode::Rgb16 | ColorMode::Rgb32f => color,
    }
}

/// Constrains a raw straight-RGBA8 pixel slice in place according to `mode`.
pub fn constrain_rgba_slice_in_place(rgba: &mut [u8], mode: ColorMode) {
    if matches!(mode, ColorMode::Rgb8 | ColorMode::Rgb16 | ColorMode::Rgb32f) {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let c = constrain_rgba_for_mode(Rgba8::rgba(px[0], px[1], px[2], px[3]), mode);
        px[0] = c.r;
        px[1] = c.g;
        px[2] = c.b;
        px[3] = c.a;
    }
}

fn convert_layer_rec(layer: &mut LayerNode, mode: ColorMode) {
    layer.effects.drop_shadow.color = constrain_rgba_for_mode(layer.effects.drop_shadow.color, mode);
    layer.effects.inner_shadow.color = constrain_rgba_for_mode(layer.effects.inner_shadow.color, mode);
    layer.effects.stroke.color = constrain_rgba_for_mode(layer.effects.stroke.color, mode);
    layer.effects.color_overlay.color = constrain_rgba_for_mode(layer.effects.color_overlay.color, mode);
    layer.effects.gradient_overlay.start_color =
        constrain_rgba_for_mode(layer.effects.gradient_overlay.start_color, mode);
    layer.effects.gradient_overlay.end_color = constrain_rgba_for_mode(layer.effects.gradient_overlay.end_color, mode);
    layer.effects.outer_glow.color = constrain_rgba_for_mode(layer.effects.outer_glow.color, mode);
    layer.effects.inner_glow.color = constrain_rgba_for_mode(layer.effects.inner_glow.color, mode);
    layer.effects.bevel_emboss.highlight_color =
        constrain_rgba_for_mode(layer.effects.bevel_emboss.highlight_color, mode);
    layer.effects.bevel_emboss.shadow_color = constrain_rgba_for_mode(layer.effects.bevel_emboss.shadow_color, mode);
    match &mut layer.kind {
        LayerKind::Raster(surf) => {
            surf.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::File(f) => {
            f.surface.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::Vector(vec_data) => {
            if let Some(fill) = vec_data.fill_color.as_mut() {
                *fill = constrain_rgba_for_mode(*fill, mode);
            }
            if let Some(stroke) = vec_data.stroke.as_mut() {
                stroke.color = constrain_rgba_for_mode(stroke.color, mode);
            }
            if let Some(grad) = vec_data.fill_gradient.as_mut() {
                for stop in &mut grad.stops {
                    if let crate::gradient::StopColor::Fixed(c) = &mut stop.color {
                        *c = constrain_rgba_for_mode(*c, mode);
                    }
                }
            }
            if let Some(grad) = vec_data.stroke_gradient.as_mut() {
                for stop in &mut grad.stops {
                    if let crate::gradient::StopColor::Fixed(c) = &mut stop.color {
                        *c = constrain_rgba_for_mode(*c, mode);
                    }
                }
            }
            vec_data.cache.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::Text(text_data) => {
            text_data.color = constrain_rgba_for_mode(text_data.color, mode);
            text_data.cache.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::SolidFill { color } => {
            *color = constrain_rgba_for_mode(*color, mode);
        }
        LayerKind::GradientFill(grad) => {
            grad.fg = constrain_rgba_for_mode(grad.fg, mode);
            grad.bg = constrain_rgba_for_mode(grad.bg, mode);
            for stop in &mut grad.stops {
                if let crate::gradient::StopColor::Fixed(c) = &mut stop.color {
                    *c = constrain_rgba_for_mode(*c, mode);
                }
            }
            grad.cache.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::Group { children, .. } => {
            for child in children {
                convert_layer_rec(child, mode);
            }
        }
        LayerKind::Blend(blend) => {
            for child in &mut blend.keys {
                convert_layer_rec(child, mode);
            }
            blend.cache.map_tiles_in_place(|tile| constrain_rgba_slice_in_place(tile, mode));
        }
        LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {}
    }
}

/// Converts `doc` metadata and layer pixel/color data to `target` [`ColorMode`].
pub fn convert_document_to_color_mode(doc: &mut PainterDocument, target: ColorMode) {
    doc.color_mode = target;
    if matches!(target, ColorMode::Grayscale8 | ColorMode::Cmyk8) {
        let bg = constrain_rgba_for_mode(
            Rgba8::rgba(doc.background_rgba[0], doc.background_rgba[1], doc.background_rgba[2], doc.background_rgba[3]),
            target,
        );
        doc.background_rgba = [bg.r, bg.g, bg.b, bg.a];
        for layer in &mut doc.layers {
            convert_layer_rec(layer, target);
        }
    }
    doc.touch();
}
