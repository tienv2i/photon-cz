use serde_json::json;

use super::{
    AutoLevelsKind, CurvesChannel, CurvesParams, LevelsChannel, LevelsParams, ToneEyedropper, apply_curves_eyedropper,
    apply_levels_eyedropper, auto_levels_analyze, build_natural_curve_lut, build_pencil_curve_lut,
    builtin_curve_presets, levels_channel_lut, levels_gamma, smooth_pencil_curve,
};
use crate::geom::PixelSize;
use crate::surface::TiledSurface;

#[test]
fn levels_gamma_shadow_toe_is_smooth_monotonic_and_finite() {
    assert!((levels_gamma(0.0, 2.0) - 0.0).abs() < 1e-6);
    assert!((levels_gamma(1.0, 2.0) - 1.0).abs() < 1e-6);
    assert!(levels_gamma(0.01, 2.0) < 0.01f32.powf(0.5), "shadow toe softens slope near black");
    // Near g = 1.0001 must stay finite and not NaN.
    for g in [0.1, 0.67, 1.0, 1.0001, 1.3, 2.0, 5.0] {
        let mut prev = -1.0f32;
        for i in 0..=255 {
            let y = levels_gamma(i as f32 / 255.0, g);
            assert!(y.is_finite() && (0.0..=1.0).contains(&y), "non-finite at g={g}, i={i}");
            assert!(y + 1e-5 >= prev, "non-monotonic at g={g}, i={i}");
            prev = y;
        }
    }
}

#[test]
fn per_channel_levels_applies_channel_before_master_and_parses_legacy_json() {
    let legacy = LevelsParams::from_json(&json!({ "black_in": 20, "gamma": 1.5, "white_in": 230 }));
    assert_eq!(legacy.master.in_black, 20.0);
    assert_eq!(legacy.master.in_white, 230.0);
    assert!(legacy.red.is_identity());

    let per_ch = LevelsParams {
        master: LevelsChannel { out_black: 50.0, out_white: 200.0, ..LevelsChannel::default() },
        red: LevelsChannel { in_black: 0.0, in_white: 128.0, ..LevelsChannel::default() },
        green: LevelsChannel::default(),
        blue: LevelsChannel::default(),
    };
    let luts = per_ch.compile_rgb_luts();
    // Red channel stretches 128 -> 255 first, then master maps 255 -> 200.
    assert_eq!(luts[0][128], 200);
    // Green channel leaves 128 at ~128, then master maps ~128 -> ~125.
    assert!((i32::from(luts[1][128]) - 125).abs() <= 2);
    // Identity channel produces identity LUT.
    let ident = levels_channel_lut(LevelsChannel::default());
    assert_eq!(ident[0], 0);
    assert_eq!(ident[128], 128);
    assert_eq!(ident[255], 255);
}

#[test]
fn natural_spline_pencil_and_smooth_curves_work_per_channel() {
    let s_curve = build_natural_curve_lut(&[[0.0, 0.0], [0.25, 0.15], [0.75, 0.85], [1.0, 1.0]]);
    assert_eq!(s_curve[0], 0);
    assert_eq!(s_curve[255], 255);
    assert!(s_curve[64] < 64, "shadow pulled down");
    assert!(s_curve[192] > 192, "highlight lifted");

    let pencil = build_pencil_curve_lut(&[[0.0, 0.0], [0.5, 0.8], [1.0, 1.0]]);
    // Piecewise linear: at 0.25 (64), output is ~0.40 (~102).
    assert!((i32::from(pencil[64]) - 102).abs() <= 2);

    let jagged = vec![[0.0, 0.0], [0.25, 0.9], [0.5, 0.1], [0.75, 0.9], [1.0, 1.0]];
    let smoothed = smooth_pencil_curve(&jagged);
    assert!(smoothed[2][1] > 0.1 && smoothed[1][1] < 0.9, "smoothing damps spikes");

    let params = CurvesParams {
        master: CurvesChannel { points: vec![[0.0, 0.0], [1.0, 1.0]], pencil: false },
        red: CurvesChannel { points: vec![[0.0, 1.0], [1.0, 0.0]], pencil: false },
        green: CurvesChannel::default(),
        blue: CurvesChannel::default(),
    };
    let luts = params.compile_rgb_luts();
    assert_eq!(luts[0][0], 255);
    assert_eq!(luts[0][255], 0);
    assert_eq!(luts[1][128], 128);
}

#[test]
fn auto_levels_and_eyedroppers_calibrate_channels_and_skip_transparent() {
    let mut surf = TiledSurface::empty();
    let size = PixelSize { width: 32, height: 16 };
    // Half transparent (must be ignored), half opaque with compressed range R:40..200, G:60..220, B:50..210.
    for y in 0..16 {
        for x in 0..16 {
            let t = x as u8;
            surf.write_pixel(x, y, [40 + t * 10, 60 + t * 10, 50 + t * 10, 255]);
        }
    }
    let tone = auto_levels_analyze(&surf, size, None, AutoLevelsKind::Tone);
    assert!((tone.red.in_black - 40.0).abs() <= 1.0 && (tone.red.in_white - 190.0).abs() <= 1.0);
    assert!((tone.green.in_black - 60.0).abs() <= 1.0 && (tone.green.in_white - 210.0).abs() <= 1.0);

    let contrast = auto_levels_analyze(&surf, size, None, AutoLevelsKind::Contrast);
    assert!((contrast.master.in_black - 40.0).abs() <= 1.0 && (contrast.master.in_white - 210.0).abs() <= 1.0);

    let color = auto_levels_analyze(&surf, size, None, AutoLevelsKind::Color);
    assert!(color.red.gamma > 0.25 && color.green.gamma > 0.25 && color.blue.gamma > 0.25);

    let mut lp = LevelsParams::default();
    apply_levels_eyedropper(&mut lp, ToneEyedropper::Black, [20, 30, 40]);
    apply_levels_eyedropper(&mut lp, ToneEyedropper::White, [220, 230, 240]);
    apply_levels_eyedropper(&mut lp, ToneEyedropper::Gray, [100, 140, 120]);
    assert_eq!(lp.red.in_black, 20.0);
    assert_eq!(lp.blue.in_white, 240.0);
    assert!(lp.red.gamma > 1.0 && lp.green.gamma < 1.0, "gray eyedropper neutralizes cast");

    let mut cp = CurvesParams::default();
    apply_curves_eyedropper(&mut cp, ToneEyedropper::Black, [25, 25, 25]);
    apply_curves_eyedropper(&mut cp, ToneEyedropper::White, [230, 230, 230]);
    apply_curves_eyedropper(&mut cp, ToneEyedropper::Gray, [100, 140, 120]);
    assert!(cp.red.points.len() >= 3);
}

#[test]
fn builtin_curve_presets_compile_valid_luts() {
    let presets = builtin_curve_presets();
    assert!(presets.len() >= 8);
    let neg = presets.iter().find(|p| p.id == "negative").map(|p| p.params.compile_rgb_luts());
    assert!(neg.is_some());
    if let Some(luts) = neg {
        assert_eq!(luts[0][0], 255);
        assert_eq!(luts[0][255], 0);
    }
}
