//! Tab-first file-open routing, single-instance forwarding, and drag-and-drop batching (`L6`).

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use iced::{Task, window};
use photon_painter_automation::{RpcClient, default_instance_file, probe_live_instance};
use photon_painter_engine::painter::{ImportDocumentReport, open_document_from_path};
use photon_painter_engine::{PainterDocumentSlot, PainterState, resolve_startup_path};
use serde_json::json;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

/// Maximum concurrent file-decode worker threads for multi-file batch opens.
const MAX_DECODE_WORKERS: usize = 4;

/// Default loopback TCP RPC port used by the primary `photon-painter` GUI instance.
pub(crate) const DEFAULT_CONTROL_PORT: u16 = 7879;

struct DecodedOpenItem {
    path: PathBuf,
    result: Result<ImportDocumentReport, String>,
}

struct DecodedOpenBatchInner {
    items: Vec<DecodedOpenItem>,
    last_already_open: Option<u64>,
}

/// Move-once, `Clone + Debug` payload carrying decoded documents from the background worker pool.
#[derive(Clone)]
pub struct DecodedOpenBatch(Arc<Mutex<Option<DecodedOpenBatchInner>>>);

impl fmt::Debug for DecodedOpenBatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecodedOpenBatch").finish_non_exhaustive()
    }
}

/// Decodes `paths` outside `Mutex<Session>` using a bounded worker pool while preserving input order.
pub(crate) fn decode_paths_parallel(paths: Vec<PathBuf>, last_already_open: Option<u64>) -> DecodedOpenBatch {
    let count = paths.len();
    let results: Mutex<Vec<Option<DecodedOpenItem>>> = Mutex::new((0..count).map(|_| None).collect());
    let next_idx = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(2, std::num::NonZeroUsize::get)
        .clamp(1, MAX_DECODE_WORKERS)
        .min(count.max(1));

    if count > 0 {
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = paths.get(idx) else {
                            break;
                        };
                        let result = open_document_from_path(path, 0).map_err(|e| e.to_string());
                        if let Ok(mut guard) = results.lock() {
                            guard[idx] = Some(DecodedOpenItem { path: path.clone(), result });
                        }
                    }
                });
            }
        });
    }

    let items = results.into_inner().map(|v| v.into_iter().flatten().collect()).unwrap_or_default();
    DecodedOpenBatch(Arc::new(Mutex::new(Some(DecodedOpenBatchInner { items, last_already_open }))))
}

/// Normalizes a CLI/drop path into an absolute filesystem path string (decoding `file://` URIs).
pub(crate) fn normalize_absolute_path(raw: &Path) -> PathBuf {
    let resolved = resolve_startup_path(raw);
    let abs = if resolved.is_absolute() {
        resolved
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(resolved)
    } else {
        resolved
    };
    std::fs::canonicalize(&abs).unwrap_or(abs)
}

/// Forwards `files` to an already-running primary instance via `window.openFiles`.
///
/// Returns `true` when the live instance accepted the request and the caller should exit.
pub(crate) fn try_forward_to_existing_instance(files: &[PathBuf]) -> bool {
    let Some(info) = probe_live_instance(&default_instance_file()) else {
        return false;
    };
    if info.pid == std::process::id() {
        return false;
    }
    let paths: Vec<String> = files.iter().map(|p| normalize_absolute_path(p).to_string_lossy().into_owned()).collect();
    let client = RpcClient::new(format!("127.0.0.1:{}", info.port));
    client.call("window.openFiles", json!({ "paths": paths })).is_ok()
}

/// Schedules a short 30 ms flush tick to coalesce multi-file OS drag-and-drop bursts into one batch.
pub(crate) fn schedule_drop_flush(seq: u64) -> Task<PainterMsg> {
    Task::perform(
        async move {
            let (tx, rx) = iced::futures::channel::oneshot::channel();
            let _ = std::thread::Builder::new().name("painter-drop-flush".to_string()).spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(30));
                let _ = tx.send(());
            });
            let _ = rx.await;
        },
        move |_| PainterMsg::FlushDroppedFiles(seq),
    )
}

