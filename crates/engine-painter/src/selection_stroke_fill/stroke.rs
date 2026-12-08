use std::collections::HashMap;

use serde::Deserialize;

use crate::geom::{PixelRect, PixelSize};
use crate::paint::StrokePoint;
use crate::selection::SelectionMask;
use crate::selection_modify::edt_sq;

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Location {
    Inside,
    #[default]
    Center,
    Outside,
}

pub(super) fn line_coverage(mask: &SelectionMask, size: PixelSize, width: f32, location: Location) -> SelectionMask {
    let Some(bounds) = mask.bounds() else { return SelectionMask::empty() };
    // Include an empty sample beyond the canvas so a full-canvas selection still has an edge.
    let padded = bounds.inflate(width.ceil() as i32 + 2).intersect(&PixelRect::from_size(size).inflate(1));
    let inside: Vec<_> =
        (padded.y0..padded.y1).flat_map(|y| (padded.x0..padded.x1).map(move |x| mask.byte_at(x, y) >= 128)).collect();
    let outside: Vec<_> = inside.iter().map(|v| !v).collect();
    let w = padded.width() as usize;
    let h = padded.height() as usize;
    let to_outside = edt_sq(&outside, w, h);
    let to_inside = edt_sq(&inside, w, h);
    let (inner, outer) = match location {
        Location::Inside => (-width, 0.0),
        Location::Center => (-width * 0.5, width * 0.5),
        Location::Outside => (0.0, width),
    };
    let region = padded.intersect(&PixelRect::from_size(size));
    let mut coverage = Vec::with_capacity(region.width() as usize * region.height() as usize);
    for y in region.y0..region.y1 {
        for x in region.x0..region.x1 {
            let i = (y - padded.y0) as usize * w + (x - padded.x0) as usize;
            let signed = if inside[i] { 0.5 - to_outside[i].sqrt() } else { to_inside[i].sqrt() - 0.5 };
            coverage.push((0.5 + (signed - inner).min(outer - signed)).clamp(0.0, 1.0));
        }
    }
    SelectionMask::from_region_coverage(&coverage, region)
}

type Coord = [i32; 2];

pub(super) fn extract_contour_loops(mask: &SelectionMask, size: PixelSize) -> Vec<Vec<StrokePoint>> {
    let edges: Vec<_> = mask
        .outline_runs(size, usize::MAX)
        .unwrap_or_default()
        .into_iter()
        .map(|(a, b)| [a.map(|p| p as i32), b.map(|p| p as i32)])
        .collect();
    let mut adjacency: HashMap<Coord, Vec<usize>> = HashMap::new();
    for (i, edge) in edges.iter().enumerate() {
        for &point in edge {
            adjacency.entry(point).or_default().push(i);
        }
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for (i, &[start, next]) in edges.iter().enumerate() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut previous = start;
        let mut cursor = next;
        let mut points = vec![point(start), point(next)];
        while cursor != start {
            let Some(next_edge) = adjacency[&cursor]
                .iter()
                .copied()
                .filter(|&k| !used[k])
                .min_by_key(|&k| (previous[0] == cursor[0]) == (edges[k][0][0] == edges[k][1][0]))
            else {
                break;
            };
            used[next_edge] = true;
            previous = cursor;
            let [a, b] = edges[next_edge];
            cursor = if cursor == a { b } else { a };
            points.push(point(cursor));
        }
        if cursor == start {
            loops.push(points);
        }
    }
    loops
}

fn point([x, y]: Coord) -> StrokePoint {
    StrokePoint { x: f64::from(x), y: f64::from(y), pressure: 1.0, pressure_present: false }
}
