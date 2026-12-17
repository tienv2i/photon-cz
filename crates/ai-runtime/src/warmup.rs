//! 3-Stage Non-Blocking AI Warm-up, Dynamic ONNX Runtime Loader & LRU Session Cache (`L1`, zero GUI).
//!
//! Guarantees `0 ms` startup overhead by default (`WarmupPolicy::OnStudioOpen`): models warm up
//! asynchronously in the background when AI Studio opens or when the user switches models, and
//! concurrent inference requests join any in-flight warm-up rather than double-loading.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ort::environment::Environment;
use ort::session::Session as OrtSession;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};

use crate::registry::{AiModelSpec, default_runtime_dir, find_model, is_model_installed, model_path};

/// User-configurable policy controlling when AI models are warmed up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarmupPolicy {
    /// Warm up selected model in background as soon as AI Studio opens (0 ms app startup).
    #[default]
    OnStudioOpen,
    /// Warm up default model quietly after app startup idle delay.
    IdleAfterStartup,
    /// Load only when the user explicitly clicks Run (lowest RAM usage).
    OnDemand,
}

impl WarmupPolicy {
    pub const fn id(self) -> &'static str {
        match self {
            Self::OnStudioOpen => "on_studio_open",
            Self::IdleAfterStartup => "idle_after_startup",
            Self::OnDemand => "on_demand",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "on_studio_open" | "studio" => Some(Self::OnStudioOpen),
            "idle_after_startup" | "startup" | "idle" => Some(Self::IdleAfterStartup),
            "on_demand" | "manual" => Some(Self::OnDemand),
            _ => None,
        }
    }
}

/// Lock-free observable warm-up lifecycle state for a single ONNX model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AiWarmupState {
    NotInstalled,
    Cold,
    LoadingRuntime,
    CompilingGraph,
    WarmingUp,
    Ready { provider: String, load_ms: u64, warmup_ms: u64 },
    Failed { message: String },
}

impl AiWarmupState {
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::LoadingRuntime | Self::CompilingGraph | Self::WarmingUp)
    }
}

struct CachedSession {
    session: Arc<Mutex<OrtSession>>,
    last_used: Instant,
}

struct Inner {
    models_dir: PathBuf,
    runtime_dir: PathBuf,
    policy: WarmupPolicy,
    max_loaded_models: usize,
    idle_ttl: Duration,
    states: BTreeMap<String, AiWarmupState>,
    sessions: BTreeMap<String, CachedSession>,
    lru_order: VecDeque<String>,
    in_flight_cancel: BTreeMap<String, Arc<AtomicBool>>,
}

static ORT_INIT: OnceLock<Result<(Environment, String), String>> = OnceLock::new();

/// Thread-safe AI runtime & warm-up coordinator shared across worker threads.
pub struct AiRuntimeManager {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl AiRuntimeManager {
    pub fn new(models_dir: PathBuf) -> Self {
        Self::with_config(models_dir, default_runtime_dir(), WarmupPolicy::OnStudioOpen, 2, Duration::from_secs(300))
    }

