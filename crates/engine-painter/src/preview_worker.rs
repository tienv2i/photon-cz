//! Tier 1 Latest-Wins Async Background Preview Worker (`0%` GUI dependencies).
//!
//! Keeps the UI thread responsive during heavy filter / layer-style slider drags by running
//! compute jobs on a dedicated worker thread with an [`AtomicU64`] generation token: whenever a
//! newer request arrives, older queued or in-flight results are automatically discarded.

use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::{self, JoinHandle};

type PendingSlot<Req> = Arc<(Mutex<Option<(u64, Req)>>, Condvar)>;

/// Generic single-worker latest-wins background executor for interactive previews.
pub struct LatestWinsWorker<Req, Res>
where
    Req: Send + 'static,
    Res: Send + 'static,
{
    generation: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    pending: PendingSlot<Req>,
    completed: Arc<Mutex<Option<(u64, Res)>>>,
    handle: Option<JoinHandle<()>>,
}

impl<Req, Res> LatestWinsWorker<Req, Res>
where
    Req: Send + 'static,
    Res: Send + 'static,
{
    /// Spawn a background worker thread executing `compute(req, cancel_check)`.
    /// `compute` can periodically inspect `cancel_check()` (`true` when a newer generation was
    /// submitted or shutdown was requested) to abort early and return `None`.
    pub fn spawn<F>(name: &str, mut compute: F) -> Self
    where
        F: FnMut(Req, &dyn Fn() -> bool) -> Option<Res> + Send + 'static,
    {
        let generation = Arc::new(AtomicU64::new(0));
        let shutdown = Arc::new(AtomicBool::new(false));
        let pending: PendingSlot<Req> = Arc::new((Mutex::new(None), Condvar::new()));
        let completed: Arc<Mutex<Option<(u64, Res)>>> = Arc::new(Mutex::new(None));

        let g_w = Arc::clone(&generation);
        let s_w = Arc::clone(&shutdown);
        let p_w = Arc::clone(&pending);
        let c_w = Arc::clone(&completed);

        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let (lock, cvar) = &*p_w;
                loop {
                    let job = {
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        while guard.is_none() && !s_w.load(Ordering::Acquire) {
                            guard = match cvar.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        if s_w.load(Ordering::Acquire) {
                            break;
                        }
                        guard.take()
                    };
                    let Some((gen_id, req)) = job else {
                        continue;
                    };
                    if g_w.load(Ordering::Acquire) != gen_id {
                        continue;
                    }
                    let is_cancelled = || s_w.load(Ordering::Acquire) || g_w.load(Ordering::Acquire) != gen_id;
                    if let Some(res) = compute(req, &is_cancelled)
                        && g_w.load(Ordering::Acquire) == gen_id
                        && let Ok(mut out) = c_w.lock()
                    {
                        *out = Some((gen_id, res));
                    }
                }
            })
            .ok();

        Self { generation, shutdown, pending, completed, handle }
    }

    /// Submit a new preview request, superseding any older queued/running job.
    /// Returns the monotonically increasing generation token for this request.
    pub fn submit(&self, req: Req) -> u64 {
        let (lock, cvar) = &*self.pending;
        let Ok(mut guard) = lock.lock() else {
            return self.current_generation();
        };
        let gen_id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        *guard = Some((gen_id, req));
        cvar.notify_one();
        gen_id
    }

    /// Cancel any in-flight or queued preview without submitting a replacement.
    pub fn cancel(&self) {
        if let Ok(mut guard) = self.pending.0.lock() {
            self.generation.fetch_add(1, Ordering::AcqRel);
            *guard = None;
        }
        if let Ok(mut out) = self.completed.lock() {
            *out = None;
        }
    }

    /// Poll for the latest completed result. Stale results from superseded generations are
    /// automatically dropped.
    pub fn poll_latest(&self) -> Option<(u64, Res)> {
        let current = self.generation.load(Ordering::Acquire);
        let mut out = self.completed.lock().ok()?;
        match out.take() {
            Some((gen_id, res)) if gen_id == current => Some((gen_id, res)),
            _ => None,
        }
    }

    /// Current generation token.
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

impl<Req, Res> Drop for LatestWinsWorker<Req, Res>
where
    Req: Send + 'static,
    Res: Send + 'static,
{
    fn drop(&mut self) {
        if let Ok(_pending) = self.pending.0.lock() {
            self.shutdown.store(true, Ordering::Release);
            self.generation.fetch_add(1, Ordering::AcqRel);
            self.pending.1.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LatestWinsWorker;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn latest_wins_worker_discards_stale_requests_and_returns_newest() {
        let worker = LatestWinsWorker::spawn("test-preview-worker", |v: u32, cancelled| {
            for _ in 0..5 {
                if cancelled() {
                    return None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Some(v * 10)
        });
        let _g1 = worker.submit(1);
        let _g2 = worker.submit(2);
        let g3 = worker.submit(3);

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut result = None;
        while Instant::now() < deadline {
            if let Some(r) = worker.poll_latest() {
                result = Some(r);
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(result, Some((g3, 30)));
    }
}
