use std::sync::{Arc, Mutex};

use photon_painter_engine_core::Session;
use serde::Deserialize;

use crate::doc::{PainterDocument, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::preview_worker::LatestWinsWorker;
use crate::selection::{OutlineRuns, SelectionMask};
use crate::selection_magnetic::sample_pixel;
use crate::tools::PainterState;

use super::edge_brush::EdgeBrush;
use super::refine::{Edit, RefineParams, edit_base, refine, values};

const REFINE_PROXY_MAX_EDGE: f32 = 1024.0;
const REFINE_THUMB_MAX_EDGE: u32 = 256;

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
    pub thumb_size: PixelSize,
    pub rgba: Option<Arc<Vec<u8>>>,
    pub thumbnail: Arc<Vec<u8>>,
    pub edges: Arc<OutlineRuns>,
}

/// Tier-1 source identity key (`doc_id`, `revision`, `active_layer_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SourceKey {
    pub doc_id: u64,
    pub revision: u64,
    pub layer_id: Option<u64>,
}

pub(super) struct Request {
    pub source_key: SourceKey,
    /// `Some(doc)` only when `SourceKey` changed since the last submission (zero `doc.clone()` on slider/brush ticks!).
    pub doc: Option<PainterDocument>,
    pub params: RefineParams,
    pub display: DisplayParams,
}

#[derive(Default)]
pub(crate) struct PreviewWorker {
    worker: Option<LatestWinsWorker<Request, RefinePreview>>,
    /// SourceKey already materialized in the worker thread's Tier-1 `SourceCache`.
    /// Updated only after `SourceCache` finishes building so rapid back-to-back submits
    /// coalesced in `LatestWinsWorker` can never drop the initial `doc` snapshot.
    cached_source_key: Arc<Mutex<Option<SourceKey>>>,
}

impl PreviewWorker {
    pub(super) fn needs_doc_clone(&self, key: SourceKey) -> bool {
        self.worker.is_none() || self.cached_source_key.lock().ok().and_then(|g| *g) != Some(key)
    }

    pub(super) fn submit(&mut self, request: Request) -> u64 {
        let cached_key = Arc::clone(&self.cached_source_key);
        self.worker
            .get_or_insert_with(|| {
                let mut cache = ThreeTierCache::default();
                LatestWinsWorker::spawn("painter-refine-preview", move |request, cancel| {
                    let out = compute(&request, &mut cache, cancel);
                    if let Some(built_key) = cache.source.as_ref().map(|s| s.key)
                        && let Ok(mut guard) = cached_key.lock()
                    {
                        *guard = Some(built_key);
                    }
                    out
                })
            })
            .submit(request)
    }

    pub(super) fn cancel(&mut self) {
        if let Ok(mut guard) = self.cached_source_key.lock() {
            *guard = None;
        }
        if let Some(worker) = &self.worker {
            worker.cancel();
        }
    }
}

pub fn poll_refine_preview(session: &mut Session) -> Option<RefinePreview> {
    let worker = session.slot::<PreviewWorker>().ok()?;
    let (_, preview) = worker.worker.as_ref()?.poll_latest()?;
    let doc_id = session.slot::<PainterDocumentSlot>().ok()?.active_id?;
    if doc_id != preview.doc_id {
        return None;
    }
    session.slot_mut::<PainterState>().ok()?.refine_preview = Some(preview.clone());
    Some(preview)
}

/// Tier 1: Immutable document proxy source (`guide`, `original`, `below`, `initial` mask).
struct SourceCache {
    key: SourceKey,
    size: PixelSize,
    scale: f32,
    guide: Vec<[u8; 4]>,
    original: Vec<[u8; 4]>,
    below: Vec<[u8; 4]>,
    initial: SelectionMask,
}

/// Tier 2: Applied brush/edge-brush edits (`selection` + `edge`) kept separate from `SourceCache`.
struct EditCache {
    edits: Vec<Edit>,
    selection: SelectionMask,
    edge: EdgeBrush,
    edit_gen: u64,
}

/// Tier 3: Refined mask cached by `(edit_gen, RefineParams)` so `View`/`Opacity`/`ShowEdge` changes skip `refine()`!
#[derive(PartialEq)]
struct RefineKey {
    edit_gen: u64,
    radius: u32,
    smart_radius: bool,
    smooth: u32,
    feather: u32,
    contrast: u32,
    shift_edge: u32,
    decontaminate: bool,
    decontaminate_amount: u32,
}

impl RefineKey {
    fn from_params(edit_gen: u64, p: &RefineParams) -> Self {
        Self {
            edit_gen,
            radius: p.radius.to_bits(),
            smart_radius: p.smart_radius,
            smooth: p.smooth.to_bits(),
            feather: p.feather.to_bits(),
            contrast: p.contrast.to_bits(),
            shift_edge: p.shift_edge.to_bits(),
            decontaminate: p.decontaminate,
            decontaminate_amount: p.decontaminate_amount.to_bits(),
        }
    }
}

