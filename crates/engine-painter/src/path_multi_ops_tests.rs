//! Headless regression tests for direct Bézier bending and multi-anchor editing (`L2`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::curve_math::cubic_point;
use crate::doc::LayerKind;
use crate::{PainterDocumentSlot, PainterState, register};

fn boot_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn rect_session() -> Result<Session> {
    let mut session = boot_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 512 })))?;
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [30, 160, 90, 255] })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 20.0, "y0": 20.0, "x1": 60.0, "y1": 60.0 }),
    ))?;
    Ok(session)
}

fn layer_data(session: &Session) -> Result<(u64, LayerKind)> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("missing layer".into()))?;
    let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed("missing layer data".into()))?;
    Ok((lid, layer.kind.clone()))
}

fn vector_data(session: &Session) -> Result<(u64, crate::shapes::VectorLayerData)> {
    let (lid, kind) = layer_data(session)?;
    match kind {
        LayerKind::Vector(data) => Ok((lid, data)),
        _ => Err(EngineError::Failed("expected vector layer".into())),
    }
}

fn revision(session: &Session) -> Result<u64> {
    Ok(session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("doc".into()))?.revision)
}

#[test]
fn bend_segment_command_previews_without_revision_and_undoes() -> Result<()> {
    let mut session = rect_session()?;
    let (_, before) = vector_data(&session)?;
    let sub = before.path.subpaths.first().ok_or_else(|| EngineError::Failed("subpath".into()))?;
    let ctrl = [sub.knots[0].anchor, sub.knots[0].out_ctrl, sub.knots[1].in_ctrl, sub.knots[1].anchor];
    let mid = cubic_point(ctrl[0], ctrl[1], ctrl[2], ctrl[3], 0.5);
    let rev_before = revision(&session)?;

    session.execute(CommandInvocation::new(
        "painter.path.bendSegmentBegin",
        json!({ "x": mid[0], "y": mid[1], "subpath_idx": 0, "segment_idx": 0, "t": 0.5 }),
    ))?;
    let step = session.execute(CommandInvocation::new(
        "painter.path.bendSegmentStep",
        json!({ "x": mid[0] + 12.0, "y": mid[1] + 8.0, "preview": true }),
    ))?;
    assert_eq!(step.data.get("preview"), Some(&json!(true)));
    assert_eq!(revision(&session)?, rev_before, "preview must not bump revision");

    let (_, preview) = vector_data(&session)?;
    let psub = preview.path.subpaths.first().ok_or_else(|| EngineError::Failed("subpath".into()))?;
    let pctrl = [psub.knots[0].anchor, psub.knots[0].out_ctrl, psub.knots[1].in_ctrl, psub.knots[1].anchor];
    let moved = cubic_point(pctrl[0], pctrl[1], pctrl[2], pctrl[3], 0.5);
    assert!((moved[0] - mid[0] - 12.0).abs() < 1e-4);
    assert!((moved[1] - mid[1] - 8.0).abs() < 1e-4);

    let end = session.execute(CommandInvocation::new(
        "painter.path.bendSegmentEnd",
        json!({ "x": mid[0] + 12.0, "y": mid[1] + 8.0 }),
    ))?;
    assert_eq!(end.data.get("bent"), Some(&json!(true)));
    assert!(revision(&session)? > rev_before);

    session.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    let (_, undone) = vector_data(&session)?;
    let usub = undone.path.subpaths.first().ok_or_else(|| EngineError::Failed("subpath".into()))?;
    let uctrl = [usub.knots[0].anchor, usub.knots[0].out_ctrl, usub.knots[1].in_ctrl, usub.knots[1].anchor];
    let restored = cubic_point(uctrl[0], uctrl[1], uctrl[2], uctrl[3], 0.5);
    assert!((restored[0] - mid[0]).abs() < 1e-4, "undo restores geometry");

    session.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    let (_, redone) = vector_data(&session)?;
    let rsub = redone.path.subpaths.first().ok_or_else(|| EngineError::Failed("subpath".into()))?;
    let rctrl = [rsub.knots[0].anchor, rsub.knots[0].out_ctrl, rsub.knots[1].in_ctrl, rsub.knots[1].anchor];
    let again = cubic_point(rctrl[0], rctrl[1], rctrl[2], rctrl[3], 0.5);
    assert!((again[0] - mid[0] - 12.0).abs() < 1e-4, "redo reapplies bend");
    Ok(())
}

