//! Krita-style on-canvas Reference Images (`L2`, zero GUI): floating visual references excluded from flatten/export.

use std::path::Path;
use std::sync::Arc;

use photon_painter_codecs::{DecodeBudget, decode_file_with_budget};
use photon_painter_engine_core::{EngineError, Result};
use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

const fn default_scale() -> f32 {
    1.0
}

const fn default_opacity() -> f32 {
    0.85
}

const fn default_visible() -> bool {
    true
}

/// A non-destructive reference image displayed on/beside the canvas, never flattened into exports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceImage {
    pub id: u64,
    pub label: String,
    #[serde(default)]
    pub source_path: Option<String>,
    /// Top-left position in document pixel coordinates (may be outside canvas bounds on the pasteboard).
    pub x: f64,
    pub y: f64,
    pub width: u32,
    pub height: u32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default = "default_visible")]
    pub visible: bool,
    /// Straight RGBA8 pixel buffer (`width * height * 4`), omitted from JSON manifest (reloaded from `source_path`).
    #[serde(skip)]
    pub rgba: Arc<Vec<u8>>,
}

impl ReferenceImage {
    /// Returns normalized document UV bounds `[u0, v0, u1, v1]` for GPU stage overlay rendering.
    pub fn rect_uv(&self, doc_w: u32, doc_h: u32) -> [f32; 4] {
        let dw = f64::from(doc_w.max(1));
        let dh = f64::from(doc_h.max(1));
        let s = f64::from(self.scale.clamp(0.05, 16.0));
        let w = f64::from(self.width.max(1)) * s;
        let h = f64::from(self.height.max(1)) * s;
        [(self.x / dw) as f32, (self.y / dh) as f32, ((self.x + w) / dw) as f32, ((self.y + h) / dh) as f32]
    }
}

/// Decodes a reference image from disk using `photon-painter-codecs`, reusing its bounded overview buffer.
pub fn load_reference_from_path(path: &Path) -> Result<(u32, u32, Arc<Vec<u8>>, String)> {
    if !path.is_file() {
        return Err(EngineError::Failed(format!("reference image not found: `{}`", path.display())));
    }
    let budget = DecodeBudget { overview_max_edge: 1024, ..DecodeBudget::default() };
    let decoded = decode_file_with_budget(path, &budget)
        .map_err(|e| EngineError::Failed(format!("failed to decode reference image: {e}")))?;
    let label = path.file_name().and_then(|n| n.to_str()).unwrap_or("Reference").to_string();
    Ok((decoded.overview_width, decoded.overview_height, decoded.overview_rgba8, label))
}

/// Builds a solid/swatch RGBA8 reference card buffer (useful for color boards & headless tests).
pub fn solid_reference_rgba(width: u32, height: u32, color: Rgba8) -> Arc<Vec<u8>> {
    let w = width.clamp(1, 1024);
    let h = height.clamp(1, 1024);
    let mut buf = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for _ in 0..(w as usize * h as usize) {
        buf.extend_from_slice(&[color.r, color.g, color.b, color.a]);
    }
    Arc::new(buf)
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};

    use crate::compose::flatten_document;
    use crate::doc::PainterDocumentSlot;

    #[test]
    fn reference_images_crud_and_excluded_from_flatten() {
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        let _ = session
            .execute(CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 128, "height": 128 })));
        let added = session.execute(CommandInvocation::new(
            "painter.reference.add",
            serde_json::json!({
                "label": "Color Card",
                "x": 16.0,
                "y": 16.0,
                "width": 64,
                "height": 64,
                "color": "#ff0000",
                "opacity": 0.9
            }),
        ));
        assert!(added.is_ok());

        let updated = session.execute(CommandInvocation::new(
            "painter.reference.update",
            serde_json::json!({ "id": 1, "x": 24.0, "y": 32.0, "scale": 0.5, "opacity": 0.75 }),
        ));
        assert!(updated.is_ok());

        if let Ok(slot) = session.slot::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc()
        {
            assert_eq!(doc.reference_images.len(), 1);
            assert!((doc.reference_images[0].x - 24.0).abs() < 1e-6);
            assert!((doc.reference_images[0].scale - 0.5).abs() < 1e-6);
            // Flattened output must NOT include the red reference card over the white canvas.
            let flat = flatten_document(doc);
            let off = (40usize * 128 + 32) * 4;
            assert_eq!(&flat[off..off + 4], &[255, 255, 255, 255]);
        }

        let removed =
            session.execute(CommandInvocation::new("painter.reference.remove", serde_json::json!({ "id": 1 })));
        assert!(removed.is_ok());
        if let Ok(slot) = session.slot::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc()
        {
            assert!(doc.reference_images.is_empty());
        }
    }
}
