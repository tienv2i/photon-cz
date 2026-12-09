mod command;
mod dialog;
mod edge_brush;
mod guided;
mod output;
mod preview;
mod refine;

pub(crate) use command::{handle_apply, handle_cancel, handle_edit, handle_preview, handle_preview_result};
pub(crate) use dialog::handle_dialog;
pub(crate) use preview::PreviewWorker;
pub use preview::{RefinePreview, poll_refine_preview};

use crate::geom::PixelSize;
use crate::selection::SelectionMask;

/// Parameters for lightweight non-interactive edge refinement (used by Remove Background).
#[derive(Clone, Copy, Debug)]
pub(crate) struct QuickRefineOptions {
    pub radius: f32,
    pub smart_radius: bool,
    pub smooth: f32,
    pub feather: f32,
    pub contrast: f32,
    pub shift_edge: f32,
}

/// Refines a binary/soft subject mask using PhotoCraft's guided edge matting pass.
/// Returns `None` if cooperatively cancelled.
pub(crate) fn refine_subject_mask(
    base: &SelectionMask,
    size: PixelSize,
    read: &dyn Fn(i32, i32) -> [u8; 4],
    opts: QuickRefineOptions,
    cancelled: &dyn Fn() -> bool,
) -> Option<SelectionMask> {
    let params = refine::RefineParams {
        radius: opts.radius,
        smart_radius: opts.smart_radius,
        smooth: opts.smooth,
        feather: opts.feather,
        contrast: opts.contrast,
        shift_edge: opts.shift_edge,
        ..refine::RefineParams::default()
    };
    let edge = edge_brush::EdgeBrush::default();
    if cancelled() {
        return None;
    }
    Some(refine::refine(base, &edge, size, read, &params, cancelled).unwrap_or_else(|| base.clone()))
}
