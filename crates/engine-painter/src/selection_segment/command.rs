use photon_painter_engine_core::{EngineError, Result, Session};
use serde::Deserialize;
use serde_json::{Value, json};

use super::grabcut::object_select_rect;
use super::object_point::{OBJECT_AT_WORK_PX, object_select_point, object_select_point_with};
use super::subject::select_subject_with;
use super::{Interrupt, Region, Sampler};
use crate::doc::{PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::preview_worker::LatestWinsWorker;
use crate::selection::{SelectOp, SelectionMask};
use crate::selection_extra_handlers::selection_result;
use crate::selection_magnetic::sample_pixel;
use crate::selection_wand::combine_selection;
use crate::tools::PainterState;

type FinderKey = (u64, u64, Option<u64>, bool);

#[derive(Clone, Debug)]
pub struct ObjectFinderPreview {
    pub doc_id: u64,
    pub mask: SelectionMask,
}

#[derive(Default)]
pub(crate) struct ObjectFinderCache {
    worker: Option<LatestWinsWorker<Scan, ObjectFinderPreview>>,
    key: Option<FinderKey>,
    last: Option<ObjectFinderPreview>,
    all: bool,
    emit_cached: bool,
}

struct DocSampler<'a> {
    doc: &'a PainterDocument,
    sample_all: bool,
}

impl Sampler for DocSampler<'_> {
    fn rgba(&self, rect: PixelRect) -> Vec<[f32; 4]> {
        (rect.y0..rect.y1)
            .flat_map(|y| {
                (rect.x0..rect.x1)
                    .map(move |x| sample_pixel(self.doc, x, y, self.sample_all).map(|c| f32::from(c) / 255.0))
            })
            .collect()
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Rect,
    Lasso,
    Point,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    mode: Mode,
    x: Option<f32>,
    y: Option<f32>,
    points: Vec<[f64; 2]>,
    sample_all_layers: Option<bool>,
    hard_edge: bool,
    op: Option<SelectOp>,
    all: bool,
}

pub(crate) fn handle_object(session: &mut Session, value: &Value) -> Result<Value> {
    let params = parse("painter.select.object", value)?;
    apply(session, &params, |sampler, canvas| {
        let region = match params.mode {
            Mode::Point => {
                params.x.zip(params.y).and_then(|(x, y)| object_select_point(sampler, canvas, x, y, OBJECT_AT_WORK_PX))
            }
            Mode::Rect => {
                let rect = crate::selection_handlers::parse_rect_arg(value, "painter.select.object")?;
                object_select_rect(sampler, canvas, rect, 110_000, None)
            }
            Mode::Lasso => {
                let size = crate::geom::PixelSize { width: canvas.width(), height: canvas.height() };
                let polygon = SelectionMask::polygon(&params.points, size);
                polygon.bounds().and_then(|bounds| object_select_rect(sampler, canvas, bounds, 110_000, Some(&polygon)))
            }
        };
        Ok(region)
    })
}

pub(crate) fn handle_subject(session: &mut Session, value: &Value) -> Result<Value> {
    let params = parse("painter.select.subject", value)?;
    apply(session, &params, |sampler, canvas| {
        Ok(select_subject_with(sampler, canvas, &Interrupt::NONE).unwrap_or_default())
    })
}