    pub fn with_config(
        models_dir: PathBuf,
        runtime_dir: PathBuf,
        policy: WarmupPolicy,
        max_loaded_models: usize,
        idle_ttl: Duration,
    ) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(Inner {
                    models_dir,
                    runtime_dir,
                    policy,
                    max_loaded_models: max_loaded_models.max(1),
                    idle_ttl,
                    states: BTreeMap::new(),
                    sessions: BTreeMap::new(),
                    lru_order: VecDeque::new(),
                    in_flight_cancel: BTreeMap::new(),
                }),
                Condvar::new(),
            )),
        }
    }

    pub fn models_dir(&self) -> PathBuf {
        self.inner.0.lock().map_or_else(|_| PathBuf::new(), |g| g.models_dir.clone())
    }

    pub fn policy(&self) -> WarmupPolicy {
        self.inner.0.lock().map_or(WarmupPolicy::OnStudioOpen, |g| g.policy)
    }

    pub fn set_policy(&self, policy: WarmupPolicy) {
        if let Ok(mut g) = self.inner.0.lock() {
            g.policy = policy;
        }
    }

    /// Returns the current warm-up state for `model_id`, checking disk presence when untracked.
    pub fn model_state(&self, model_id: &str) -> AiWarmupState {
        let Some(spec) = find_model(model_id) else {
            return AiWarmupState::Failed { message: format!("unknown model `{model_id}`") };
        };
        let Ok(g) = self.inner.0.lock() else {
            return AiWarmupState::Cold;
        };
        if let Some(st) = g.states.get(model_id) {
            return st.clone();
        }
        if is_model_installed(&g.models_dir, spec) { AiWarmupState::Cold } else { AiWarmupState::NotInstalled }
    }

    /// Triggers a non-blocking 3-stage warm-up for `model_id` on a background thread.
    ///
    /// Returns immediately; if the model is already `Ready` or already warming up, this is a no-op.
    pub fn warmup_async(&self, model_id: &str) -> Result<AiWarmupState, String> {
        let spec = find_model(model_id).ok_or_else(|| format!("unknown model `{model_id}`"))?;
        let (models_dir, runtime_dir, cancel) = {
            let mut g = self.inner.0.lock().map_err(|_| "ai runtime lock poisoned".to_string())?;
            if !is_model_installed(&g.models_dir, spec) {
                g.states.insert(spec.id.to_string(), AiWarmupState::NotInstalled);
                return Ok(AiWarmupState::NotInstalled);
            }
            if let Some(st) = g.states.get(spec.id)
                && (st.is_ready() || st.is_busy())
            {
                return Ok(st.clone());
            }
            let cancel = Arc::new(AtomicBool::new(false));
            g.in_flight_cancel.insert(spec.id.to_string(), Arc::clone(&cancel));
            g.states.insert(spec.id.to_string(), AiWarmupState::LoadingRuntime);
            (g.models_dir.clone(), g.runtime_dir.clone(), cancel)
        };

        let shared = Arc::clone(&self.inner);
        let _ = std::thread::Builder::new().name(format!("ai-warmup-{}", spec.id)).spawn(move || {
            run_warmup_pipeline(&shared, &models_dir, &runtime_dir, spec, &cancel);
        });
        Ok(AiWarmupState::LoadingRuntime)
    }

    /// Returns a ready ONNX session for `model_id`, joining any in-flight warm-up or loading synchronously.
    pub fn get_or_load_session(&self, model_id: &str) -> Result<Arc<Mutex<OrtSession>>, String> {
        let spec = find_model(model_id).ok_or_else(|| format!("unknown model `{model_id}`"))?;
        let mut g = self.inner.0.lock().map_err(|_| "ai runtime lock poisoned".to_string())?;
        loop {
            if let Some(cached) = g.sessions.get_mut(spec.id) {
                cached.last_used = Instant::now();
                let sess = Arc::clone(&cached.session);
                touch_lru(&mut g.lru_order, spec.id);
                return Ok(sess);
            }
            let state = g.states.get(spec.id).cloned();
            match state {
                Some(ref s) if s.is_busy() => {
                    g = self.inner.1.wait(g).map_err(|_| "ai runtime condvar poisoned".to_string())?;
                }
                Some(AiWarmupState::Failed { message }) => {
                    return Err(message);
                }
                _ => {
                    if !is_model_installed(&g.models_dir, spec) {
                        g.states.insert(spec.id.to_string(), AiWarmupState::NotInstalled);
                        return Err(format!("model `{}` is not downloaded", spec.id));
                    }
                    let models_dir = g.models_dir.clone();
                    let runtime_dir = g.runtime_dir.clone();
                    let cancel = Arc::new(AtomicBool::new(false));
                    g.in_flight_cancel.insert(spec.id.to_string(), Arc::clone(&cancel));
                    g.states.insert(spec.id.to_string(), AiWarmupState::LoadingRuntime);
                    drop(g);
                    run_warmup_pipeline(&self.inner, &models_dir, &runtime_dir, spec, &cancel);
                    g = self.inner.0.lock().map_err(|_| "ai runtime lock poisoned".to_string())?;
                }
            }
        }
    }

    /// Unloads a specific model session from RAM/VRAM (cancelling any in-flight warm-up).
    pub fn unload(&self, model_id: &str) -> bool {
        let Ok(mut g) = self.inner.0.lock() else {
            return false;
        };
        if let Some(c) = g.in_flight_cancel.remove(model_id) {
            c.store(true, Ordering::Release);
        }
        let existed = g.sessions.remove(model_id).is_some();
        g.lru_order.retain(|id| id != model_id);
        if let Some(spec) = find_model(model_id) {
            let next =
                if is_model_installed(&g.models_dir, spec) { AiWarmupState::Cold } else { AiWarmupState::NotInstalled };
            g.states.insert(model_id.to_string(), next);
        }
        self.inner.1.notify_all();
        existed
    }

    /// Unloads all cached ONNX sessions.
    pub fn unload_all(&self) -> usize {
        let Ok(mut g) = self.inner.0.lock() else {
            return 0;
        };
        for c in g.in_flight_cancel.values() {
            c.store(true, Ordering::Release);
        }
        g.in_flight_cancel.clear();
        let count = g.sessions.len();
        g.sessions.clear();
        g.lru_order.clear();
        let models_dir = g.models_dir.clone();
        for (id, st) in &mut g.states {
            if let Some(spec) = find_model(id) {
                *st = if is_model_installed(&models_dir, spec) {
                    AiWarmupState::Cold
                } else {
                    AiWarmupState::NotInstalled
                };
            }
        }
        self.inner.1.notify_all();
        count
    }

    /// Evicts any cached sessions idle longer than `idle_ttl`.
    pub fn evict_idle(&self) -> usize {
        let Ok(mut g) = self.inner.0.lock() else {
            return 0;
        };
        let ttl = g.idle_ttl;
        let now = Instant::now();
        let stale: Vec<String> = g
            .sessions
            .iter()
            .filter(|(_, c)| now.saturating_duration_since(c.last_used) >= ttl)
            .map(|(id, _)| id.clone())
            .collect();
        let count = stale.len();
        for id in stale {
            g.sessions.remove(&id);
            g.lru_order.retain(|k| k != &id);
            g.states.insert(id, AiWarmupState::Cold);
        }
        count
    }

    /// Returns the number of currently loaded ONNX sessions in RAM.
    pub fn loaded_count(&self) -> usize {
        self.inner.0.lock().map_or(0, |g| g.sessions.len())
    }
}