#[test]
fn marquee_select_move_delete_and_toggle_smooth_are_batched_and_undoable() -> Result<()> {
    let mut session = rect_session()?;
    let (_, _) = vector_data(&session)?;

    let sel = session.execute(CommandInvocation::new(
        "painter.path.selectNodesInRect",
        json!({ "x0": 10.0, "y0": 10.0, "x1": 70.0, "y1": 30.0 }),
    ))?;
    assert!(sel.data.get("selected").and_then(|v| v.as_u64()).unwrap_or(0) >= 2);
    {
        let ws = session.slot::<PainterState>()?;
        assert_eq!(ws.selected_path_nodes.len(), 2, "top-left & top-right anchors");
        assert!(ws.selected_path_node.is_some());
    }

    let rev_before = revision(&session)?;
    session.execute(CommandInvocation::new("painter.path.moveNodesBegin", json!({ "x": 20.0, "y": 20.0 })))?;
    session.execute(CommandInvocation::new(
        "painter.path.moveNodesStep",
        json!({ "x": 35.0, "y": 30.0, "preview": true }),
    ))?;
    assert_eq!(revision(&session)?, rev_before, "multi preview skips revision");
    let (_, preview) = vector_data(&session)?;
    let anchors: Vec<[f64; 2]> = preview.path.subpaths[0].knots.iter().map(|k| k.anchor).collect();
    let x_values: Vec<f64> = anchors.iter().map(|a| a[0]).collect();
    assert!(x_values.contains(&35.0) && x_values.contains(&75.0), "both selected anchors moved: {x_values:?}");

    let end = session.execute(CommandInvocation::new("painter.path.moveNodesEnd", json!({ "x": 35.0, "y": 30.0 })))?;
    assert_eq!(end.data.get("moved"), Some(&json!(true)));
    assert!(revision(&session)? > rev_before);
    session.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    let (_, undone) = vector_data(&session)?;
    assert_eq!(undone.path.subpaths[0].knots[0].anchor, [20.0, 20.0]);
    session.execute(CommandInvocation::new("engine.history.redo", json!({})))?;

    // Toggle smooth for every selected anchor in one undoable step.
    session.execute(CommandInvocation::new("painter.path.toggleSmooth", json!({})))?;
    let (_, smoothed) = vector_data(&session)?;
    assert!(smoothed.path.subpaths[0].knots[0].smooth && smoothed.path.subpaths[0].knots[1].smooth);

    // Delete both selected anchors in one undoable step.
    let del = session.execute(CommandInvocation::new("painter.path.deleteNode", json!({})))?;
    assert_eq!(del.data.get("deleted_count"), Some(&json!(2)));
    let (_, deleted) = vector_data(&session)?;
    assert_eq!(deleted.path.subpaths.first().map_or(0, |s| s.knots.len()), 2);
    session.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    let (_, restored) = vector_data(&session)?;
    assert_eq!(restored.path.subpaths[0].knots.len(), 4);
    Ok(())
}

