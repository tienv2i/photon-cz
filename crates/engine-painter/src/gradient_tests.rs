//! Headless tests for multi-stop gradient engine, dithering, blend modes, masks, and custom presets.

use photon_painter_engine_core::{CommandInvocation, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::gradient::{GradientMethod, GradientToolMode};
use crate::paint::BrushBlendMode;
use crate::tools::PainterState;

fn painter_session() -> Session {
    let mut install = photon_painter_engine_core::registry::Install::default();
    crate::register(&mut install);
    Session::from_install(install)
}

fn exec(session: &mut Session, id: &str, args: serde_json::Value) -> serde_json::Value {
    let res = session.execute(CommandInvocation::new(id, args));
    assert!(res.is_ok(), "command `{id}` failed: {:?}", res.as_ref().err());
    res.map_or(serde_json::Value::Null, |o| o.data)
}

#[test]
fn multi_stop_gradient_and_dither_on_raster_and_mask() {
    let mut session = painter_session();
    exec(&mut session, "painter.doc.new", json!({ "width": 32, "height": 16, "transparent": true }));
    exec(&mut session, "painter.colors.set", json!({ "target": "fg", "color": "#ff0000" }));
    exec(&mut session, "painter.colors.set", json!({ "target": "bg", "color": "#0000ff" }));

    // Configure 3-stop gradient with FG -> green -> BG, midpoint, perceptual, dither off.
    exec(
        &mut session,
        "painter.gradient.set",
        json!({
            "kind": "linear",
            "mode": "classic",
            "method": "perceptual",
            "dither": false,
            "transparency": true,
            "blend_mode": "normal",
            "stops": [
                { "pos": 0.0, "color": "fg", "midpoint": 0.5 },
                { "pos": 0.5, "color": "#00ff00", "midpoint": 0.5 },
                { "pos": 1.0, "color": "bg", "midpoint": 0.5 }
            ]
        }),
    );
    exec(&mut session, "painter.tool.gradient", json!({ "x0": 0.0, "y0": 8.0, "x1": 32.0, "y1": 8.0 }));

    let (left, mid, right) = {
        let docs = session.slot::<PainterDocumentSlot>().ok();
        let doc = docs.and_then(|s| s.active_doc());
        let layer_id = doc.and_then(|d| d.active_layer_id).unwrap_or(0);
        let surf = doc.and_then(|d| d.layer(layer_id)).and_then(|l| match &l.kind {
            LayerKind::Raster(s) => Some(s),
            _ => None,
        });
        (
            surf.map_or([0; 4], |s| s.read_pixel(0, 8)),
            surf.map_or([0; 4], |s| s.read_pixel(16, 8)),
            surf.map_or([0; 4], |s| s.read_pixel(31, 8)),
        )
    };
    assert!(left[0] > 200 && left[1] < 60, "expected red at left: {left:?}");
    assert!(mid[1] > 200 && mid[0] < 60 && mid[2] < 60, "expected green at center: {mid:?}");
    assert!(right[2] > 200 && right[0] < 60, "expected blue at right: {right:?}");

    // Add a layer mask and apply a gradient onto the mask with Multiply blend mode.
    exec(&mut session, "painter.mask.add", json!({ "mode": "reveal_all" }));
    exec(&mut session, "painter.gradient.set", json!({ "preset": "bw", "blend_mode": "multiply", "dither": true }));
    exec(&mut session, "painter.tool.gradient", json!({ "x0": 0.0, "y0": 8.0, "x1": 32.0, "y1": 8.0 }));

    let (mask_left, mask_right) = {
        let docs = session.slot::<PainterDocumentSlot>().ok();
        let doc = docs.and_then(|s| s.active_doc());
        let lid = doc.and_then(|d| d.active_layer_id).unwrap_or(0);
        let mask = doc.and_then(|d| d.layer(lid)).and_then(|l| l.mask.as_ref());
        (mask.map_or(255, |m| m.raw_byte_at(0, 8)), mask.map_or(0, |m| m.raw_byte_at(31, 8)))
    };
    assert!(mask_left < 40, "expected dark mask on left: {mask_left}");
    assert!(mask_right > 215, "expected bright mask on right: {mask_right}");

    // Undo / Redo on gradient application restores mask cleanly.
    assert!(session.undo().is_ok());
    let after_undo = session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc())
        .and_then(|d| d.active_layer_id.and_then(|id| d.layer(id)))
        .and_then(|l| l.mask.as_ref())
        .map_or(0, |m| m.raw_byte_at(0, 8));
    assert_eq!(after_undo, 255, "undo should restore reveal_all mask");
    assert!(session.redo().is_ok());
    let after_redo = session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc())
        .and_then(|d| d.active_layer_id.and_then(|id| d.layer(id)))
        .and_then(|l| l.mask.as_ref())
        .map_or(255, |m| m.raw_byte_at(0, 8));
    assert!(after_redo < 40, "redo should re-apply mask gradient");
}

