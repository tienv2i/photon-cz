use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use super::model::{
    ColorModelId, MAX_RECENT_COLORS, ModelValues, is_web_safe, remember_recent, web_safe_channel, web_safe_snap,
};

const SAMPLES: [Rgba8; 8] = [
    Rgba8::rgb(0, 0, 0),
    Rgba8::rgb(255, 255, 255),
    Rgba8::rgb(255, 0, 0),
    Rgba8::rgb(0, 255, 0),
    Rgba8::rgb(0, 0, 255),
    Rgba8::rgb(128, 128, 128),
    Rgba8::rgb(37, 129, 201),
    Rgba8::rgba(210, 75, 40, 96),
];

fn close(a: Rgba8, b: Rgba8, tolerance: u8) -> bool {
    let delta = |x: u8, y: u8| x.abs_diff(y);
    delta(a.r, b.r) <= tolerance && delta(a.g, b.g) <= tolerance && delta(a.b, b.b) <= tolerance && a.a == b.a
}

#[test]
fn every_model_roundtrips_srgb_within_two_levels() {
    for color in SAMPLES {
        for model in ColorModelId::ALL {
            let values = ModelValues::from_rgb(model, color);
            let back = values.to_rgb(color.a);
            assert!(close(color, back, 2), "{}: {:?} -> {:?} -> {:?}", model.as_str(), color, values, back);
        }
    }
}

#[test]
fn model_values_preserve_alpha() {
    for color in SAMPLES {
        for model in ColorModelId::ALL {
            let values = ModelValues::from_rgb(model, color);
            assert_eq!(values.to_rgb(color.a).a, color.a, "{}", model.as_str());
        }
    }
}

#[test]
fn hsb_hue_matches_primary_colors() {
    let [h, s, v] = super::convert::rgb_to_hsb(Rgba8::rgb(255, 0, 0));
    assert!(h.abs() < 0.5 && (s - 1.0).abs() < 1e-3 && (v - 1.0).abs() < 1e-3);
    let [h, _, _] = super::convert::rgb_to_hsb(Rgba8::rgb(0, 255, 0));
    assert!((h - 120.0).abs() < 0.5);
    let [h, _, _] = super::convert::rgb_to_hsb(Rgba8::rgb(0, 0, 255));
    assert!((h - 240.0).abs() < 0.5);
}

#[test]
fn typed_cmyk_inks_survive_serialization_and_conversion() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let values = ModelValues::Cmyk { c: 10.0, m: 20.0, y: 30.0, k: 5.0 };
    let encoded = serde_json::to_value(values)?;
    assert_eq!(encoded, json!({ "model": "cmyk", "c": 10.0, "m": 20.0, "y": 30.0, "k": 5.0 }));
    let decoded: ModelValues = serde_json::from_value(encoded)?;
    assert_eq!(decoded, values);
    assert_eq!(values.model(), ColorModelId::Cmyk);
    assert_eq!(values.channel_count(), 4);
    assert_eq!(decoded.to_rgb(255), super::convert::cmyk_to_rgb([0.1, 0.2, 0.3, 0.05], 255));
    Ok(())
}

#[test]
fn channel_edits_clamp_to_model_bounds() {
    let rgb = ModelValues::Rgb { r: 0.0, g: 0.0, b: 0.0 };
    assert_eq!(rgb.with_channel(0, 300.0), ModelValues::Rgb { r: 255.0, g: 0.0, b: 0.0 });
    assert_eq!(rgb.with_channel(0, -12.0), ModelValues::Rgb { r: 0.0, g: 0.0, b: 0.0 });
    let cmyk = ModelValues::Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 0.0 };
    assert_eq!(cmyk.with_channel(3, 140.0).channels()[3], 100.0);
    assert_eq!(rgb.with_channel(9, 50.0), rgb);
    assert_eq!(rgb.label_keys().len(), 3);
    assert_eq!(cmyk.label_keys().len(), 4);
}

#[test]
fn web_safe_snap_preserves_alpha_and_detects_safe_colors() {
    assert_eq!(web_safe_channel(10), 0);
    assert_eq!(web_safe_channel(25), 0);
    assert_eq!(web_safe_channel(26), 51);
    assert_eq!(web_safe_channel(255), 255);
    let snapped = web_safe_snap(Rgba8::rgba(10, 247, 130, 96));
    assert_eq!(snapped, Rgba8::rgba(0, 255, 153, 96));
    assert!(is_web_safe(snapped));
    assert!(!is_web_safe(Rgba8::rgb(1, 51, 102)));
}

#[test]
fn gamut_warning_fires_only_for_unrepresentable_native_values() {
    assert!(!ModelValues::Lab { l: 50.0, a: 0.0, b: 0.0 }.is_out_of_gamut());
    assert!(ModelValues::Lab { l: 50.0, a: 200.0, b: 200.0 }.is_out_of_gamut());
    assert!(!ModelValues::Oklch { l: 50.0, c: 0.05, h: 30.0 }.is_out_of_gamut());
    assert!(ModelValues::Oklch { l: 50.0, c: 0.5, h: 30.0 }.is_out_of_gamut());
    assert!(!ModelValues::from_rgb(ColorModelId::Cmyk, Rgba8::rgb(37, 129, 201)).is_out_of_gamut());
}

#[test]
fn recent_colors_are_newest_first_deduplicated_and_capped() {
    let mut recent = Vec::new();
    remember_recent(&mut recent, Rgba8::rgb(1, 2, 3));
    remember_recent(&mut recent, Rgba8::rgb(4, 5, 6));
    remember_recent(&mut recent, Rgba8::rgb(1, 2, 3));
    assert_eq!(recent, vec![Rgba8::rgb(1, 2, 3), Rgba8::rgb(4, 5, 6)]);
    for i in 0u8..30 {
        remember_recent(&mut recent, Rgba8::rgb(i, 0, 0));
    }
    assert_eq!(recent.len(), MAX_RECENT_COLORS);
    assert_eq!(recent.first(), Some(&Rgba8::rgb(29, 0, 0)));
    assert_eq!(recent.last(), Some(&Rgba8::rgb(15, 0, 0)));
}
