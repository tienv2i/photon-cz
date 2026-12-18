//! Non-destructive `Clone Layer` and externally linked `File Layer` commands (`L2`, zero GUI).

use std::path::Path;

use photon_painter_codecs::{DecodeBudget, decode_rgba8_for_import};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{FileLayerData, LayerKind, LayerNode, PainterDocumentSlot, would_create_clone_cycle};
use crate::surface::TiledSurface;

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".into())
}

fn bad(command: &str, msg: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: msg.into() }
}

/// Command `painter.layer.addClone`: creates a live non-destructive clone of `source_id` (defaults to active layer).
pub fn handle_layer_add_clone(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.layer.addClone";
    let custom_name = args.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let source_id = match args.get("source_id") {
        Some(v) => v.as_u64().ok_or_else(|| bad(cmd, "invalid `source_id`"))?,
        None => doc.active_layer_id.ok_or_else(|| bad(cmd, "no active layer to clone"))?,
    };
    let source_name = doc.layer(source_id).ok_or_else(|| bad(cmd, "source layer not found"))?.name.clone();
    let id = doc.alloc_layer_id();
    if would_create_clone_cycle(&doc.layers, id, source_id) {
        return Err(bad(cmd, "clone layer would form a cycle"));
    }
    let name = custom_name.map_or_else(|| format!("Clone of {source_name}"), str::to_string);
    let node = LayerNode::new(id, name.clone(), LayerKind::Clone { source_id });
    doc.layers.push(node);
    doc.active_layer_id = Some(id);
    doc.touch();
    Ok(json!({ "id": id, "name": name, "source_id": source_id }))
}

/// Command `painter.layer.addFile`: creates a linked image layer backed by `path` (bounded by `DecodeBudget`).
pub fn handle_layer_add_file(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.layer.addFile";
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(cmd, "missing non-empty string `path`"))?;
    let custom_name = args.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let imported = decode_rgba8_for_import(Path::new(path_str), &DecodeBudget::default())?;
    let surface = TiledSurface::from_rgba8(imported.width, imported.height, &imported.rgba8);
    let default_name = Path::new(path_str)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("File Layer")
        .to_string();
    let name = custom_name.map_or(default_name, str::to_string);
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let id = doc.alloc_layer_id();
    let node = LayerNode::new(id, name.clone(), LayerKind::File(FileLayerData { path: path_str.to_string(), surface }));
    doc.layers.push(node);
    doc.active_layer_id = Some(id);
    doc.touch();
    Ok(json!({ "id": id, "name": name, "path": path_str, "width": imported.width, "height": imported.height }))
}

/// Command `painter.layer.reloadFile`: reloads a `File Layer`'s cached pixels from disk.
pub fn handle_layer_reload_file(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.layer.reloadFile";
    let override_path = args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let (id, target_path) = {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
        let id = match args.get("id") {
            Some(v) => v.as_u64().ok_or_else(|| bad(cmd, "invalid `id`"))?,
            None => doc.active_layer_id.ok_or_else(|| bad(cmd, "no active layer"))?,
        };
        let layer = doc.layer(id).ok_or_else(|| bad(cmd, "layer not found"))?;
        let LayerKind::File(f) = &layer.kind else {
            return Err(bad(cmd, "target layer is not a file layer"));
        };
        (id, override_path.unwrap_or(&f.path).to_string())
    };
    let imported = decode_rgba8_for_import(Path::new(&target_path), &DecodeBudget::default())?;
    let surface = TiledSurface::from_rgba8(imported.width, imported.height, &imported.rgba8);
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let Some(layer) = doc.layer_mut(id) else {
        return Err(bad(cmd, "layer not found"));
    };
    if let LayerKind::File(f) = &mut layer.kind {
        f.path.clone_from(&target_path);
        f.surface = surface;
    }
    doc.touch();
    Ok(json!({ "id": id, "path": target_path, "width": imported.width, "height": imported.height }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Session, registry::Install};
    use serde_json::json;

    use crate::compose::sample_document_pixel;
    use crate::doc::{LayerKind, PainterDocumentSlot, would_create_clone_cycle};
    use crate::surface::TiledSurface;

    fn setup() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 8, "height": 8 })));
        s
    }

    #[test]
    fn clone_layer_tracks_source_and_guards_cycles() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = setup();
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Src" })))?;
        let src_id = s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).ok_or("src_id")?;
        let cloned = s.execute(CommandInvocation::new("painter.layer.addClone", json!({ "source_id": src_id })))?;
        let clone_id = cloned.data["id"].as_u64().ok_or("clone_id")?;
        // Hide source, paint into source → clone must still render the new red pixel!
        {
            let doc = s.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or("doc")?;
            let src = doc.layer_mut(src_id).ok_or("src")?;
            src.visible = false;
            if let LayerKind::Raster(surf) = &mut src.kind {
                *surf = TiledSurface::empty();
                surf.write_pixel(2, 2, [255, 0, 0, 255]);
            }
        }
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?;
        assert_eq!(sample_document_pixel(doc, 2, 2), [255, 0, 0, 255]);
        assert!(would_create_clone_cycle(&doc.layers, src_id, clone_id));
        Ok(())
    }

    #[test]
    fn file_layer_loads_and_reloads_from_disk() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = setup();
        let path = std::env::temp_dir().join(format!("pp_file_layer_{}.png", std::process::id()));
        photon_painter_codecs::save_rgba8_png(&path, 1, 1, &[10, 20, 30, 255])?;
        let created =
            s.execute(CommandInvocation::new("painter.layer.addFile", json!({ "path": path.to_string_lossy() })))?;
        let id = created.data["id"].as_u64().ok_or("id")?;
        assert_eq!(
            sample_document_pixel(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?, 0, 0),
            [10, 20, 30, 255]
        );
        photon_painter_codecs::save_rgba8_png(&path, 1, 1, &[40, 200, 90, 255])?;
        s.execute(CommandInvocation::new("painter.layer.reloadFile", json!({ "id": id })))?;
        assert_eq!(
            sample_document_pixel(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?, 0, 0),
            [40, 200, 90, 255]
        );
        let _ = std::fs::remove_file(&path);
        Ok(())
    }
}
