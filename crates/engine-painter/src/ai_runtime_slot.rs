//! Per-Session AI Runtime slot & command handlers for Model Manager and AI Warm-up (`L2`, zero GUI).

use std::path::PathBuf;
use std::sync::Arc;

use photon_painter_ai_runtime::{
    AI_MODELS, AiModelCategory, AiRuntimeManager, AiWarmupState, DownloadManager, WarmupPolicy, default_models_dir,
    delete_model, find_model, import_local_model, is_model_installed,
};
use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::UiState;
use serde_json::{Value, json};

/// UI-friendly lifecycle state for a single cataloged ONNX model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiModelLifecycle {
    NotInstalled,
    Downloading(u8),
    Cold,
    Busy,
    Ready,
    Failed,
}

/// Snapshot row describing one cataloged ONNX model for the `AI Models…` dialog (`0%` GUI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiModelRow {
    pub id: &'static str,
    pub name_key: &'static str,
    pub is_rembg: bool,
    pub size_bytes: u64,
    pub license: &'static str,
    pub status_key: &'static str,
    pub status_detail: Option<String>,
    pub lifecycle: AiModelLifecycle,
}

/// Session slot holding the shared [`AiRuntimeManager`] and [`DownloadManager`].
pub struct AiRuntimeSlot {
    pub runtime: Arc<AiRuntimeManager>,
    pub downloads: Arc<DownloadManager>,
    pub dialog_open: bool,
}

impl Default for AiRuntimeSlot {
    fn default() -> Self {
        Self {
            runtime: Arc::new(AiRuntimeManager::new(default_models_dir())),
            downloads: Arc::new(DownloadManager::new()),
            dialog_open: false,
        }
    }
}

/// Collects live status rows for all cataloged ONNX models.
pub fn collect_ai_model_rows(slot: &AiRuntimeSlot) -> Vec<AiModelRow> {
    let models_dir = slot.runtime.models_dir();
    AI_MODELS
        .iter()
        .map(|spec| {
            let is_rembg = spec.category == AiModelCategory::Rembg;
            if let Some(dl) = slot.downloads.status(spec.id) {
                if dl.active {
                    return AiModelRow {
                        id: spec.id,
                        name_key: spec.name_key,
                        is_rembg,
                        size_bytes: spec.size_bytes,
                        license: spec.license,
                        status_key: "painter.ai_models.download",
                        status_detail: Some(format!("{}%", dl.percent)),
                        lifecycle: AiModelLifecycle::Downloading(dl.percent),
                    };
                }
                if let Some(err) = dl.error {
                    return AiModelRow {
                        id: spec.id,
                        name_key: spec.name_key,
                        is_rembg,
                        size_bytes: spec.size_bytes,
                        license: spec.license,
                        status_key: "painter.ai_studio.state.failed",
                        status_detail: Some(err),
                        lifecycle: AiModelLifecycle::Failed,
                    };
                }
            }
            let installed = is_model_installed(&models_dir, spec);
            let warmup = slot.runtime.model_state(spec.id);
            let (status_key, status_detail) = warmup_state_i18n(&warmup);
            let lifecycle = match warmup {
                AiWarmupState::NotInstalled => {
                    if installed {
                        AiModelLifecycle::Cold
                    } else {
                        AiModelLifecycle::NotInstalled
                    }
                }
                AiWarmupState::Cold => AiModelLifecycle::Cold,
                AiWarmupState::LoadingRuntime | AiWarmupState::CompilingGraph | AiWarmupState::WarmingUp => {
                    AiModelLifecycle::Busy
                }
                AiWarmupState::Ready { .. } => AiModelLifecycle::Ready,
                AiWarmupState::Failed { .. } => AiModelLifecycle::Failed,
            };
            AiModelRow {
                id: spec.id,
                name_key: spec.name_key,
                is_rembg,
                size_bytes: spec.size_bytes,
                license: spec.license,
                status_key,
                status_detail,
                lifecycle,
            }
        })
        .collect()
}

/// Returns the current warm-up policy identifier (`on_studio_open` | `idle_after_startup` | `on_demand`).
pub fn warmup_policy_id(slot: &AiRuntimeSlot) -> &'static str {
    slot.runtime.policy().id()
}

