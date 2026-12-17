//! Headless `L2` regression tests for Wave 4 (PhotoCraft `v0.24.6..965b4970a0` bugfix sync):
//! - Spot Healing feathered selection blending (`#8975`)
//! - Marquee Copy/Paste padding & smaller-canvas visibility (`#12522`, `#24334`)
//! - OpenRaster (`.ora`) lossy-save dirty flag (`#24675`)
//! - Upscaled rotated Type Free Transform crisp glyph rasterization (`#5901`)

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::io::ora_export_is_lossy;
use crate::selection::SelectionMask;
use crate::transform::{TransformParams, transform_text_data};

fn boot_painter() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

#[test]
fn spot_healing_blends_smoothly_across_feathered_selection_edges() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    // Fill green background, paint a small red blemish at [28..36]x[28..36], and build a feathered selection.
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        for y in 0..64 {
            for x in 0..64 {
                surf.write_pixel(x, y, [40, 180, 40, 255]);
            }
        }
        for y in 28..36 {
            for x in 28..36 {
                surf.write_pixel(x, y, [220, 30, 30, 255]);
            }
        }
        // Left edge unselected (x < 30), soft-feathered strip (x in 30..33, cov=128), fully selected (x >= 33, cov=255).
        let mut mask = SelectionMask::empty();
        for y in 20..44 {
            for x in 30..33 {
                mask.write_byte(x, y, 128);
            }
            for x in 33..48 {
                mask.write_byte(x, y, 255);
            }
        }
        doc.selection = Some(mask);
    }

    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 24.0, "hardness": 100.0, "opacity": 100.0 }),
    ))?;
    session
        .execute(CommandInvocation::new("painter.retouch.options.set", json!({ "heal_mode": "proximity_match" })))?;
    session.execute(CommandInvocation::new(
        "painter.retouch.begin",
        json!({ "x": 34.0, "y": 32.0, "tool": "spot_healing" }),
    ))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let Some(LayerKind::Raster(surf)) = doc.active_layer().map(|l| &l.kind) else {
        return Err(EngineError::Failed("expected raster".into()));
    };
    let unselected = surf.read_pixel(29, 32);
    let feathered = surf.read_pixel(31, 32);
    let selected = surf.read_pixel(34, 32);
    assert_eq!(unselected, [220, 30, 30, 255], "unselected pixel must remain untouched");
    assert!(selected[1] > 100, "fully selected blemish pixel must heal toward green, got {selected:?}");
    assert!(
        feathered[0] > selected[0] && feathered[0] < unselected[0],
        "feathered edge must blend smoothly between original ({unselected:?}) and healed ({selected:?}), got {feathered:?}"
    );
    Ok(())
}

#[test]
fn marquee_copy_preserves_padding_and_paste_onto_smaller_canvas_stays_visible() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Paint" })))?;
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        for y in 10..30 {
            for x in 10..30 {
                surf.write_pixel(x, y, [240, 80, 20, 255]);
            }
        }
    }
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 0.0, "y0": 0.0, "x1": 180.0, "y1": 180.0 }),
    ))?;
    let copied = session.execute(CommandInvocation::new("painter.edit.copy", json!({})))?;
    assert_eq!(copied.data["width"], json!(180));
    assert_eq!(copied.data["height"], json!(180));

    // Create a smaller 64x64 document and paste: painted 20x20 square must land inside [0..64)x[0..64).
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 64, "height": 64, "background": [0, 0, 0, 0] }),
    ))?;
    session.execute(CommandInvocation::new("painter.edit.paste", json!({})))?;

    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let Some(LayerKind::Raster(surf)) = doc.active_layer().map(|l| &l.kind) else {
        return Err(EngineError::Failed("expected pasted raster".into()));
    };
    let center_px = surf.read_pixel(32, 32);
    assert_eq!(center_px, [240, 80, 20, 255], "painted pixels must be centered and visible on smaller canvas");
    Ok(())
}

#[test]
fn ora_export_keeps_dirty_flag_when_lossy_and_clears_when_lossless() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        doc.touch();
        assert!(!ora_export_is_lossy(doc));
    }
    let tmp_lossless = std::env::temp_dir().join("photon_painter_wave4_lossless.ora");
    let res1 = session
        .execute(CommandInvocation::new("painter.doc.export", json!({ "path": tmp_lossless.to_string_lossy() })))?;
    assert_eq!(res1.data["warnings"], json!([]));
    assert_eq!(session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.dirty), Some(false));
    let _ = std::fs::remove_file(&tmp_lossless);

    // Add a Vector layer (non-raster -> ORA flattens it -> lossy!).
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 4.0, "y0": 4.0, "x1": 24.0, "y1": 24.0, "new_layer": true }),
    ))?;
    assert!(session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(ora_export_is_lossy));

    let tmp_lossy = std::env::temp_dir().join("photon_painter_wave4_lossy.ora");
    let res2 = session
        .execute(CommandInvocation::new("painter.doc.export", json!({ "path": tmp_lossy.to_string_lossy() })))?;
    assert!(res2.data["warnings"].as_array().is_some_and(|w| !w.is_empty()));
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.dirty),
        Some(true),
        "lossy .ora export must keep document marked dirty (#24675)"
    );
    let _ = std::fs::remove_file(&tmp_lossy);
    Ok(())
}

#[test]
fn upscaled_rotated_type_transform_rerasterizes_crisply() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 256, "height": 256 })))?;
    session.execute(CommandInvocation::new(
        "painter.text.create",
        json!({ "body": "Hi", "x": 40.0, "y": 80.0, "size_pt": 18.0 }),
    ))?;
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let Some(LayerKind::Text(base)) = doc.active_layer().map(|l| &l.kind) else {
        return Err(EngineError::Failed("expected text layer".into()));
    };
    let bounds = base.cache.content_bounds().unwrap_or(PixelRect::from_size(doc.size));
    let src_bounds = [f64::from(bounds.x0), f64::from(bounds.y0), f64::from(bounds.x1), f64::from(bounds.y1)];
    let pivot = [(src_bounds[0] + src_bounds[2]) * 0.5, (src_bounds[1] + src_bounds[3]) * 0.5];
    let params = TransformParams { scale_x: 3.0, scale_y: 3.0, rotation_deg: 12.0, ..TransformParams::identity(pivot) };
    let next = transform_text_data(base, &params, src_bounds, PixelRect::from_size(doc.size), doc.dpi, false);
    assert!(!next.cache.is_empty(), "upscaled rotated text must render non-empty crisp cache");
    assert!(next.size_pt > 50.0);
    Ok(())
}
