use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session, registry::Install};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, args: Value) -> Result<Value> {
    Ok(s.execute(CommandInvocation::new(id, args))?.data)
}
fn setup() -> Result<Session> {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    let mut s = Session::from_install(install);
    run(&mut s, "painter.doc.new", json!({"width":512,"height":64,"transparent":true}))?;
    run(&mut s, "painter.layer.add", json!({"name":"Ink"}))?;
    Ok(s)
}
fn missing() -> EngineError {
    EngineError::Failed("missing test fixture".into())
}
fn doc(s: &Session) -> Result<&PainterDocument> {
    s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(missing)
}
fn px(s: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
    let LayerKind::Raster(surface) = &doc(s)?.active_layer().ok_or_else(missing)?.kind else { return Err(missing()) };
    Ok(surface.read_pixel(x, y))
}
fn ring(s: &mut Session, gap: bool) -> Result<()> {
    let doc = s.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(missing)?;
    let surface = doc.raster_surface_mut(doc.active_layer_id.ok_or_else(missing)?).map_err(EngineError::Failed)?;
    for i in 0..=16 {
        for (x, y) in [(248 + i, 8), (248 + i, 24), (248, 8 + i), (264, 8 + i)] {
            if !gap || x != 256 || y != 8 {
                surface.write_pixel(x, y, [0, 0, 0, 255]);
            }
        }
    }
    doc.touch();
    Ok(())
}
#[test]
fn bucket_edges_cross_tiles_and_keep_selection_local() -> Result<()> {
    for grow in [-1, 1] {
        let mut s = setup()?;
        ring(&mut s, false)?;
        run(&mut s, "painter.fill.set", json!({"grow_px":grow}))?;
        run(&mut s, "painter.tool.fill", json!({"x":256,"y":16,"color":[255,0,0,255]}))?;
        assert_eq!(px(&s, 256, 16)?[0], 255);
        assert_eq!(px(&s, 248, 16)?[0], if grow > 0 { 255 } else { 0 });
        assert_eq!(px(&s, 249, 16)?[3], if grow > 0 { 255 } else { 0 });
        assert_eq!(px(&s, 247, 16)?[3], 0);
    }
    let mut s = setup()?;
    ring(&mut s, false)?;
    run(&mut s, "painter.tool.fill", json!({"x":256,"y":16,"feather_px":1,"color":[255,0,0,255]}))?;
    assert!((1..255).contains(&px(&s, 256, 9)?[3]));
    assert!(run(&mut s, "painter.fill.set", json!({"grow_px":251})).is_err());
    Ok(())
}

#[test]
fn enclose_respects_open_lines_and_other_layers() -> Result<()> {
    for gap in [true, false] {
        let mut s = setup()?;
        ring(&mut s, gap)?;
        run(&mut s, "painter.layer.add", json!({}))?;
        run(&mut s, "painter.outlineFill.set", json!({"mode":"enclose"}))?;
        run(
            &mut s,
            "painter.tool.outlineFill",
            json!({"points":[[240,2],[270,2],[270,30],[240,30]],"fill_color":[255,0,0,255]}),
        )?;
        assert_eq!(px(&s, 256, 16)?[3], if gap { 0 } else { 255 });
        assert_eq!(px(&s, 248, 16)?[3], 0);
        assert_eq!(px(&s, 245, 16)?[3], 0);
    }
    Ok(())
}

#[test]
fn isolate_restores_hidden_parent_and_is_undoable() -> Result<()> {
    let mut s = setup()?;
    let id = doc(&s)?.active_layer_id.ok_or_else(missing)?;
    let group = run(&mut s, "painter.layer.addGroup", json!({}))?["group_id"].as_u64().ok_or_else(missing)?;
    run(&mut s, "painter.layer.reorder", json!({"id":id,"parent_id":group}))?;
    run(&mut s, "painter.layer.setVisibility", json!({"id":group,"visible":false}))?;
    let check = |s: &Session, solo: bool| -> Result<()> {
        assert_eq!(doc(s)?.layer(group).ok_or_else(missing)?.visible, solo);
        assert_eq!(doc(s)?.layers[0].visible, !solo);
        assert!(doc(s)?.layer(id).ok_or_else(missing)?.visible);
        Ok(())
    };
    check(&s, false)?;
    for target in [id, group] {
        run(&mut s, "painter.layer.isolate", json!({"id":target}))?;
        check(&s, true)?;
        run(&mut s, "painter.layer.isolate", json!({"id":target}))?;
        check(&s, false)?;
        run(&mut s, "engine.history.undo", json!({}))?;
        check(&s, true)?;
        run(&mut s, "engine.history.undo", json!({}))?;
        check(&s, false)?;
    }
    Ok(())
}
#[test]
fn drop_filter_and_grid_commands() -> Result<()> {
    let mut s = setup()?;
    let id = doc(&s)?.active_layer_id.ok_or_else(missing)?;
    let under = doc(&s)?.layers[0].id;
    run(&mut s, "painter.layer.reorder", json!({"id":id,"drop_at":under}))?;
    assert_eq!(doc(&s)?.layers[0].id, id);
    run(&mut s, "painter.layer.setLabelColor", json!({"id":id,"color":"red"}))?;
    assert_eq!(run(&mut s, "painter.layer.filterLabel", json!({"color":"red"}))?["ids"], json!([id]));
    assert!(run(&mut s, "painter.layer.filterLabel", json!({"color":"unknown"})).is_err());
    let grid = run(&mut s, "painter.view.grid", json!({"isometric":true}))?;
    assert_eq!(grid["pixel"], true);
    assert_eq!(grid["isometric"], true);
    Ok(())
}
