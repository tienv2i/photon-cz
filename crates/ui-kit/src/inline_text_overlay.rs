//! Pure UI-Kit view-model for the on-canvas multi-line inline text editor overlay (`L4`, zero GUI).

use photon_painter_engine_ui::Rgba8;

/// View-model describing an active on-canvas inline text editing box positioned at `origin_doc`.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineTextOverlaySpec {
    pub layer_id: u64,
    pub origin_doc: [f64; 2],
    pub font_size_pt: f32,
    pub line_height_mul: f32,
    pub tracking: f32,
    pub color: Rgba8,
    pub placeholder: String,
    pub commit_label: String,
    pub cancel_label: String,
    pub hint_label: String,
}
