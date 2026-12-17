use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::geom::{PixelRect, PixelSize};
use crate::paint::{ActiveStrokeSession, BrushParams, COV_TILE, StrokePoint};
use crate::paint_handlers::{parse_points_arg, resolve_brush_params};
use crate::selection::{SelectOp, SelectionMask};
use crate::surface::TILE_SIZE;
use crate::tools::{PainterState, PainterTool};

mod palette;
pub use palette::SELECTION_TINT_PRESETS;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SelectionBrushStroke {
    brush: ActiveStrokeSession,
    before: Option<SelectionMask>,
    subtract: bool,
    path: Vec<[f64; 2]>,
}

fn prepare(session: &Session) -> Result<(u64, PixelSize, Option<SelectionMask>)> {
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
    Ok((doc.id, doc.size, doc.selection.clone()))
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active selection brush document".to_string())
}

pub(crate) fn begin(session: &mut Session, point: StrokePoint, params: BrushParams, subtract: bool) -> Result<Value> {
    let mut stroke = new_stroke(session, params, subtract)?;
    let dirty = stroke.push(&[point]);
    apply(session, &stroke, dirty, None)?;
    session.slot_mut::<PainterState>()?.active_selection_brush = Some(stroke);
    Ok(json!({ "selection_brush": true }))
}

pub(crate) fn push(session: &mut Session, points: &[StrokePoint]) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let mut stroke = ws.active_selection_brush.take().ok_or_else(no_doc)?;
    let dirty = stroke.push(points);
    let result = apply(session, &stroke, dirty, None);
    session.slot_mut::<PainterState>()?.active_selection_brush = Some(stroke);
    result.map(|()| json!({ "selection_brush": true }))
}

pub(crate) fn end(session: &mut Session, mut stroke: SelectionBrushStroke) -> Result<Value> {
    let mut dirty = PixelRect::EMPTY;
    let closed = !stroke.subtract && closes(&stroke.path, stroke.brush.params.size);
    if closed && let Some(&[x, y]) = stroke.path.first() {
        dirty = stroke.brush.push_points_to_coverage(&[StrokePoint { x, y, pressure: 1.0, pressure_present: false }]);
    }
    dirty = dirty.union(&stroke.brush.finish_coverage());
    let shape = closed.then(|| SelectionMask::polygon(&stroke.path, stroke.brush.doc_size));
    if let Some(bounds) = shape.as_ref().and_then(SelectionMask::bounds) {
        dirty = dirty.union(&bounds);
    }
    apply(session, &stroke, dirty, shape.as_ref())?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    if let Some(mut mask) = doc.selection.take() {
        mask.normalize();
        doc.selection = (!mask.is_empty()).then_some(mask);
    }
    Ok(json!({ "selection_brush": true, "closed": closed, "active": doc.selection.is_some() }))
}

pub(crate) fn cancel(session: &mut Session) -> bool {
    let Ok(ws) = session.slot_mut::<PainterState>() else { return false };
    let Some(stroke) = ws.active_selection_brush.take() else { return false };
    if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = slot.documents.iter_mut().find(|doc| doc.id == stroke.brush.doc_id)
    {
        doc.set_selection(stroke.before, false);
    }
    true
}

pub(crate) fn apply_all(
    session: &mut Session,
    points: &[StrokePoint],
    params: BrushParams,
    subtract: bool,
) -> Result<Value> {
    let mut stroke = new_stroke(session, params, subtract)?;
    let dirty = stroke.push(points);
    apply(session, &stroke, dirty, None)?;
    end(session, stroke)
}

pub(crate) fn handle_brush(session: &mut Session, args: &Value) -> Result<Value> {
    let points = parse_points_arg(args, "painter.select.brush")?;
    let ws = session.slot_mut::<PainterState>()?;
    let (params, subtract) = brush_config(ws, args);
    apply_all(session, &points, params, subtract)
}

pub(crate) fn brush_config(ws: &mut PainterState, args: &Value) -> (BrushParams, bool) {
    let params = resolve_brush_params(ws, args);
    let subtract = args.get("op").and_then(Value::as_str).map_or(ws.selection_op, |op| SelectOp::parse(Some(op)))
        == SelectOp::Subtract;
    (params, subtract)
}

