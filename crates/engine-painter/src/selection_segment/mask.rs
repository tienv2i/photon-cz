use super::Region;
use crate::geom::PixelRect as Rect;

/// Softens a hard 0/255 mask's edges: edge pixels blend with their 3×3 neighbourhood (the same
/// rule as the magic wand's anti-aliasing).
pub fn antialias_u8(mask: &mut [u8], w: usize, h: usize) {
    let src = mask.to_vec();
    // A span whose 3×3 neighbourhood holds one value has no edge pixel, so it is only compared:
    // most of a full-resolution mask is far from its boundary. 64 pixels keep the three row
    // compares cheap per pixel, and a span that does reach the boundary costs few extra pixels.
    const SPAN: usize = 64;
    let uniform = |y: usize, x0: usize, x1: usize| {
        let (a, b, v) = (x0.saturating_sub(1), (x1 + 1).min(w), src[y * w + x0]);
        (y.saturating_sub(1)..(y + 2).min(h)).all(|ny| src[ny * w + a..ny * w + b].iter().all(|n| *n == v))
    };
    let row = |y: usize, out: &mut [u8]| {
        for (c, span) in out.chunks_mut(SPAN).enumerate() {
            let x0 = c * SPAN;
            if uniform(y, x0, x0 + span.len()) {
                continue;
            }
            for (i, o) in span.iter_mut().enumerate() {
                if let Some(v) = edge_value(&src, w, h, x0 + i, y) {
                    *o = v;
                }
            }
        }
    };
    mask.chunks_mut(w).enumerate().for_each(|(y, r)| row(y, r));
}

/// The anti-aliased value of pixel `(x, y)` of `src` (`w` × `h`), or `None` when every neighbour
/// in its 3×3 neighbourhood has its value (neighbours outside the mask count as the pixel itself).
fn edge_value(src: &[u8], w: usize, h: usize, x: usize, y: usize) -> Option<u8> {
    let v = src[y * w + x];
    let mut sum = 0u32;
    let mut edge = false;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            let n = if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                v
            } else {
                src[ny as usize * w + nx as usize]
            };
            edge |= n != v;
            sum += n as u32;
        }
    }
    edge.then(|| {
        let avg = sum as f32 / (9.0 * 255.0);
        let f = if v > 127 { 0.5 + 0.5 * avg } else { 0.5 * avg };
        (f * 255.0).round() as u8
    })
}

/// Shrinks a region's box to its non-zero pixels (`None` if empty).
pub fn trim_region(r: Region) -> Option<Region> {
    let w = r.bbox.width() as usize;
    if w == 0 {
        return None;
    }
    let h = r.mask.len() / w;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..h {
        let row = &r.mask[y * w..(y + 1) * w];
        if let (Some(a), Some(b)) = (row.iter().position(|v| *v != 0), row.iter().rposition(|v| *v != 0)) {
            x0 = x0.min(a);
            x1 = x1.max(b + 1);
            y0 = y0.min(y);
            y1 = y + 1;
        }
    }
    if x0 == usize::MAX {
        return None;
    }
    if (x0, y0, x1, y1) == (0, 0, w, h) {
        return Some(r);
    }
    let nw = x1 - x0;
    let mut mask = Vec::with_capacity(nw * (y1 - y0));
    for y in y0..y1 {
        mask.extend_from_slice(&r.mask[y * w + x0..y * w + x1]);
    }
    let b = r.bbox;
    Some(Region { bbox: Rect::new(b.x0 + x0 as i32, b.y0 + y0 as i32, b.x0 + x1 as i32, b.y0 + y1 as i32), mask })
}
