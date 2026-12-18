//! Tab-first file-open routing, single-instance forwarding, and drag-and-drop batching (`L6`).

use std::path::{Path, PathBuf};

use iced::{Task, window};
use photon_painter_automation::{RpcClient, default_instance_file, probe_live_instance};
use photon_painter_engine::{CommandInvocation, CommandSource, PainterState, resolve_startup_path};
use serde_json::json;

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

/// Default loopback TCP RPC port used by the primary `photon-painter` GUI instance.
pub(crate) const DEFAULT_CONTROL_PORT: u16 = 7879;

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

    /// Opens `paths` as tabs, activating only the last tab (or none when a blocking overlay is active).
    pub(crate) fn open_paths_in_tabs(&mut self, paths: Vec<PathBuf>, raise_window: bool) -> Task<PainterMsg> {
        let raise_task = if raise_window {
            window::oldest().then(|id| id.map_or_else(Task::none, window::gain_focus))
        } else {
            Task::none()
        };
        if paths.is_empty() {
            return raise_task;
        }

        let background = self.has_blocking_overlay_or_session();
        let total = paths.len();
        let mut opened = 0usize;
        let mut errors = Vec::new();

        if let Ok(mut guard) = self.session.lock() {
            for (idx, path) in paths.into_iter().enumerate() {
                let focus = !background && idx + 1 == total;
                let normalized = normalize_absolute_path(&path);
                let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: "file.open".to_string() };
                let cmd = CommandInvocation::new(
                    "painter.doc.open",
                    json!({ "path": normalized.to_string_lossy(), "focus": focus }),
                );
                match guard.execute_from(src, cmd) {
                    Ok(_) => opened += 1,
                    Err(err) => errors.push(err.to_string()),
                }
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
        raise_task
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use photon_painter_automation::{LiveControlServer, RpcClient};
    use photon_painter_engine::{CommandInvocation, EngineError, PainterDocumentSlot, Session};
    use serde_json::json;

    use crate::PainterApp;
    use crate::components::workspace::PainterMsg;

    #[test]
    fn open_paths_activates_last_tab_and_opens_in_background_when_modal_open() -> photon_painter_engine::Result<()> {
        let dir = std::env::temp_dir().join(format!("photon_painter_file_open_p2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
        let p1 = dir.join("a.png");
        let p2 = dir.join("b.png");
        let p3 = dir.join("c.png");
        let rgba = vec![200u8; 4 * 4 * 4];
        photon_painter_engine::save_rgba8_png(&p1, 4, 4, &rgba)?;
        photon_painter_engine::save_rgba8_png(&p2, 4, 4, &rgba)?;
        photon_painter_engine::save_rgba8_png(&p3, 4, 4, &rgba)?;

        let session = Arc::new(Mutex::new(Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        let _ = app.open_paths_in_tabs(vec![p1, p2], false);
        let active_title = {
            let g = session.lock().map_err(|_| EngineError::Failed("lock".into()))?;
            let slot = g.slot::<PainterDocumentSlot>()?;
            assert_eq!(slot.documents.len(), 2);
            slot.active_doc().map(|d| d.title.clone())
        };
        assert_eq!(active_title.as_deref(), Some("b.png"), "batch open must activate the last tab");

        // Open a blocking modal dialog, then send ExternalOpenFiles -> must open in background.
        app.exec("test.modal", CommandInvocation::new("painter.newDocDialog.open", json!({})));
        assert!(app.has_blocking_overlay_or_session());
        let _ = app.update(PainterMsg::ExternalOpenFiles(vec![p3]));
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
}
