//! Headless tests for Step 3.2: Duplicate, Merge Down/Visible, Flatten, Group/Ungroup,
//! Lock Layer, Lock Alpha (brush/fill/gradient), Reorder/Reparent, and Undo.

use photon_cz_engine_core::registry::Install;
use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::compose::flatten_document;
use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::register;

fn painter_session() -> Session {
    let mut install = Install::new();
    photon_cz_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn active_doc(session: &Session) -> Result<&PainterDocument> {
    session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing active doc".into()))
}

fn px_at(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

#[test]
fn duplicate_layer_clones_pixels_and_supports_undo() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 8.0, "y": 8.0 }], "size": 4.0, "hardness": 1.0, "color": [200, 30, 40, 255] }),
    ))?;

    s.execute(CommandInvocation::new("painter.layer.duplicate", json!({})))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 3);
        let dup = doc.active_layer().ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        assert_eq!(dup.name, "Ink copy");
        let LayerKind::Raster(ref surf) = dup.kind else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(8, 8), [200, 30, 40, 255]);
    }

    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(active_doc(&s)?.layers.len(), 2);
    Ok(())
}

#[test]
fn merge_down_composites_top_into_below_and_supports_undo() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Red" })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 4.0, "y": 4.0 }], "size": 4.0, "hardness": 1.0, "color": [255, 0, 0, 255] }),
    ))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Blue" })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 12.0, "y": 12.0 }], "size": 4.0, "hardness": 1.0, "color": [0, 0, 255, 255] }),
    ))?;

    let before = flatten_document(active_doc(&s)?);
    s.execute(CommandInvocation::new("painter.layer.mergeDown", json!({})))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 2);
        let after = flatten_document(doc);
        assert_eq!(before, after);
        assert_eq!(px_at(&after, 16, 4, 4), [255, 0, 0, 255]);
        assert_eq!(px_at(&after, 16, 12, 12), [0, 0, 255, 255]);
    }

    // Undo restores both layers
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(active_doc(&s)?.layers.len(), 3);
    Ok(())
}

#[test]
fn merge_visible_keeps_hidden_layers_and_flatten_discards_hidden() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "VisibleRed" })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 8, "y": 8, "color": [255, 0, 0, 255] })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "HiddenGreen" })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 8, "y": 8, "color": [0, 255, 0, 255] })))?;
    s.execute(CommandInvocation::new("painter.layer.setVisibility", json!({ "visible": false })))?;

    // Merge Visible keeps HiddenGreen and merges Background + VisibleRed
    s.execute(CommandInvocation::new("painter.layer.mergeVisible", json!({})))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 2);
        assert!(doc.layers.iter().any(|l| l.name == "HiddenGreen" && !l.visible));
        assert!(doc.layers.iter().any(|l| l.name == "Merged" && l.visible));
        let flat = flatten_document(doc);
        assert_eq!(px_at(&flat, 16, 8, 8), [255, 0, 0, 255]);
    }

    // Flatten Image discards hidden layers too
    s.execute(CommandInvocation::new("painter.layer.flattenImage", json!({})))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 1);
        assert_eq!(doc.layers[0].name, "Background");
        let flat = flatten_document(doc);
        assert_eq!(px_at(&flat, 16, 8, 8), [255, 0, 0, 255]);
    }

    // Undo restores 2 layers
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(active_doc(&s)?.layers.len(), 2);
    Ok(())
}

#[test]
fn group_and_ungroup_preserve_order_and_composite() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    let l2 = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L2" })))?.data["layer_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing layer_id".into()))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 5.0, "y": 5.0 }], "size": 4.0, "hardness": 1.0, "color": [10, 200, 10, 255] }),
    ))?;
    let l3 = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L3" })))?.data["layer_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing layer_id".into()))?;

    let before = flatten_document(active_doc(&s)?);
    s.execute(CommandInvocation::new("painter.layer.group", json!({ "ids": [l2, l3], "name": "Folder" })))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 2);
        let LayerKind::Group { ref children, .. } = doc.layers[1].kind else {
            return Err(EngineError::Failed("expected group".into()));
        };
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].id, l2);
        assert_eq!(children[1].id, l3);
        assert_eq!(flatten_document(doc), before);
    }

    // Ungroup restores flat stack
    s.execute(CommandInvocation::new("painter.layer.ungroup", json!({})))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 3);
        assert_eq!(doc.layers[1].id, l2);
        assert_eq!(doc.layers[2].id, l3);
    }
    Ok(())
}