fn touch_lru(lru: &mut VecDeque<String>, id: &str) {
    lru.retain(|k| k != id);
    lru.push_back(id.to_string());
}

fn set_state(shared: &(Mutex<Inner>, Condvar), model_id: &str, state: AiWarmupState) {
    if let Ok(mut g) = shared.0.lock() {
        g.states.insert(model_id.to_string(), state);
        shared.1.notify_all();
    }
}

fn ensure_ort_initialized(runtime_dir: &Path) -> Result<(Environment, String), String> {
    ORT_INIT
        .get_or_init(|| {
            let candidates = candidate_ort_dylib_paths(runtime_dir);
            for path in &candidates {
                if path.is_file()
                    && let Ok(builder) = ort::init_from(path)
                    && let Ok(env) = builder.with_name("photon-painter").build()
                {
                    return Ok((env, "CPU".to_string()));
                }
            }
            let default_lib = if cfg!(target_os = "macos") {
                "libonnxruntime.dylib"
            } else if cfg!(windows) {
                "onnxruntime.dll"
            } else {
                "libonnxruntime.so"
            };
            match ort::init_from(default_lib)
                .map_err(|e| e.to_string())
                .and_then(|b| b.with_name("photon-painter").build().map_err(|e| e.to_string()))
            {
                Ok(env) => Ok((env, "CPU".to_string())),
                Err(e) => Err(format!(
                    "ONNX Runtime library not found ({default_lib}). Install onnxruntime or place it in {}: {e}",
                    runtime_dir.display()
                )),
            }
        })
        .clone()
}

