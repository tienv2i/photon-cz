//! Real Quick Mask editing: Brush/Eraser strokes paint directly into `doc.selection` via [`ActiveStrokeSession`] (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::geom::{PixelRect, PixelSize};
use crate::paint::{ActiveStrokeSession, BrushParams, COV_TILE, StrokePoint};
use crate::selection::SelectionMask;
use crate::symmetry::SymmetryMode;
use crate::tools::{PainterState, PainterTool};

/// In-flight Quick Mask stroke backed by [`ActiveStrokeSession`] (zero per-dab opacity stacking,
/// full stabilizer, symmetry, ellipse/tip shape & dynamics).
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMaskStroke {
    pub doc_id: u64,
    pub pre_selection: Option<SelectionMask>,
    /// `true` raises coverage (selects / unmasks), `false` lowers it (masks).
    pub select: bool,
    pub dab_count: u32,
    stroke: ActiveStrokeSession,
}

/// Rec.601 luma of `0..=255` RGB in `0.0..=1.0`.
pub fn luma01(c: photon_painter_engine_ui::Rgba8) -> f32 {
    (0.299 * f32::from(c.r) + 0.587 * f32::from(c.g) + 0.114 * f32::from(c.b)) / 255.0
}

impl ActiveMaskStroke {
    pub fn update_live_size_hardness(&mut self, size: f32, hardness: f32) {
        self.stroke.update_live_size_hardness(size, hardness);
    }

    pub fn stabilizer_tether(&self) -> Option<([f64; 2], [f64; 2], f32)> {
        self.stroke.stabilizer_tether()
    }
    pub fn new(
        doc_id: u64,
        pre: Option<SelectionMask>,
        params: &BrushParams,
        size: PixelSize,
        symmetry: SymmetryMode,
        sym_center: [f64; 2],
    ) -> Self {
        let select = params.erase || luma01(params.color) >= 0.5;
        let tool = if params.erase { PainterTool::Eraser } else { PainterTool::Brush };
        let stroke =
            ActiveStrokeSession::begin(doc_id, 0, tool, *params, size, None).with_symmetry(symmetry, sym_center);
        Self { doc_id, pre_selection: pre, select, dab_count: 0, stroke }
    }

