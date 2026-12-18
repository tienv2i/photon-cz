use crate::{LayerKind, PainterDocumentSlot, PainterState, register};
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session, registry::Install};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, args: Value) -> Result<Value> {
    Ok(s.execute(CommandInvocation::new(id, args))?.data)
}
fn new_session() -> Result<Session> {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    let mut s = Session::from_install(install);
    run(&mut s, "painter.doc.new", json!({"width":512,"height":128,"transparent":true}))?;
    run(&mut s, "painter.layer.add", json!({"name":"Ink"}))?;
    Ok(s)
}

#[test]
fn slots_recent_and_temporary_tweaks_are_per_preset() -> Result<()> {
    let mut s = new_session()?;
    let select = "painter.brushes.select";
    let tweaks = "painter.brushes.tweaks";
    let slot = "painter.brushes.slot";
    run(&mut s, select, json!({"id":"fine_ink"}))?;
    run(&mut s, "painter.brush.set", json!({"size":17}))?;
    run(&mut s, slot, json!({"action":"assign","slot":10}))?;
    run(&mut s, tweaks, json!({"action":"save"}))?;
    run(&mut s, select, json!({"id":"soft_round"}))?;
    let out = run(&mut s, slot, json!({"action":"select","slot":10}))?;
    assert_eq!(out["id"], "fine_ink");
    assert_eq!(out["size"], 17.0);
    let status = run(&mut s, tweaks, json!({"action":"reset"}))?;
    assert_eq!(status["recent"], json!(["fine_ink", "soft_round", "hard_round"]));
    assert_eq!(s.slot::<PainterState>()?.brush_size, 4.0);
    run(&mut s, tweaks, json!({"action":"remember","enabled":true}))?;
    run(&mut s, "painter.brush.set", json!({"size":31}))?;
    run(&mut s, select, json!({"id":"hard_round"}))?;
    assert_eq!(run(&mut s, select, json!({"id":"fine_ink"}))?["size"], 31.0);
    for bad in [
        json!({"slot":0,"action":"select"}),
        json!({"slot":11,"action":"assign"}),
        json!({"slot":1,"action":"invalid"}),
        json!({"slot":1,"action":"assign","id":"missing"}),
    ] {
        assert!(matches!(run(&mut s, slot, bad), Err(EngineError::InvalidParams { .. })));
    }
    let custom = run(&mut s, "painter.brushes.add", json!({"name":"Ink"}))?;
    run(&mut s, slot, json!({"action":"assign","slot":3}))?;
    run(&mut s, "painter.brushes.delete", json!({"id":custom["id"]}))?;
    assert!(s.slot::<PainterState>()?.workflow.slots[2].is_none());
    Ok(())
}

#[test]
fn scratchpad_does_not_change_document_history_or_stroke_seed() -> Result<()> {
    let mut s = new_session()?;
    let cmd = "painter.brush.scratchpad";
    let before = s.slot::<PainterDocumentSlot>()?.active_doc().cloned();
    let seed = s.slot::<PainterState>()?.stroke_seed_counter;
    let depth = s.history_depth();
    let initial = run(&mut s, cmd, json!({"action":"inspect"}))?;
    let stroke = run(&mut s, cmd, json!({"action":"stroke","points":[[12,20],[332,42]]}))?;
    assert_ne!(stroke["hash"], initial["hash"]);
    let clear = run(&mut s, cmd, json!({"action":"clear"}))?;
    assert_eq!(clear["hash"], initial["hash"]);
    assert_eq!(s.slot::<PainterState>()?.stroke_seed_counter, seed);
    assert_eq!(s.history_depth(), depth);
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc(), before.as_ref());
    assert!(run(&mut s, cmd, json!({"action":"stroke","points":[[-1,0]]})).is_err());
    Ok(())
}

#[test]
fn geometry_uses_the_same_dabs_as_active_brush_and_undoes_once() -> Result<()> {
    let mut s = new_session()?;
    let cmd = "painter.stroke.geometry";
    run(&mut s, "painter.brushes.select", json!({"id":"marker_chisel"}))?;
    run(&mut s, "painter.brush.set", json!({"size":6,"color":[200,20,40,255],"scatter":5}))?;
    let pixels = |s: &Session| -> Result<crate::TiledSurface> {
        if let Some(LayerKind::Raster(surface)) =
            s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer()).map(|l| &l.kind)
        {
            Ok(surface.clone())
        } else {
            Err(EngineError::Failed("no paint layer".into()))
        }
    };
    for (kind, points) in [
        ("line", json!([[220, 32, 0.5], [280, 60, 1]])),
        ("rectangle", json!([[220, 32], [280, 60]])),
        ("ellipse", json!([[220, 32], [280, 60]])),
        ("polyline", json!([[220, 32], [245, 40], [280, 60]])),
        ("bezier", json!([[220, 32], [235, 100], [260, 20], [280, 60]])),
    ] {
        let out = run(&mut s, cmd, json!({"kind":kind,"points":points,"seed":14}))?;
        assert!(out["dabs"].as_u64().is_some_and(|n| n > 1));
        let result = pixels(&s)?;
        assert_eq!(result.tile_count(), 2);
        s.undo()?;
        assert!(pixels(&s)?.is_empty());
        if kind == "line" {
            run(&mut s, "painter.stroke.apply", json!({"points":points,"seed":14,"stabilizer_mode":"none"}))?;
            assert_eq!(result, pixels(&s)?);
            s.undo()?;
        }
    }
    for kind in ["unknown", "freehand", "bezier"] {
        assert!(matches!(
            run(&mut s, cmd, json!({"kind":kind,"points":[[0,0],[1,1]]})),
            Err(EngineError::InvalidParams { .. })
        ));
    }
    Ok(())
}
