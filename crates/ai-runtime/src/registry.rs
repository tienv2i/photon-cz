//! Static AI model catalog & XDG storage management (`L1`, zero GUI).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Functional category of an on-demand ONNX AI model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiModelCategory {
    Rembg,
    Inpaint,
}

impl AiModelCategory {
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Rembg => "rembg",
            Self::Inpaint => "inpaint",
        }
    }
}

/// Static descriptor for a downloadable ONNX model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiModelSpec {
    pub id: &'static str,
    pub name_key: &'static str,
    pub category: AiModelCategory,
    pub size_bytes: u64,
    pub input_size: (u32, u32),
    pub filename: &'static str,
    pub sha256: Option<&'static str>,
    pub url: &'static str,
    pub license: &'static str,
}

/// Authoritative catalog of supported `rembg` and `inpaint` ONNX models.
pub const AI_MODELS: &[AiModelSpec] = &[
    AiModelSpec {
        id: "u2netp",
        name_key: "painter.ai_studio.model.u2netp",
        category: AiModelCategory::Rembg,
        size_bytes: 4_574_861,
        input_size: (320, 320),
        filename: "u2netp.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx",
        license: "Apache-2.0",
    },
    AiModelSpec {
        id: "silueta",
        name_key: "painter.ai_studio.model.silueta",
        category: AiModelCategory::Rembg,
        size_bytes: 44_197_642,
        input_size: (320, 320),
        filename: "silueta.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/silueta.onnx",
        license: "Apache-2.0",
    },
    AiModelSpec {
        id: "u2net",
        name_key: "painter.ai_studio.model.u2net",
        category: AiModelCategory::Rembg,
        size_bytes: 176_145_552,
        input_size: (320, 320),
        filename: "u2net.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2net.onnx",
        license: "Apache-2.0",
    },
    AiModelSpec {
        id: "isnet-general-use",
        name_key: "painter.ai_studio.model.isnet_general",
        category: AiModelCategory::Rembg,
        size_bytes: 178_647_356,
        input_size: (1024, 1024),
        filename: "isnet-general-use.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx",
        license: "Apache-2.0",
    },
    AiModelSpec {
        id: "isnet-anime",
        name_key: "painter.ai_studio.model.isnet_anime",
        category: AiModelCategory::Rembg,
        size_bytes: 176_070_272,
        input_size: (1024, 1024),
        filename: "isnet-anime.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-anime.onnx",
        license: "Apache-2.0",
    },
    AiModelSpec {
        id: "birefnet-general-lite",
        name_key: "painter.ai_studio.model.birefnet_lite",
        category: AiModelCategory::Rembg,
        size_bytes: 224_000_000,
        input_size: (1024, 1024),
        filename: "BiRefNet-general-bb_swin_v1_tiny-epoch_232.onnx",
        sha256: None,
        url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/BiRefNet-general-bb_swin_v1_tiny-epoch_232.onnx",
        license: "MIT",
    },
    AiModelSpec {
        id: "migan-512",
        name_key: "painter.ai_studio.model.migan_512",
        category: AiModelCategory::Inpaint,
        size_bytes: 29_000_000,
        input_size: (512, 512),
        filename: "migan_pipeline_v2.onnx",
        sha256: None,
        url: "https://huggingface.co/andraniksargsyan/migan/resolve/main/migan_pipeline_v2.onnx",
        license: "MIT",
    },
    AiModelSpec {
        id: "lama-512",
        name_key: "painter.ai_studio.model.lama_512",
        category: AiModelCategory::Inpaint,
        size_bytes: 208_000_000,
        input_size: (512, 512),
        filename: "lama_fp32.onnx",
        sha256: None,
        url: "https://huggingface.co/Carve/LaMa-ONNX/resolve/main/lama_fp32.onnx",
        license: "Apache-2.0",
    },
];

/// Looks up a model specification by its stable ID.
pub fn find_model(id: &str) -> Option<&'static AiModelSpec> {
    let key = id.trim();
    AI_MODELS.iter().find(|m| m.id == key)
}

/// Resolves the default user data directory for downloaded AI models.
pub fn default_models_dir() -> PathBuf {
    for var in ["PHOTON_PAINTER_MODELS_DIR", "PHOTON_CZ_MODELS_DIR"] {
        if let Ok(custom) = std::env::var(var)
            && !custom.trim().is_empty()
        {
            return PathBuf::from(custom);
        }
    }
    let base = if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        PathBuf::from(xdg)
    } else if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        PathBuf::from(home).join(".local").join("share")
    } else {
        std::env::temp_dir()
    };
    let primary = base.join("photon-painter").join("models");
    if !primary.exists() {
        let legacy = base.join("photon-cz").join("models");
        if legacy.exists() {
            return legacy;
        }
    }
    primary
}

/// Resolves the default directory for dynamically loaded `libonnxruntime` binaries.
pub fn default_runtime_dir() -> PathBuf {
    default_models_dir().parent().map_or_else(|| PathBuf::from("runtime"), |p| p.join("runtime"))
}

/// Returns the on-disk `.onnx` path for `spec` under `models_dir`.
pub fn model_path(models_dir: &Path, spec: &AiModelSpec) -> PathBuf {
    models_dir.join(spec.category.dir_name()).join(spec.filename)
}

/// Returns `true` if `spec` is installed as a non-empty file on disk.
pub fn is_model_installed(models_dir: &Path, spec: &AiModelSpec) -> bool {
    std::fs::metadata(model_path(models_dir, spec)).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// Removes an installed model file (and any partial `.part` download) from disk.
pub fn delete_model(models_dir: &Path, spec: &AiModelSpec) -> Result<bool, String> {
    let path = model_path(models_dir, spec);
    let part = path.with_extension("onnx.part");
    let mut removed = false;
    if part.exists() {
        let _ = std::fs::remove_file(&part);
    }
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("failed to delete {}: {e}", path.display()))?;
        removed = true;
    }
    Ok(removed)
}

/// Imports a local `.onnx` file into the managed models directory (offline-friendly).
pub fn import_local_model(models_dir: &Path, spec: &AiModelSpec, src: &Path) -> Result<PathBuf, String> {
    if !src.is_file() {
        return Err(format!("source model file does not exist: {}", src.display()));
    }
    let dst = model_path(models_dir, spec);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    std::fs::copy(src, &dst).map_err(|e| format!("failed to copy model: {e}"))?;
    Ok(dst)
}
