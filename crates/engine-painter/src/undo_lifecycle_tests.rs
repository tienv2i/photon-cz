//! Headless regression tests for multi-tab document lifecycle (`New`, failed `Open`,
//! two tabs, tab switching, `Close`, and `Reopen`) with Undo/Redo.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use photon_painter_engine_core::{CommandInvocation, EngineError, Install, Result, Session};
use serde_json::json;

use crate::compose::flatten_document;
use crate::doc::PainterDocumentSlot;
use crate::pcz::write_pcz_file;

static LIFECYCLE_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn new_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn unique_temp_dir(tag: &str) -> Result<PathBuf> {
    let seq = LIFECYCLE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("photon_painter_{tag}_{}_{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(format!("create temp dir: {e}")))?;
    Ok(dir)
}

fn build_pcz(path: &Path, width: u32, height: u32, color: [u8; 4], layer_name: &str) -> Result<()> {
    let mut s = new_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": width, "height": height })))?;
    s.execute(CommandInvocation::new("painter.layer.rename", json!({ "name": layer_name })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "target": "fg", "color": color })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [[8.0, 8.0], [24.0, 24.0]], "size": 8.0 }),
    ))?;
    let slot = s.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    write_pcz_file(doc, path)?;
    Ok(())
}

#[test]
fn new_doc_and_failed_open_keep_undo_consistent() -> Result<()> {
    let dir = unique_temp_dir("lifecycle_new_failed_open")?;
    let valid = dir.join("valid.pcz");
    let invalid = dir.join("corrupt.pcz");
    build_pcz(&valid, 48, 36, [20, 140, 220, 255], "BaseA")?;
    std::fs::write(&invalid, b"not a zip archive").map_err(|e| EngineError::Failed(e.to_string()))?;

    // 1. New Document + edit + undo preserves New Document, second undo removes it.
    let mut s_new = new_session();
    s_new.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    s_new.execute(CommandInvocation::new("painter.layer.rename", json!({ "name": "Renamed" })))?;
    s_new.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(s_new.slot::<PainterDocumentSlot>()?.documents.len(), 1);
    s_new.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    assert_eq!(s_new.slot::<PainterDocumentSlot>()?.documents.len(), 0);

    // 2. Open valid, then failed Open (missing + corrupt), then edit + undo restores valid doc.
    let mut s = new_session();
    s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": valid.to_string_lossy() })))?;
    let baseline_pixels = {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing valid doc".into()))?;
        flatten_document(doc)
    };
    assert!(
        s.execute(CommandInvocation::new(
            "painter.doc.open",
            json!({ "path": dir.join("missing.pcz").to_string_lossy() })
        ))
        .is_err()
    );
    assert!(
        s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": invalid.to_string_lossy() }))).is_err()
    );
    assert!(!s.can_undo(), "failed Open must not push undo history");

    s.execute(CommandInvocation::new(
        "painter.doc.resize",
        json!({ "width": 24, "height": 18, "mode": "exact", "filter": "lanczos3" }),
    ))?;
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 1);
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc".into()))?;
        assert_eq!((doc.size.width, doc.size.height), (48, 36));
        assert_eq!(flatten_document(doc), baseline_pixels);
    }

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn two_tabs_open_switch_and_undo_never_drop_or_corrupt_other_tab() -> Result<()> {
    let dir = unique_temp_dir("lifecycle_two_tabs")?;
    let file_a = dir.join("tab_a.pcz");
    let file_b = dir.join("tab_b.pcz");
    build_pcz(&file_a, 64, 48, [220, 40, 40, 255], "LayerA")?;
    build_pcz(&file_b, 40, 60, [40, 180, 90, 255], "LayerB")?;

    let mut s = new_session();
    let out_a = s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": file_a.to_string_lossy() })))?;
    let id_a = out_a.data["doc_id"].as_u64().ok_or_else(|| EngineError::Failed("missing id_a".into()))?;
    let orig_a_pixels = {
        let doc =
            s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc A".into()))?;
        flatten_document(doc)
    };

    // Edit Tab A
    s.execute(CommandInvocation::new("painter.layer.rename", json!({ "name": "LayerA_Edited" })))?;

    // Open Tab B (non-undoable) while Tab A already has undo history
    let out_b = s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": file_b.to_string_lossy() })))?;
    let id_b = out_b.data["doc_id"].as_u64().ok_or_else(|| EngineError::Failed("missing id_b".into()))?;
    let orig_b_pixels = {
        let doc =
            s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc B".into()))?;
        flatten_document(doc)
    };

    // Edit Tab B
    s.execute(CommandInvocation::new(
        "painter.doc.resize",
        json!({ "width": 20, "height": 30, "mode": "exact", "filter": "lanczos3" }),
    ))?;

    // Switch to Tab A and undo twice (first undoes Tab B resize, second undoes Tab A rename)
    s.execute(CommandInvocation::new("painter.doc.select", json!({ "id": id_a })))?;
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 2, "undo #1 must keep both tabs open");
        let doc_a = slot.documents.iter().find(|d| d.id == id_a).ok_or_else(|| EngineError::Failed("lost A".into()))?;
        let doc_b = slot.documents.iter().find(|d| d.id == id_b).ok_or_else(|| EngineError::Failed("lost B".into()))?;
        assert_eq!(doc_a.layers[0].name, "LayerA_Edited");
        assert_eq!((doc_b.size.width, doc_b.size.height), (40, 60));
        assert_eq!(flatten_document(doc_b), orig_b_pixels);
    }

    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 2, "undo #2 must NOT drop Tab B opened after Initial snapshot");
        let doc_a = slot.documents.iter().find(|d| d.id == id_a).ok_or_else(|| EngineError::Failed("lost A".into()))?;
        let doc_b = slot.documents.iter().find(|d| d.id == id_b).ok_or_else(|| EngineError::Failed("lost B".into()))?;
        assert_eq!(doc_a.layers[0].name, "LayerA");
        assert_eq!(flatten_document(doc_a), orig_a_pixels);
        assert_eq!((doc_b.size.width, doc_b.size.height), (40, 60));
        assert_eq!(flatten_document(doc_b), orig_b_pixels);
    }

    // Redo twice restores both edits without losing either tab
    s.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    s.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 2);
        let doc_a = slot.documents.iter().find(|d| d.id == id_a).ok_or_else(|| EngineError::Failed("lost A".into()))?;
        let doc_b = slot.documents.iter().find(|d| d.id == id_b).ok_or_else(|| EngineError::Failed("lost B".into()))?;
        assert_eq!(doc_a.layers[0].name, "LayerA_Edited");
        assert_eq!((doc_b.size.width, doc_b.size.height), (20, 30));
    }

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn close_and_reopen_do_not_resurrect_closed_tab_or_lose_reopened_tab() -> Result<()> {
    let dir = unique_temp_dir("lifecycle_close_reopen")?;
    let file_a = dir.join("close_a.pcz");
    let file_b = dir.join("close_b.pcz");
    build_pcz(&file_a, 48, 48, [190, 90, 20, 255], "OrigA")?;
    build_pcz(&file_b, 32, 32, [60, 80, 210, 255], "OrigB")?;

    let mut s = new_session();
    let id_a = s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": file_a.to_string_lossy() })))?.data
        ["doc_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing id_a".into()))?;
    let id_b = s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": file_b.to_string_lossy() })))?.data
        ["doc_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing id_b".into()))?;

    // Edit Tab A, then closeSaved removes unmodified Tab B outside undo history
    s.execute(CommandInvocation::new("painter.doc.select", json!({ "id": id_a })))?;
    s.execute(CommandInvocation::new("painter.layer.rename", json!({ "name": "DirtyA" })))?;
    s.execute(CommandInvocation::new("painter.doc.closeSaved", json!({})))?;
    assert_eq!(s.slot::<PainterDocumentSlot>()?.documents.len(), 1);

    // Undo on Tab A must revert Tab A without resurrecting closed Tab B
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 1, "closed Tab B must not be resurrected");
        assert!(slot.documents.iter().all(|d| d.id != id_b));
        assert_eq!(slot.active_id, Some(id_a));
        assert_eq!(slot.documents[0].layers[0].name, "OrigA");
    }

    // Close Tab A, reopen file_a -> gets a fresh ID -> edit + undo must preserve reopened Tab A
    s.execute(CommandInvocation::new("painter.doc.close", json!({ "id": id_a, "force": true })))?;
    assert!(s.slot::<PainterDocumentSlot>()?.documents.is_empty());

    let reopened_id = s
        .execute(CommandInvocation::new("painter.doc.open", json!({ "path": file_a.to_string_lossy() })))?
        .data["doc_id"]
        .as_u64()
        .ok_or_else(|| EngineError::Failed("missing reopened_id".into()))?;
    assert_ne!(reopened_id, id_a);

    s.execute(CommandInvocation::new(
        "painter.doc.crop",
        json!({ "x0": 4, "y0": 4, "x1": 36, "y1": 36, "preserve_pixels": false }),
    ))?;
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 1);
        assert_eq!(slot.active_id, Some(reopened_id));
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing reopened doc".into()))?;
        assert_eq!((doc.size.width, doc.size.height), (48, 48));
        assert_eq!(doc.layers[0].name, "OrigA");
    }

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
