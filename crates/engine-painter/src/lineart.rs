//! Region detection for Paint Bucket and Enclose & Fill.
use crate::{
    doc::{LayerKind, PainterDocument},
    geom::PixelRect,
    paint::{BrushBlendMode, FillConfig, color_within_tolerance},
    selection::SelectionMask,
    selection_stroke_fill::composite::{Composite, Target},
    tools::PainterState,
};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::Value;

pub(crate) struct Edge {
    pub grow: i32,
    pub feather: f32,
}
impl Edge {
    pub fn parse(session: &Session, args: &Value, cmd: &str) -> Result<Self> {
        let ws = session.slot::<PainterState>()?;
        let invalid = || EngineError::InvalidParams {
            command: cmd.into(),
            message: "grow_px must be an integer in -250..250 and feather_px in 0..250".into(),
        };
        let grow = match args.get("grow_px") {
            Some(v) => {
                v.as_f64().filter(|g| g.fract() == 0.0 && (-250.0..=250.0).contains(g)).ok_or_else(invalid)? as i32
            }
            None => ws.fill_grow_px,
        };
        let feather = match args.get("feather_px") {
            Some(v) => v.as_f64().filter(|f| (0.0..=250.0).contains(f)).ok_or_else(invalid)? as f32,
            None => ws.fill_feather_px,
        };
        Ok(Self { grow, feather })
    }
    pub fn enabled(&self) -> bool {
        self.grow != 0 || self.feather > 0.0
    }
}

fn region(bounds: PixelRect, seed: (i32, i32), contiguous: bool, accept: impl Fn(i32, i32) -> bool) -> SelectionMask {
    let mut mask = SelectionMask::empty();
    if !bounds.contains_point(seed.0, seed.1) || !accept(seed.0, seed.1) {
        return mask;
    }
    if contiguous {
        let mut stack = vec![seed];
        let open = |m: &SelectionMask, x, y| bounds.contains_point(x, y) && m.byte_at(x, y) == 0 && accept(x, y);
        while let Some((x, y)) = stack.pop() {
            if !open(&mask, x, y) {
                continue;
            }
            let mut left = x;
            while open(&mask, left - 1, y) {
                left -= 1;
            }
            let mut right = x;
            while open(&mask, right + 1, y) {
                right += 1;
            }
            for px in left..=right {
                mask.write_byte(px, y, 255);
            }
            for row in [y - 1, y + 1] {
                let mut span = false;
                for px in left..=right {
                    let hit = open(&mask, px, row);
                    if hit && !span {
                        stack.push((px, row));
                    }
                    span = hit;
                }
            }
        }
    } else {
        for y in bounds.y0..bounds.y1 {
            for x in bounds.x0..bounds.x1 {
                if accept(x, y) {
                    mask.write_byte(x, y, 255);
                }
            }
        }
    }
    mask.normalize();
    mask
}