#[test]
fn alt_drag_on_anchor_converts_it_to_a_smooth_handle() -> Result<()> {
    let mut session = rect_session()?;
    let hit = session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "x": 20.0, "y": 20.0, "tolerance": 4.0, "break_smooth": true }),
    ))?;
    assert_eq!(hit.data.get("handle"), Some(&json!("convert")));
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeStep",
        json!({ "x": 32.0, "y": 26.0, "preview": true, "break_smooth": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeEnd",
        json!({ "x": 32.0, "y": 26.0, "break_smooth": true }),
    ))?;
    let (_, data) = vector_data(&session)?;
    let knot = data.path.subpaths[0].knots[0];
    assert!(knot.smooth, "converted knot is smooth");
    assert!((knot.out_ctrl[0] - 32.0).abs() < 1e-4 && (knot.out_ctrl[1] - 26.0).abs() < 1e-4);
    assert!((knot.in_ctrl[0] - 8.0).abs() < 1e-4 && (knot.in_ctrl[1] - 14.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn hit_test_classifies_nodes_and_segment_bodies() -> Result<()> {
    let mut session = rect_session()?;
    let node = session
        .execute(CommandInvocation::new("painter.path.hitTest", json!({ "x": 20.0, "y": 20.0, "tolerance": 4.0 })))?;
    assert_eq!(node.data.get("kind"), Some(&json!("node")));
    let segment = session
        .execute(CommandInvocation::new("painter.path.hitTest", json!({ "x": 40.0, "y": 20.0, "tolerance": 4.0 })))?;
    assert_eq!(segment.data.get("kind"), Some(&json!("segment")));
    let none = session
        .execute(CommandInvocation::new("painter.path.hitTest", json!({ "x": 300.0, "y": 300.0, "tolerance": 4.0 })))?;
    assert_eq!(none.data.get("kind"), Some(&json!("none")));
    // Center of rect [20..80, 20..80] is "none" when include_interior is false, and "interior" when true.
    let no_fill = session
        .execute(CommandInvocation::new("painter.path.hitTest", json!({ "x": 50.0, "y": 50.0, "tolerance": 4.0 })))?;
    assert_eq!(no_fill.data.get("kind"), Some(&json!("none")));
    let fill = session.execute(CommandInvocation::new(
        "painter.path.hitTest",
        json!({ "x": 50.0, "y": 50.0, "tolerance": 4.0, "include_interior": true }),
    ))?;
    assert_eq!(fill.data.get("kind"), Some(&json!("interior")));
    assert_eq!(fill.data.get("subpath_idx"), Some(&json!(0)));
    Ok(())
}

#[test]
fn hit_test_prioritizes_selected_handle_over_anchor_and_segment() -> Result<()> {
    let mut session = rect_session()?;
    // Convert anchor 0 into a smooth node with an extended out_ctrl handle, then select it.
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 0, "additive": false }),
    ))?;
    session.execute(CommandInvocation::new("painter.path.toggleSmooth", json!({})))?;
    let out_ctrl = {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let lid =
            doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?;
        let crate::LayerKind::Vector(ref data) =
            doc.layer(lid).ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing layer".into()))?.kind
        else {
            return Err(photon_painter_engine_core::EngineError::Failed("not vector".into()));
        };
        data.path.subpaths[0].knots[0].out_ctrl
    };
    let hit = session.execute(CommandInvocation::new(
        "painter.path.hitTest",
        json!({ "x": out_ctrl[0], "y": out_ctrl[1], "tolerance": 13.0, "handle_tolerance": 11.0 }),
    ))?;
    assert_eq!(hit.data.get("kind"), Some(&json!("handle")));
    assert_eq!(hit.data.get("handle"), Some(&json!("out")));
    Ok(())
}

#[test]
fn node_modes_sharp_cusp_smooth_symmetric_and_handle_drag_constraints() -> Result<()> {
    let mut session = rect_session()?;
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 0, "additive": false }),
    ))?;

    // 1. Symmetric: collinear + equal lengths.
    session.execute(CommandInvocation::new("painter.path.setNodeMode", json!({ "mode": "symmetric" })))?;
    let k_sym = vector_layer_knots(&session)?[0][0];
    assert!(k_sym.smooth && k_sym.symmetric);
    let in_len = (k_sym.in_ctrl[0] - k_sym.anchor[0]).hypot(k_sym.in_ctrl[1] - k_sym.anchor[1]);
    let out_len = (k_sym.out_ctrl[0] - k_sym.anchor[0]).hypot(k_sym.out_ctrl[1] - k_sym.anchor[1]);
    assert!((in_len - out_len).abs() < 1e-6 && out_len > 2.0);

    // Dragging out_ctrl on a Symmetric node mirrors length onto in_ctrl.
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "subpath_idx": 0, "knot_idx": 0, "handle": "out", "x": k_sym.out_ctrl[0], "y": k_sym.out_ctrl[1] }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeEnd",
        json!({ "x": k_sym.out_ctrl[0] + 20.0, "y": k_sym.out_ctrl[1] }),
    ))?;
    let k_drag = vector_layer_knots(&session)?[0][0];
    let in_len2 = (k_drag.in_ctrl[0] - k_drag.anchor[0]).hypot(k_drag.in_ctrl[1] - k_drag.anchor[1]);
    let out_len2 = (k_drag.out_ctrl[0] - k_drag.anchor[0]).hypot(k_drag.out_ctrl[1] - k_drag.anchor[1]);
    assert!((in_len2 - out_len2).abs() < 1e-5, "symmetric drag must keep handle lengths equal");

    // 2. Smooth (collinear, non-symmetric).
    session.execute(CommandInvocation::new("painter.path.setNodeMode", json!({ "mode": "smooth" })))?;
    let k_sm = vector_layer_knots(&session)?[0][0];
    assert!(k_sm.smooth && !k_sm.symmetric);

    // 3. Cusp (broken tangent): keeps handles but unlocks collinearity.
    session.execute(CommandInvocation::new("painter.path.setNodeMode", json!({ "mode": "cusp" })))?;
    let k_cusp = vector_layer_knots(&session)?[0][0];
    assert!(!k_cusp.smooth && !k_cusp.symmetric);
    assert!((k_cusp.out_ctrl[0] - k_cusp.anchor[0]).hypot(k_cusp.out_ctrl[1] - k_cusp.anchor[1]) > 2.0);

    // 4. Sharp corner: collapses both handles onto anchor.
    session.execute(CommandInvocation::new("painter.path.setNodeMode", json!({ "mode": "sharp" })))?;
    let k_sharp = vector_layer_knots(&session)?[0][0];
    assert!(!k_sharp.smooth && !k_sharp.symmetric);
    assert_eq!(k_sharp.in_ctrl, k_sharp.anchor);
    assert_eq!(k_sharp.out_ctrl, k_sharp.anchor);

    session.undo()?;
    assert_eq!(vector_layer_knots(&session)?[0][0], k_cusp);
    Ok(())
}