/// Opens the standalone `AI Models…` manager dialog.
pub fn handle_ai_models_open(session: &mut Session, _params: &Value) -> Result<Value> {
    session.slot_mut::<AiRuntimeSlot>()?.dialog_open = true;
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "open": true }))
}

/// Closes the standalone `AI Models…` manager dialog.
pub fn handle_ai_models_close(session: &mut Session, _params: &Value) -> Result<Value> {
    session.slot_mut::<AiRuntimeSlot>()?.dialog_open = false;
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "open": false }))
}

/// Maps an [`AiWarmupState`] to its `(i18n_key, optional_detail)` for localized UI rendering.
pub fn warmup_state_i18n(state: &AiWarmupState) -> (&'static str, Option<String>) {
    match state {
        AiWarmupState::NotInstalled => ("painter.ai_studio.state.not_installed", None),
        AiWarmupState::Cold => ("painter.ai_studio.state.cold", None),
        AiWarmupState::LoadingRuntime => ("painter.ai_studio.state.loading_runtime", None),
        AiWarmupState::CompilingGraph => ("painter.ai_studio.state.compiling", None),
        AiWarmupState::WarmingUp => ("painter.ai_studio.state.warming_up", None),
        AiWarmupState::Ready { provider, warmup_ms, .. } => {
            ("painter.ai_studio.state.ready", Some(format!("{provider} · {warmup_ms} ms")))
        }
        AiWarmupState::Failed { message } => ("painter.ai_studio.state.failed", Some(message.clone())),
    }
}

/// Returns JSON status of all cataloged AI models, download progress, warm-up state, and policy.
pub fn handle_ai_status(session: &mut Session, _params: &Value) -> Result<Value> {
    let slot = session.slot::<AiRuntimeSlot>()?;
    let models_dir = slot.runtime.models_dir();
    let mut entries = Vec::with_capacity(AI_MODELS.len());
    for spec in AI_MODELS {
        let installed = is_model_installed(&models_dir, spec);
        let warmup = slot.runtime.model_state(spec.id);
        let download = slot.downloads.status(spec.id);
        entries.push(json!({
            "id": spec.id,
            "name_key": spec.name_key,
            "category": spec.category,
            "size_bytes": spec.size_bytes,
            "input_size": [spec.input_size.0, spec.input_size.1],
            "license": spec.license,
            "installed": installed,
            "warmup": warmup,
            "download": download,
        }));
    }
    Ok(json!({
        "models_dir": models_dir.display().to_string(),
        "warmup_policy": slot.runtime.policy().id(),
        "loaded_count": slot.runtime.loaded_count(),
        "models": entries,
    }))
}

/// Triggers non-blocking 3-stage AI warm-up for `model_id`.
pub fn handle_ai_warmup(session: &mut Session, params: &Value) -> Result<Value> {
    let model_id = params.get("model_id").and_then(Value::as_str).unwrap_or("u2netp");
    let slot = session.slot::<AiRuntimeSlot>()?;
    let state = slot.runtime.warmup_async(model_id).map_err(EngineError::Failed)?;
    Ok(json!({ "model_id": model_id, "warmup": state }))
}

/// Unloads one model (if `model_id` is given) or all cached ONNX sessions from RAM/VRAM.
pub fn handle_ai_unload(session: &mut Session, params: &Value) -> Result<Value> {
    let slot = session.slot::<AiRuntimeSlot>()?;
    if let Some(model_id) = params.get("model_id").and_then(Value::as_str) {
        let unloaded = slot.runtime.unload(model_id);
        Ok(json!({ "model_id": model_id, "unloaded": unloaded }))
    } else {
        let count = slot.runtime.unload_all();
        Ok(json!({ "unloaded_count": count }))
    }
}

/// Updates the AI warm-up policy (`on_studio_open` | `idle_after_startup` | `on_demand`).
pub fn handle_ai_set_warmup_policy(session: &mut Session, params: &Value) -> Result<Value> {
    let raw = params.get("policy").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.setWarmupPolicy".into(),
        message: "missing `policy` string".into(),
    })?;
    let policy = WarmupPolicy::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.setWarmupPolicy".into(),
        message: format!("unknown warmup policy `{raw}`"),
    })?;
    let slot = session.slot::<AiRuntimeSlot>()?;
    slot.runtime.set_policy(policy);
    Ok(json!({ "policy": policy.id() }))
}