pub(crate) fn bucket(
    doc: &mut PainterDocument,
    id: u64,
    seed: (i32, i32),
    cfg: FillConfig,
    contiguous: bool,
    all: bool,
    edge: Edge,
) -> Result<(u64, PixelRect)> {
    let size = doc.size;
    let clip = doc.selection.as_ref();
    let bounds = clip
        .and_then(SelectionMask::bounds)
        .unwrap_or_else(|| PixelRect::from_size(size))
        .intersect(&PixelRect::from_size(size));
    if !bounds.contains_point(seed.0, seed.1) {
        return Ok((0, PixelRect::EMPTY));
    }
    let layer = doc.layer(id).ok_or_else(|| EngineError::Failed("missing layer".into()))?;
    let alpha = doc.active_alpha_index();
    let mask_target = doc.is_editing_mask();
    let source_mask =
        alpha.map(|i| &doc.alpha_channels[i].surface).or(if mask_target { layer.mask.as_ref() } else { None });
    let sample = |x, y| {
        if all {
            return crate::compose::sample_document_pixel(doc, x, y);
        }
        if let Some(m) = source_mask {
            let v = m.raw_byte_at(x, y);
            return [v, v, v, 255];
        }
        if let LayerKind::Raster(s) = &layer.kind { s.read_pixel(x, y) } else { [0; 4] }
    };
    let base = sample(seed.0, seed.1);
    let mut area = region(bounds, seed, contiguous, |x, y| {
        clip.is_none_or(|s| s.byte_at(x, y) > 0) && color_within_tolerance(sample(x, y), base, cfg.tolerance)
    });
    if edge.grow > 0 {
        area = area.expanded(edge.grow as u32, size);
    }
    if edge.grow < 0 {
        area = area.contracted(edge.grow.unsigned_abs(), size);
    }
    if edge.feather > 0.0 {
        area = area.feathered(edge.feather, size);
    }
    let Some(rect) = area.bounds() else { return Ok((0, PixelRect::EMPTY)) };
    let clip = doc.selection.clone();
    let mut target = if let Some(i) = alpha {
        Target::Mask(&mut doc.alpha_channels[i].surface)
    } else if mask_target {
        let m = doc
            .layer_mut(id)
            .filter(|l| !l.locked)
            .and_then(|l| l.mask.as_mut())
            .ok_or_else(|| EngineError::Failed("missing or locked mask".into()))?;
        Target::Mask(m)
    } else {
        Target::Raster(doc.raster_surface_mut(id).map_err(EngineError::Failed)?)
    };
    let ink = Composite {
        color: cfg.color,
        opacity: cfg.opacity,
        blend: BrushBlendMode::Normal,
        lock_alpha: cfg.lock_alpha && !mask_target && alpha.is_none(),
        channels: cfg.channel_mask,
    };
    let mut dirty = PixelRect::EMPTY;
    let mut count = 0;
    const SIDE: i32 = crate::surface::TILE_SIZE as i32;
    for ((tx, ty), bytes) in area.tiles() {
        let tile = PixelRect::new(tx * SIDE, ty * SIDE, (tx + 1) * SIDE, (ty + 1) * SIDE).intersect(&rect);
        for y in tile.y0..tile.y1 {
            let row = ((y - ty * SIDE) * SIDE) as usize;
            for x in tile.x0..tile.x1 {
                let v = bytes[row + (x - tx * SIDE) as usize];
                if v == 0 {
                    continue;
                }
                let coverage = f32::from(v) / 255.0 * clip.as_ref().map_or(1.0, |s| s.coverage_at(x, y));
                if target.apply([x, y], ink, coverage) {
                    count += 1;
                    dirty = dirty.union(&PixelRect::new(x, y, x + 1, y + 1));
                }
            }
        }
    }
    Ok((count, dirty))
}

// Remove every light/transparent component connected to the polygon boundary.
// Composite only the lasso bounds so lineart on an upper layer can guide a lower fill.
pub(crate) fn enclosed(doc: &PainterDocument, poly: &SelectionMask) -> SelectionMask {
    let Some(r) = poly.bounds() else { return SelectionMask::empty() };
    let pixels = crate::compose::flatten_slice_region(doc.size, &doc.layers, r);
    let w = r.width() as usize;
    let mut cov = poly.region_coverage(r);
    let mut stack = Vec::new();
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let x = r.x0 + (i % w) as i32;
        let y = r.y0 + (i / w) as i32;
        if cov[i] < 0.5 || (p[3] >= 64 && p[..3].iter().copied().max().unwrap_or(0) < 192) {
            cov[i] = 0.0;
        } else if [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().any(|&(a, b)| poly.byte_at(a, b) < 128) {
            cov[i] = 0.0;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        for j in [i.wrapping_sub(w), i + w, if i % w > 0 { i - 1 } else { i }, if i % w + 1 < w { i + 1 } else { i }] {
            if let Some(v) = cov.get_mut(j)
                && *v > 0.0
            {
                *v = 0.0;
                stack.push(j);
            }
        }
    }
    SelectionMask::from_region_coverage(&cov, r)
}