fn candidate_ort_dylib_paths(runtime_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(env_path) = std::env::var("ORT_DYLIB_PATH")
        && !env_path.trim().is_empty()
    {
        out.push(PathBuf::from(env_path));
    }
    let lib_name = if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    out.push(runtime_dir.join(lib_name));
    if cfg!(target_os = "linux") {
        out.push(PathBuf::from("/usr/lib/libonnxruntime.so"));
        out.push(PathBuf::from("/usr/lib64/libonnxruntime.so"));
        out.push(PathBuf::from("/usr/local/lib/libonnxruntime.so"));
    }
    out
}

fn run_warmup_pipeline(
    shared: &(Mutex<Inner>, Condvar),
    models_dir: &Path,
    runtime_dir: &Path,
    spec: &AiModelSpec,
    cancel: &AtomicBool,
) {
    let t0 = Instant::now();
    let (env, provider) = match ensure_ort_initialized(runtime_dir) {
        Ok(pair) => pair,
        Err(msg) => {
            set_state(shared, spec.id, AiWarmupState::Failed { message: msg });
            return;
        }
    };
    if cancel.load(Ordering::Acquire) {
        set_state(shared, spec.id, AiWarmupState::Cold);
        return;
    }

    set_state(shared, spec.id, AiWarmupState::CompilingGraph);
    let path = model_path(models_dir, spec);
    let mut session = match OrtSession::builder(&env).and_then(|mut b| b.commit_from_file(&path)) {
        Ok(s) => s,
        Err(e) => {
            set_state(shared, spec.id, AiWarmupState::Failed { message: format!("ONNX load failed: {e}") });
            return;
        }
    };
    let load_ms = t0.elapsed().as_millis() as u64;
    if cancel.load(Ordering::Acquire) {
        set_state(shared, spec.id, AiWarmupState::Cold);
        return;
    }

    // Stage 3: Dummy forward pass to JIT-compile kernels and warm memory arenas.
    set_state(shared, spec.id, AiWarmupState::WarmingUp);
    let t_warm = Instant::now();
    let _ = run_dummy_warmup_pass(&mut session, spec);
    let warmup_ms = t_warm.elapsed().as_millis() as u64;

    if let Ok(mut g) = shared.0.lock() {
        g.in_flight_cancel.remove(spec.id);
        if cancel.load(Ordering::Acquire) {
            g.states.insert(spec.id.to_string(), AiWarmupState::Cold);
            shared.1.notify_all();
            return;
        }
        // Evict LRU if over budget before inserting.
        while g.sessions.len() >= g.max_loaded_models {
            let Some(evict_id) = g.lru_order.pop_front() else { break };
            if evict_id != spec.id {
                g.sessions.remove(&evict_id);
                g.states.insert(evict_id, AiWarmupState::Cold);
            }
        }
        g.sessions.insert(
            spec.id.to_string(),
            CachedSession { session: Arc::new(Mutex::new(session)), last_used: Instant::now() },
        );
        touch_lru(&mut g.lru_order, spec.id);
        g.states.insert(spec.id.to_string(), AiWarmupState::Ready { provider, load_ms, warmup_ms });
        shared.1.notify_all();
    }
}

fn run_dummy_warmup_pass(session: &mut OrtSession, spec: &AiModelSpec) -> Result<(), String> {
    let (w, h) = spec.input_size;
    let plane = (w as usize).saturating_mul(h as usize);
    let dummy_img = vec![0.0f32; plane.saturating_mul(3)];
    let img_tensor = Tensor::from_array(([1usize, 3, h as usize, w as usize], dummy_img))
        .map_err(|e| format!("dummy image tensor failed: {e}"))?;
    let in0 = session.inputs().first().map(|i| i.name().to_string()).unwrap_or_else(|| "input".to_string());
    if spec.category == crate::registry::AiModelCategory::Inpaint && session.inputs().len() >= 2 {
        let in1 = session.inputs().get(1).map(|i| i.name().to_string()).unwrap_or_else(|| "mask".to_string());
        let mask_tensor = Tensor::from_array(([1usize, 1, h as usize, w as usize], vec![0.0f32; plane]))
            .map_err(|e| format!("dummy mask tensor failed: {e}"))?;
        let _ = session.run(ort::inputs![in0 => img_tensor, in1 => mask_tensor]);
    } else {
        let _ = session.run(ort::inputs![in0 => img_tensor]);
    }
    Ok(())
}
