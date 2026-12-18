use super::{IMAGE, Material, SET, StampImage};
use crate::{
    PainterState, PainterTool, PixelSize, TiledSurface,
    paint::{ActiveStrokeSession, BrushParams, StrokePoint},
};
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session, registry::Install};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, args: Value) -> Result<Value> {
    Ok(s.execute(CommandInvocation::new(id, args))?.data)
}
fn session() -> Result<Session> {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    let mut s = Session::from_install(install);
    run(&mut s, "painter.doc.new", json!({"width":512,"height":128,"transparent":true}))?;
    run(&mut s, "painter.layer.add", json!({"name":"Ink"}))?;
    Ok(s)
}
fn paint(material: Material, size: u32) -> (TiledSurface, ActiveStrokeSession) {
    let p = BrushParams { size: 32.0, hardness: 1.0, pressure_size: false, smoothing: 0.0, ..Default::default() };
    let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, p, PixelSize::new(size, size), None);
    stroke.material = material;
    let mut surface = TiledSurface::empty();
    stroke.push_points(&[StrokePoint::from_stylus(256.0, 80.0, 0.5, 0.0, 0.0)], &mut surface);
    stroke.finish(&mut surface);
    (surface, stroke)
}
#[test]
fn image_stamps_keep_color_alpha_and_sparse_tile_bounds() {
    let im = StampImage {
        width: 2,
        height: 2,
        color: true,
        rgba: [255, 0, 0, 255, 0, 0, 255, 128, 0, 0, 0, 0, 0, 255, 0, 255].to_vec(),
    };
    let m = Material { tip: Some(Arc::new(im)), ..Default::default() };
    let (small, stroke) = paint(m.clone(), 512);
    let (large, huge) = paint(m, 100_000);
    assert_eq!(small, large);
    assert_eq!(stroke.dirty_bounds, huge.dirty_bounds);
    assert!(huge.dirty_bounds.width() <= 36 && huge.dirty_bounds.height() <= 36);
    assert_eq!(large.tile_count(), 2);
    assert_eq!(large.read_pixel(255, 75), [255, 0, 0, 255]);
    assert_eq!(large.read_pixel(256, 75), [0, 0, 255, 128]);
    assert_eq!(large.read_pixel(255, 85)[3], 0);
    assert_eq!(large.read_pixel(256, 85), [0, 255, 0, 255]);
}
#[test]
fn texture_repeats_across_tile_seam_and_wet_and_dual_change_coverage() {
    let im = StampImage { width: 2, height: 1, color: false, rgba: vec![0, 0, 0, 255, 255, 255, 255, 255] };
    let (tex, _) = paint(Material { texture: 1.0, pattern: Some(Arc::new(im)), ..Default::default() }, 512);
    for x in 246..266 {
        assert_eq!(tex.read_pixel(x, 80)[3], if x % 2 == 0 { 255 } else { 0 })
    }
    let (wet, _) = paint(Material { wet: 1.0, ..Default::default() }, 512);
    assert!(wet.read_pixel(270, 80)[3] > wet.read_pixel(256, 80)[3]);
    let (dual, _) = paint(Material { dual: 1.0, ..Default::default() }, 512);
    assert_eq!(dual.read_pixel(242, 80)[3], 0);
    assert_eq!(dual.read_pixel(256, 80)[3], 255);
}
#[test]
fn pressure_remapping_only_affects_selected_attributes_and_validates_atomically() -> Result<()> {
    let mut s = session()?;
    for (attr, amount) in [("size", 0.5), ("opacity", 0.6), ("flow", 0.4), ("spacing", 0.25)] {
        run(&mut s, SET, json!({"attribute":attr,"curve":[0,0,amount,1,1]}))?;
    }
    let mat = s.slot::<PainterState>()?.material.clone();
    let point = StrokePoint::from_stylus(0.0, 0.0, 0.5, 0.0, 0.0);
    assert_eq!(mat.response(point, &BrushParams::default()), [0.5, 0.4, 0.6]);
    assert_eq!(mat.spacing(point, 8.0), 2.0);
    assert_eq!(mat.response(StrokePoint::default(), &BrushParams::default()), [1.0; 3]);
    let (surface, _) = paint(mat.clone(), 512);
    assert_eq!(surface.read_pixel(266, 80)[3], 0);
    assert_eq!(surface.read_pixel(256, 80)[3], 61);
    for args in [
        json!({"wet":0.6,"dual":2}),
        json!({"attribute":"bad","curve":null}),
        json!({"curve":[1]}),
        json!({"texture":false}),
        json!({"wet":1,"other":3}),
    ] {
        assert!(matches!(run(&mut s, SET, args), Err(EngineError::InvalidParams { .. })));
        assert_eq!(s.slot::<PainterState>()?.material, mat);
    }
    run(&mut s, SET, json!({"attribute":"size","curve":null}))?;
    assert_eq!(s.slot::<PainterState>()?.material.curves[0], None);
    Ok(())
}
#[test]
fn png_import_sample_scratch_and_preset_state_are_shared() -> Result<()> {
    let mut s = session()?;
    let path = std::env::temp_dir().join(format!("photon-brush-{}.png", std::process::id()));
    photon_painter_codecs::save_rgba8_png(&path, 2, 1, &[0, 0, 0, 255, 255, 255, 255, 255])?;
    let result = run(&mut s, IMAGE, json!({"target":"tip","source":"png","path":path,"mode":"grayscale"}));
    let _ = std::fs::remove_file(path);
    assert_eq!(result?["tip"]["width"], 2);
    let stroke = json!({"action":"stroke","points":[[216,32,1]]});
    let pad = "painter.brush.scratchpad";
    let a = run(&mut s, pad, stroke.clone())?;
    run(&mut s, "painter.brushes.tweaks", json!({"action":"save"}))?;
    run(&mut s, "painter.brushes.select", json!({"id":"fine_ink"}))?;
    assert!(s.slot::<PainterState>()?.material.tip.is_none());
    run(&mut s, "painter.brushes.select", json!({"id":"hard_round"}))?;
    assert!(s.slot::<PainterState>()?.material.tip.is_some());
    run(&mut s, IMAGE, json!({"source":"clear","target":"tip"}))?;
    run(&mut s, pad, json!({"action":"clear"}))?;
    assert_ne!(a["hash"], run(&mut s, pad, stroke)?["hash"]);
    run(&mut s, "painter.stroke.apply", json!({"points":[[256,64,1]]}))?;
    let b = run(&mut s, IMAGE, json!({"target":"tip","source":"sample","mode":"rgba"}))?;
    assert_eq!(b["tip"]["width"], 256);
    assert_eq!(b["tip"]["color"], true);
    Ok(())
}

