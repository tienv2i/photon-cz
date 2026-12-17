//! Headless `L2` regression tests for Wave 3: true geometric Boolean operations,
//! curve-safe `Inset`/`Outset` + Offset dialog, and `Blend Paths`.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Result, Session};
use serde_json::json;

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::vector_boolean::{BOOLEAN_FLATTEN_TOL, signed_area, subpaths_to_polygons};
use crate::vector_ops::{can_boolean_vectors, can_break_apart_vector, can_combine_vector_layers};

fn boot_painter() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn active_vector_alpha(session: &Session, x: i32, y: i32) -> Result<u8> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
    let layer =
        doc.active_layer().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no active layer".into()))?;
    let LayerKind::Vector(v) = &layer.kind else {
        return Err(photon_painter_engine_core::EngineError::Failed("not vector".into()));
    };
    Ok(v.cache.read_pixel(x, y)[3])
}

#[test]
fn geometric_boolean_union_removes_internal_stroke_seam() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 80, "height": 64 })))?;
    // Two overlapping stroke-only rectangles: [10,40]x[10,50] and [30,60]x[10,50].
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle", "x0": 10.0, "y0": 10.0, "x1": 40.0, "y1": 50.0,
            "fill_enabled": false, "stroke_enabled": true, "stroke_width": 4.0,
            "stroke_color": [220, 40, 40, 255], "new_layer": true
        }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle", "x0": 30.0, "y0": 10.0, "x1": 60.0, "y1": 50.0,
            "fill_enabled": false, "stroke_enabled": true, "stroke_width": 4.0,
            "stroke_color": [40, 40, 220, 255], "new_layer": true
        }),
    ))?;

    let res = session.execute(CommandInvocation::new("painter.path.boolean", json!({ "op": "combine" })))?;
    assert_eq!(res.data.get("subpaths"), Some(&json!(1)));
    // Outer border at x=10, y=30 and x=60, y=30 must be stroked; internal seams at x=30 and x=40 must be empty!
    assert!(active_vector_alpha(&session, 10, 30)? > 180, "left outer stroke must exist");
    assert!(active_vector_alpha(&session, 60, 30)? > 180, "right outer stroke must exist");
    assert_eq!(active_vector_alpha(&session, 30, 30)?, 0, "internal left seam must be removed by geometric union");
    assert_eq!(active_vector_alpha(&session, 40, 30)?, 0, "internal right seam must be removed by geometric union");
    Ok(())
}

#[test]
fn geometric_boolean_subtract_intersect_exclude_verify_pixels() -> Result<()> {
    for (op, expect_left, expect_mid, expect_right) in
        [("subtract", true, false, false), ("intersect", false, true, false), ("exclude", true, false, true)]
    {
        let mut session = boot_painter();
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 80, "height": 64 })))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({
                "kind": "rectangle", "x0": 10.0, "y0": 10.0, "x1": 40.0, "y1": 50.0,
                "fill_color": [220, 40, 40, 255], "new_layer": true
            }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({
                "kind": "rectangle", "x0": 30.0, "y0": 10.0, "x1": 60.0, "y1": 50.0,
                "fill_color": [40, 40, 220, 255], "new_layer": true
            }),
        ))?;
        session.execute(CommandInvocation::new("painter.path.boolean", json!({ "op": op })))?;

        assert_eq!(active_vector_alpha(&session, 20, 30)? > 128, expect_left, "op={op} left pixel");
        assert_eq!(active_vector_alpha(&session, 35, 30)? > 128, expect_mid, "op={op} mid pixel");
        assert_eq!(active_vector_alpha(&session, 50, 30)? > 128, expect_right, "op={op} right pixel");
    }
    Ok(())
}

#[test]
fn geometric_boolean_works_inside_layer_group_without_leaking_layers() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 8.0, "y0": 8.0, "x1": 40.0, "y1": 40.0, "fill_color": [200, 0, 0, 255], "new_layer": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 24.0, "y0": 8.0, "x1": 56.0, "y1": 40.0, "fill_color": [0, 0, 200, 255], "new_layer": true }),
    ))?;
    // Move both vector layers into a Group.
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc =
            slot.active_doc_mut().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let v2 = doc.layers.pop().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no v2".into()))?;
        let v1 = doc.layers.pop().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no v1".into()))?;
        let active_id = v2.id;
        let gid = doc.alloc_layer_id();
        doc.layers.push(LayerNode::new(
            gid,
            "VecGroup",
            LayerKind::Group { children: vec![v1, v2], pass_through: true },
        ));
        doc.active_layer_id = Some(active_id);
        assert!(can_boolean_vectors(doc));
        assert!(can_combine_vector_layers(doc));
        assert!(!can_break_apart_vector(doc));
    }

    session.execute(CommandInvocation::new("painter.path.boolean", json!({ "op": "combine" })))?;
    let group_children_len = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        match &doc.layers[1].kind {
            LayerKind::Group { children, .. } => children.len(),
            _ => 0,
        }
    };
    assert_eq!(group_children_len, 1, "merged vector layer inside group must remove the second sibling");
    Ok(())
}

