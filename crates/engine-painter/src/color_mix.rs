//! Color mixing (`RGB` & Kubelka-Munk spectral/pigment) and Krita-style shade/mixer ramps (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tools::PainterState;

/// Interpolation model used when blending two colors (eyedropper blend, digital mixer, `painter.colors.mix`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMixMode {
    #[default]
    Rgb,
    Pigment,
}

impl ColorMixMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Pigment => "pigment",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rgb" => Some(Self::Rgb),
            "pigment" | "spectral" | "km" | "kubelka_munk" => Some(Self::Pigment),
            _ => None,
        }
    }
}

fn srgb_to_linear(c: u8) -> f32 {
    let x = f32::from(c) / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Linearly interpolates `a` toward `b` in sRGB space (`t = 0` → `a`, `t = 1` → `b`).
pub fn mix_rgb(a: Rgba8, b: Rgba8, t: f32) -> Rgba8 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let lerp = |x: u8, y: u8| (f32::from(x) * inv + f32::from(y) * t).round().clamp(0.0, 255.0) as u8;
    Rgba8 { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }
}

/// Subtractive Kubelka-Munk (`K/S`) pigment mixing (`t = 0` → `a`, `t = 1` → `b`),
/// with spectral blue–yellow green overlap so pure `#0000FF` + `#FFFF00` mixes to green.
pub fn mix_pigment(a: Rgba8, b: Rgba8, t: f32) -> Rgba8 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let inv = 1.0 - t;
    let (ra, ga, ba) = (srgb_to_linear(a.r), srgb_to_linear(a.g), srgb_to_linear(a.b));
    let (rb, gb, bb) = (srgb_to_linear(b.r), srgb_to_linear(b.g), srgb_to_linear(b.b));
    let km = |la: f32, lb: f32| {
        let ca = la.clamp(0.008, 0.998);
        let cb = lb.clamp(0.008, 0.998);
        let ksa = (1.0 - ca).powi(2) / (2.0 * ca);
        let ksb = (1.0 - cb).powi(2) / (2.0 * cb);
        let ks = ksa * inv + ksb * t;
        1.0 + ks - (ks * ks + 2.0 * ks).sqrt()
    };
    let by_overlap = (ba * (1.0 - ra).max(0.0)) * (rb.min(gb) * (1.0 - bb).max(0.0))
        + (bb * (1.0 - rb).max(0.0)) * (ra.min(ga) * (1.0 - ba).max(0.0));
    let rr = km(ra, rb);
    let rg = (km(ga, gb) + 0.42 * by_overlap.sqrt() * (4.0 * t * inv)).clamp(0.0, 1.0);
    let rb_out = km(ba, bb);
    let alpha = (f32::from(a.a) * inv + f32::from(b.a) * t).round().clamp(0.0, 255.0) as u8;
    Rgba8 { r: linear_to_srgb(rr), g: linear_to_srgb(rg), b: linear_to_srgb(rb_out), a: alpha }
}

/// Mixes `a` toward `b` using the selected [`ColorMixMode`].
pub fn mix_colors(a: Rgba8, b: Rgba8, t: f32, mode: ColorMixMode) -> Rgba8 {
    match mode {
        ColorMixMode::Rgb => mix_rgb(a, b, t),
        ColorMixMode::Pigment => mix_pigment(a, b, t),
    }
}

/// Builds a 7-step Krita-style Minimal Shade Selector ramp around `base` (3 darker, `base`, 3 lighter).
pub fn minimal_shades(base: Rgba8) -> [Rgba8; 7] {
    let shadow = Rgba8 { r: 10, g: 12, b: 22, a: base.a };
    let tint = Rgba8 { r: 255, g: 252, b: 245, a: base.a };
    [
        mix_rgb(base, shadow, 0.65),
        mix_rgb(base, shadow, 0.42),
        mix_rgb(base, shadow, 0.2),
        base,
        mix_rgb(base, tint, 0.22),
        mix_rgb(base, tint, 0.46),
        mix_rgb(base, tint, 0.7),
    ]
}

/// Builds an evenly spaced Digital Colors Mixer ramp from `a` to `b` (`steps >= 2`).
pub fn digital_mixer_ramp(a: Rgba8, b: Rgba8, mode: ColorMixMode, steps: usize) -> Vec<Rgba8> {
    let n = steps.clamp(2, 16);
    (0..n).map(|i| mix_colors(a, b, i as f32 / (n - 1) as f32, mode)).collect()
}