#[test]
fn lock_alpha_preserves_transparent_pixels_for_brush_fill_and_gradient() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 32, "height": 32, "bg_preset": "transparent" }),
    ))?;

    // Paint a solid red spot at (8, 8); (24, 24) remains alpha=0
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 8.0, "y": 8.0 }], "size": 6.0, "hardness": 1.0, "color": [255, 0, 0, 255] }),
    ))?;

    // Enable Lock Alpha
    s.execute(CommandInvocation::new("painter.layer.toggleLockAlpha", json!({ "lock_alpha": true })))?;
    assert!(active_doc(&s)?.active_layer().is_some_and(|l| l.lock_alpha));

    // Brush with blue across both (8, 8) and transparent (24, 24)
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({
            "points": [{ "x": 8.0, "y": 8.0 }, { "x": 24.0, "y": 24.0 }],
            "size": 8.0,
            "hardness": 1.0,
            "color": [0, 0, 255, 255]
        }),
    ))?;
    {
        let doc = active_doc(&s)?;
        let LayerKind::Raster(ref surf) =
            doc.active_layer().ok_or_else(|| EngineError::Failed("no layer".into()))?.kind
        else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(8, 8), [0, 0, 255, 255]);
        assert_eq!(surf.read_pixel(24, 24)[3], 0);
    }

    // Flood fill on transparent pixel (24, 24) must keep alpha=0
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 24, "y": 24, "color": [0, 255, 0, 255] })))?;
    {
        let doc = active_doc(&s)?;
        let LayerKind::Raster(ref surf) =
            doc.active_layer().ok_or_else(|| EngineError::Failed("no layer".into()))?.kind
        else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(24, 24)[3], 0);
    }

    // Gradient across entire canvas must recolor (8, 8) while keeping (24, 24) alpha=0
    s.execute(CommandInvocation::new(
        "painter.tool.gradient",
        json!({
            "x0": 0.0,
            "y0": 0.0,
            "x1": 32.0,
            "y1": 32.0,
            "start_color": [0, 255, 0, 255],
            "end_color": [0, 255, 0, 255],
            "opacity": 100.0
        }),
    ))?;
    {
        let doc = active_doc(&s)?;
        let LayerKind::Raster(ref surf) =
            doc.active_layer().ok_or_else(|| EngineError::Failed("no layer".into()))?.kind
        else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(8, 8), [0, 255, 0, 255]);
        assert_eq!(surf.read_pixel(24, 24)[3], 0);
    }
    Ok(())
}

#[test]
fn lock_layer_blocks_paint_fill_delete_and_merge_down() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "LockedOne" })))?;
    s.execute(CommandInvocation::new("painter.layer.toggleLock", json!({ "locked": true })))?;
    assert!(active_doc(&s)?.active_layer().is_some_and(|l| l.locked));

    assert!(
        s.execute(CommandInvocation::new(
            "painter.stroke.apply",
            json!({ "points": [{ "x": 4.0, "y": 4.0 }], "size": 4.0 }),
        ))
        .is_err()
    );
    assert!(s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 4, "y": 4 }))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.layer.mergeDown", json!({}))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.layer.delete", json!({}))).is_err());

    // Unlock restores editing
    s.execute(CommandInvocation::new("painter.layer.toggleLock", json!({})))?;
    assert!(active_doc(&s)?.active_layer().is_some_and(|l| !l.locked));
    s.execute(CommandInvocation::new("painter.layer.delete", json!({})))?;
    assert_eq!(active_doc(&s)?.layers.len(), 1);
    Ok(())
}

#[test]
fn reorder_layers_up_down_top_bottom_and_into_out_of_groups() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    let bg_id = active_doc(&s)?.layers[0].id;
    let l2 = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L2" })))?.data["layer_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing layer_id".into()))?;
    let l3 = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L3" })))?.data["layer_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing layer_id".into()))?;

    // Order is [bg_id, l2, l3]; move l3 down -> [bg_id, l3, l2]
    s.execute(CommandInvocation::new("painter.layer.reorder", json!({ "id": l3, "direction": "down" })))?;
    assert_eq!(active_doc(&s)?.layers.iter().map(|l| l.id).collect::<Vec<_>>(), vec![bg_id, l3, l2]);

    // Move l3 to top -> [bg_id, l2, l3]
    s.execute(CommandInvocation::new("painter.layer.reorder", json!({ "id": l3, "direction": "top" })))?;
    assert_eq!(active_doc(&s)?.layers.iter().map(|l| l.id).collect::<Vec<_>>(), vec![bg_id, l2, l3]);

    // Group l2 into a folder, then move l3 into that group, then move l3 back out
    let grp_id =
        s.execute(CommandInvocation::new("painter.layer.group", json!({ "id": l2, "name": "G" })))?.data["group_id"]
            .as_u64()
            .ok_or_else(|| EngineError::Failed("missing group_id".into()))?;

    s.execute(CommandInvocation::new(
        "painter.layer.reorder",
        json!({ "id": l3, "direction": "into_group", "target_group_id": grp_id }),
    ))?;
    {
        let doc = active_doc(&s)?;
        assert_eq!(doc.layers.len(), 2);
        let LayerKind::Group { ref children, .. } = doc.layers[1].kind else {
            return Err(EngineError::Failed("expected group".into()));
        };
        assert_eq!(children.iter().map(|c| c.id).collect::<Vec<_>>(), vec![l2, l3]);
    }

    // Move l3 out of group -> placed right above the group
    s.execute(CommandInvocation::new("painter.layer.reorder", json!({ "id": l3, "direction": "out_of_group" })))?;
    assert_eq!(active_doc(&s)?.layers.iter().map(|l| l.id).collect::<Vec<_>>(), vec![bg_id, grp_id, l3]);

    // Undo puts l3 back inside the group
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(active_doc(&s)?.layers.len(), 2);
    Ok(())
}
