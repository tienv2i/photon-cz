use std::collections::BTreeMap;

use super::{SelectionMask, write_mask_span};
use crate::geom::{PixelRect, PixelSize};

impl SelectionMask {
    pub fn polygon(points: &[[f64; 2]], size: PixelSize) -> Self {
        Self::polygon_ex(points, size, true)
    }

    /// Rasterizes an even-odd polygon with one or sixteen samples per pixel.
    pub fn polygon_ex(points: &[[f64; 2]], size: PixelSize, anti_alias: bool) -> Self {
        if points.len() < 3 || !points.iter().flatten().all(|p| p.is_finite()) {
            return Self::empty();
        }
        let bounds = points
            .iter()
            .fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |[x0, y0, x1, y1], &[x, y]| {
                [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
            });
        let region = PixelRect::new(
            bounds[0].floor() as i32,
            bounds[1].floor() as i32,
            bounds[2].ceil() as i32,
            bounds[3].ceil() as i32,
        )
        .intersect(&PixelRect::from_size(size));
        if region.is_empty() {
            return Self::empty();
        }

        let side = if anti_alias { 4 } else { 1 };
        let sample_width = region.width() as usize * side;
        let mut differences = vec![0i32; sample_width + 1];
        let mut xs = Vec::with_capacity(points.len());
        let mut tiles = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        let sample_index =
            |x: f64| ((x - f64::from(region.x0)) * side as f64 - 0.5).ceil().clamp(0.0, sample_width as f64) as usize;
        for y in region.y0..region.y1 {
            differences.fill(0);
            for subrow in 0..side {
                let sy = f64::from(y) + (subrow as f64 + 0.5) / side as f64;
                scanline(points, sy, &mut xs);
                for &[left, right] in xs.as_chunks::<2>().0 {
                    differences[sample_index(left)] += 1;
                    differences[sample_index(right)] -= 1;
                }
            }
            let mut samples = 0;
            for (col, pixel) in differences[..sample_width].chunks_exact(side).enumerate() {
                let mut hits = 0;
                for delta in pixel {
                    samples += delta;
                    hits += samples;
                }
                if hits != 0 {
                    let x = region.x0 + col as i32;
                    let total = (side * side) as i32;
                    write_mask_span(&mut tiles, y, x, x + 1, ((hits * 255 + total / 2) / total) as u8);
                    tight = tight.union(&PixelRect::new(x, y, x + 1, y + 1));
                }
            }
        }
        Self { tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }
}

fn scanline(points: &[[f64; 2]], y: f64, xs: &mut Vec<f64>) {
    xs.clear();
    for (&[ax, ay], &[bx, by]) in points.iter().zip(points.iter().cycle().skip(1)) {
        if (ay <= y && by > y) || (by <= y && ay > y) {
            xs.push(ax + (y - ay) / (by - ay) * (bx - ax));
        }
    }
    xs.sort_by(f64::total_cmp);
}