fn new_stroke(session: &Session, mut params: BrushParams, subtract: bool) -> Result<SelectionBrushStroke> {
    let (id, size, before) = prepare(session)?;
    params.erase = false;
    let brush = ActiveStrokeSession::begin(id, 0, PainterTool::SelectionBrush, params, size, None);
    Ok(SelectionBrushStroke { brush, before, subtract, path: Vec::new() })
}

impl SelectionBrushStroke {
    fn push(&mut self, points: &[StrokePoint]) -> PixelRect {
        if !self.subtract {
            let remaining = 100_000usize.saturating_sub(self.path.len());
            self.path.extend(points.iter().take(remaining).map(|point| [point.x, point.y]));
        }
        self.brush.push_points_to_coverage(points)
    }

    fn composite(&self, selection: &mut SelectionMask, dirty: PixelRect, inside: Option<&SelectionMask>) {
        let side = TILE_SIZE as i32;
        let clipped = dirty.intersect(&PixelRect::from_size(self.brush.doc_size));
        if clipped.is_empty() {
            return;
        }
        for ty in clipped.y0.div_euclid(COV_TILE)..=(clipped.y1 - 1).div_euclid(COV_TILE) {
            for tx in clipped.x0.div_euclid(COV_TILE)..=(clipped.x1 - 1).div_euclid(COV_TILE) {
                let affected = clipped.intersect(&PixelRect::new(
                    tx * COV_TILE,
                    ty * COV_TILE,
                    (tx + 1) * COV_TILE,
                    (ty + 1) * COV_TILE,
                ));
                let coord = (affected.x0.div_euclid(side), affected.y0.div_euclid(side));
                let cover = self.brush.coverage_tile((tx, ty));
                let base = self.before.as_ref().and_then(|m| m.tile_bytes(coord.0, coord.1));
                let fill = inside.and_then(|m| m.tile_bytes(coord.0, coord.1));
                if cover.is_none() && fill.is_none() {
                    continue;
                }
                for y in affected.y0..affected.y1 {
                    for x in affected.x0..affected.x1 {
                        let offset = (y.rem_euclid(side) * side + x.rem_euclid(side)) as usize;
                        let dab_offset = (y.rem_euclid(COV_TILE) * COV_TILE + x.rem_euclid(COV_TILE)) as usize;
                        let dab = cover.map_or(0.0, |v| v[dab_offset]);
                        let enclosed = fill.map_or(0.0, |v| f32::from(v[offset]) / 255.0);
                        let alpha = dab.max(enclosed) * self.brush.params.opacity;
                        if alpha <= 0.0 {
                            continue;
                        }
                        let before = base.map_or(0.0, |v| f32::from(v[offset]));
                        let next =
                            if self.subtract { before * (1.0 - alpha) } else { before + alpha * (255.0 - before) };
                        selection.write_byte(x, y, next.round() as u8);
                    }
                }
            }
        }
        selection.expand_bounds(dirty, self.brush.doc_size);
    }
}

fn apply(
    session: &mut Session,
    stroke: &SelectionBrushStroke,
    dirty: PixelRect,
    inside: Option<&SelectionMask>,
) -> Result<()> {
    if dirty.is_empty() {
        return Ok(());
    }
    let doc = session
        .slot_mut::<PainterDocumentSlot>()?
        .active_doc_mut()
        .filter(|doc| doc.id == stroke.brush.doc_id)
        .ok_or_else(no_doc)?;
    let mut mask = doc.selection.take().unwrap_or_default();
    stroke.composite(&mut mask, dirty, inside);
    doc.set_selection((!mask.is_empty()).then_some(mask), false);
    let (id, revision) = (doc.id, doc.revision);
    session.slot_mut::<PainterState>()?.record_dirty(id, revision, Some(dirty));
    Ok(())
}

fn closes(points: &[[f64; 2]], size: f32) -> bool {
    let (Some(a), Some(b)) = (points.first(), points.last()) else { return false };
    if points.len() < 3 {
        return false;
    }
    let bnd = points
        .iter()
        .fold([a[0], a[1], a[0], a[1]], |[x0, y0, x1, y1], &[x, y]| [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
    let radius = ((bnd[2] - bnd[0]) + (bnd[3] - bnd[1])) / 4.0;
    let limit = (0.5 * radius + 0.7 * f64::from(size) - 6.0).max(1.0);
    (b[0] - a[0]).hypot(b[1] - a[1]) <= limit
}