fn apply(
    session: &mut Session,
    params: &Params,
    run: impl FnOnce(&DocSampler<'_>, PixelRect) -> Result<Option<Region>>,
) -> Result<Value> {
    let ws = session.slot::<PainterState>()?;
    let sample_all = params.sample_all_layers.unwrap_or(ws.quick_select_sample_all);
    let op = params.op.unwrap_or(ws.selection_op);
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let sampler = DocSampler { doc, sample_all };
    let canvas = PixelRect::from_size(doc.size);
    let found = run(&sampler, canvas)?;
    let Some(found) = found else {
        return Ok(selection_result(None));
    };
    let next = combine_selection(doc.selection.as_ref(), found.to_mask(params.hard_edge), op, doc.size);
    doc.set_selection(next, op == SelectOp::Replace);
    Ok(selection_result(doc.selection.as_ref()))
}

fn parse(command: &str, value: &Value) -> Result<Params> {
    serde_json::from_value(value.clone())
        .map_err(|err| EngineError::InvalidParams { command: command.to_string(), message: err.to_string() })
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

struct Scan {
    doc: PainterDocument,
    sample_all: bool,
    point: Option<(f32, f32)>,
}

pub(crate) fn handle_scan(session: &mut Session, value: &Value) -> Result<Value> {
    let params = parse("painter.select.objectFinder.scan", value)?;
    let ws = session.slot::<PainterState>()?;
    let sample_all = params.sample_all_layers.unwrap_or(ws.quick_select_sample_all);
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
    let key = (doc.id, doc.pixel_revision(), doc.active_layer_id, sample_all);
    let request = Scan { doc: doc.clone(), sample_all, point: params.x.zip(params.y).filter(|_| !params.all) };
    let state = session.slot_mut::<ObjectFinderCache>()?;
    let can_reuse = state.key == Some(key)
        && state.all == params.all
        && state.last.as_ref().is_some_and(|cached| {
            params.all || request.point.is_some_and(|(x, y)| cached.mask.byte_at(x as i32, y as i32) >= 128)
        });
    if can_reuse {
        state.emit_cached = true;
        return Ok(json!({ "cached": true }));
    }
    state.emit_cached = false;
    state.key = Some(key);
    state.last = None;
    state.all = params.all;
    let worker = state.worker.get_or_insert_with(|| LatestWinsWorker::spawn("painter-object-finder", compute_scan));
    Ok(json!({ "generation": worker.submit(request) }))
}

fn compute_scan(request: Scan, cancelled: &dyn Fn() -> bool) -> Option<ObjectFinderPreview> {
    let doc = &request.doc;
    let sampler = DocSampler { doc, sample_all: request.sample_all };
    let canvas = PixelRect::from_size(doc.size);
    let mut mask = if let Some((x, y)) = request.point {
        object_select_point_with(&sampler, canvas, [x, y], OBJECT_AT_WORK_PX, &Interrupt { cancel: cancelled })
            .map_or_else(SelectionMask::empty, |r| r.to_mask(false))
    } else {
        select_subject_with(&sampler, canvas, &Interrupt { cancel: cancelled })
            .ok()?
            .map_or_else(SelectionMask::empty, |r| r.to_mask(false))
    };
    if request.point.is_none() {
        for y in [0.25, 0.5, 0.75] {
            for x in [0.25, 0.5, 0.75] {
                if cancelled() {
                    return None;
                }
                let x = doc.size.width as f32 * x;
                let y = doc.size.height as f32 * y;
                if mask.byte_at(x as i32, y as i32) < 128
                    && let Some(region) = object_select_point_with(
                        &sampler,
                        canvas,
                        [x, y],
                        OBJECT_AT_WORK_PX,
                        &Interrupt { cancel: cancelled },
                    )
                {
                    mask = mask.combine(&region.to_mask(false), SelectOp::Add, doc.size);
                }
            }
        }
    }
    Some(ObjectFinderPreview { doc_id: doc.id, mask })
}

pub fn poll_object_finder(session: &mut Session) -> Option<ObjectFinderPreview> {
    let active = session.slot::<PainterDocumentSlot>().ok()?.active_doc()?;
    let key = (active.id, active.pixel_revision(), active.active_layer_id);
    let state = session.slot_mut::<ObjectFinderCache>().ok()?;
    if state.key.is_none_or(|(id, revision, layer, _)| (id, revision, layer) != key) {
        return None;
    }
    if std::mem::take(&mut state.emit_cached) {
        return state.last.clone();
    }
    let (_, result) = state.worker.as_ref()?.poll_latest()?;
    state.last = Some(result.clone());
    Some(result)
}

pub(crate) fn handle_scan_result(session: &mut Session, _args: &Value) -> Result<Value> {
    let result = poll_object_finder(session);
    let state = session.slot::<ObjectFinderCache>()?;
    let Some(preview) = result.as_ref().or(state.last.as_ref()) else {
        return Ok(json!({ "ready": false }));
    };
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
    let sample_all = state.key.is_some_and(|key| key.3);
    if state.key != Some((doc.id, doc.pixel_revision(), doc.active_layer_id, sample_all)) {
        return Ok(json!({ "ready": false }));
    }
    Ok(json!({ "ready": true, "selection": selection_result(Some(&preview.mask)) }))
}