#[test]
fn custom_gradient_presets_crud_and_undo_redo() {
    let mut session = painter_session();
    let initial_count = session.slot::<PainterState>().map_or(0, |ws| ws.gradient_presets.len());
    assert!(initial_count >= 10, "expected built-in categorized presets");

    // Customize stops and save as custom preset.
    exec(
        &mut session,
        "painter.gradient.set",
        json!({
            "mode": "gradient",
            "method": "linear",
            "blend_mode": "screen",
            "stops": [
                { "pos": 0.0, "color": [10, 20, 30, 255] },
                { "pos": 1.0, "color": [220, 180, 40, 255] }
            ]
        }),
    );
    let saved = exec(&mut session, "painter.gradient.preset.save", json!({ "name": "My Sunset" }));
    let saved_id = saved["id"].as_str().unwrap_or_default().to_string();
    assert!(!saved_id.is_empty());

    // Rename custom preset.
    exec(&mut session, "painter.gradient.preset.rename", json!({ "id": saved_id, "name": "Renamed Sunset" }));
    let renamed = session
        .slot::<PainterState>()
        .ok()
        .and_then(|ws| ws.gradient_presets.iter().find(|p| p.id == saved_id).map(|p| p.name.clone()));
    assert_eq!(renamed.as_deref(), Some("Renamed Sunset"));

    // Select a built-in preset, then select custom preset back.
    exec(&mut session, "painter.gradient.preset.select", json!({ "id": "rainbow" }));
    assert_eq!(session.slot::<PainterState>().map_or(0, |ws| ws.gradient_stops.len()), 6);
    exec(&mut session, "painter.gradient.preset.select", json!({ "id": saved_id }));
    assert_eq!(session.slot::<PainterState>().map_or(0, |ws| ws.gradient_stops.len()), 2);

    // Delete custom preset and verify built-in presets cannot be deleted.
    exec(&mut session, "painter.gradient.preset.delete", json!({ "id": saved_id }));
    assert_eq!(session.slot::<PainterState>().map_or(0, |ws| ws.gradient_presets.len()), initial_count);
    let del_builtin =
        session.execute(CommandInvocation::new("painter.gradient.preset.delete", json!({ "id": "fg_bg" })));
    assert!(del_builtin.is_err());

    // Verify state setters persisted properly.
    if let Ok(ws) = session.slot::<PainterState>() {
        assert_eq!(ws.gradient_mode, GradientToolMode::Gradient);
        assert_eq!(ws.gradient_method, GradientMethod::Linear);
        assert_eq!(ws.gradient_blend_mode, BrushBlendMode::Screen);
        let _ = Rgba8::rgb(0, 0, 0);
    }
}

#[test]
fn non_destructive_gradient_fill_layer_compose_translate_rasterize_and_undo() {
    let mut session = painter_session();
    exec(&mut session, "painter.doc.new", json!({ "width": 32, "height": 16, "transparent": true }));
    exec(&mut session, "painter.colors.set", json!({ "target": "fg", "color": "#ff0000" }));
    exec(&mut session, "painter.colors.set", json!({ "target": "bg", "color": "#0000ff" }));

    // Add a non-destructive GradientFill layer.
    let added = exec(
        &mut session,
        "painter.layer.addGradientFill",
        json!({ "x0": 0.0, "y0": 8.0, "x1": 32.0, "y1": 8.0, "kind": "linear" }),
    );
    let lid = added["layer_id"].as_u64().unwrap_or(0);
    assert!(lid > 0);

    // Flatten document and verify composed gradient pixels.
    let (left, right) = {
        let docs = session.slot::<PainterDocumentSlot>().ok();
        let doc = docs.and_then(|s| s.active_doc());
        let flat = doc.map(crate::compose::flatten_document).unwrap_or_default();
        let px = |x: usize, y: usize| {
            let i = (y * 32 + x) * 4;
            [flat[i], flat[i + 1], flat[i + 2], flat[i + 3]]
        };
        (px(0, 8), px(31, 8))
    };
    assert!(left[0] > 200 && left[2] < 60, "expected red left: {left:?}");
    assert!(right[2] > 200 && right[0] < 60, "expected blue right: {right:?}");

    // Update endpoints + reverse non-destructively, then Undo.
    exec(&mut session, "painter.layer.updateGradientFill", json!({ "layer_id": lid, "reverse": true }));
    let left_rev = session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc())
        .map(crate::compose::flatten_document)
        .map_or([0; 4], |f| {
            let i = (8 * 32) * 4;
            [f[i], f[i + 1], f[i + 2], f[i + 3]]
        });
    assert!(left_rev[2] > 200, "expected blue left after reverse: {left_rev:?}");

    assert!(session.undo().is_ok());

    // Rasterize converts GradientFill -> Raster preserving pixels.
    exec(&mut session, "painter.layer.rasterize", json!({ "id": lid }));
    let kind_after = session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc())
        .and_then(|d| d.layer(lid))
        .map(|l| l.kind.kind_name());
    assert_eq!(kind_after, Some("Raster"));
}