impl PainterApp {
    pub(crate) fn handle_open_files_dialog_finished(
        &mut self,
        res: photon_painter_system_dialog::SystemDialogFilesResult,
    ) -> Task<PainterMsg> {
        if !self.system_dialogs.complete(res.id) {
            return Task::none();
        }
        if res.paths.is_empty() {
            self.refresh_snapshot();
            return Task::none();
        }
        self.open_paths_in_tabs(res.paths, false)
    }

    pub(crate) fn handle_file_dropped(&mut self, path: PathBuf) -> Task<PainterMsg> {
        self.pending_dropped_files.push(path);
        self.drop_flush_seq = self.drop_flush_seq.wrapping_add(1);
        schedule_drop_flush(self.drop_flush_seq)
    }

    pub(crate) fn handle_flush_dropped_files(&mut self, seq: u64) -> Task<PainterMsg> {
        if seq != self.drop_flush_seq || self.pending_dropped_files.is_empty() {
            return Task::none();
        }
        let paths = std::mem::take(&mut self.pending_dropped_files);
        self.open_paths_in_tabs(paths, true)
    }

    /// Returns `true` when a modal dialog, studio overlay, or active document transform/text session
    /// is open so incoming external files should open in background tabs instead of hijacking focus.
    pub(crate) fn has_blocking_overlay_or_session(&self) -> bool {
        if self.system_dialogs.is_open()
            || self.snapshot.ui_dialog.is_some()
            || self.snapshot.new_doc_dialog.is_some()
            || self.snapshot.color_picker.is_some()
            || self.snapshot.gradient_editor.is_some()
            || self.liquify_ui.is_some()
            || self.camera_raw_ui.is_some()
            || self.ai_studio_ui.is_some()
            || self.ai_models_ui.is_some()
            || self.levels_dialog.is_some()
            || self.curves_dialog.is_some()
            || self.gradient_editor.is_some()
        {
            return true;
        }
        self.session.lock().ok().is_some_and(|guard| {
            guard
                .slot::<PainterState>()
                .is_ok_and(|ws| ws.active_transform.is_some() || ws.active_inline_text.is_some())
        })
    }

