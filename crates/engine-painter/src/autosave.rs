//! Periodic `.pcz` auto-save snapshots and crash-recovery commands (`L2`, zero GUI).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::pcz::write_pcz_file;

static AUTOSAVE_INSTANCE_ID: AtomicU32 = AtomicU32::new(0);

/// Scopes [`default_autosave_dir`] to a `win_<id>` subdirectory for isolated `--new-window` instances.
pub fn set_autosave_instance_id(id: u32) {
    AUTOSAVE_INSTANCE_ID.store(id, Ordering::Relaxed);
}

/// Resolves the default directory for crash-recovery `.pcz` snapshots.
pub fn default_autosave_dir() -> PathBuf {
    let base = if let Ok(custom) = std::env::var("PHOTON_PAINTER_AUTOSAVE_DIR")
        && !custom.trim().is_empty()
    {
        PathBuf::from(custom)
    } else if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        PathBuf::from(xdg).join("photon-painter").join("autosave")
    } else if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        PathBuf::from(home).join(".local").join("share").join("photon-painter").join("autosave")
    } else {
        std::env::temp_dir().join("photon-painter").join("autosave")
    };
    let inst = AUTOSAVE_INSTANCE_ID.load(Ordering::Relaxed);
    if inst != 0 { base.join(format!("win_{inst}")) } else { base }
}

/// Canonical recovery file path for `doc_id` inside `dir`.
pub fn autosave_path_for(dir: &Path, doc_id: u64) -> PathBuf {
    dir.join(format!("doc_{doc_id}.pcz"))
}

/// Removes the crash-recovery `.pcz` snapshot for `doc_id` if present.
pub fn clear_autosave_for_doc(doc_id: u64) {
    let path = autosave_path_for(&default_autosave_dir(), doc_id);
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

fn resolve_dir(args: &Value) -> PathBuf {
    args.get("dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(default_autosave_dir, PathBuf::from)
}

/// Command `painter.doc.autosave`: writes lossless `.pcz` recovery snapshots for dirty documents.
pub fn handle_doc_autosave(session: &mut Session, args: &Value) -> Result<Value> {
    let dir = resolve_dir(args);
    let only_id = args.get("id").and_then(Value::as_u64);
    let docs_to_save: Vec<_> = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.documents.iter().filter(|d| d.dirty && only_id.is_none_or(|id| d.id == id)).cloned().collect()
    };

    if docs_to_save.is_empty() {
        return Ok(json!({ "saved_count": 0, "paths": [] }));
    }

    fs::create_dir_all(&dir)
        .map_err(|e| EngineError::Failed(format!("failed creating autosave dir `{}`: {e}", dir.display())))?;

    let mut paths = Vec::with_capacity(docs_to_save.len());
    for doc in &docs_to_save {
        let path = autosave_path_for(&dir, doc.id);
        let report = write_pcz_file(doc, &path)?;
        paths.push(report.path);
    }
    Ok(json!({ "saved_count": paths.len(), "paths": paths }))
}

/// Command `painter.doc.listRecovery`: lists available `.pcz` crash-recovery snapshots.
pub fn handle_doc_list_recovery(_session: &mut Session, args: &Value) -> Result<Value> {
    let dir = resolve_dir(args);
    let mut entries = Vec::new();
    if let Ok(read_dir) = fs::read_dir(&dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pcz"))
            {
                let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                entries.push(json!({
                    "path": path.to_string_lossy().into_owned(),
                    "name": name,
                    "bytes": bytes,
                }));
            }
        }
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "count": entries.len(), "files": entries }))
}

/// Command `painter.doc.recover`: opens one (or all) crash-recovery `.pcz` snapshots as dirty documents.
pub fn handle_doc_recover(session: &mut Session, args: &Value) -> Result<Value> {
    let dir = resolve_dir(args);
    let explicit_path = args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());

    let targets: Vec<PathBuf> = if let Some(p) = explicit_path {
        vec![PathBuf::from(p)]
    } else if let Ok(read_dir) = fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = read_dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pcz"))
            })
            .collect();
        files.sort();
        files
    } else {
        Vec::new()
    };

    if targets.is_empty() {
        return Ok(json!({ "recovered_ids": [], "count": 0 }));
    }

    let mut recovered_ids = Vec::with_capacity(targets.len());
    for path in targets {
        let doc_id = {
            let slot = session.slot_mut::<PainterDocumentSlot>()?;
            let id = slot.next_doc_id;
            slot.next_doc_id = id.saturating_add(1);
            id
        };
        let mut report = crate::pcz::open_pcz_file_with_title_mode(&path, doc_id, true)?;
        report.document.dirty = true;
        report.document.file_path = None;
        let title_base = report.document.title.trim_end_matches(".pcz");
        report.document.title = format!("{title_base} (Recovered)");
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let pushed_id = slot.push_document(report.document);
        slot.mark_opened_outside_history(pushed_id);
        let _ = fs::remove_file(&path);
        recovered_ids.push(doc_id);
    }
    if !recovered_ids.is_empty() {
        session.mark_history_baseline_dirty();
    }

    Ok(json!({ "recovered_ids": recovered_ids, "count": recovered_ids.len() }))
}

/// Command `painter.doc.discardRecovery`: deletes one or all `.pcz` recovery snapshots.
pub fn handle_doc_discard_recovery(_session: &mut Session, args: &Value) -> Result<Value> {
    let dir = resolve_dir(args);
    let explicit_path = args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let mut removed = 0usize;
    if let Some(p) = explicit_path {
        if fs::remove_file(p).is_ok() {
            removed = 1;
        }
    } else if let Ok(read_dir) = fs::read_dir(&dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pcz"))
                && fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
    }
    Ok(json!({ "removed": removed }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_painter_engine_core::{CommandInvocation, Install, Session};

    #[test]
    fn autosave_list_recover_and_discard_work_headlessly() -> Result<()> {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        let dir = std::env::temp_dir().join(format!("photon_painter_autosave_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dir_str = dir.to_string_lossy().into_owned();

        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "kind": "rectangle", "x0": 8.0, "y0": 8.0, "x1": 40.0, "y1": 40.0, "fill_color": [220, 40, 40, 255] }),
        ))?;

        let saved = session.execute(CommandInvocation::new("painter.doc.autosave", json!({ "dir": dir_str })))?;
        assert_eq!(saved.data["saved_count"], json!(1));

        let listed = session.execute(CommandInvocation::new("painter.doc.listRecovery", json!({ "dir": dir_str })))?;
        assert_eq!(listed.data["count"], json!(1));

        let recovered = session.execute(CommandInvocation::new("painter.doc.recover", json!({ "dir": dir_str })))?;
        assert_eq!(recovered.data["count"], json!(1));
        let listed_after =
            session.execute(CommandInvocation::new("painter.doc.listRecovery", json!({ "dir": dir_str })))?;
        assert_eq!(listed_after.data["count"], json!(0));

        // Re-autosave then discard
        session.execute(CommandInvocation::new("painter.doc.autosave", json!({ "dir": dir_str })))?;
        let discarded =
            session.execute(CommandInvocation::new("painter.doc.discardRecovery", json!({ "dir": dir_str })))?;
        assert!(discarded.data["removed"].as_u64().is_some_and(|n| n >= 1));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