#[test]
fn path_topology_subdivide_cut_break_join_and_reverse_work_with_undo() -> Result<()> {
    let mut session = rect_session()?;
    // Select nodes 0 and 1, then subdivide -> adds 1 midpoint between them (4 -> 5 knots).
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 0, "additive": false }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 1, "additive": true }),
    ))?;
    let sub = session.execute(CommandInvocation::new("painter.path.subdivide", json!({})))?;
    assert_eq!(sub.data["inserted"], json!(1));
    assert_eq!(vector_layer_knots(&session)?[0].len(), 5);

    // Cut at node 0 on closed subpath -> opens subpath (5 -> 6 knots, closed = false).
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 0, "additive": false }),
    ))?;
    let cut = session.execute(CommandInvocation::new("painter.path.cutAtNode", json!({})))?;
    assert_eq!(cut.data["cut"], json!(true));
    assert_eq!(vector_layer_knots(&session)?[0].len(), 6);

    // Cut at interior node 2 on open subpath -> splits into 2 open subpaths!
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 2, "additive": false }),
    ))?;
    let cut2 = session.execute(CommandInvocation::new("painter.path.cutAtNode", json!({})))?;
    assert_eq!(cut2.data["subpaths"], json!(2));
    assert_eq!(vector_layer_knots(&session)?.len(), 2);

    // Join the 2 open subpaths back into 1 continuous subpath!
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 2, "additive": false }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 1, "knot_idx": 0, "additive": true }),
    ))?;
    let joined = session.execute(CommandInvocation::new("painter.path.joinNodes", json!({})))?;
    assert_eq!(joined.data["joined"], json!(true));
    assert_eq!(vector_layer_knots(&session)?.len(), 1);

    // Break segment between nodes 1 and 2 on open subpath -> splits into 2 subpaths without that segment.
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 1, "additive": false }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 2, "additive": true }),
    ))?;
    let brk = session.execute(CommandInvocation::new("painter.path.breakSegment", json!({})))?;
    assert_eq!(brk.data["broken"], json!(true));
    assert_eq!(vector_layer_knots(&session)?.len(), 2);

    // Reverse subpath 0 swaps first & last anchor.
    let first_before = vector_layer_knots(&session)?[0][0].anchor;
    let last_before = vector_layer_knots(&session)?[0].last().map(|k| k.anchor);
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "subpath_idx": 0, "knot_idx": 0, "additive": false }),
    ))?;
    let rev = session.execute(CommandInvocation::new("painter.path.reverse", json!({})))?;
    assert_eq!(rev.data["reversed"], json!(1));
    assert_eq!(Some(vector_layer_knots(&session)?[0][0].anchor), last_before);
    assert_eq!(vector_layer_knots(&session)?[0].last().map(|k| k.anchor), Some(first_before));

    session.undo()?;
    assert_eq!(vector_layer_knots(&session)?[0][0].anchor, first_before);
    Ok(())
}

