use std::sync::Arc;

use photon_cz_engine_core::Session;
use serde::Deserialize;

use crate::doc::{PainterDocument, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::preview_worker::LatestWinsWorker;
use crate::selection::{OutlineRuns, SelectionMask};
use crate::selection_magnetic::sample_pixel;
use crate::tools::PainterState;

use super::edge_brush::EdgeBrush;
use super::refine::{Edit, RefineParams, edit_base, refine, values};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum View {
    MarchingAnts,
    #[default]
    Overlay,
    OnBlack,
    OnWhite,
    BlackAndWhite,
    OnLayers,
    OnionSkin,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub(super) struct DisplayParams {
    pub view: View,
    pub show_edge: bool,
    pub show_original: bool,
    pub preview_opacity: f32,
}

impl Default for DisplayParams {
    fn default() -> Self {
        Self { view: View::Overlay, show_edge: false, show_original: false, preview_opacity: 55.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefinePreview {
    pub doc_id: u64,
    pub size: PixelSize,
    pub rgba: Option<Arc<Vec<u8>>>,
    pub thumbnail: Arc<Vec<u8>>,
    pub edges: Arc<OutlineRuns>,
}

pub(super) struct Request {
    pub doc: PainterDocument,
    pub params: RefineParams,
    pub display: DisplayParams,
}

#[derive(Default)]
pub(crate) struct PreviewWorker(Option<LatestWinsWorker<Request, RefinePreview>>);

impl PreviewWorker {
    pub(super) fn submit(&mut self, request: Request) -> u64 {
        self.0
            .get_or_insert_with(|| {
                let mut cache = None;
                LatestWinsWorker::spawn("painter-refine-preview", move |request, cancel| {
                    compute(&request, &mut cache, cancel)
                })
            })
            .submit(request)
    }

    pub(super) fn cancel(&self) {
        if let Some(worker) = &self.0 {
            worker.cancel();
        }
    }
}

pub fn poll_refine_preview(session: &mut Session) -> Option<RefinePreview> {
    let worker = session.slot::<PreviewWorker>().ok()?;
    let (_, preview) = worker.0.as_ref()?.poll_latest()?;
    let doc_id = session.slot::<PainterDocumentSlot>().ok()?.active_id?;
    if doc_id != preview.doc_id {
        return None;
    }
    session.slot_mut::<PainterState>().ok()?.refine_preview = Some(preview.clone());
    Some(preview)
}

#[derive(PartialEq)]
struct BaseKey {
    doc_id: u64,
    revision: u64,
    layer_id: Option<u64>,
    edits: Vec<Edit>,
}

struct BaseCache {
    key: BaseKey,
    size: PixelSize,
    scale: f32,
    guide: Vec<[u8; 4]>,
    original: Vec<[u8; 4]>,
    below: Vec<[u8; 4]>,
    initial: SelectionMask,
    selection: SelectionMask,
    edge: EdgeBrush,
}

fn compute(request: &Request, cached: &mut Option<BaseCache>, cancel: &dyn Fn() -> bool) -> Option<RefinePreview> {
    let key = BaseKey {
        doc_id: request.doc.id,
        revision: request.doc.revision,
        layer_id: request.doc.active_layer_id,
        edits: request.params.edits.clone(),
    };
    if cached.as_ref().is_none_or(|base| base.key != key) {
        *cached = Some(build_cache(&request.doc, key, cancel)?);
    }
    let base = cached.as_ref()?;
    let mask = if request.display.show_original {
        base.initial.clone()
    } else {
        let read = |x, y| base.guide[y as usize * base.size.width as usize + x as usize];
        refine(&base.selection, &base.edge, base.size, &read, &request.params.scaled(base.scale), cancel)?
    };
    Some(render_preview(base, &mask, &request.display))
}

fn build_cache(doc: &PainterDocument, key: BaseKey, cancel: &dyn Fn() -> bool) -> Option<BaseCache> {
    let edge = doc.size.width.max(doc.size.height).max(1);
    let scale = (1600.0 / edge as f32).min(1.0);
    let size = PixelSize {
        width: (doc.size.width as f32 * scale).round().max(1.0) as u32,
        height: (doc.size.height as f32 * scale).round().max(1.0) as u32,
    };
    let region = PixelRect::from_size(size);
    let convert = |x: i32, y: i32| {
        [
            ((x as f32 + 0.5) * doc.size.width as f32 / size.width as f32) as i32,
            ((y as f32 + 0.5) * doc.size.height as f32 / size.height as f32) as i32,
        ]
    };
    let mut coverage = Vec::new();
    let mut guide = Vec::new();
    let mut original = Vec::new();
    let mut below = Vec::new();
    let mut backdrop = doc.clone();
    if let Some(id) = doc.active_layer_id {
        backdrop.remove_layer(id);
        if backdrop.active_layer_id == Some(id) {
            backdrop.layers.clear();
        }
    }
    for y in 0..size.height as i32 {
        if cancel() {
            return None;
        }
        for x in 0..size.width as i32 {
            let [x, y] = convert(x, y);
            guide.push(sample_pixel(doc, x, y, false));
            original.push(sample_pixel(doc, x, y, true));
            below.push(sample_pixel(&backdrop, x, y, true));
            coverage.push(doc.selection.as_ref().map_or(0.0, |mask| mask.coverage_at(x, y)));
        }
    }
    let initial = SelectionMask::from_region_coverage(&coverage, region);
    let read = |x, y| guide[y as usize * size.width as usize + x as usize];
    let edits: Vec<_> = key.edits.iter().map(|edit| edit.scaled(scale)).collect();
    let (selection, edge) = edit_base(initial.clone(), size, &read, &edits, cancel)?;
    Some(BaseCache { key, size, scale, guide, original, below, initial, selection, edge })
}

fn render_preview(base: &BaseCache, mask: &SelectionMask, display: &DisplayParams) -> RefinePreview {
    let region = PixelRect::from_size(base.size);
    let alpha = values(region, |x, y| mask.byte_at(x, y));
    let thumb: Vec<_> = alpha.iter().flat_map(|&v| [v, v, v, 255]).collect();
    let opacity = display.preview_opacity.clamp(0.0, 100.0) / 100.0;
    let rgba = if display.view == View::MarchingAnts && !display.show_edge {
        None
    } else {
        Some(Arc::new(
            alpha.iter().enumerate().flat_map(|(i, &v)| render_pixel(base, display, i, v, opacity)).collect(),
        ))
    };
    let edges = if display.view == View::MarchingAnts && !display.show_edge {
        mask.outline_uv(base.size)
    } else {
        Arc::default()
    };
    RefinePreview { doc_id: base.key.doc_id, size: base.size, rgba, thumbnail: Arc::new(thumb), edges }
}

fn render_pixel(base: &BaseCache, display: &DisplayParams, i: usize, alpha: u8, opacity: f32) -> [u8; 4] {
    let a = f32::from(alpha) / 255.0;
    let source = base.guide[i];
    let original = base.original[i];
    let px = |color: [u8; 4], k| crate::compose::composite_u8(crate::BlendMode::Normal, color, source, k, 0, 0);
    if display.show_edge {
        let strength = if alpha > 0 && alpha < 255 { 255 } else { 0 };
        return [strength, strength, strength, 255];
    }
    match display.view {
        View::Overlay => [255, 38, 43, ((1.0 - a) * opacity * 255.0).round() as u8],
        View::OnBlack => px([0, 0, 0, 255], a),
        View::OnWhite => px([255, 255, 255, 255], a),
        View::BlackAndWhite => [alpha, alpha, alpha, 255],
        View::OnLayers => {
            let background =
                crate::compose::composite_u8(crate::BlendMode::Normal, [52, 52, 52, 255], base.below[i], 1.0, 0, 0);
            px(background, a)
        }
        View::OnionSkin => {
            let back = [original[0] / 2, original[1] / 2, original[2] / 2, 255];
            px(back, a + (1.0 - a) * (1.0 - opacity))
        }
        View::MarchingAnts => [0; 4],
    }
}
