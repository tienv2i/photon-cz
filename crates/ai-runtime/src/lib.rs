//! Headless ONNX AI Runtime, Model Registry, Resumable Downloader & Warm-up Engine (`L1`, zero GUI).
//!
//! Strictly `0%` GUI and `unsafe_code = "forbid"`. Designed to keep app startup at `0 ms` while
//! warming up downloaded `rembg` and inpainting models asynchronously on demand or when AI Studio opens.

pub mod downloader;
pub mod inference;
pub mod registry;
pub mod warmup;

pub use downloader::{DownloadManager, DownloadStatus, sha256_file_hex};
pub use inference::{postprocess_matte_to_u8, preprocess_rgba_to_nchw, run_inpaint_crop_rgba8, run_rembg_rgba8};
pub use registry::{
    AI_MODELS, AiModelCategory, AiModelSpec, default_models_dir, default_runtime_dir, delete_model, find_model,
    import_local_model, is_model_installed, model_path,
};
pub use warmup::{AiRuntimeManager, AiWarmupState, WarmupPolicy};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("photon_painter_ai_rt_{tag}_{nanos}"))
    }

    #[test]
    fn model_registry_has_rembg_and_inpaint_specs() {
        assert!(find_model("u2netp").is_some());
        assert!(find_model("isnet-general-use").is_some());
        assert!(find_model("birefnet-general-lite").is_some());
        assert!(find_model("migan-512").is_some());
        assert!(find_model("lama-512").is_some());
        assert!(find_model("nonexistent").is_none());
    }

    #[test]
    fn import_verify_sha256_and_delete_local_model() -> Result<(), String> {
        let dir = temp_dir("import");
        let src_dir = temp_dir("src");
        std::fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
        let fake_onnx = src_dir.join("u2netp.onnx");
        std::fs::write(&fake_onnx, b"fake-onnx-model-bytes").map_err(|e| e.to_string())?;

        let spec = find_model("u2netp").ok_or("missing u2netp")?;
        assert!(!is_model_installed(&dir, spec));

        let dst = import_local_model(&dir, spec, &fake_onnx)?;
        assert!(is_model_installed(&dir, spec));
        let digest = sha256_file_hex(&dst)?;
        assert_eq!(digest.len(), 64);

        let rt = AiRuntimeManager::with_config(
            dir.clone(),
            dir.join("runtime"),
            WarmupPolicy::OnStudioOpen,
            2,
            Duration::from_secs(60),
        );
        assert_eq!(rt.model_state("u2netp"), AiWarmupState::Cold);
        assert_eq!(rt.model_state("u2net"), AiWarmupState::NotInstalled);

        assert!(delete_model(&dir, spec)?);
        assert!(!is_model_installed(&dir, spec));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src_dir);
        Ok(())
    }

    #[test]
    fn warmup_policy_roundtrips_all_variants() {
        for policy in [WarmupPolicy::OnStudioOpen, WarmupPolicy::IdleAfterStartup, WarmupPolicy::OnDemand] {
            assert_eq!(WarmupPolicy::from_id(policy.id()), Some(policy));
        }
    }

    #[test]
    fn rembg_preprocess_and_postprocess_preserve_shape_and_range() {
        let rgba = vec![128u8; 16 * 16 * 4];
        let nchw = preprocess_rgba_to_nchw(&rgba, 16, 16, 8, 8, [0.5, 0.5, 0.5], [1.0, 1.0, 1.0]);
        assert_eq!(nchw.len(), 3 * 8 * 8);
        assert!(nchw.iter().all(|v| v.is_finite() && v.abs() < 0.05));

        let mut matte = vec![0.0f32; 8 * 8];
        for y in 3..5 {
            for x in 3..5 {
                matte[y * 8 + x] = 1.0;
            }
        }
        let up = postprocess_matte_to_u8(&matte, 8, 8, 16, 16);
        assert_eq!(up.len(), 16 * 16);
        assert_eq!(*up.iter().max().unwrap_or(&0), 255);
    }
}
