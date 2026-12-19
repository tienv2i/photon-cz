//! Headless regression tests for Undo/Redo after `painter.doc.open`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use photon_painter_engine_core::{CommandInvocation, EngineError, Install, Result, Session};
use serde_json::{Value, json};

use crate::compose::flatten_document;
use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::pcz::write_pcz_file;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn new_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn unique_temp_dir(tag: &str) -> Result<PathBuf> {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("photon_painter_{tag}_{}_{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(format!("create temp dir: {e}")))?;
    Ok(dir)
}

/// Creates a self-contained `.pcz` fixture with both raster pixels and a vector shape layer.
fn build_fixture_pcz(path: &Path, width: u32, height: u32, fill: [u8; 4]) -> Result<()> {
    let mut s = new_session();
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": width, "height": height, "title": "Fixture" }),
    ))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "target": "fg", "color": fill })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [[12.0, 12.0], [44.0, 36.0]], "size": 10.0 }),
    ))?;
    s.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle",
            "x0": 16.0,
            "y0": 20.0,
            "x1": 60.0,
            "y1": 72.0,
            "fill_color": [220, 60, 40, 255]
        }),
    ))?;
    let slot = s.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing fixture doc".into()))?;
    write_pcz_file(doc, path)?;
    Ok(())
}

struct DocSnapshot {
    doc_id: u64,
    size: (u32, u32),
    layer_names: Vec<String>,
    vector_paths: Vec<Option<Value>>,
    pixels: Vec<u8>,
}

fn capture_doc_snapshot(doc: &PainterDocument) -> DocSnapshot {
    let layer_names = doc.layers.iter().map(|l| l.name.clone()).collect();
    let vector_paths = doc
        .layers
        .iter()
        .filter_map(|l| match &l.kind {
            LayerKind::Vector(v) => Some(serde_json::to_value(&v.path).ok()),
            _ => None,
        })
        .collect();
    DocSnapshot {
        doc_id: doc.id,
        size: (doc.size.width, doc.size.height),
        layer_names,
        vector_paths,
        pixels: flatten_document(doc),
    }
}

fn assert_matches_snapshot(doc: &PainterDocument, expected: &DocSnapshot, ctx: &str) {
    assert_eq!(doc.id, expected.doc_id, "{ctx}: doc_id mismatch");
    assert_eq!((doc.size.width, doc.size.height), expected.size, "{ctx}: dimensions mismatch");
    let names: Vec<String> = doc.layers.iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, expected.layer_names, "{ctx}: layer names mismatch");
    let vec_paths: Vec<Option<Value>> = doc
        .layers
        .iter()
        .filter_map(|l| match &l.kind {
            LayerKind::Vector(v) => Some(serde_json::to_value(&v.path).ok()),
            _ => None,
        })
        .collect();
    assert_eq!(vec_paths, expected.vector_paths, "{ctx}: vector paths mismatch");
    assert_eq!(flatten_document(doc), expected.pixels, "{ctx}: flattened pixels mismatch");
}

fn run_single_edit_after_open_case(
    fixture: &Path,
    export_path: &Path,
    case_name: &str,
    edit_cmd: &str,
    edit_params: Value,
    expected_after_redo_size: (u32, u32),
    expected_after_redo_layer_name: Option<&str>,
) -> Result<()> {
    let mut s = new_session();
    let hist_before_open = s.history_entries().len();

    s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": fixture.to_string_lossy() })))?;
    assert!(!s.can_undo(), "{case_name}: Open must remain outside Undo stack");
    assert_eq!(s.history_entries().len(), hist_before_open, "{case_name}: Open must not add history entry");

    let baseline = {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 1, "{case_name}: expected 1 open document");
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc after open".into()))?;
        capture_doc_snapshot(doc)
    };

    s.execute(CommandInvocation::new(edit_cmd, edit_params))?;
    assert!(s.can_undo(), "{case_name}: edit must be undoable");

    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(
            slot.documents.len(),
            1,
            "{case_name}: Undo lost the opened document (documents.len() == {}, active_id == {:?})",
            slot.documents.len(),
            slot.active_id
        );
        assert_eq!(slot.active_id, Some(baseline.doc_id), "{case_name}: Undo lost active_id focus");
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc after undo".into()))?;
        assert_matches_snapshot(doc, &baseline, case_name);
    }
    assert!(!s.can_undo(), "{case_name}: Open must still not be undoable after undoing first edit");
    assert!(s.can_redo(), "{case_name}: Redo must be enabled after Undo");

    // Export must remain enabled and succeed after Undo.
    s.execute(CommandInvocation::new("painter.doc.export", json!({ "path": export_path.to_string_lossy() })))?;
    assert!(export_path.is_file(), "{case_name}: exported PNG missing");

    // Redo must restore the edit.
    s.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc after redo".into()))?;
        assert_eq!(
            (doc.size.width, doc.size.height),
            expected_after_redo_size,
            "{case_name}: Redo did not restore edited size"
        );
        if let Some(expected_name) = expected_after_redo_layer_name {
            let active_name = doc.active_layer().map(|l| l.name.as_str());
            assert_eq!(active_name, Some(expected_name), "{case_name}: Redo did not restore renamed layer");
        }
    }
    Ok(())
}