/// Starts a resumable background download for `model_id`.
pub fn handle_ai_model_download(session: &mut Session, params: &Value) -> Result<Value> {
    let model_id = params.get("model_id").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.model.download".into(),
        message: "missing `model_id`".into(),
    })?;
    let spec = find_model(model_id).ok_or_else(|| EngineError::Failed(format!("unknown model `{model_id}`")))?;
    let slot = session.slot::<AiRuntimeSlot>()?;
    slot.downloads.start_download(slot.runtime.models_dir(), spec).map_err(EngineError::Failed)?;
    Ok(json!({ "model_id": model_id, "started": true }))
}

/// Cancels an in-flight download for `model_id`.
pub fn handle_ai_model_cancel_download(session: &mut Session, params: &Value) -> Result<Value> {
    let model_id = params.get("model_id").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.model.cancelDownload".into(),
        message: "missing `model_id`".into(),
    })?;
    let slot = session.slot::<AiRuntimeSlot>()?;
    let cancelled = slot.downloads.cancel_download(model_id);
    Ok(json!({ "model_id": model_id, "cancelled": cancelled }))
}

/// Deletes an installed model from disk and unloads it from RAM/VRAM.
pub fn handle_ai_model_delete(session: &mut Session, params: &Value) -> Result<Value> {
    let model_id = params.get("model_id").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.model.delete".into(),
        message: "missing `model_id`".into(),
    })?;
    let spec = find_model(model_id).ok_or_else(|| EngineError::Failed(format!("unknown model `{model_id}`")))?;
    let slot = session.slot::<AiRuntimeSlot>()?;
    let _ = slot.runtime.unload(model_id);
    let deleted = delete_model(&slot.runtime.models_dir(), spec).map_err(EngineError::Failed)?;
    Ok(json!({ "model_id": model_id, "deleted": deleted }))
}

/// Imports a local `.onnx` file into the managed models directory for offline usage.
pub fn handle_ai_model_import(session: &mut Session, params: &Value) -> Result<Value> {
    let model_id = params.get("model_id").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.model.import".into(),
        message: "missing `model_id`".into(),
    })?;
    let path_str = params.get("path").and_then(Value::as_str).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.ai.model.import".into(),
        message: "missing `path`".into(),
    })?;
    let spec = find_model(model_id).ok_or_else(|| EngineError::Failed(format!("unknown model `{model_id}`")))?;
    let slot = session.slot::<AiRuntimeSlot>()?;
    let dst =
        import_local_model(&slot.runtime.models_dir(), spec, &PathBuf::from(path_str)).map_err(EngineError::Failed)?;
    Ok(json!({ "model_id": model_id, "path": dst.display().to_string() }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    #[test]
    fn ai_status_warmup_policy_and_unload_commands_work_headlessly() {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);

        let st = s.execute(CommandInvocation::new("painter.ai.status", json!({})));
        assert!(st.is_ok());
        assert_eq!(
            st.ok().and_then(|o| o.data.get("warmup_policy").and_then(|v| v.as_str()).map(str::to_string)),
            Some("on_studio_open".to_string())
        );

        let set_p = s.execute(CommandInvocation::new("painter.ai.setWarmupPolicy", json!({ "policy": "on_demand" })));
        assert!(set_p.is_ok());

        let unload = s.execute(CommandInvocation::new("painter.ai.unload", json!({})));
        assert!(unload.is_ok());

        let open_dlg = s.execute(CommandInvocation::new("painter.dialog.aiModels", json!({})));
        assert!(open_dlg.is_ok());
        assert!(s.slot::<super::AiRuntimeSlot>().is_ok_and(|rt| rt.dialog_open));
        let rows = s.slot::<super::AiRuntimeSlot>().ok().map(super::collect_ai_model_rows).unwrap_or_default();
        assert_eq!(rows.len(), super::AI_MODELS.len());
        let close_dlg = s.execute(CommandInvocation::new("painter.dialog.aiModels.close", json!({})));
        assert!(close_dlg.is_ok());
        assert!(s.slot::<super::AiRuntimeSlot>().is_ok_and(|rt| !rt.dialog_open));
    }
}