#[test]
fn curve_safe_inset_and_outset_preserve_ellipse_roundness() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 120 })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "ellipse", "x0": 20.0, "y0": 20.0, "x1": 100.0, "y1": 100.0,
            "fill_color": [40, 160, 220, 255], "new_layer": true
        }),
    ))?;

    let measure_area = |s: &Session| -> Result<(usize, f64)> {
        let slot = s.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Vector(v)) = doc.active_layer().map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("not vector".into()));
        };
        let polys = subpaths_to_polygons(&v.path.subpaths, BOOLEAN_FLATTEN_TOL);
        let area: f64 = polys.iter().map(|p| signed_area(p).abs()).sum();
        let knots = v.path.subpaths.first().map_or(0, |sp| sp.knots.len());
        Ok((knots, area))
    };

    let (_, orig_area) = measure_area(&session)?;
    // Outset (+6 px): ellipse should remain smooth (>12 knots) and area must grow significantly.
    session.execute(CommandInvocation::new("painter.path.offset", json!({ "distance": 6.0 })))?;
    let (out_knots, out_area) = measure_area(&session)?;
    assert!(out_knots > 12, "ellipse outset must preserve curve smoothness, got {out_knots} knots");
    assert!(out_area > orig_area * 1.25, "outset area {out_area} must exceed original {orig_area}");

    // Undo back to original, then Inset (-8 px): area must shrink and stay positive.
    session.undo()?;
    session.execute(CommandInvocation::new("painter.path.offset", json!({ "distance": -8.0 })))?;
    let (in_knots, in_area) = measure_area(&session)?;
    assert!(in_knots > 12, "ellipse inset must preserve curve smoothness, got {in_knots} knots");
    assert!(in_area > 100.0 && in_area < orig_area * 0.75, "inset area {in_area} must shrink cleanly from {orig_area}");

    // Extreme negative inset collapses and returns Err without mutating.
    let collapsed = session.execute(CommandInvocation::new("painter.path.offset", json!({ "distance": -100.0 })));
    assert!(collapsed.is_err(), "extreme inward inset must return an error instead of an inverted loop");

    // Offset dialog opens cleanly.
    let dlg = session.execute(CommandInvocation::new("painter.dialog.path.offset", json!({})))?;
    assert_eq!(dlg.data.get("opened"), Some(&json!("painter.path.offset")));
    Ok(())
}