    fn partition_open_paths(&self, paths: Vec<PathBuf>) -> (Vec<PathBuf>, Option<u64>) {
        let mut to_decode = Vec::new();
        let mut seen = HashSet::new();
        let mut last_already_open = None;
        let open_docs: Vec<(u64, PathBuf)> = self
            .session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<PainterDocumentSlot>().ok().map(|s| {
                    s.documents
                        .iter()
                        .filter_map(|d| d.file_path.as_deref().map(|p| (d.id, normalize_absolute_path(Path::new(p)))))
                        .collect()
                })
            })
            .unwrap_or_default();

        for raw in paths {
            let norm = normalize_absolute_path(&raw);
            if let Some((doc_id, _)) = open_docs.iter().find(|(_, p)| *p == norm) {
                last_already_open = Some(*doc_id);
                continue;
            }
            if seen.insert(norm.clone()) {
                last_already_open = None;
                to_decode.push(norm);
            }
        }
        (to_decode, last_already_open)
    }

    /// Opens `paths` as tabs using a background worker pool, activating only the last tab
    /// (or keeping all in background when a blocking modal/studio overlay is active).
    pub(crate) fn open_paths_in_tabs(&mut self, paths: Vec<PathBuf>, raise_window: bool) -> Task<PainterMsg> {
        let raise_task = if raise_window {
            window::oldest().then(|id| id.map_or_else(Task::none, window::gain_focus))
        } else {
            Task::none()
        };
        if paths.is_empty() {
            return raise_task;
        }

        let (to_decode, last_already_open) = self.partition_open_paths(paths);
        if to_decode.is_empty() {
            if let Some(doc_id) = last_already_open {
                let background = self.has_blocking_overlay_or_session();
                self.activate_existing_tab(doc_id, background);
            }
            return raise_task;
        }

        let decode_task = Task::perform(
            async move {
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                let _ = std::thread::Builder::new().name("painter-batch-open".to_string()).spawn(move || {
                    let _ = tx.send(decode_paths_parallel(to_decode, last_already_open));
                });
                rx.await.unwrap_or_else(|_| {
                    DecodedOpenBatch(Arc::new(Mutex::new(Some(DecodedOpenBatchInner {
                        items: Vec::new(),
                        last_already_open,
                    }))))
                })
            },
            PainterMsg::BatchOpenFinished,
        );
        Task::batch([raise_task, decode_task])
    }

    fn activate_existing_tab(&mut self, doc_id: u64, background: bool) {
        if let Ok(mut guard) = self.session.lock()
            && let Ok(slot) = guard.slot_mut::<PainterDocumentSlot>()
        {
            let prev = slot.active_id;
            if let Some(path) = slot.documents.iter().find(|d| d.id == doc_id).and_then(|d| d.file_path.clone()) {
                slot.record_recent(Path::new(&path));
            }
            if !background {
                slot.select_document(doc_id);
                if prev != Some(doc_id)
                    && let Ok(ws) = guard.slot_mut::<PainterState>()
                {
                    ws.selected_path_node = None;
                    ws.active_path_edit = None;
                    ws.quick_mask = false;
                }
            }
        }
        self.refresh_snapshot();
    }

    /// Commits a decoded batch under one short `Session` lock, persisting history and refreshing once.
    pub(crate) fn apply_decoded_batch(&mut self, batch: DecodedOpenBatch) {
        let Some(inner) = batch.0.lock().ok().and_then(|mut g| g.take()) else {
            return;
        };
        let background = self.has_blocking_overlay_or_session();
        let mut opened = 0usize;
        let mut errors = Vec::new();
        let mut last_target_id = inner.last_already_open;
        let mut touched_recent = false;

        if let Ok(mut guard) = self.session.lock() {
            let prev_active = guard.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_id);
            if let Ok(slot) = guard.slot_mut::<PainterDocumentSlot>() {
                for item in inner.items {
                    let norm_str = item.path.to_string_lossy().into_owned();
                    if let Some(existing_id) = slot
                        .documents
                        .iter()
                        .find(|d| d.file_path.as_deref().is_some_and(|p| p == norm_str))
                        .map(|d| d.id)
                    {
                        slot.record_recent_no_persist(&item.path);
                        touched_recent = true;
                        last_target_id = Some(existing_id);
                        continue;
                    }
                    match item.result {
                        Ok(mut report) => {
                            report.document.id = slot.next_doc_id;
                            report.document.file_path = Some(norm_str);
                            let id = slot.push_document_batch_entry(report.document);
                            slot.mark_opened_outside_history(id);
                            touched_recent = true;
                            opened += 1;
                            last_target_id = Some(id);
                        }
                        Err(err) => errors.push(err),
                    }
                }
                if touched_recent {
                    slot.persist_history();
                }
                if !background && let Some(target) = last_target_id {
                    slot.select_document(target);
                }
            }
            let next_active = guard.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_id);
            if opened > 0 || (!background && next_active != prev_active) {
                guard.mark_history_baseline_dirty();
            }
            if !background
                && next_active != prev_active
                && let Ok(ws) = guard.slot_mut::<PainterState>()
            {
                ws.selected_path_node = None;
                ws.active_path_edit = None;
                ws.quick_mask = false;
            }
        }

        if !errors.is_empty() {
            let prefix = self.tr_key("painter.status.open_failed");
            self.status_message = Some(format!("{prefix}: {}", errors.join("; ")));
        } else if background && opened > 0 {
            let label = self.tr_key("painter.status.opened_background");
            self.status_message = Some(format!("{label} ({opened})"));
        } else if opened > 0 {
            self.status_message = None;
        }

        self.refresh_snapshot();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use photon_painter_automation::{LiveControlServer, RpcClient};
    use photon_painter_engine::{CommandInvocation, EngineError, PainterDocumentSlot, Session};
    use serde_json::json;

    use super::decode_paths_parallel;
    use crate::PainterApp;

    #[test]
    fn batch_open_activates_last_tab_handles_partial_failure_and_respects_modal() -> photon_painter_engine::Result<()> {
        let dir = std::env::temp_dir().join(format!("photon_painter_file_open_p3_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
        let p1 = dir.join("a.png");
        let p2 = dir.join("b.png");
        let p3 = dir.join("c.png");
        let missing = dir.join("does_not_exist.png");
        let rgba = vec![200u8; 4 * 4 * 4];
        photon_painter_engine::save_rgba8_png(&p1, 4, 4, &rgba)?;
        photon_painter_engine::save_rgba8_png(&p2, 4, 4, &rgba)?;
        photon_painter_engine::save_rgba8_png(&p3, 4, 4, &rgba)?;

        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        let (to_decode, last_existing) = app.partition_open_paths(vec![p1.clone(), missing, p2.clone(), p1.clone()]);
        assert_eq!(to_decode.len(), 3, "duplicate path inside batch must be deduplicated");
        let batch = decode_paths_parallel(to_decode, last_existing);
        app.apply_decoded_batch(batch);
        let active_title = {
            let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
            let slot = g.slot::<PainterDocumentSlot>()?;
            assert_eq!(slot.documents.len(), 2, "valid files must still open when one fails");
            slot.active_doc().map(|d| d.title.clone())
        };
        assert_eq!(active_title.as_deref(), Some("b.png"), "batch open must activate the last valid tab");
        assert!(app.status_message.is_some(), "partial failure must report status message");

        // Open a blocking modal dialog, then apply batch -> must open in background.
        app.exec("test.modal", CommandInvocation::new("painter.newDocDialog.open", json!({})));
        assert!(app.has_blocking_overlay_or_session());
        let batch3 = decode_paths_parallel(vec![p3], None);
        app.apply_decoded_batch(batch3);
        let after = {
            let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
            let slot = g.slot::<PainterDocumentSlot>()?;
            assert_eq!(slot.documents.len(), 3);
            slot.active_doc().map(|d| d.title.clone())
        };
        assert_eq!(after.as_deref(), Some("b.png"), "external open while modal is open must stay in background");
        assert!(app.status_message.as_ref().is_some_and(|m| m.contains("1")));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn rpc_window_open_files_forwards_paths_to_handler() -> Result<(), Box<dyn std::error::Error>> {
        let session = Arc::new(Mutex::new(Session::painter()));
        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let rx_clone = Arc::clone(&received);
        let server = LiveControlServer::start_with_open_handler(
            0,
            session,
            Arc::new(|_| {}),
            Some(Arc::new(move |paths| {
                if let Ok(mut g) = rx_clone.lock() {
                    g.extend(paths);
                }
            })),
        )?;
        let client = RpcClient::new(server.addr().to_string());
        let res = client.call("window.openFiles", json!({ "paths": ["/tmp/x.png", "/tmp/y.png"] }))?;
        assert_eq!(res["accepted"], json!(2));
        let got = received.lock().map_err(|_| "lock")?.clone();
        assert_eq!(got, vec!["/tmp/x.png", "/tmp/y.png"]);
        Ok(())
    }

    #[test]
    fn alt_digit_jumps_tabs_across_all_control_schemes_and_queues_scroll() -> photon_painter_engine::Result<()> {
        use iced::keyboard::{Key, Modifiers};
        use photon_painter_engine::CanvasControlScheme;

        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        for title in ["t1", "t2", "t3"] {
            app.exec(
                "test.new",
                CommandInvocation::new("painter.doc.new", json!({ "title": title, "width": 16, "height": 16 })),
            );
        }
        let ids: Vec<u64> = {
            let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
            g.slot::<PainterDocumentSlot>()?.documents.iter().map(|d| d.id).collect()
        };
        assert_eq!(ids.len(), 3);

        for scheme in [CanvasControlScheme::Photoshop, CanvasControlScheme::Krita, CanvasControlScheme::Hybrid] {
            app.snapshot.canvas_control_scheme = scheme;
            app.pending_tab_bar_scroll = None;
            let _ = app.handle_key_shortcut(Key::Character("1".into()), Modifiers::ALT);
            assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.id), Some(ids[0]));
            assert_eq!(app.pending_tab_bar_scroll, Some(0.0));

            let _ = app.handle_key_shortcut(Key::Character("9".into()), Modifiers::ALT);
            assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.id), Some(ids[2]));
            assert_eq!(app.pending_tab_bar_scroll, Some(1.0));

            let _ = app.handle_key_shortcut(Key::Character("2".into()), Modifiers::ALT);
            assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.id), Some(ids[1]));
            assert_eq!(app.pending_tab_bar_scroll, Some(0.5));
        }
        Ok(())
    }

    #[test]
    fn gui_ctrl_z_after_async_file_open_preserves_document_for_all_four_edits() -> photon_painter_engine::Result<()> {
        use iced::keyboard::{Key, Modifiers};

        let dir = std::env::temp_dir().join(format!("photon_painter_gui_ctrl_z_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
        let img_path = dir.join("sample.png");
        let rgba = vec![90u8; 40 * 50 * 4];
        photon_painter_engine::save_rgba8_png(&img_path, 40, 50, &rgba)?;

        let cases = [
            (
                "resize",
                "painter.doc.resize",
                json!({ "width": 20, "height": 25, "mode": "exact", "filter": "lanczos3" }),
            ),
            ("crop", "painter.doc.crop", json!({ "x0": 4, "y0": 5, "x1": 34, "y1": 45, "preserve_pixels": false })),
            ("crop-keep", "painter.doc.crop", json!({ "x0": 4, "y0": 5, "x1": 34, "y1": 45, "preserve_pixels": true })),
            ("rename", "painter.layer.rename", json!({ "name": "Test" })),
        ];

        for (label, cmd_id, params) in cases {
            let session = Arc::new(Mutex::new(Session::painter()));
            let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
            let (to_decode, last_existing) = app.partition_open_paths(vec![img_path.clone()]);
            let batch = decode_paths_parallel(to_decode, last_existing);
            app.apply_decoded_batch(batch);

            let (doc_id, orig_layer_name) = {
                let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
                assert!(!g.can_undo(), "{label}: GUI open must not push undo entry");
                let slot = g.slot::<PainterDocumentSlot>()?;
                let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing opened doc".into()))?;
                (doc.id, doc.layers[0].name.clone())
            };

            app.exec(label, CommandInvocation::new(cmd_id, params));
            let _ = app.handle_key_shortcut(Key::Character("z".into()), Modifiers::COMMAND);

            {
                let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
                let slot = g.slot::<PainterDocumentSlot>()?;
                assert_eq!(slot.documents.len(), 1, "{label}: Ctrl+Z must keep opened document");
                assert_eq!(slot.active_id, Some(doc_id), "{label}: Ctrl+Z must keep active_id");
                let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("missing doc after Ctrl+Z".into()))?;
                assert_eq!((doc.size.width, doc.size.height), (40, 50), "{label}: Ctrl+Z must restore dimensions");
                assert_eq!(doc.layers[0].name, orig_layer_name, "{label}: Ctrl+Z must restore layer name");
                assert!(!g.can_undo(), "{label}: Open must remain outside undo stack");
                assert!(g.can_redo(), "{label}: Redo must be available after Ctrl+Z");
            }
            assert_eq!(app.snapshot.active_doc.as_ref().map(|d| (d.id, d.width, d.height)), Some((doc_id, 40, 50)));
        }

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
