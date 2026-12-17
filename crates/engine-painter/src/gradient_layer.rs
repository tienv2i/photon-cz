//! Non-destructive [`GradientLayerData`] for `LayerKind::GradientFill` & command handlers (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::channels::ChannelWriteMask;
use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::gradient::{
    AlphaStop, GradientKind, GradientMethod, GradientParams, GradientStop, StopColor, apply_gradient_surface,
};
use crate::paint::BrushBlendMode;
use crate::paint_handlers::parse_rgba;
use crate::surface::TiledSurface;
use crate::tools::PainterState;

const fn default_gradient_scale() -> f32 {
    1.0
}

/// Non-destructive live gradient fill payload stored inside [`LayerKind::GradientFill`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientLayerData {
    pub kind: GradientKind,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub stops: Vec<GradientStop>,
    pub alpha_stops: Vec<AlphaStop>,
    pub fg: Rgba8,
    pub bg: Rgba8,
    pub reverse: bool,
    pub dither: bool,
    pub transparency: bool,
    pub method: GradientMethod,
    #[serde(default = "default_gradient_scale")]
    pub scale: f32,
    /// Cached rasterized tiles for fast compositing & instant `Rasterize Layer`.
    #[serde(skip)]
    pub cache: TiledSurface,
}

impl GradientLayerData {
    /// Constructs a new live gradient fill from active [`PainterState`] and renders its initial cache.
    pub fn from_state(ws: &PainterState, start: [f64; 2], end: [f64; 2], doc_size: PixelSize) -> Self {
        let mut data = Self {
            kind: ws.gradient_kind,
            start,
            end,
            stops: ws.gradient_stops.clone(),
            alpha_stops: ws.gradient_alpha_stops.clone(),
            fg: ws.fg_color,
            bg: ws.bg_color,
            reverse: ws.gradient_reverse,
            dither: ws.gradient_dither,
            transparency: ws.gradient_transparency,
            method: ws.gradient_method,
            scale: 1.0,
            cache: TiledSurface::empty(),
        };
        data.rebuild_cache(doc_size);
        data
    }

    /// Re-renders `self.cache` across `doc_size` honoring `scale` around the gradient midpoint.
    pub fn rebuild_cache(&mut self, doc_size: PixelSize) {
        self.cache = TiledSurface::empty();
        if doc_size.width == 0 || doc_size.height == 0 {
            return;
        }
        let s = f64::from(self.scale.clamp(0.1, 4.0));
        let mx = (self.start[0] + self.end[0]) * 0.5;
        let my = (self.start[1] + self.end[1]) * 0.5;
        let x0 = mx + (self.start[0] - mx) * s;
        let y0 = my + (self.start[1] - my) * s;
        let x1 = mx + (self.end[0] - mx) * s;
        let y1 = my + (self.end[1] - my) * s;
        let params = GradientParams {
            x0,
            y0,
            x1,
            y1,
            kind: self.kind,
            stops: self.stops.clone(),
            alpha_stops: self.alpha_stops.clone(),
            fg: self.fg,
            bg: self.bg,
            reverse: self.reverse,
            opacity: 1.0,
            dither: self.dither,
            transparency: self.transparency,
            method: self.method,
            blend_mode: BrushBlendMode::Normal,
            lock_alpha: false,
            channel_mask: ChannelWriteMask::ALL,
        };
        let _ = apply_gradient_surface(&mut self.cache, doc_size, None, &params);
    }

    /// Translates the gradient axis by `(dx, dy)` and rebuilds the raster cache.
    pub fn translate(&mut self, dx: f64, dy: f64, doc_size: PixelSize) {
        self.start[0] += dx;
        self.start[1] += dy;
        self.end[0] += dx;
        self.end[1] += dy;
        self.rebuild_cache(doc_size);
    }