#[derive(Default)]
struct ThreeTierCache {
    source: Option<SourceCache>,
    edit: Option<EditCache>,
    refined: Option<(RefineKey, Arc<SelectionMask>)>,
    edit_counter: u64,
    #[cfg(test)]
    refine_runs: usize,
    #[cfg(test)]
    source_builds: usize,
}

fn compute(request: &Request, cache: &mut ThreeTierCache, cancel: &dyn Fn() -> bool) -> Option<RefinePreview> {
    // Tier 1: SourceCache — rebuild ONLY when (doc_id, revision, layer_id) changed.
    if cache.source.as_ref().is_none_or(|s| s.key != request.source_key) {
        let doc = request.doc.as_ref()?;
        cache.source = Some(build_source_cache(doc, request.source_key, cancel)?);
        cache.edit = None;
        cache.refined = None;
        #[cfg(test)]
        {
            cache.source_builds += 1;
        }
    }
    let src = cache.source.as_ref()?;

    // Tier 2: EditCache — rebuild only when edits changed (never touching SourceCache).
    let edits_match = cache.edit.as_ref().is_some_and(|e| e.edits == request.params.edits);
    if !edits_match {
        let read = |x, y| src.guide[y as usize * src.size.width as usize + x as usize];
        let scaled_edits: Vec<_> = request.params.edits.iter().map(|e| e.scaled(src.scale)).collect();
        let (selection, edge) = edit_base(src.initial.clone(), src.size, &read, &scaled_edits, cancel)?;
        cache.edit_counter = cache.edit_counter.wrapping_add(1);
        cache.edit =
            Some(EditCache { edits: request.params.edits.clone(), selection, edge, edit_gen: cache.edit_counter });
        cache.refined = None;
    }
    let edit_cache = cache.edit.as_ref()?;

    // Tier 3: RefinedMaskCache — skip `refine()` completely when only DisplayParams changed!
    let mask = if request.display.show_original {
        Arc::new(src.initial.clone())
    } else {
        let rkey = RefineKey::from_params(edit_cache.edit_gen, &request.params);
        if let Some((cached_key, cached_mask)) = cache.refined.as_ref()
            && *cached_key == rkey
        {
            Arc::clone(cached_mask)
        } else {
            let read = |x, y| src.guide[y as usize * src.size.width as usize + x as usize];
            let m = Arc::new(refine(
                &edit_cache.selection,
                &edit_cache.edge,
                src.size,
                &read,
                &request.params.scaled(src.scale),
                cancel,
            )?);
            cache.refined = Some((rkey, Arc::clone(&m)));
            #[cfg(test)]
            {
                cache.refine_runs += 1;
            }
            m
        }
    };
    Some(render_preview(src, &mask, &request.display))
}

fn build_source_cache(doc: &PainterDocument, key: SourceKey, cancel: &dyn Fn() -> bool) -> Option<SourceCache> {
    let edge = doc.size.width.max(doc.size.height).max(1);
    let scale = (REFINE_PROXY_MAX_EDGE / edge as f32).min(1.0);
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
    let total = (size.width as usize).saturating_mul(size.height as usize);
    let mut coverage = Vec::with_capacity(total);
    let mut guide = Vec::with_capacity(total);
    let mut original = Vec::with_capacity(total);
    let mut below = Vec::with_capacity(total);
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
            let [sx, sy] = convert(x, y);
            guide.push(sample_pixel(doc, sx, sy, false));
            original.push(sample_pixel(doc, sx, sy, true));
            below.push(sample_pixel(&backdrop, sx, sy, true));
            coverage.push(doc.selection.as_ref().map_or(0.0, |mask| mask.coverage_at(sx, sy)));
        }
    }
    let initial = SelectionMask::from_region_coverage(&coverage, region);
    Some(SourceCache { key, size, scale, guide, original, below, initial })
}

