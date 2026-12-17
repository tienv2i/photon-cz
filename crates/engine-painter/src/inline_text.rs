//! Live on-canvas inline text editing session state & hit-testing (`L2`, zero GUI).
//!
//! Supports clicking an existing [`crate::doc::LayerKind::Text`] layer to edit it in-place,
//! or clicking empty canvas to create a new Text layer and edit it live with multi-line
//! text, font family, size, leading (`line_height_mul`), tracking, alignment, and color.

use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::text::TextLayerData;
use crate::transform::compute_text_bounds;

/// Hit-test expansion margin (in document pixels) around existing text layer bounds.
const TEXT_HIT_MARGIN_PX: f64 = 10.0;

/// Live in-progress inline text editing session stored on [`crate::tools::PainterState`].
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveInlineTextSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub is_new_layer: bool,
    pub created_vector_layer_id: Option<u64>,
    pub original_data: Option<TextLayerData>,
    pub original_layer_name: Option<String>,
    pub original_active_layer_id: Option<u64>,
    pub draft: TextLayerData,
}

impl ActiveInlineTextSession {
    /// Derives a concise display name for the text layer from the current body.
    pub fn display_layer_name(&self) -> String {
        layer_name_from_body(&self.draft.body)
    }
}

/// Computes a short layer title from the first non-empty line of text.
pub fn layer_name_from_body(body: &str) -> String {
    let first = body.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("Text");
    let snippet: String = first.chars().take(18).collect();
    if snippet.is_empty() { "Text".to_string() } else { snippet }
}

/// Hit-tests visible, unlocked [`LayerKind::Text`] layers from top to bottom in document space.
pub fn hit_test_text_layer(doc: &PainterDocument, x: f64, y: f64) -> Option<u64> {
    hit_test_layers_rev(&doc.layers, x, y)
}

fn hit_test_layers_rev(layers: &[LayerNode], x: f64, y: f64) -> Option<u64> {
    for layer in layers.iter().rev() {
        if !layer.visible || layer.locked {
            continue;
        }
        match &layer.kind {
            LayerKind::Text(data) => {
                let b = compute_text_bounds(data);
                if x >= b[0] - TEXT_HIT_MARGIN_PX
                    && x <= b[2] + TEXT_HIT_MARGIN_PX
                    && y >= b[1] - TEXT_HIT_MARGIN_PX
                    && y <= b[3] + TEXT_HIT_MARGIN_PX
                {
                    return Some(layer.id);
                }
            }
            LayerKind::Group { children, .. } => {
                if let Some(hit) = hit_test_layers_rev(children, x, y) {
                    return Some(hit);
                }
            }
            _ => {}
        }
    }
    None
}