    /// Rescales the gradient axis when the document is resized.
    pub fn scale_axes(&mut self, sx: f64, sy: f64, doc_size: PixelSize) {
        self.start[0] *= sx;
        self.start[1] *= sy;
        self.end[0] *= sx;
        self.end[1] *= sy;
        self.rebuild_cache(doc_size);
    }
}

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn parse_stops_opt(args: &Value, cmd: &str) -> Result<Option<Vec<GradientStop>>> {
    let Some(val) = args.get("stops") else {
        return Ok(None);
    };
    let arr = val.as_array().ok_or_else(|| invalid(cmd, "`stops` must be an array"))?;
    if arr.len() < 2 {
        return Err(invalid(cmd, "`stops` requires at least 2 stops"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pos = item.get("pos").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "stop missing `pos`"))? as f32;
        let midpoint = item.get("midpoint").and_then(Value::as_f64).map_or(0.5, |m| m as f32).clamp(0.05, 0.95);
        let color = match item.get("color") {
            Some(Value::String(s)) if s.eq_ignore_ascii_case("fg") || s.eq_ignore_ascii_case("foreground") => {
                StopColor::Foreground
            }
            Some(Value::String(s)) if s.eq_ignore_ascii_case("bg") || s.eq_ignore_ascii_case("background") => {
                StopColor::Background
            }
            Some(v) => parse_rgba(v)
                .map(StopColor::Fixed)
                .or_else(|| serde_json::from_value::<StopColor>(v.clone()).ok())
                .ok_or_else(|| invalid(cmd, "invalid stop `color`"))?,
            None => return Err(invalid(cmd, "stop missing `color`")),
        };
        out.push(GradientStop { pos: pos.clamp(0.0, 1.0), color, midpoint });
    }
    out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    Ok(Some(out))
}

fn parse_alpha_stops_opt(args: &Value, cmd: &str) -> Result<Option<Vec<AlphaStop>>> {
    let Some(val) = args.get("alpha_stops") else {
        return Ok(None);
    };
    let arr = val.as_array().ok_or_else(|| invalid(cmd, "`alpha_stops` must be an array"))?;
    if arr.len() < 2 {
        return Err(invalid(cmd, "`alpha_stops` requires at least 2 stops"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pos =
            item.get("pos").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "alpha stop missing `pos`"))? as f32;
        let alpha =
            item.get("alpha").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "alpha stop missing `alpha`"))? as f32;
        let midpoint = item.get("midpoint").and_then(Value::as_f64).map_or(0.5, |m| m as f32).clamp(0.05, 0.95);
        out.push(AlphaStop { pos: pos.clamp(0.0, 1.0), alpha: alpha.clamp(0.0, 1.0), midpoint });
    }
    out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    Ok(Some(out))
}

/// Creates a new non-destructive `LayerKind::GradientFill` layer above the active layer (`Layer > New Fill Layer > Gradient…`).
pub fn handle_gradient_layer_new(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot::<PainterState>()?.clone();
    let doc_size = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        doc.size
    };
    let w = f64::from(doc_size.width);
    let h = f64::from(doc_size.height);
    let x0 = args.get("x0").and_then(Value::as_f64).unwrap_or(w * 0.15);
    let y0 = args.get("y0").and_then(Value::as_f64).unwrap_or(h * 0.5);
    let x1 = args.get("x1").and_then(Value::as_f64).unwrap_or(w * 0.85);
    let y1 = args.get("y1").and_then(Value::as_f64).unwrap_or(h * 0.5);

    let mut data = GradientLayerData::from_state(&ws, [x0, y0], [x1, y1], doc_size);
    if let Some(k) = args.get("kind").and_then(Value::as_str).and_then(GradientKind::from_id) {
        data.kind = k;
    }
    if let Some(rev) = args.get("reverse").and_then(Value::as_bool) {
        data.reverse = rev;
    }
    if let Some(stops) = parse_stops_opt(args, "painter.layer.addGradientFill")? {
        data.stops = stops;
    }
    if let Some(alpha_stops) = parse_alpha_stops_opt(args, "painter.layer.addGradientFill")? {
        data.alpha_stops = alpha_stops;
    }
    data.rebuild_cache(doc_size);

    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| "Gradient Fill".to_string(), str::to_string);

    let (doc_id, layer_id, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let id = doc.alloc_layer_id();
        let node = LayerNode::new(id, name.clone(), LayerKind::GradientFill(data));
        let insert_idx = doc
            .active_layer_id
            .and_then(|aid| doc.layers.iter().position(|l| l.id == aid))
            .map_or(doc.layers.len(), |idx| idx + 1);
        doc.layers.insert(insert_idx, node);
        doc.active_layer_id = Some(id);
        doc.touch();
        (doc.id, id, doc.revision)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, None);
    Ok(json!({ "layer_id": layer_id, "name": name }))
}

