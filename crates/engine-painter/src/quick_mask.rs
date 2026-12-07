//! Real Quick Mask editing: Brush/Eraser strokes paint directly into `doc.selection` (`L2`, zero GUI).

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::geom::PixelSize;
use crate::paint::{BrushParams, StrokePoint};
use crate::selection::SelectionMask;
use crate::tools::PainterState;

/// In-flight Quick Mask stroke (preview lives on `doc.selection`; `pre_selection` restores on cancel).
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMaskStroke {
    pub doc_id: u64,
    pub pre_selection: Option<SelectionMask>,
    /// `true` raises coverage (selects / unmasks), `false` lowers it (masks).
    pub select: bool,
    pub radius: f32,
    pub hardness: f32,
    pub strength: f32,
    pub step: f32,
    pub dab_count: u32,
    last: Option<[f32; 2]>,
    since_dab: f32,
}

/// Rec.601 luma of `0..=255` RGB in `0.0..=1.0`.
pub fn luma01(c: photon_cz_engine_ui::Rgba8) -> f32 {
    (0.299 * f32::from(c.r) + 0.587 * f32::from(c.g) + 0.114 * f32::from(c.b)) / 255.0
}

impl ActiveMaskStroke {
    pub fn new(doc_id: u64, pre: Option<SelectionMask>, params: &BrushParams) -> Self {
        let select = params.erase || luma01(params.color) >= 0.5;
        let radius = (params.size * 0.5).max(0.5);
        Self {
            doc_id,
            pre_selection: pre,
            select,
            radius,
            hardness: params.hardness,
            strength: (params.opacity * params.flow).clamp(0.0, 1.0),
            step: (params.size * params.spacing).max(1.0),
            dab_count: 0,
            last: None,
            since_dab: 0.0,
        }
    }

    fn dab(&mut self, mask: &mut SelectionMask, at: [f32; 2], size: PixelSize) {
        mask.paint_dab(at, self.radius, self.hardness, self.strength, self.select, size);
        self.dab_count += 1;
    }

    pub fn push_points(&mut self, mask: &mut SelectionMask, pts: &[StrokePoint], size: PixelSize) {
        for p in pts {
            let cur = [p.x as f32, p.y as f32];
            let Some(prev) = self.last else {
                self.dab(mask, cur, size);
                self.last = Some(cur);
                self.since_dab = 0.0;
                continue;
            };
            let len = ((cur[0] - prev[0]).powi(2) + (cur[1] - prev[1]).powi(2)).sqrt();
            let mut t = self.step - self.since_dab;
            let mut last_dab = None;
            while t <= len {
                let f = t / len.max(1e-6);
                self.dab(mask, [prev[0] + (cur[0] - prev[0]) * f, prev[1] + (cur[1] - prev[1]) * f], size);
                last_dab = Some(t);
                t += self.step;
            }
            self.since_dab = last_dab.map_or(self.since_dab + len, |d| len - d);
            self.last = Some(cur);
        }
    }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

/// Applies `pts` to the working selection of the active document and returns `(dabs, bounds)`.
fn apply(session: &mut Session, stroke: &mut ActiveMaskStroke, pts: &[StrokePoint]) -> Result<()> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id).ok_or_else(no_doc)?;
    let size = doc.size;
    let mut mask = doc.selection.take().unwrap_or_default();
    stroke.push_points(&mut mask, pts, size);
    mask.normalize();
    doc.selection = (!mask.is_empty()).then_some(mask);
    doc.touch();
    Ok(())
}

pub fn begin(session: &mut Session, pt: StrokePoint, params: &BrushParams) -> Result<Value> {
    let (doc_id, pre, size) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        (doc.id, doc.selection.clone(), doc.size)
    };
    let mut stroke = ActiveMaskStroke::new(doc_id, pre.clone(), params);
    {
        // Painting "mask" with no selection starts from a fully selected canvas.
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(no_doc)?;
        if pre.is_none() && !stroke.select {
            doc.selection = Some(SelectionMask::select_all(size));
        }
    }
    apply(session, &mut stroke, &[pt])?;
    let dabs = stroke.dab_count;
    let select = stroke.select;
    session.slot_mut::<PainterState>()?.active_mask_stroke = Some(stroke);
    Ok(json!({ "quick_mask": true, "dabs": dabs, "selects": select }))
}

pub fn push(session: &mut Session, pts: &[StrokePoint]) -> Result<Value> {
    let mut stroke = session
        .slot_mut::<PainterState>()?
        .active_mask_stroke
        .take()
        .ok_or_else(|| EngineError::Failed("no active stroke in progress".to_string()))?;
    let res = apply(session, &mut stroke, pts);
    let dabs = stroke.dab_count;
    session.slot_mut::<PainterState>()?.active_mask_stroke = Some(stroke);
    res.map(|()| json!({ "quick_mask": true, "dabs": dabs }))
}

pub fn end(stroke: ActiveMaskStroke) -> Value {
    json!({ "doc_id": stroke.doc_id, "quick_mask": true, "dabs": stroke.dab_count })
}

/// Applies a complete one-shot Quick Mask stroke in a single undoable step.
pub fn apply_stroke(session: &mut Session, pts: &[StrokePoint], params: &BrushParams) -> Result<Value> {
    let (doc_id, pre, size) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        (doc.id, doc.selection.clone(), doc.size)
    };
    let mut stroke = ActiveMaskStroke::new(doc_id, pre.clone(), params);
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(no_doc)?;
        if pre.is_none() && !stroke.select {
            doc.selection = Some(SelectionMask::select_all(size));
        }
    }
    apply(session, &mut stroke, pts)?;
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
        doc.touch();
    }
    true
}