#[test]
fn path_blend_interpolates_geometry_and_color_with_undo() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 64 })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle", "x0": 8.0, "y0": 16.0, "x1": 32.0, "y1": 48.0,
            "fill_color": [240, 20, 20, 255], "new_layer": true
        }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "ellipse", "x0": 96.0, "y0": 16.0, "x1": 120.0, "y1": 48.0,
            "fill_color": [20, 20, 240, 255], "new_layer": true
        }),
    ))?;

    // Blend dialog opens cleanly (target = make).
    let dlg = session.execute(CommandInvocation::new("painter.dialog.path.blend", json!({})))?;
    assert_eq!(dlg.data.get("opened"), Some(&json!("painter.path.blend")));
    assert_eq!(dlg.data.get("target"), Some(&json!("make")));

    // Execute Blend with 3 intermediate steps -> Live LayerKind::Blend with 2 keys & 5 evaluated steps.
    let res = session.execute(CommandInvocation::new("painter.path.blend", json!({ "steps": 3 })))?;
    assert_eq!(res.data.get("spacing"), Some(&json!("steps")));
    assert_eq!(res.data.get("layers"), Some(&json!(5)));

    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(blend)) = doc.active_layer().map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed(
                "blend must produce a Live Blend layer".into(),
            ));
        };
        assert_eq!(blend.keys.len(), 2);
        let bounds = crate::geom::PixelRect::from_size(doc.size);
        let steps = blend.evaluate_steps(bounds);
        assert_eq!(steps.len(), 5);
        // Middle step (index 2, t = 0.5) should have midpoint RGB ~(130, 20, 130) and preserve smooth Bezier knots.
        let mid = &steps[2].1;
        let fill =
            mid.fill_color.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing fill".into()))?;
        assert!((i16::from(fill.r) - 130).abs() <= 2 && (i16::from(fill.b) - 130).abs() <= 2);
        assert!(mid.path.subpaths[0].knots.iter().any(|k| k.smooth), "Bezier smoothness must be preserved");
        assert!(blend.cache.tile_count() > 0, "Live Blend cache must be rasterized");
    }

    // Blend dialog opened on active Live Blend targets `blend` (edit mode).
    let dlg_edit = session.execute(CommandInvocation::new("painter.dialog.path.blend", json!({})))?;
    assert_eq!(dlg_edit.data.get("target"), Some(&json!("blend")));

    // Update Blend Options: Smooth Color, Align to Path, Ease In Out + Ramp 50%, Color Shift +50.
    let opt_res = session.execute(CommandInvocation::new(
        "painter.path.blend.options",
        json!({
            "spacing": "distance",
            "distance": 20.0,
            "orientation": "path",
            "easing_type": "easeInOut",
            "ramp": 50.0,
            "color_shift": 50.0
        }),
    ))?;
    assert_eq!(opt_res.data.get("spacing"), Some(&json!("distance")));
    assert_eq!(opt_res.data.get("orientation"), Some(&json!("path")));

    // Reverse Front to Back & Reverse Spine work cleanly.
    let rev_stack = session.execute(CommandInvocation::new("painter.path.blend.reverseFrontToBack", json!({})))?;
    assert_eq!(rev_stack.data.get("reverse_stack"), Some(&json!(true)));
    let rev_spine = session.execute(CommandInvocation::new("painter.path.blend.reverseSpine", json!({})))?;
    assert_eq!(rev_spine.data.get("reversed_spine"), Some(&json!(true)));

    // Replace Spine with a new vector path layer, then Release returns 2 keys + 1 standalone spine layer.
    let blend_id = session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).unwrap_or(0);
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "ellipse", "x0": 20.0, "y0": 10.0, "x1": 110.0, "y1": 70.0, "new_layer": true }),
    ))?;
    let spine_id = session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).unwrap_or(0);
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut() {
            doc.active_layer_id = Some(blend_id);
            doc.move_layer_selection = vec![blend_id, spine_id];
        }
    }
    let rep = session.execute(CommandInvocation::new("painter.path.blend.replaceSpine", json!({})))?;
    assert_eq!(rep.data.get("replaced_spine"), Some(&json!(true)));

    // Expand converts Live Blend into a Group of editable Vector layers, then Undo restores Live Blend.
    let exp = session.execute(CommandInvocation::new("painter.path.blend.expand", json!({})))?;
    assert!(exp.data.get("layers").and_then(|v| v.as_u64()).unwrap_or(0) >= 3);
    assert!(matches!(
        session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer()).map(|l| &l.kind),
        Some(LayerKind::Group { .. })
    ));
    session.undo()?;
    assert!(matches!(
        session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer()).map(|l| &l.kind),
        Some(LayerKind::Blend(_))
    ));

    // Release dissolves Live Blend back into 2 original keys + 1 custom spine layer.
    let rel = session.execute(CommandInvocation::new("painter.path.blend.release", json!({})))?;
    assert_eq!(rel.data.get("released"), Some(&json!(3)));
    Ok(())
}

