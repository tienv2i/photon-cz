use photon_painter_engine_core::{EngineError, Result, Session};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{MagneticEdgeMap, Settings};
use crate::compose::sample_document_pixel;
use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::tools::PainterState;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cache {
    key: (u64, u64, bool, Option<u64>),
    edges: MagneticEdgeMap,
}

#[derive(Deserialize)]
struct TraceArgs {
    from: [f64; 2],
    to: [f64; 2],
    #[serde(default)]
    guide: Vec<[f64; 2]>,
    #[serde(default)]
    straight: bool,
    #[serde(default)]
    snap: bool,
    width: Option<f64>,
    contrast: Option<f32>,
    sample_all_layers: Option<bool>,
}

pub(crate) fn handle_trace(session: &mut Session, args: &Value) -> Result<Value> {
    let args: TraceArgs = serde_json::from_value(args.clone()).map_err(|err| EngineError::InvalidParams {
        command: "painter.select.magnetic.trace".to_string(),
        message: err.to_string(),
    })?;
    if args.straight {
        return Ok(json!({ "points": [args.from, args.to] }));
    }
    let (settings, sample_all, previous) = {
        let state = session.slot_mut::<PainterState>()?;
        (
            Settings::new(
                args.width.unwrap_or(f64::from(state.magnetic_width_px)),
                args.contrast.unwrap_or(state.magnetic_contrast),
            ),
            args.sample_all_layers.unwrap_or(state.quick_select_sample_all),
            state.magnetic_cache.take(),
        )
    };
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let key = (doc.id, doc.pixel_revision, sample_all, if sample_all { None } else { doc.active_layer_id });
    let mut cache = previous
        .filter(|cache| cache.key == key)
        .unwrap_or_else(|| Cache { key, edges: MagneticEdgeMap::new(PixelRect::from_size(doc.size)) });
    let mut fetch = |bounds| sample_region(doc, bounds, sample_all);
    let to = if args.snap { cache.edges.snap(&mut fetch, args.to, settings).unwrap_or(args.to) } else { args.to };
    let mut points = cache.edges.trace(&mut fetch, args.from, to, &args.guide, settings);
    if args.from == args.to && args.snap {
        points = vec![to];
    }
    session.slot_mut::<PainterState>()?.magnetic_cache = Some(cache);
    Ok(json!({ "points": points }))
}

fn sample_region(doc: &PainterDocument, bounds: PixelRect, sample_all: bool) -> Vec<[u8; 4]> {
    (bounds.y0..bounds.y1)
        .flat_map(|y| (bounds.x0..bounds.x1).map(move |x| sample_pixel(doc, x, y, sample_all)))
        .collect()
}

pub(crate) fn sample_pixel(doc: &PainterDocument, x: i32, y: i32, sample_all: bool) -> [u8; 4] {
    if sample_all {
        return sample_document_pixel(doc, x, y);
    }
    match doc.active_layer().map(|l| &l.kind) {
        Some(LayerKind::Raster(surface)) => surface.read_pixel(x, y),
        Some(LayerKind::Vector(v)) => v.cache.read_pixel(x, y),
        Some(LayerKind::Text(t)) => t.cache.read_pixel(x, y),
        Some(LayerKind::SolidFill { color }) => [color.r, color.g, color.b, color.a],
        _ => [0; 4],
    }
}