#[test]
fn overlapping_wash_preserves_the_rim_and_pressure_spacing_survives_event_splits() {
    let p = BrushParams {
        size: 32.0,
        hardness: 1.0,
        pressure_size: false,
        smoothing: 0.0,
        spacing: 0.09,
        stabilizer_mode: crate::stabilizer::StabilizerMode::None,
        ..Default::default()
    };
    let draw = |split: bool| {
        let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, p, PixelSize::new(512, 128), None);
        stroke.material.wet = 1.0;
        stroke.material.curves[3] = Some([0.25, 0.5, 0.75, 0.875, 1.0]);
        let mut output = TiledSurface::empty();
        for i in 0..=16 {
            if split || i == 0 || i == 16 {
                stroke.push_points(
                    &[StrokePoint::from_stylus(192.0 + 8.0 * i as f64, 64.0, i as f32 / 16.0, 0.0, 0.0)],
                    &mut output,
                );
            }
        }
        stroke.finish(&mut output);
        assert!(output.read_pixel(256, 78)[3] > output.read_pixel(256, 64)[3]);
        (stroke.dab_count, output)
    };
    assert_eq!(draw(true), draw(false));
}

#[test]
fn prepared_png_is_consumed_once_and_invalid_options_leave_the_tip_unchanged() -> Result<()> {
    let mut s = session()?;
    let path = std::env::temp_dir().join(format!("photon-prepared-{}.png", std::process::id()));
    photon_painter_codecs::save_rgba8_png(&path, 1, 1, &[24, 90, 132, 255])?;
    *s.slot_mut::<super::PreparedPng>()? = super::PreparedPng::decode(path.clone());
    let _ = std::fs::remove_file(&path);
    let args = json!({"source":"png","path":path,"mode":"rgba","target":"tip"});
    run(&mut s, IMAGE, args.clone())?;
    let m = s.slot::<PainterState>()?.material.clone();
    for bad in [
        args,
        json!({"source":"unknown","target":"tip"}),
        json!({"source":"sample","target":"pattern","mode":"rgba"}),
        json!({"source":"clear","target":"tip","mode":null}),
    ] {
        assert!(matches!(run(&mut s, IMAGE, bad), Err(EngineError::InvalidParams { .. })));
        assert_eq!(s.slot::<PainterState>()?.material, m);
    }
    let preview = super::BrushPreview::new(s.slot::<PainterState>()?);
    assert!(preview.render().as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    Ok(())
}

#[test]
fn preview_matches_finished_raster_through_the_last_dab() -> Result<()> {
    let mut s = session()?;
    let points: Vec<_> = (0..=80)
        .map(|i| {
            let t = i as f64 / 80.0;
            [20.0 + 392.0 * t, 32.0 + 12.0 * (t * std::f64::consts::TAU).sin()]
        })
        .collect();
    for (start, end, spacing) in [(0, 100, 0.05), (0, 200, 0.01), (100, 0, 0.05), (80, 125, 0.05), (0, 0, 0.05)] {
        run(
            &mut s,
            "painter.brush.set",
            json!({"size":24,"spacing":spacing,"taper_start":start,"taper_end":end,"taper_tip_size":0.05,"taper_enabled":true,"stabilizer_mode":"none"}),
        )?;
        let preview = super::BrushPreview::new(s.slot::<PainterState>()?).render();
        run(&mut s, "painter.brush.scratchpad", json!({"action":"clear"}))?;
        run(&mut s, "painter.brush.scratchpad", json!({"action":"stroke","points":points}))?;
        let expected = s.slot::<crate::scratchpad::Scratchpad>()?.surface.to_rgba8(432, 64);
        assert!(preview == expected, "preview differs at {start}/{end}, spacing {spacing}");
        let thickness = |x: usize| (0..64).filter(|y| preview[(y * 432 + x) * 4 + 3] > 32).count();
        assert!(thickness(407) > 0);
        assert_eq!(thickness(407) < thickness(216) / 2, end > 0);
        assert_eq!(thickness(25) < thickness(216) / 2, start > 0);
    }
    Ok(())
}
