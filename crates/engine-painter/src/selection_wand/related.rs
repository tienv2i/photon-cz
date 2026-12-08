use std::collections::{HashSet, VecDeque};

use super::{SampleBuffer, matches};
use crate::geom::PixelRect;
use crate::selection::SelectionMask;

pub fn grow_selection_mask(
    buf: &SampleBuffer,
    current: &SelectionMask,
    tolerance: u8,
    anti_alias: bool,
) -> SelectionMask {
    let width = buf.size.width as usize;
    let height = buf.size.height as usize;
    let mut selected = vec![false; width * height];
    let mut queue = VecDeque::new();
    for (x, y) in selected_pixels(current) {
        let index = y * width + x;
        selected[index] = true;
        if neighbors(index, width, height).any(|i| current.byte_at((i % width) as i32, (i / width) as i32) < 128) {
            queue.push_back((index, buf.px(x, y)));
        }
    }

    while let Some((index, seed_color)) = queue.pop_front() {
        for next in neighbors(index, width, height) {
            if !selected[next] && matches(buf.px(next % width, next / width), seed_color, i32::from(tolerance)) {
                selected[next] = true;
                queue.push_back((next, seed_color));
            }
        }
    }
    coverage_mask(buf, current, &selected, anti_alias)
}

/// Uses exact color membership for tolerance zero. Nonzero tolerance uses
/// separable dilation of a compact RGBA histogram in Chebyshev distance.
pub fn similar_selection_mask(
    buf: &SampleBuffer,
    current: &SelectionMask,
    tolerance: u8,
    anti_alias: bool,
) -> SelectionMask {
    let width = buf.size.width as usize;
    let height = buf.size.height as usize;
    let seeds = selected_pixels(current).map(|(x, y)| canonical_color(buf.px(x, y)));
    let selected: Vec<bool> = if tolerance == 0 {
        let colors: HashSet<_> = seeds.collect();
        buf.rgba.as_chunks::<4>().0.iter().map(|&p| colors.contains(&canonical_color(p))).collect()
    } else {
        let mut occupied = vec![false; BINS.pow(4)];
        for seed in seeds {
            occupied[color_bin(seed)] = true;
        }
        let radius = usize::from(tolerance).div_ceil(256 / BINS).min(BINS - 1);
        dilate_histogram(&mut occupied, radius);
        (0..width * height).map(|i| occupied[color_bin(canonical_color(buf.px(i % width, i / width)))]).collect()
    };
    coverage_mask(buf, current, &selected, anti_alias)
}

const BINS: usize = 16;

fn canonical_color(pixel: [u8; 4]) -> [u8; 4] {
    if pixel[3] == 0 { [0; 4] } else { pixel }
}

fn color_bin(pixel: [u8; 4]) -> usize {
    pixel.into_iter().fold(0, |bin, v| bin * BINS + usize::from(v) / (256 / BINS))
}

fn dilate_histogram(occupied: &mut Vec<bool>, radius: usize) {
    let mut next = vec![false; occupied.len()];
    for axis in 0..4 {
        let stride = BINS.pow(axis);
        for (index, result) in next.iter_mut().enumerate() {
            let coordinate = (index / stride) % BINS;
            let base = index - coordinate * stride;
            let low = coordinate.saturating_sub(radius);
            let high = (coordinate + radius).min(BINS - 1);
            *result = (low..=high).any(|i| occupied[base + i * stride]);
        }
        std::mem::swap(occupied, &mut next);
    }
}

fn selected_pixels(mask: &SelectionMask) -> impl Iterator<Item = (usize, usize)> + '_ {
    let bounds = mask.bounds().unwrap_or(PixelRect::EMPTY);
    (bounds.y0..bounds.y1).flat_map(move |y| {
        (bounds.x0..bounds.x1).filter_map(move |x| (mask.byte_at(x, y) >= 128).then_some((x as usize, y as usize)))
    })
}

fn neighbors(index: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    let x = index % width;
    let y = index / width;
    [
        (x > 0).then(|| index - 1),
        (x + 1 < width).then(|| index + 1),
        (y > 0).then(|| index - width),
        (y + 1 < height).then(|| index + width),
    ]
    .into_iter()
    .flatten()
}

fn coverage_mask(buf: &SampleBuffer, current: &SelectionMask, selected: &[bool], aa: bool) -> SelectionMask {
    let width = buf.size.width as usize;
    let height = buf.size.height as usize;
    let coverage: Vec<f32> = selected
        .iter()
        .enumerate()
        .map(|(index, &full)| {
            if full {
                return 1.0;
            }
            let x = index % width;
            let y = index / width;
            let base = current.coverage_at(x as i32, y as i32);
            if !aa {
                return base;
            }
            let fringe = neighbors(index, width, height)
                .filter(|&i| selected[i])
                .map(|i| {
                    let delta = super::max_diff(buf.px(x, y), buf.px(i % width, i / width));
                    (0.5 - delta as f32 / 510.0).max(0.0)
                })
                .fold(0.0, f32::max);
            base.max(fringe)
        })
        .collect();
    SelectionMask::from_coverage(&coverage, buf.size)
}
