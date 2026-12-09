//! Classical color-model segmentation, adapted from PhotoCraft's GrabCut and subject detector.

mod command;
mod components;
pub(crate) use command::{ObjectFinderCache, handle_object, handle_scan, handle_scan_result, handle_subject};
pub use command::{ObjectFinderPreview, poll_object_finder};
mod edge_starts;
mod gmm;
mod grabcut;
mod grid;
mod image;
mod mask;
mod maxflow;
mod object_point;
mod refine;
mod saliency;
mod sampling;
mod slic;
mod subject;

use crate::geom::PixelRect;
use crate::selection::SelectionMask;

use components::{clean_mask, components, fill_holes_by_model, keep_seeded};
use grid::{FREE, HARD_BG, HARD_FG, contrast_beta, d2, data_costs, grid_cut_bk_cancellable};
pub(crate) use image::{RgbImage, Sampler};
use refine::{Labels, finish_region, finish_region_with};
use sampling::{Rng, scale_for, subsample};
pub(crate) use subject::select_subject_with;

#[derive(Debug)]
pub(crate) struct Cancelled;

pub(crate) struct Interrupt<'a> {
    pub(crate) cancel: &'a dyn Fn() -> bool,
}

impl Interrupt<'_> {
    pub(crate) const NONE: Self = Self { cancel: &|| false };

    fn cancelled(&self) -> bool {
        (self.cancel)()
    }

    fn check(&self) -> Result<(), Cancelled> {
        if self.cancelled() { Err(Cancelled) } else { Ok(()) }
    }
}

pub(crate) struct Region {
    pub(crate) bbox: PixelRect,
    pub(crate) mask: Vec<u8>,
}

impl Region {
    pub(crate) fn to_mask(&self, hard_edge: bool) -> SelectionMask {
        let coverage: Vec<_> =
            self.mask.iter().map(|&v| if hard_edge { f32::from(v >= 128) } else { f32::from(v) / 255.0 }).collect();
        SelectionMask::from_region_coverage(&coverage, self.bbox)
    }
}
