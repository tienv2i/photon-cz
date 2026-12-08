use serde::Deserialize;

use crate::dirty_tiles::dirty_tiles_for_rect;
use crate::geom::{PixelRect, PixelSize};
use crate::selection::{SelectOp, SelectionMask};
use crate::selection_modify::edt_sq;
use crate::selection_segment::RgbImage;
use crate::selection_wand::{SampleBuffer, quick_select_mask_ex};

use super::edge_brush::{EdgeBrush, brush_coverage, estimate};
use super::guided::{edge_width, gaussian_blur, guided_filter_color};

pub(super) type ReadPixel<'a> = &'a dyn Fn(i32, i32) -> [u8; 4];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum RefineOutput {
    #[default]
    Selection,
    LayerMask,
    NewLayer,
    NewLayerWithMask,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub(super) enum Edit {
    EdgeBrush {
        points: Vec<[f64; 2]>,
        size: f32,
        #[serde(default)]
        subtract: bool,
    },
    Brush {
        points: Vec<[f64; 2]>,
        size: f32,
        #[serde(default)]
        subtract: bool,
    },
    Lasso {
        points: Vec<[f64; 2]>,
        #[serde(default)]
        subtract: bool,
    },
    QuickSelect {
        points: Vec<[f64; 2]>,
        size: f32,
        #[serde(default)]
        subtract: bool,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub(super) struct RefineParams {
    pub radius: f32,
    pub smart_radius: bool,
    pub smooth: f32,
    pub feather: f32,
    pub contrast: f32,
    pub shift_edge: f32,
    pub invert: bool,
    pub decontaminate: bool,
    pub decontaminate_amount: f32,
    pub output: RefineOutput,
    pub edits: Vec<Edit>,
}

impl Default for RefineParams {
    fn default() -> Self {
        Self {
            radius: 0.0,
            smart_radius: false,
            smooth: 0.0,
            feather: 0.0,
            contrast: 0.0,
            shift_edge: 0.0,
            invert: false,
            decontaminate: false,
            decontaminate_amount: 100.0,
            output: RefineOutput::Selection,
            edits: Vec::new(),
        }
    }
}

impl RefineParams {
    fn sigma(&self) -> [f32; 2] {
        [self.smooth.clamp(0.0, 100.0) * 0.04, self.feather.clamp(0.0, 250.0) * 0.5]
    }

    fn margin(&self) -> i32 {
        let [smooth, feather] = self.sigma();
        self.radius.clamp(0.0, 64.0).ceil() as i32 + ((smooth + feather) * 3.0).ceil() as i32 + 2
    }

    pub fn scaled(&self, scale: f32) -> Self {
        Self { radius: self.radius * scale, feather: self.feather * scale, ..self.clone() }
    }
}

impl Edit {
    pub fn scaled(&self, scale: f32) -> Self {
        let scaled_points = |points: &[[f64; 2]]| points.iter().map(|p| p.map(|x| x * f64::from(scale))).collect();
        match self {
            Self::EdgeBrush { points, size, subtract } => {
                Self::EdgeBrush { points: scaled_points(points), size: size * scale, subtract: *subtract }
            }
            Self::Brush { points, size, subtract } => {
                Self::Brush { points: scaled_points(points), size: size * scale, subtract: *subtract }
            }
            Self::Lasso { points, subtract } => Self::Lasso { points: scaled_points(points), subtract: *subtract },
            Self::QuickSelect { points, size, subtract } => {
                Self::QuickSelect { points: scaled_points(points), size: size * scale, subtract: *subtract }
            }
        }
    }
}

pub(super) fn edit_base(
    mut base: SelectionMask,
    size: PixelSize,
    read: ReadPixel<'_>,
    edits: &[Edit],
    cancelled: &dyn Fn() -> bool,
) -> Option<(SelectionMask, EdgeBrush)> {
    let mut edge = EdgeBrush::default();
    let mut samples = None;
    for edit in edits {
        if cancelled() {
            return None;
        }
        let (next, subtract) = match edit {
            Edit::EdgeBrush { points, size: diameter, subtract } => {
                edge.stroke(points, *diameter, *subtract, size);
                continue;
            }
            Edit::Lasso { points, subtract } => (SelectionMask::polygon(points, size), *subtract),
            Edit::Brush { points, size: diameter, subtract } => {
                let (stroke, bounds) = brush_coverage(points, *diameter, size);
                let values: Vec<_> = (bounds.y0..bounds.y1)
                    .flat_map(|y| {
                        let stroke = &stroke;
                        (bounds.x0..bounds.x1).map(move |x| stroke.coverage_at(x, y))
                    })
                    .collect();
                (SelectionMask::from_region_coverage(&values, bounds), *subtract)
            }
            Edit::QuickSelect { points, size: diameter, subtract } => {
                let sample = samples.get_or_insert_with(|| SampleBuffer {
                    size,
                    rgba: (0..size.height as i32)
                        .flat_map(|y| (0..size.width as i32).flat_map(move |x| read(x, y)))
                        .collect(),
                });
                let points: Vec<_> = points.iter().map(|p| p.map(|x| x as f32)).collect();
                (quick_select_mask_ex(sample, &points, diameter * 0.5, 32, true), *subtract)
            }
        };
        let op = if subtract { SelectOp::Subtract } else { SelectOp::Add };
        base = base.combine(&next, op, size);
    }
    Some((base, edge))
}

pub(super) fn refine(
    base: &SelectionMask,
    edge: &EdgeBrush,
    size: PixelSize,
    read: ReadPixel<'_>,
    params: &RefineParams,
    cancelled: &dyn Fn() -> bool,
) -> Option<SelectionMask> {
    let canvas = PixelRect::from_size(size);
    let Some(bounds) = base.bounds().map(|bounds| bounds.union(&edge.bounds)) else {
        return Some(if params.invert { SelectionMask::select_all(size) } else { SelectionMask::empty() });
    };
    let region = bounds.inflate(params.margin()).intersect(&canvas);
    let mut result = base.clone();
    let radius = params.radius.clamp(0.0, 64.0).ceil() as usize;
    let halo = (params.margin() + (2 * radius) as i32).max((edge.window * 4) as i32);
    for tile in dirty_tiles_for_rect(region, size) {
        if cancelled() {
            return None;
        }
        let ext = tile.bounds.inflate(halo).intersect(&canvas);
        let coverage = values(ext, |x, y| base.coverage_at(x, y));
        let has_edge_brush = !tile.bounds.intersect(&edge.bounds).is_empty();
        if !has_edge_brush && (coverage.iter().all(|&v| v == 0.0) || coverage.iter().all(|&v| v == 1.0)) {
            continue;
        }
        let (w, h) = (ext.width() as usize, ext.height() as usize);
        let guide = (radius > 0 || has_edge_brush).then(|| RgbImage {
            w,
            h,
            px: values(ext, |x, y| {
                let [r, g, b, _] = read(x, y);
                [r, g, b].map(|c| f32::from(c) / 255.0)
            }),
        });
        let mut refined = coverage.clone();
        if let Some(guide) = guide.as_ref() {
            let strokes = values(ext, |x, y| edge.at(x, y));
            refine_guided(guide, &coverage, &strokes, radius, params, &mut refined);
            if has_edge_brush && edge.window > 0 {
                let projected = estimate(guide, &coverage, &strokes, w, h, edge.window);
                for ((v, &estimate), &stroke) in refined.iter_mut().zip(&projected).zip(&strokes) {
                    *v += (estimate - *v) * stroke.max(0.0);
                }
            }
        }
        let refined = finish(refined, w, h, params);
        for y in tile.bounds.y0..tile.bounds.y1 {
            for x in tile.bounds.x0..tile.bounds.x1 {
                let i = (y - ext.y0) as usize * w + (x - ext.x0) as usize;
                let byte = (refined[i].clamp(0.0, 1.0) * 255.0).round() as u8;
                if byte != result.byte_at(x, y) {
                    result.write_byte(x, y, byte);
                }
            }
        }
    }
    result.normalize();
    Some(if params.invert { result.invert(size) } else { result })
}

fn refine_guided(
    guide: &RgbImage,
    coverage: &[f32],
    strokes: &[f32],
    radius: usize,
    params: &RefineParams,
    out: &mut [f32],
) {
    if radius == 0 {
        return;
    }
    let (w, h) = (guide.w, guide.h);
    let is_inside = |i: usize| coverage[i] >= 0.5;
    let is_edge = |i: usize| {
        let inside = is_inside(i);
        (!i.is_multiple_of(w) && is_inside(i - 1) != inside)
            || (i % w + 1 < w && is_inside(i + 1) != inside)
            || (i >= w && is_inside(i - w) != inside)
            || (i + w < w * h && is_inside(i + w) != inside)
    };
    let edge: Vec<_> = (0..w * h).map(is_edge).collect();
    if !edge.iter().any(|&v| v) {
        return;
    }
    let dist = edt_sq(&edge, w, h);
    let smoothed = guided_filter_color(guide, coverage, radius, 1e-4);
    let widths = params.smart_radius.then(|| edge_width(guide, radius));
    for (i, v) in out.iter_mut().enumerate() {
        let local = widths.as_ref().map_or(radius as f32, |widths| widths[i].clamp(1.0, radius as f32));
        let strength = (local + 1.0 - dist[i].sqrt()).clamp(0.0, 1.0) * (1.0 + strokes[i].min(0.0));
        *v += (smoothed[i].clamp(0.0, 1.0) - *v) * strength;
    }
}

fn finish(mut mask: Vec<f32>, w: usize, h: usize, params: &RefineParams) -> Vec<f32> {
    let [smooth, feather] = params.sigma();
    if smooth > 0.0 {
        mask = gaussian_blur(&mask, w, h, smooth);
        for v in &mut mask {
            *v = ((*v - 0.5) * (1.0 + smooth) + 0.5).clamp(0.0, 1.0);
        }
    }
    if feather > 0.0 {
        mask = gaussian_blur(&mask, w, h, feather);
    }
    let gain = 1.0 / (1.0 - 0.0099 * params.contrast.clamp(0.0, 100.0));
    let odds = 49.0f32.powf(params.shift_edge.clamp(-100.0, 100.0) / 100.0);
    for v in &mut mask {
        let alpha = ((*v - 0.5) * gain + 0.5).clamp(0.0, 1.0);
        *v = alpha * odds / (1.0 + alpha * (odds - 1.0));
    }
    mask
}

pub(super) fn values<T>(region: PixelRect, read: impl Fn(i32, i32) -> T) -> Vec<T> {
    let read = &read;
    (region.y0..region.y1).flat_map(|y| (region.x0..region.x1).map(move |x| read(x, y))).collect()
}