#[test]
fn live_blend_key_edit_spine_drag_and_dialog_live_preview_work() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 96 })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle", "x0": 8.0, "y0": 24.0, "x1": 28.0, "y1": 44.0,
            "fill_color": [240, 20, 20, 255], "new_layer": true
        }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "ellipse", "x0": 92.0, "y0": 24.0, "x1": 112.0, "y1": 44.0,
            "fill_color": [20, 20, 240, 255], "new_layer": true
        }),
    ))?;
    session.execute(CommandInvocation::new("painter.path.blend", json!({ "steps": 2 })))?;

    let (blend_id, key0_id) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let bid =
            doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no blend".into()))?;
        let Some(LayerKind::Blend(b)) = doc.layer(bid).map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        (bid, b.keys[0].id)
    };

    // 1. Recoloring key0 inside the Blend automatically rebuilds the parent Blend's steps & cache.
    session.execute(CommandInvocation::new(
        "painter.shape.recolor",
        json!({ "target": "fill", "color": [20, 240, 20, 255], "layer": key0_id }),
    ))?;
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(b)) = doc.layer(blend_id).map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        let steps = b.evaluate_steps(crate::geom::PixelRect::from_size(doc.size));
        let fill =
            steps[1].1.fill_color.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no fill".into()))?;
        assert!(fill.g > 150, "key0 green recolor must propagate live into Blend step: {fill:?}");
    }

    // 2. Direct Spine knot drag materializes `spec.spine` and updates Blend live.
    let begin = session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "subpath_idx": 0, "knot_idx": 0, "x": 18.0, "y": 34.0 }),
    ))?;
    assert_eq!(begin.data.get("hit"), Some(&json!(true)));
    session.execute(CommandInvocation::new("painter.path.moveNodeStep", json!({ "dx": 0.0, "dy": 20.0 })))?;
    let end = session.execute(CommandInvocation::new("painter.path.moveNodeEnd", json!({})))?;
    assert_eq!(end.data.get("moved"), Some(&json!(true)));
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(b)) = doc.layer(blend_id).map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        let spine = b
            .spec
            .spine
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("spine missing".into()))?;
        assert!((spine.subpaths[0].knots[0].anchor[1] - 54.0).abs() < 1.0, "spine knot must move by +20px");
    }

    // 3. Blend Options dialog live preview & cancel rollback.
    session.execute(CommandInvocation::new("painter.dialog.path.blend", json!({})))?;
    session.execute(CommandInvocation::new("painter.path.blend.preview", json!({ "spacing": "steps", "steps": 7 })))?;
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.layer(blend_id).map(|l| l.name.as_str()), Some("Blend (7)"));
    }
    session.execute(CommandInvocation::new("painter.path.blend.cancelPreview", json!({})))?;
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.layer(blend_id).map(|l| l.name.as_str()), Some("Blend (2)"));
    }
    Ok(())
}

#[test]
fn blend_tool_click_chains_three_objects_and_widget_drag_updates_ramp_and_color_shift() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 160, "height": 96 })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 8.0, "y0": 24.0, "x1": 28.0, "y1": 44.0, "fill_color": [240, 20, 20, 255], "new_layer": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "ellipse", "x0": 68.0, "y0": 24.0, "x1": 88.0, "y1": 44.0, "fill_color": [20, 220, 20, 255], "new_layer": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 124.0, "y0": 24.0, "x1": 144.0, "y1": 44.0, "fill_color": [20, 20, 240, 255], "new_layer": true }),
    ))?;

    // 1st click on A's top-left anchor (8, 24) pins start anchor.
    let c1 = session.execute(CommandInvocation::new("painter.path.blend.click", json!({ "x": 8.0, "y": 24.0 })))?;
    assert_eq!(c1.data.get("stage"), Some(&json!("first")));
    assert_eq!(c1.data.get("anchor_idx"), Some(&json!(0)));

    // 2nd click on B creates Live Blend of A + B.
    let c2 = session.execute(CommandInvocation::new("painter.path.blend.click", json!({ "x": 78.0, "y": 34.0 })))?;
    assert_eq!(c2.data.get("stage"), Some(&json!("blended")));

    // 3rd click on C chains and appends C as the 3rd key!
    let c3 = session.execute(CommandInvocation::new("painter.path.blend.click", json!({ "x": 134.0, "y": 34.0 })))?;
    assert_eq!(c3.data.get("stage"), Some(&json!("blended")));

    let geom = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(b)) = doc.active_layer().map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        assert_eq!(b.keys.len(), 3, "chaining 3rd click must append 3rd key");
        assert_eq!(b.spec.start(0), Some(0), "1st click anchor pin must be stored in spec.starts");
        crate::blend_tool::blend_widget_geometry(doc, 1.0)
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("expected widget geometry".into()))?
    };
    assert!(geom.ramp_handle.is_some());

    // Drag Ramp widget to 75% and commit.
    session.execute(CommandInvocation::new(
        "painter.path.blend.widgetPreview",
        json!({ "control": "ramp", "value": 75.0 }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.blend.widgetCommit",
        json!({ "control": "ramp", "value": 75.0 }),
    ))?;
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(b)) = doc.active_layer().map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        assert!((b.spec.ease.ramp - 0.75).abs() < 1e-6);
    }

    // Preview Color Shift then cancel restores 0.0 cleanly.
    session.execute(CommandInvocation::new(
        "painter.path.blend.widgetPreview",
        json!({ "control": "color_shift", "value": -60.0 }),
    ))?;
    session.execute(CommandInvocation::new("painter.path.blend.cancelPreview", json!({})))?;
    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let Some(LayerKind::Blend(b)) = doc.active_layer().map(|l| &l.kind) else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected blend".into()));
        };
        assert!(b.spec.color_shift.abs() < 1e-6);
    }
    Ok(())
}
