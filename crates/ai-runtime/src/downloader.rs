//! Resumable, cancellable SHA-256 verified model downloader (`L1`, zero GUI).

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::registry::{AiModelSpec, model_path};

/// Snapshot of an active or recently finished model download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadStatus {
    pub model_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    pub active: bool,
    pub done: bool,
    pub error: Option<String>,
}

struct ActiveJob {
    cancel: Arc<AtomicBool>,
    status: Arc<Mutex<DownloadStatus>>,
}

/// Manages concurrent per-model background downloads with `.part` resume and cancellation.
#[derive(Default)]
pub struct DownloadManager {
    jobs: Mutex<BTreeMap<String, ActiveJob>>,
}

impl DownloadManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts downloading `spec` into `models_dir` on a background thread (idempotent if already active).
    pub fn start_download(&self, models_dir: PathBuf, spec: &'static AiModelSpec) -> Result<(), String> {
        let mut guard = self.jobs.lock().map_err(|_| "download manager lock poisoned".to_string())?;
        if let Some(existing) = guard.get(spec.id)
            && let Ok(st) = existing.status.lock()
            && st.active
        {
            return Ok(());
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(DownloadStatus {
            model_id: spec.id.to_string(),
            downloaded_bytes: 0,
            total_bytes: spec.size_bytes,
            percent: 0,
            active: true,
            done: false,
            error: None,
        }));

        guard.insert(spec.id.to_string(), ActiveJob { cancel: Arc::clone(&cancel), status: Arc::clone(&status) });
        drop(guard);

        let _ = std::thread::Builder::new().name(format!("ai-dl-{}", spec.id)).spawn(move || {
            let res = download_model_blocking(&models_dir, spec, &cancel, &status);
            if let Ok(mut st) = status.lock() {
                st.active = false;
                match res {
                    Ok(()) => {
                        st.done = true;
                        st.percent = 100;
                        st.error = None;
                    }
                    Err(err) => {
                        st.done = false;
                        st.error = Some(err);
                    }
                }
            }
        });
        Ok(())
    }

    /// Signals cancellation for an active download of `model_id`.
    pub fn cancel_download(&self, model_id: &str) -> bool {
        let Ok(guard) = self.jobs.lock() else {
            return false;
        };
        if let Some(job) = guard.get(model_id) {
            job.cancel.store(true, Ordering::Release);
            return true;
        }
        false
    }

    /// Returns a snapshot of the download status for `model_id`, if any.
    pub fn status(&self, model_id: &str) -> Option<DownloadStatus> {
        let guard = self.jobs.lock().ok()?;
        let job = guard.get(model_id)?;
        job.status.lock().ok().map(|s| s.clone())
    }

    /// Returns all tracked download statuses.
    pub fn all_statuses(&self) -> Vec<DownloadStatus> {
        let Ok(guard) = self.jobs.lock() else {
            return Vec::new();
        };
        guard.values().filter_map(|j| j.status.lock().ok().map(|s| s.clone())).collect()
    }
}

fn download_model_blocking(
    models_dir: &Path,
    spec: &AiModelSpec,
    cancel: &AtomicBool,
    status: &Mutex<DownloadStatus>,
) -> Result<(), String> {
    let dst = model_path(models_dir, spec);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let part = dst.with_extension("onnx.part");
    let existing_len = std::fs::metadata(&part).map_or(0, |m| m.len());

    let mut req = ureq::get(spec.url);
    if existing_len > 0 {
        req = req.header("Range", &format!("bytes={existing_len}-"));
    }
    let resp = req.call().map_err(|e| format!("HTTP error: {e}"))?;
    let http_status = resp.status().as_u16();
    let resuming = existing_len > 0 && http_status == 206;

    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(spec.size_bytes);
    let total_bytes = if resuming { existing_len.saturating_add(content_len) } else { content_len.max(1) };

    let mut file = if resuming {
        OpenOptions::new().append(true).open(&part).map_err(|e| format!("open part failed: {e}"))?
    } else {
        File::create(&part).map_err(|e| format!("create part failed: {e}"))?
    };

    let mut downloaded = if resuming { existing_len } else { 0 };
    let mut reader = resp.into_body().into_reader();
    let mut buf = [0u8; 64 * 1024];

    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("download cancelled".to_string());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("read stream failed: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("write part failed: {e}"))?;
        downloaded = downloaded.saturating_add(n as u64);
        if let Ok(mut st) = status.lock() {
            st.downloaded_bytes = downloaded;
            st.total_bytes = total_bytes;
            st.percent = ((downloaded.saturating_mul(100)) / total_bytes.max(1)).min(99) as u8;
        }
    }
    file.flush().map_err(|e| format!("flush failed: {e}"))?;
    drop(file);

    if let Some(expected_hex) = spec.sha256 {
        let actual = sha256_file_hex(&part)?;
        if !actual.eq_ignore_ascii_case(expected_hex) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("SHA-256 mismatch: expected {expected_hex}, got {actual}"));
        }
    }

    std::fs::rename(&part, &dst).map_err(|e| format!("finalize model file failed: {e}"))?;
    Ok(())
}

/// Computes lowercase hex SHA-256 of a file on disk.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open for sha256 failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read for sha256 failed: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}