#[test]
fn undo_first_edit_after_open_preserves_doc_dimensions_pixels_vector_and_layers() -> Result<()> {
    let dir = unique_temp_dir("undo_after_open")?;
    let fixture = dir.join("fixture.pcz");
    build_fixture_pcz(&fixture, 80, 100, [30, 160, 210, 255])?;

    run_single_edit_after_open_case(
        &fixture,
        &dir.join("resize-undo.png"),
        "resize",
        "painter.doc.resize",
        json!({ "width": 40, "height": 50, "mode": "exact", "filter": "lanczos3" }),
        (40, 50),
        None,
    )?;
    run_single_edit_after_open_case(
        &fixture,
        &dir.join("crop-undo.png"),
        "crop",
        "painter.doc.crop",
        json!({ "x0": 10, "y0": 8, "x1": 70, "y1": 80, "preserve_pixels": false }),
        (60, 72),
        None,
    )?;
    run_single_edit_after_open_case(
        &fixture,
        &dir.join("crop-keep-undo.png"),
        "crop-keep",
        "painter.doc.crop",
        json!({ "x0": 10, "y0": 8, "x1": 70, "y1": 80, "preserve_pixels": true }),
        (60, 72),
        None,
    )?;
    run_single_edit_after_open_case(
        &fixture,
        &dir.join("rename-undo.png"),
        "rename",
        "painter.layer.rename",
        json!({ "name": "Test" }),
        (80, 100),
        Some("Test"),
    )?;

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn two_edits_after_open_undo_twice_and_redo_twice() -> Result<()> {
    let dir = unique_temp_dir("undo_after_open_two_edits")?;
    let fixture = dir.join("fixture.pcz");
    build_fixture_pcz(&fixture, 80, 100, [40, 190, 110, 255])?;

    let mut s = new_session();
    s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": fixture.to_string_lossy() })))?;
    let baseline = {
        let slot = s.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc".into()))?;
        capture_doc_snapshot(doc)
    };
    let orig_active_layer_name = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer())
        .map(|l| l.name.clone())
        .ok_or_else(|| EngineError::Failed("missing active layer".into()))?;

    // Edit 1: Resize
    s.execute(CommandInvocation::new(
        "painter.doc.resize",
        json!({ "width": 40, "height": 50, "mode": "exact", "filter": "lanczos3" }),
    ))?;
    // Edit 2: Rename active layer
    s.execute(CommandInvocation::new("painter.layer.rename", json!({ "name": "Next" })))?;

    // Undo #1 -> reverts Rename, keeps Resize
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing active doc after undo 1".into()))?;
        assert_eq!((doc.size.width, doc.size.height), (40, 50));
        assert_eq!(doc.active_layer().map(|l| l.name.as_str()), Some(orig_active_layer_name.as_str()));
    }

    // Undo #2 -> reverts Resize, back to exact post-Open baseline
    s.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    {
        let slot = s.slot::<PainterDocumentSlot>()?;
        assert_eq!(slot.documents.len(), 1);
        assert_eq!(slot.active_id, Some(baseline.doc_id));
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing active doc after undo 2".into()))?;
        assert_matches_snapshot(doc, &baseline, "two-edits-undo-2");
    }
    assert!(!s.can_undo());
    assert!(s.can_redo());

    // Redo #1 -> restores Resize
    s.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing active doc after redo 1".into()))?;
        assert_eq!((doc.size.width, doc.size.height), (40, 50));
        assert_eq!(doc.active_layer().map(|l| l.name.as_str()), Some(orig_active_layer_name.as_str()));
    }

    // Redo #2 -> restores Rename
    s.execute(CommandInvocation::new("engine.history.redo", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing active doc after redo 2".into()))?;
        assert_eq!((doc.size.width, doc.size.height), (40, 50));
        assert_eq!(doc.active_layer().map(|l| l.name.as_str()), Some("Next"));
    }
    assert!(!s.can_redo());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