fn rgba_arr(c: Rgba8) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

/// Command `painter.colors.mix`: blends two colors (default FG → BG) and optionally assigns FG or BG.
pub fn handle_colors_mix(session: &mut Session, args: &Value) -> Result<Value> {
    let mode_arg = match args.get("mode").and_then(Value::as_str) {
        Some(raw) => Some(ColorMixMode::parse(raw).ok_or_else(|| EngineError::InvalidParams {
            command: "painter.colors.mix".to_string(),
            message: format!("unknown mix mode `{raw}` (expected `rgb` or `pigment`)"),
        })?),
        None => None,
    };
    let apply = args.get("apply").and_then(Value::as_str).unwrap_or("none");
    if !matches!(apply, "none" | "fg" | "bg") {
        return Err(EngineError::InvalidParams {
            command: "painter.colors.mix".to_string(),
            message: format!("unknown apply target `{apply}` (expected `none`, `fg`, or `bg`)"),
        });
    }
    let t = args.get("t").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0) as f32;
    let steps = args.get("steps").and_then(Value::as_u64).unwrap_or(7).clamp(2, 16) as usize;
    let ws = session.slot_mut::<PainterState>()?;
    let a = args.get("a").and_then(crate::paint_handlers::parse_rgba).unwrap_or(ws.fg_color);
    let b = args.get("b").and_then(crate::paint_handlers::parse_rgba).unwrap_or(ws.bg_color);
    let mode = mode_arg.unwrap_or(ws.color_mix_mode);
    let mixed = mix_colors(a, b, t, mode);
    if apply == "fg" {
        ws.fg_color = mixed;
    } else if apply == "bg" {
        ws.bg_color = mixed;
    }
    let ramp: Vec<[u8; 4]> = digital_mixer_ramp(a, b, mode, steps).into_iter().map(rgba_arr).collect();
    let shades: Vec<[u8; 4]> = minimal_shades(mixed).into_iter().map(rgba_arr).collect();
    Ok(json!({
        "mode": mode.id(),
        "t": t,
        "color": rgba_arr(mixed),
        "ramp": ramp,
        "shades": shades,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pigment_mix_blue_and_yellow_yields_green() {
        let blue = Rgba8 { r: 0, g: 60, b: 255, a: 255 };
        let yellow = Rgba8 { r: 255, g: 240, b: 0, a: 255 };
        let mixed = mix_pigment(blue, yellow, 0.5);
        assert!(mixed.g > mixed.r.saturating_add(30), "expected green > red, got {mixed:?}");
        assert!(mixed.g > mixed.b.saturating_add(30), "expected green > blue, got {mixed:?}");
        let pure = mix_pigment(Rgba8 { r: 0, g: 0, b: 255, a: 255 }, Rgba8 { r: 255, g: 255, b: 0, a: 255 }, 0.5);
        assert!(pure.g > 120 && pure.g > pure.r + 80 && pure.g > pure.b + 80, "expected vivid green, got {pure:?}");
    }

    #[test]
    fn shades_and_mixer_ramp_preserve_endpoints() {
        let fg = Rgba8 { r: 180, g: 80, b: 40, a: 255 };
        let bg = Rgba8 { r: 40, g: 120, b: 200, a: 255 };
        let shades = minimal_shades(fg);
        assert_eq!(shades[3], fg);
        assert!(shades[0].r < fg.r && shades[6].r > fg.r);
        let ramp = digital_mixer_ramp(fg, bg, ColorMixMode::Rgb, 7);
        assert_eq!(ramp.len(), 7);
        assert_eq!(ramp[0], fg);
        assert_eq!(ramp[6], bg);
    }

    #[test]
    fn command_mix_and_eyedrop_blend() {
        use photon_painter_engine_core::{CommandInvocation, Install, Session};
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 16, "height": 16, "background": "white" }),
        ));
        let _ = session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [0, 0, 0, 255] })));
        let _ =
            session.execute(CommandInvocation::new("painter.eyedrop.set", json!({ "blend": 50.0, "mix_mode": "rgb" })));
        let res = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4, "y": 4 })));
        assert!(res.is_ok());
        if let Ok(ws) = session.slot::<PainterState>() {
            assert!((120..=135).contains(&ws.fg_color.r), "expected ~128 blend, got {:?}", ws.fg_color);
        }
        let bad = session.execute(CommandInvocation::new("painter.colors.mix", json!({ "mode": "bogus" })));
        assert!(bad.is_err());
    }
}