fn downsample_alpha_thumb(alpha: &[u8], src: PixelSize) -> (PixelSize, Vec<u8>) {
    let longest = src.width.max(src.height).max(1);
    if longest <= REFINE_THUMB_MAX_EDGE {
        let rgba: Vec<u8> = alpha.iter().flat_map(|&v| [v, v, v, 255]).collect();
        return (src, rgba);
    }
    let scale = REFINE_THUMB_MAX_EDGE as f32 / longest as f32;
    let tw = (src.width as f32 * scale).round().max(1.0) as u32;
    let th = (src.height as f32 * scale).round().max(1.0) as u32;
    let mut out = Vec::with_capacity((tw as usize) * (th as usize) * 4);
    for ty in 0..th {
        let sy = (((ty as f32 + 0.5) * src.height as f32 / th as f32) as usize).min(src.height as usize - 1);
        for tx in 0..tw {
            let sx = (((tx as f32 + 0.5) * src.width as f32 / tw as f32) as usize).min(src.width as usize - 1);
            let v = alpha[sy * src.width as usize + sx];
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    (PixelSize { width: tw, height: th }, out)
}

fn render_preview(base: &SourceCache, mask: &SelectionMask, display: &DisplayParams) -> RefinePreview {
    let region = PixelRect::from_size(base.size);
    let alpha = values(region, |x, y| mask.byte_at(x, y));
    let (thumb_size, thumb) = downsample_alpha_thumb(&alpha, base.size);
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
    RefinePreview { doc_id: base.key.doc_id, size: base.size, thumb_size, rgba, thumbnail: Arc::new(thumb), edges }
}

fn render_pixel(base: &SourceCache, display: &DisplayParams, i: usize, alpha: u8, opacity: f32) -> [u8; 4] {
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
        View::OnLayers => crate::compose::composite_u8(crate::BlendMode::Normal, base.below[i], source, a, 0, 0),
        View::OnionSkin => crate::compose::composite_u8(crate::BlendMode::Normal, original, source, a * opacity, 0, 0),
        View::MarchingAnts => original,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::PainterDocument;
    use photon_painter_engine_ui::Rgba8;

    #[test]
    fn three_tier_cache_skips_refine_on_view_change_and_downsamples_thumbnail() {
        let mut doc =
            PainterDocument::new(1, "RefineCache", PixelSize { width: 512, height: 512 }, 72, Rgba8::rgb(80, 120, 200));
        doc.selection = Some(SelectionMask::rect(PixelRect::new(64, 64, 320, 320), doc.size));
        let key = SourceKey { doc_id: doc.id, revision: doc.revision, layer_id: doc.active_layer_id };
        let mut cache = ThreeTierCache::default();

        // 1st compute builds SourceCache + runs refine once.
        let req1 = Request {
            source_key: key,
            doc: Some(doc),
            params: RefineParams::default(),
            display: DisplayParams { view: View::Overlay, ..Default::default() },
        };
        let p1 = compute(&req1, &mut cache, &|| false);
        assert!(p1.is_some());
        assert_eq!(cache.source_builds, 1);
        assert_eq!(cache.refine_runs, 1);
        let thumb_sz = p1.as_ref().map(|p| p.thumb_size).unwrap_or(PixelSize { width: 0, height: 0 });
        assert!(thumb_sz.width <= 256 && thumb_sz.height <= 256, "thumb must be <= 256px: {thumb_sz:?}");

        // 2nd compute with ONLY View + Opacity changed: doc is None, SourceCache hit, refine() SKIPPED!
        let req2 = Request {
            source_key: key,
            doc: None,
            params: RefineParams::default(),
            display: DisplayParams { view: View::OnBlack, preview_opacity: 80.0, ..Default::default() },
        };
        let p2 = compute(&req2, &mut cache, &|| false);
        assert!(p2.is_some());
        assert_eq!(cache.source_builds, 1, "SourceCache must not rebuild on View change");
        assert_eq!(cache.refine_runs, 1, "refine() must be skipped when only DisplayParams changed");
    }

    #[test]
    fn phase4_2048_feather_250_and_incremental_edit_reuse_source_cache() {
        let mut doc = PainterDocument::new(
            1,
            "HugeRefine2048",
            PixelSize { width: 2048, height: 2048 },
            72,
            Rgba8::rgb(40, 160, 220),
        );
        doc.selection = Some(SelectionMask::rect(PixelRect::new(256, 256, 1536, 1536), doc.size));
        let key = SourceKey { doc_id: doc.id, revision: doc.revision, layer_id: doc.active_layer_id };
        let mut cache = ThreeTierCache::default();

        // Feather = 250 triggers O(N) 3-pass box blur on 1024px proxy.
        let mut params = RefineParams { feather: 250.0, ..Default::default() };
        let req1 = Request {
            source_key: key,
            doc: Some(doc),
            params: params.clone(),
            display: DisplayParams { view: View::Overlay, ..Default::default() },
        };
        let p1 = compute(&req1, &mut cache, &|| false);
        assert!(p1.is_some());
        let p1_size = p1.as_ref().map(|p| p.size).unwrap_or(PixelSize { width: 0, height: 0 });
        assert!(p1_size.width <= 1024 && p1_size.height <= 1024, "refine proxy capped at 1024px: {p1_size:?}");
        assert_eq!(cache.source_builds, 1);

        // Brush edit updates EditCache without rebuilding SourceCache (doc: None).
        params.edits.push(Edit::Brush { points: vec![[500.0, 500.0], [600.0, 600.0]], size: 32.0, subtract: false });
        let req2 = Request { source_key: key, doc: None, params, display: DisplayParams::default() };
        let p2 = compute(&req2, &mut cache, &|| false);
        assert!(p2.is_some());
        assert_eq!(cache.source_builds, 1, "brush stroke must reuse Tier-1 SourceCache");
        assert_eq!(cache.refine_runs, 2);
    }
}