#[test]
fn interactive_add_delete_submode_and_direct_delete_node_without_selection() -> Result<()> {
    let mut session = rect_session()?;
    // Toggle AddNode mode on and off.
    let m1 = session.execute(CommandInvocation::new("painter.path.setEditMode", json!({ "toggle": "add_node" })))?;
    assert_eq!(m1.data["mode"], json!("add_node"));
    let m2 = session.execute(CommandInvocation::new("painter.path.setEditMode", json!({ "toggle": "add_node" })))?;
    assert_eq!(m2.data["mode"], json!("select"));

    // Toggle DeleteNode mode and delete knot (0, 2) directly without selecting any node first.
    let m3 = session.execute(CommandInvocation::new("painter.path.setEditMode", json!({ "toggle": "delete_node" })))?;
    assert_eq!(m3.data["mode"], json!("delete_node"));
    let del = session
        .execute(CommandInvocation::new("painter.path.deleteNode", json!({ "subpath_idx": 0, "knot_idx": 2 })))?;
    assert_eq!(del.data["deleted"], json!(true));
    assert_eq!(vector_layer_knots(&session)?[0].len(), 3);

    session.undo()?;
    assert_eq!(vector_layer_knots(&session)?[0].len(), 4);
    Ok(())
}

#[test]
fn vector_recolor_stroke_with_brush_and_fill_to_raster_work_headlessly() -> Result<()> {
    let mut session = rect_session()?;
    let vec_id = session
        .slot::<crate::PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no active layer".into()))?;

    // 1. Live recolor fill & stroke on Vector layer.
    session.execute(CommandInvocation::new(
        "painter.shape.recolor",
        json!({ "layer": vec_id, "target": "fill", "color": [10, 200, 80, 255] }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.recolor",
        json!({ "layer": vec_id, "target": "stroke", "color": [220, 30, 40, 255] }),
    ))?;
    {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let crate::LayerKind::Vector(ref data) =
            doc.layer(vec_id).ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?.kind
        else {
            return Err(photon_painter_engine_core::EngineError::Failed("not vector".into()));
        };
        assert_eq!(data.fill_color, Some(photon_painter_engine_ui::Rgba8::rgba(10, 200, 80, 255)));
        assert_eq!(data.stroke.map(|s| s.color), Some(photon_painter_engine_ui::Rgba8::rgba(220, 30, 40, 255)));
    }

    // 2. Stroke Path with Brush creates a non-destructive Raster layer above the Vector layer with brush dabs.
    let brushed = session.execute(CommandInvocation::new(
        "painter.path.strokeWithBrush",
        json!({ "simulate_pressure": true, "size": 10.0 }),
    ))?;
    let brush_layer_id = brushed.data["layer_id"]
        .as_u64()
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing layer_id".into()))?;
    assert_ne!(brush_layer_id, vec_id, "must preserve original Vector layer");
    assert!(brushed.data["dabs"].as_u64().unwrap_or(0) > 0, "Brush Engine must stamp dabs along path");
    {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        assert!(doc.layer(vec_id).is_some(), "original Vector layer remains intact");
        let crate::LayerKind::Raster(ref surf) = doc
            .layer(brush_layer_id)
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing brush layer".into()))?
            .kind
        else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected Raster layer".into()));
        };
        assert!(surf.read_pixel(40, 20)[3] > 0, "brush stroke must paint along top edge of path");
    }

    // Undo removes the created brush-stroke layer cleanly.
    session.undo()?;
    assert!(
        session.slot::<crate::PainterDocumentSlot>()?.active_doc().is_some_and(|d| d.layer(brush_layer_id).is_none())
    );

    // 3. Fill Path to Raster creates a filled Raster layer non-destructively.
    let filled =
        session.execute(CommandInvocation::new("painter.path.fillToRaster", json!({ "color": [0, 120, 255, 255] })))?;
    let fill_layer_id = filled.data["layer_id"]
        .as_u64()
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing fill layer_id".into()))?;
    assert_ne!(fill_layer_id, vec_id);
    {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let crate::LayerKind::Raster(ref surf) = doc
            .layer(fill_layer_id)
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing fill layer".into()))?
            .kind
        else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected Raster layer".into()));
        };
        assert_eq!(surf.read_pixel(50, 50), [0, 120, 255, 255]);
    }
    Ok(())
}

fn vector_layer_knots(session: &Session) -> Result<Vec<Vec<crate::shapes::VectorKnot>>> {
    let docs = session.slot::<crate::PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
    let lid = doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?;
    let crate::LayerKind::Vector(ref data) =
        doc.layer(lid).ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing layer".into()))?.kind
    else {
        return Err(photon_painter_engine_core::EngineError::Failed("not vector".into()));
    };
    Ok(data.path.subpaths.iter().map(|s| s.knots.clone()).collect())
}

