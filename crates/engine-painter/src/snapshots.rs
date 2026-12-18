//! Krita/Photoshop-style in-session Document Snapshots (`L2`, zero GUI).
//!
//! Lets artists capture named non-destructive milestones (`"Sketch"`, `"Flat Colors"`, etc.)
//! and restore any snapshot in one click (fully undoable without losing saved snapshots).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerNode, PainterDocumentSlot};
use crate::geom::PixelSize;

/// Reserved ID for the automatic `Original` document snapshot.
pub const ORIGINAL_SNAPSHOT_ID: u64 = u64::MAX;
/// Reserved ID for the automatic `Last Saved` document snapshot.
pub const LAST_SAVED_SNAPSHOT_ID: u64 = u64::MAX - 1;

/// In-session milestone snapshot of a document's layer stack and canvas dimensions.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentSnapshot {
    pub id: u64,
    pub name: String,
    pub layer_count: usize,
    pub size: PixelSize,
    pub background_rgba: [u8; 4],
    pub layers: Vec<LayerNode>,
    pub active_layer_id: Option<u64>,
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

/// Command `painter.snapshot.create`: captures the current document layers as a named snapshot.
pub fn handle_snapshot_create(session: &mut Session, args: &Value) -> Result<Value> {
    let custom_name = args.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let id = doc.next_snapshot_id;
    doc.next_snapshot_id = doc.next_snapshot_id.saturating_add(1);
    let name = custom_name.map_or_else(|| format!("Snapshot {id}"), str::to_string);
    let snap = DocumentSnapshot {
        id,
        name: name.clone(),
        layer_count: doc.total_layer_count(),
        size: doc.size,
        background_rgba: doc.background_rgba,
        layers: doc.layers.clone(),
        active_layer_id: doc.active_layer_id,
    };
    doc.snapshots.push(snap);
    let count = doc.snapshots.len();
    Ok(json!({ "id": id, "name": name, "count": count }))
}

/// Command `painter.snapshot.restore`: restores a saved snapshot onto the active document (undoable).
pub fn handle_snapshot_restore(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.snapshot.restore".to_string(),
        message: "missing integer `id`".to_string(),
    })?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let snap = doc
        .original_snapshot
        .as_deref()
        .filter(|s| s.id == id)
        .or_else(|| doc.last_saved_snapshot.as_deref().filter(|s| s.id == id))
        .or_else(|| doc.snapshots.iter().find(|s| s.id == id))
        .cloned()
        .ok_or_else(|| EngineError::Failed(format!("snapshot {id} not found")))?;
    doc.size = snap.size;
    doc.background_rgba = snap.background_rgba;
    doc.layers = snap.layers;
    doc.active_layer_id = snap.active_layer_id.or_else(|| doc.layers.last().map(|l| l.id));
    doc.move_layer_selection.clear();
    doc.selection = None;
    doc.touch();
    Ok(json!({ "id": snap.id, "name": snap.name, "restored": true }))
}

/// Command `painter.snapshot.delete`: removes a saved snapshot by `id`.
pub fn handle_snapshot_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.snapshot.delete".to_string(),
        message: "missing integer `id`".to_string(),
    })?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let before = doc.snapshots.len();
    doc.snapshots.retain(|s| s.id != id);
    if doc.snapshots.len() == before {
        return Err(EngineError::Failed(format!("snapshot {id} not found")));
    }
    Ok(json!({ "id": id, "deleted": true, "remaining": doc.snapshots.len() }))
}

/// Command `painter.snapshot.rename`: renames a saved snapshot by `id`.
pub fn handle_snapshot_rename(session: &mut Session, args: &Value) -> Result<Value> {
    let bad = |msg: &str| EngineError::InvalidParams { command: "painter.snapshot.rename".into(), message: msg.into() };
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| bad("missing integer `id`"))?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("missing non-empty string `name`"))?;
    if id == ORIGINAL_SNAPSHOT_ID || id == LAST_SAVED_SNAPSHOT_ID {
        return Err(bad("cannot rename built-in snapshot"));
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let snap = doc
        .snapshots
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or_else(|| EngineError::Failed(format!("snapshot {id} not found")))?;
    snap.name = name.to_string();
    Ok(json!({ "id": id, "name": snap.name }))
}

/// Command `painter.snapshot.list`: lists all snapshots on the active document.
pub fn handle_snapshot_list(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(no_doc)?;
    let items: Vec<Value> =
        doc.snapshots.iter().map(|s| json!({ "id": s.id, "name": s.name, "layer_count": s.layer_count })).collect();
    Ok(json!({ "snapshots": items }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::registry::Install;
    use photon_painter_engine_core::{CommandInvocation, Session};
    use serde_json::json;

    use crate::doc::PainterDocumentSlot;

    fn test_session() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        Session::from_install(install)
    }

    #[test]
    fn snapshot_create_restore_undo_and_delete_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = test_session();
        s.execute(CommandInvocation::new("painter.doc.new", json!({ "title": "Snaps", "width": 64, "height": 64 })))?;
        let created = s.execute(CommandInvocation::new("painter.snapshot.create", json!({ "name": "Base" })))?;
        let snap_id = created.data["id"].as_u64().ok_or("missing snap id")?;
        assert_eq!(created.data["name"], "Base");

        // Add two more layers after the snapshot
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L2" })))?;
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L3" })))?;
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.total_layer_count(), 3);

        // Restore snapshot → back to 1 layer, snapshot list preserved
        s.execute(CommandInvocation::new("painter.snapshot.restore", json!({ "id": snap_id })))?;
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.total_layer_count(), 1);
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.snapshots.len(), 1);

        // Undo restore → back to 3 layers, snapshot list STILL preserved!
        s.undo()?;
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.total_layer_count(), 3);
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.snapshots.len(), 1);

        // Rename snapshot and verify empty/built-in names are rejected
        let renamed =
            s.execute(CommandInvocation::new("painter.snapshot.rename", json!({ "id": snap_id, "name": "  Flat  " })))?;
        assert_eq!(renamed.data["name"], "Flat");
        assert!(
            s.execute(CommandInvocation::new("painter.snapshot.rename", json!({ "id": snap_id, "name": " " })))
                .is_err()
        );
        assert!(
            s.execute(CommandInvocation::new(
                "painter.snapshot.rename",
                json!({ "id": super::ORIGINAL_SNAPSHOT_ID, "name": "Nope" })
            ))
            .is_err()
        );

        // Delete snapshot
        s.execute(CommandInvocation::new("painter.snapshot.delete", json!({ "id": snap_id })))?;
        assert!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.snapshots.is_empty());

        // Original auto-snapshot is always present and can restore back to initial 1-layer state.
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Extra" })))?;
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.total_layer_count(), 4);
        s.execute(CommandInvocation::new("painter.snapshot.restore", json!({ "id": super::ORIGINAL_SNAPSHOT_ID })))?;
        assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?.total_layer_count(), 1);
        Ok(())
    }
}