/// Updates an existing `LayerKind::GradientFill` layer (used for both hot-path preview and undoable commit).
pub fn handle_gradient_layer_update(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.layer.updateGradientFill";
    let parsed_stops = parse_stops_opt(args, cmd)?;
    let parsed_alphas = parse_alpha_stops_opt(args, cmd)?;
    let (doc_id, layer_id, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let lid = args
            .get("layer_id")
            .and_then(Value::as_u64)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let LayerKind::GradientFill(ref mut data) = layer.kind else {
            return Err(EngineError::Failed(format!("layer {lid} is not a GradientFill layer")));
        };
        if let Some(x0) = args.get("x0").and_then(Value::as_f64) {
            data.start[0] = x0;
        }
        if let Some(y0) = args.get("y0").and_then(Value::as_f64) {
            data.start[1] = y0;
        }
        if let Some(x1) = args.get("x1").and_then(Value::as_f64) {
            data.end[0] = x1;
        }
        if let Some(y1) = args.get("y1").and_then(Value::as_f64) {
            data.end[1] = y1;
        }
        if let Some(k) = args.get("kind").and_then(Value::as_str).and_then(GradientKind::from_id) {
            data.kind = k;
        }
        if let Some(rev) = args.get("reverse").and_then(Value::as_bool) {
            data.reverse = rev;
        }
        if let Some(dither) = args.get("dither").and_then(Value::as_bool) {
            data.dither = dither;
        }
        if let Some(trans) = args.get("transparency").and_then(Value::as_bool) {
            data.transparency = trans;
        }
        if let Some(m) = args.get("method").and_then(Value::as_str).and_then(GradientMethod::from_id) {
            data.method = m;
        }
        if let Some(sc) = args.get("scale").and_then(Value::as_f64) {
            data.scale = (sc as f32).clamp(0.1, 4.0);
        }
        if let Some(stops) = parsed_stops {
            data.stops = stops;
        }
        if let Some(alphas) = parsed_alphas {
            data.alpha_stops = alphas;
        }
        data.rebuild_cache(doc_size);
        doc.touch();
        (doc.id, lid, doc.revision)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, None);
    Ok(json!({ "layer_id": layer_id }))
}

/// Updates a single color stop of a [`LayerKind::GradientFill`] layer (supports live Color Picker preview & undoable commit).
pub fn handle_gradient_layer_set_stop_color(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.gradient.layer.setStopColor";
    let stop_idx =
        args.get("stop_idx").and_then(Value::as_u64).ok_or_else(|| invalid(cmd, "missing `stop_idx`"))? as usize;
    let color = args.get("color").and_then(parse_rgba).ok_or_else(|| invalid(cmd, "missing/invalid `color`"))?;
    let (doc_id, layer_id, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let lid = args
            .get("layer")
            .or_else(|| args.get("layer_id"))
            .and_then(Value::as_u64)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let LayerKind::GradientFill(ref mut data) = layer.kind else {
            return Err(EngineError::Failed(format!("layer {lid} is not a GradientFill layer")));
        };
        let stop =
            data.stops.get_mut(stop_idx).ok_or_else(|| invalid(cmd, format!("stop index {stop_idx} out of range")))?;
        stop.color = StopColor::Fixed(color);
        data.rebuild_cache(doc_size);
        doc.touch();
        (doc.id, lid, doc.revision)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, None);
    Ok(json!({ "layer_id": layer_id, "stop_idx": stop_idx }))
}
