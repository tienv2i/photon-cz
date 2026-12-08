use std::collections::BTreeMap;

use crate::dirty_tiles::dirty_tiles_for_rect;
use crate::geom::{PixelRect, PixelSize};
use crate::paint::{ActiveStrokeSession, BrushParams, StrokePoint};
use crate::selection_segment::RgbImage;
use crate::surface::TILE_SIZE;
use crate::tools::PainterTool;

use super::guided::box_mean;

#[derive(Default)]
pub(super) struct EdgeBrush {
    tiles: BTreeMap<(i32, i32), Vec<i8>>,
    pub bounds: PixelRect,
    pub window: usize,
}

impl EdgeBrush {
    pub fn stroke(&mut self, points: &[[f64; 2]], diameter: f32, subtract: bool, size: PixelSize) {
        let (brush, bounds) = brush_coverage(points, diameter, size);
        self.window = self.window.max((diameter * 0.5).ceil() as usize).min(128);
        self.bounds = self.bounds.union(&bounds);
        for tile in dirty_tiles_for_rect(bounds, size) {
            let affected = tile.bounds.intersect(&bounds);
            let values =
                self.tiles.entry((tile.tx as i32, tile.ty as i32)).or_insert_with(|| vec![0; TILE_SIZE * TILE_SIZE]);
            for y in affected.y0..affected.y1 {
                for x in affected.x0..affected.x1 {
                    let alpha = brush.coverage_at(x, y);
                    let offset = (y - tile.bounds.y0) as usize * TILE_SIZE + (x - tile.bounds.x0) as usize;
                    let old = f32::from(values[offset]);
                    let target = if subtract { -127.0 } else { 127.0 };
                    values[offset] = (old + (target - old) * alpha).round() as i8;
                }
            }
        }
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        let side = TILE_SIZE as i32;
        let offset = (y.rem_euclid(side) * side + x.rem_euclid(side)) as usize;
        self.tiles.get(&(x.div_euclid(side), y.div_euclid(side))).map_or(0.0, |tile| f32::from(tile[offset]) / 127.0)
    }
}

pub(super) fn brush_coverage(points: &[[f64; 2]], diameter: f32, size: PixelSize) -> (ActiveStrokeSession, PixelRect) {
    let params = BrushParams { size: diameter.clamp(1.0, 1000.0), ..BrushParams::default() };
    let mut stroke = ActiveStrokeSession::begin(0, 0, PainterTool::Brush, params, size, None);
    let points: Vec<_> =
        points.iter().map(|&[x, y]| StrokePoint { x, y, pressure: 1.0, pressure_present: false }).collect();
    let bounds = stroke.push_points_to_coverage(&points).union(&stroke.finish_coverage());
    (stroke, bounds)
}

/// Coverage estimated from the image where `brush` (signed, `w × h`) adds: each pixel's colour
/// projected on the line between the mean known foreground and background colours within
/// `window` px (or `4 × window` where there are none that close). Known means outside the painted area and (nearly) fully in or out of `m`. Pixels
/// with no foreground or background nearby, or no contrast between them, keep `m`.
pub(super) fn estimate(img: &RgbImage, m: &[f32], brush: &[f32], w: usize, h: usize, window: usize) -> Vec<f32> {
    let n = w * h;
    let known = |want_fg: bool| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let (mv, bv) = (m.get(i).copied().unwrap_or(0.0), brush.get(i).copied().unwrap_or(0.0));
                let ok = bv <= 0.0 && if want_fg { mv >= 0.98 } else { mv <= 0.02 };
                if ok { 1.0 } else { 0.0 }
            })
            .collect()
    };
    let (wf, wb) = (known(true), known(false));
    // Normalised convolution of the known colours: weight sums and weighted colour sums, over the
    // window and (where the window finds none) four times as far.
    let means = |wt: &[f32], r: usize| -> (Vec<f32>, Vec<Vec<f32>>) {
        let sums = (0..3)
            .map(|c| {
                let v: Vec<f32> = img.px.iter().zip(wt).map(|(p, k)| p.get(c).copied().unwrap_or(0.0) * k).collect();
                box_mean(&v, w, h, r)
            })
            .collect();
        (box_mean(wt, w, h, r), sums)
    };
    let near = [means(&wf, window), means(&wb, window)];
    let far = [means(&wf, window * 4), means(&wb, window * 4)];
    // The mean known colour at `i` (0 = foreground, 1 = background).
    let mean = |k: usize, i: usize| -> Option<[f32; 3]> {
        let pick = |(d, s): &(Vec<f32>, Vec<Vec<f32>>)| -> Option<[f32; 3]> {
            let d = d.get(i).copied().filter(|d| *d >= 1e-4)?;
            Some([0, 1, 2].map(|c| s.get(c).and_then(|v| v.get(i)).copied().unwrap_or(0.0) / d))
        };
        near.get(k).and_then(pick).or_else(|| far.get(k).and_then(pick))
    };
    let mut out = m.to_vec();
    for (i, o) in out.iter_mut().enumerate() {
        if brush.get(i).copied().unwrap_or(0.0) <= 0.0 {
            continue;
        }
        let (Some(fm), Some(bm), Some(px)) = (mean(0, i), mean(1, i), img.px.get(i)) else { continue };
        let mut num = 0.0f32;
        let mut den = 0.0f32;
        for ((f, b), p) in fm.iter().zip(&bm).zip(px) {
            num += (p - b) * (f - b);
            den += (f - b) * (f - b);
        }
        if den > 1e-4 {
            *o = (num / den).clamp(0.0, 1.0);
        }
    }
    out
}
