//! Background latest-wins worker & cooperative progress tracker for Remove Background (`L2`, zero GUI).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use photon_painter_engine_ui::DialogProgress;

use crate::doc::PainterDocument;
use crate::preview_worker::{LatestWinsWorker, notify_preview_ready};
use crate::selection::SelectionMask;

use super::{RemoveBgParams, find_subject_cancellable, refine_if_needed_cancellable};

const STAGE_IDLE: u8 = 0;
const STAGE_FINDING: u8 = 1;
const STAGE_REFINING: u8 = 2;

/// Shared lock-free progress state written by the worker thread and read by the UI thread.
#[derive(Default)]
pub(crate) struct RemoveBgProgress {
    stage: AtomicU8,
    percent: AtomicU8,
}

impl RemoveBgProgress {
    pub(crate) fn set(&self, stage: u8, percent: u8) {
        self.stage.store(stage, Ordering::Release);
        self.percent.store(percent.min(100), Ordering::Release);
        notify_preview_ready();
    }

    pub(crate) fn clear(&self) {
        self.stage.store(STAGE_IDLE, Ordering::Release);
        self.percent.store(0, Ordering::Release);
    }

    pub(crate) fn snapshot(&self) -> Option<DialogProgress> {
        let stage = self.stage.load(Ordering::Acquire);
        let label_key = match stage {
            STAGE_FINDING => "painter.remove_bg.finding",
            STAGE_REFINING => "painter.remove_bg.refining",
            _ => return None,
        };
        Some(DialogProgress { percent: self.percent.load(Ordering::Acquire).min(100), label_key: label_key.into() })
    }
}

pub(crate) struct RemoveBgJob {
    pub(crate) doc: PainterDocument,
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) params: RemoveBgParams,
    pub(crate) cached_subject: Option<(SelectionMask, bool)>,
    pub(crate) progress: Arc<RemoveBgProgress>,
}

pub(crate) struct RemoveBgResult {
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) sample_all_layers: bool,
    pub(crate) subject: Option<(SelectionMask, bool)>,
    pub(crate) refined: Option<SelectionMask>,
}

/// Per-Session async worker slot for non-blocking Remove Background previews.
#[derive(Default)]
pub(crate) struct PreviewWorker {
    worker: Option<LatestWinsWorker<RemoveBgJob, RemoveBgResult>>,
    progress: Arc<RemoveBgProgress>,
}

impl PreviewWorker {
    pub(crate) fn submit(&mut self, mut job: RemoveBgJob) -> u64 {
        let progress = Arc::clone(&self.progress);
        progress.set(if job.cached_subject.is_some() { STAGE_REFINING } else { STAGE_FINDING }, 15);
        job.progress = progress;
        let worker = self.worker.get_or_insert_with(|| {
            LatestWinsWorker::spawn("painter-remove-bg", |job, cancelled| run_job(job, cancelled))
        });
        worker.submit(job)
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(worker) = self.worker.as_mut() {
            worker.cancel();
        }
        self.progress.clear();
    }

    pub(crate) fn poll(&self) -> Option<RemoveBgResult> {
        let (_, res) = self.worker.as_ref()?.poll_latest()?;
        self.progress.clear();
        Some(res)
    }

    pub(crate) fn progress(&self) -> Option<DialogProgress> {
        self.progress.snapshot()
    }
}

fn run_job(job: RemoveBgJob, cancelled: &dyn Fn() -> bool) -> Option<RemoveBgResult> {
    if cancelled() {
        return None;
    }
    let subject = match job.cached_subject {
        Some(pair) => Some(pair),
        None => {
            job.progress.set(STAGE_FINDING, 25);
            let found = find_subject_cancellable(&job.doc, job.layer_id, job.params.sample_all_layers, cancelled)
                .ok()
                .flatten();
            if cancelled() {
                return None;
            }
            found
        }
    };
    let Some((base, exact)) = subject else {
        job.progress.clear();
        return Some(RemoveBgResult {
            doc_id: job.doc_id,
            layer_id: job.layer_id,
            sample_all_layers: job.params.sample_all_layers,
            subject: None,
            refined: None,
        });
    };
    job.progress.set(STAGE_REFINING, 70);
    let refined = refine_if_needed_cancellable(&job.doc, job.layer_id, &base, exact, job.params, cancelled).ok()?;
    if cancelled() {
        return None;
    }
    job.progress.set(STAGE_REFINING, 100);
    job.progress.clear();
    Some(RemoveBgResult {
        doc_id: job.doc_id,
        layer_id: job.layer_id,
        sample_all_layers: job.params.sample_all_layers,
        subject: Some((base, exact)),
        refined: Some(refined),
    })
}