    fn composite_dirty(&self, mask: &mut SelectionMask, dirty: PixelRect, size: PixelSize) {
        let clipped = dirty.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            return;
        }
        let opacity = self.stroke.params.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let default_base = if self.pre_selection.is_none() && !self.select { 255u8 } else { 0u8 };
        let mask_side = crate::surface::TILE_SIZE as i32;
        let sub = mask_side / COV_TILE;
        let cx0 = clipped.x0.div_euclid(COV_TILE);
        let cy0 = clipped.y0.div_euclid(COV_TILE);
        let cx1 = (clipped.x1 - 1).div_euclid(COV_TILE);
        let cy1 = (clipped.y1 - 1).div_euclid(COV_TILE);
        for cty in cy0..=cy1 {
            let wy0 = clipped.y0.max(cty * COV_TILE);
            let wy1 = clipped.y1.min((cty + 1) * COV_TILE);
            let ty = cty.div_euclid(sub);
            for ctx in cx0..=cx1 {
                let Some(cov_tile) = self.stroke.coverage_tile((ctx, cty)) else {
                    continue;
                };
                let tx = ctx.div_euclid(sub);
                let pre_tile = self.pre_selection.as_ref().and_then(|p| p.tile_bytes(tx, ty));
                if !self.select && pre_tile.is_none() && default_base == 0 {
                    continue;
                }
                let wx0 = clipped.x0.max(ctx * COV_TILE);
                let wx1 = clipped.x1.min((ctx + 1) * COV_TILE);
                let dst_tile = mask.tile_bytes_mut((tx, ty), default_base);
                for wy in wy0..wy1 {
                    let cov_row = (wy - cty * COV_TILE) as usize * COV_TILE as usize;
                    let mask_row = (wy - ty * mask_side) as usize * crate::surface::TILE_SIZE;
                    for wx in wx0..wx1 {
                        let cov = cov_tile[cov_row + (wx - ctx * COV_TILE) as usize];
                        if cov <= 1e-4 {
                            continue;
                        }
                        let mask_idx = mask_row + (wx - tx * mask_side) as usize;
                        let a = (cov * opacity).clamp(0.0, 1.0);
                        let base = pre_tile.map_or(default_base, |p| p[mask_idx]);
                        let cur = f32::from(base);
                        let next = if self.select { cur + (255.0 - cur) * a } else { cur * (1.0 - a) };
                        dst_tile[mask_idx] = next.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        mask.expand_bounds(clipped, size);
    }

    pub fn push_points(&mut self, mask: &mut SelectionMask, pts: &[StrokePoint], size: PixelSize) -> PixelRect {
        let dirty = self.stroke.push_points_to_coverage(pts);
        self.dab_count = self.stroke.dab_count as u32;
        if !dirty.is_empty() {
            self.composite_dirty(mask, dirty, size);
        }
        dirty
    }

    pub fn finish(&mut self, mask: &mut SelectionMask, size: PixelSize) -> PixelRect {
        let dirty = self.stroke.finish_coverage();
        self.dab_count = self.stroke.dab_count as u32;
        if !dirty.is_empty() {
            self.composite_dirty(mask, dirty, size);
        }
        dirty
    }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

/// Applies `pts` to the working selection of the active document and returns `(dirty, revision)`.
fn apply(session: &mut Session, stroke: &mut ActiveMaskStroke, pts: &[StrokePoint]) -> Result<(PixelRect, u64)> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id).ok_or_else(no_doc)?;
    let size = doc.size;
    let mut mask = doc.selection.take().unwrap_or_default();
    let dirty = stroke.push_points(&mut mask, pts, size);
    if !dirty.is_empty() {
        mask.prune_empty_tiles_in_rect(dirty, size);
        doc.touch_selection();
    }
    doc.selection = (!mask.is_empty()).then_some(mask);
    Ok((dirty, doc.revision))
}

fn record_mask_dirty(session: &mut Session, doc_id: u64, revision: u64, dirty: PixelRect) {
    if dirty.is_empty() {
        return;
    }
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.last_dirty_doc_id = doc_id;
        ws.last_dirty_revision = revision;
        ws.last_dirty_rect = Some(dirty);
    }
}

pub fn begin(session: &mut Session, pt: StrokePoint, params: &BrushParams) -> Result<Value> {
    let (doc_id, pre, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        (doc.id, doc.selection.clone(), doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveMaskStroke::new(doc_id, pre.clone(), params, size, sym, sym_c);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    {
        // Painting "mask" with no selection starts from a fully selected canvas.
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(no_doc)?;
        if pre.is_none() && !stroke.select {
            doc.selection = Some(SelectionMask::select_all(size));
        }
    }
    let (dirty, revision) = apply(session, &mut stroke, &[pt])?;
    let dabs = stroke.dab_count;
    let select = stroke.select;
    record_mask_dirty(session, doc_id, revision, dirty);
    session.slot_mut::<PainterState>()?.active_mask_stroke = Some(stroke);
    Ok(json!({ "quick_mask": true, "dabs": dabs, "selects": select }))
}

pub fn push(session: &mut Session, pts: &[StrokePoint]) -> Result<Value> {
    let mut stroke = session
        .slot_mut::<PainterState>()?
        .active_mask_stroke
        .take()
        .ok_or_else(|| EngineError::Failed("no active stroke in progress".to_string()))?;
    let doc_id = stroke.doc_id;
    let res = apply(session, &mut stroke, pts);
    let dabs = stroke.dab_count;
    if let Ok((dirty, rev)) = &res {
        record_mask_dirty(session, doc_id, *rev, *dirty);
    }
    session.slot_mut::<PainterState>()?.active_mask_stroke = Some(stroke);
    res.map(|_| json!({ "quick_mask": true, "dabs": dabs }))
}

pub fn end(session: &mut Session, mut stroke: ActiveMaskStroke) -> Value {
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id)
    {
        let size = doc.size;
        let mut mask = doc.selection.take().unwrap_or_default();
        let tail = stroke.finish(&mut mask, size);
        mask.normalize();
        doc.selection = (!mask.is_empty()).then_some(mask);
        if !tail.is_empty() {
            doc.touch_selection();
            let rev = doc.revision;
            record_mask_dirty(session, stroke.doc_id, rev, tail);
        }
    }
    json!({ "doc_id": stroke.doc_id, "quick_mask": true, "dabs": stroke.dab_count })
}

/// Applies a complete one-shot Quick Mask stroke in a single undoable step.
pub fn apply_stroke(session: &mut Session, pts: &[StrokePoint], params: &BrushParams) -> Result<Value> {
    let (doc_id, pre, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        (doc.id, doc.selection.clone(), doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveMaskStroke::new(doc_id, pre.clone(), params, size, sym, sym_c);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(no_doc)?;
        if pre.is_none() && !stroke.select {
            doc.selection = Some(SelectionMask::select_all(size));
        }
    }
    let (dirty, revision) = apply(session, &mut stroke, pts)?;
    let tail_dirty = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().filter(|d| d.id == doc_id).ok_or_else(no_doc)?;
        let mut mask = doc.selection.take().unwrap_or_default();
        let td = stroke.finish(&mut mask, size);
        mask.normalize();
        doc.selection = (!mask.is_empty()).then_some(mask);
        if !td.is_empty() {
            doc.touch_selection();
        }
        td
    };
    record_mask_dirty(session, doc_id, revision, dirty.union(&tail_dirty));
    Ok(json!({ "doc_id": doc_id, "quick_mask": true, "dabs": stroke.dab_count, "selects": stroke.select }))
}

/// Restores the pre-stroke selection; returns `true` if a mask stroke was cancelled.
pub fn cancel(session: &mut Session) -> bool {
    let Ok(ws) = session.slot_mut::<PainterState>() else {
        return false;
    };
    let Some(stroke) = ws.active_mask_stroke.take() else {
        return false;
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id)
    {
        doc.selection = stroke.pre_selection;
        doc.touch_selection();
    }
    true
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::registry::Install;
    use photon_painter_engine_core::{CommandInvocation, Session};
    use serde_json::json;

    use crate::doc::PainterDocumentSlot;

    #[test]
    fn quick_mask_hoisted_composite_and_incremental_prune_preserve_accuracy_on_4k()
    -> photon_painter_engine_core::Result<()> {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 4096, "height": 4096 })))?;
        session.execute(CommandInvocation::new("painter.view.toggleQuickMask", json!({})))?;
        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 40.0, "hardness": 100.0, "opacity": 100.0, "color": [0, 0, 0, 255] }),
        ))?;

        // Painting mask onto unselected 4K canvas starts from select_all and masks strictly the dab area.
        session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 128.0, "y": 128.0 })))?;
        session.execute(CommandInvocation::new(
            "painter.stroke.move",
            json!({ "points": [{ "x": 380.0, "y": 128.0 }] }),
        ))?;
        session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;

        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let mask =
            doc.selection.as_ref().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no mask".into()))?;
        assert_eq!(mask.byte_at(128, 128), 0, "painted mask center must be masked out (0)");
        assert_eq!(mask.byte_at(380, 128), 0, "moved stroke end must be masked out (0)");
        assert_eq!(mask.byte_at(3900, 3900), 255, "untouched corner remains selected (255)");
        Ok(())
    }
}