#[test]
fn path_select_all_layers_vs_active_layers_and_multi_layer_selection() -> Result<()> {
    let mut session = rect_session()?;
    let layer_a = session
        .slot::<crate::PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing layer A".into()))?;
    // Create a second vector rectangle B at [120..180]x[20..80].
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 120.0, "y0": 20.0, "x1": 180.0, "y1": 80.0, "new_layer": true }),
    ))?;
    let layer_b = session
        .slot::<crate::PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing layer B".into()))?;
    assert_ne!(layer_a, layer_b);

    // 1. Default All Layers mode: hitTest on layer A's interior hits A even while B is active.
    let hit_a = session.execute(CommandInvocation::new(
        "painter.path.hitTest",
        json!({ "x": 50.0, "y": 50.0, "tolerance": 8.0, "include_interior": true }),
    ))?;
    assert_eq!(hit_a.data["kind"], json!("interior"));
    assert_eq!(hit_a.data["layer_id"], json!(layer_a));

    // 2. Active Layers mode: hitTest on layer A misses when only B is active.
    session.execute(CommandInvocation::new("painter.path.setEditMode", json!({ "scope": "active_layers" })))?;
    let miss_a = session.execute(CommandInvocation::new(
        "painter.path.hitTest",
        json!({ "x": 50.0, "y": 50.0, "tolerance": 8.0, "include_interior": true }),
    ))?;
    assert_eq!(miss_a.data["kind"], json!("none"));

    // 3. Switch back to All Layers: Shift+Click layer A while B is active selects BOTH layers for Boolean/Blend.
    session.execute(CommandInvocation::new("painter.path.setEditMode", json!({ "scope": "all_layers" })))?;
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "layer_id": layer_a, "subpath_idx": 0, "whole_subpath": true, "additive": true }),
    ))?;
    {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        assert!(doc.move_layer_selection.contains(&layer_a) && doc.move_layer_selection.contains(&layer_b));
        assert!(crate::can_boolean_vectors(doc));
    }

    // 4. Whole-subpath marquee across both A and B selects both vector layers even when starting from background Raster layer.
    {
        let docs = session.slot_mut::<crate::PainterDocumentSlot>()?;
        let doc =
            docs.active_doc_mut().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        doc.active_layer_id = Some(doc.layers[0].id);
        doc.move_layer_selection.clear();
    }
    let marq = session.execute(CommandInvocation::new(
        "painter.path.selectNodesInRect",
        json!({ "x0": 0.0, "y0": 0.0, "x1": 195.0, "y1": 100.0, "whole_subpath": true }),
    ))?;
    assert_eq!(marq.data["layers"], json!(2));
    {
        let docs = session.slot::<crate::PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.move_layer_selection.len(), 2);
    }
    Ok(())
}

#[test]
fn direct_select_shift_marquee_keeps_prior_nodes_and_empty_click_clears() -> Result<()> {
    let mut session = rect_session()?;
    // Marquee top-left corner (20,20) of rect [20..80]x[20..80].
    let m1 = session.execute(CommandInvocation::new(
        "painter.path.selectNodesInRect",
        json!({ "x0": 15.0, "y0": 15.0, "x1": 25.0, "y1": 25.0, "additive": false }),
    ))?;
    assert_eq!(m1.data["selected"], json!(1));

    // Shift+Marquee bottom-right corner (60,60) must ADD to existing selection (1 -> 2), not wipe it!
    let m2 = session.execute(CommandInvocation::new(
        "painter.path.selectNodesInRect",
        json!({ "x0": 55.0, "y0": 55.0, "x1": 65.0, "y1": 65.0, "additive": true }),
    ))?;
    assert_eq!(m2.data["selected"], json!(2));

    // Clicking empty space (additive=false) must clear ALL selected_path_nodes.
    session.execute(CommandInvocation::new(
        "painter.path.selectNode",
        json!({ "x": 190.0, "y": 190.0, "tolerance": 4.0, "additive": false }),
    ))?;
    let ws = session.slot::<crate::PainterState>()?;
    assert!(ws.selected_path_nodes.is_empty(), "empty click must clear selected_path_nodes");
    assert!(ws.selected_path_node.is_none());
    Ok(())
}
