//! Small, immutable source images shared across presets, strokes and undo snapshots.
use crate::{LayerKind, PainterDocumentSlot, PainterState, geom::PixelRect};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

mod preview;
mod sampling;
pub use preview::BrushPreview;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StampImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub color: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub tip: Option<Arc<StampImage>>,
    pub pattern: Option<Arc<StampImage>>,
    pub texture: f32,
    pub wet: f32,
    pub dual: f32,
    pub curves: [Option<[f32; 5]>; 4],
}

pub const ATTRIBUTES: [&str; 4] = ["size", "opacity", "flow", "spacing"];
pub const SET: &str = "painter.brush.material";
pub const IMAGE: &str = "painter.brush.image";
fn bad(command: &str, message: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: message.into() }
}

pub(crate) fn set(session: &mut Session, args: &Value) -> Result<Value> {
    let invalid = || bad(SET, "Expected texture, wet, dual in 0..1 or an attribute and five pressure values in 0..1");
    let fields = args.as_object().ok_or_else(invalid)?;
    let ws = session.slot_mut::<PainterState>()?;
    let mut m = ws.material.clone();
    for (key, v) in fields {
        match key.as_str() {
            "texture" | "wet" | "dual" => {
                let amount = v.as_f64().filter(|x| (0.0..=1.0).contains(x)).ok_or_else(invalid)? as f32;
                match key.as_str() {
                    "texture" => m.texture = amount,
                    "wet" => m.wet = amount,
                    _ => m.dual = amount,
                }
            }
            "attribute" | "curve" => {}
            _ => return Err(invalid()),
        }
    }
    if fields.contains_key("attribute") || fields.contains_key("curve") {
        let i = ATTRIBUTES.iter().position(|k| args["attribute"] == *k).ok_or_else(invalid)?;
        let curve = fields.get("curve").ok_or_else(invalid)?;
        m.curves[i] = if curve.is_null() {
            None
        } else {
            let values = serde_json::from_value::<[f64; 5]>(curve.clone()).map_err(|_| invalid())?;
            if values.iter().any(|v| !(0.0..=1.0).contains(v)) {
                return Err(invalid());
            }
            Some(values.map(|v| v as f32))
        };
    }
    let meta = |im: &Arc<StampImage>| json!({"width":im.width,"height":im.height,"color":im.color});
    let result = json!({"texture":m.texture,"wet":m.wet,"dual":m.dual,"attributes":ATTRIBUTES,"curves":m.curves,
        "tip":m.tip.as_ref().map(meta),"pattern":m.pattern.as_ref().map(meta)});
    if !fields.is_empty() {
        ws.material = m;
        ws.active_brush_preset_id = None;
    }
    Ok(result)
}

fn sample(session: &Session, color: bool) -> Result<StampImage> {
    let invalid = || bad(IMAGE, "Select a nonempty region of a raster layer");
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(invalid)?;
    let LayerKind::Raster(surface) = &doc.active_layer().ok_or_else(invalid)?.kind else { return Err(invalid()) };
    let canvas = PixelRect::from_size(doc.size);
    let area = match &doc.selection {
        Some(mask) => mask.bounds().ok_or_else(invalid)?.intersect(&canvas),
        None => canvas,
    };
    if area.is_empty() {
        return Err(invalid());
    }
    // Fixed budget even when sampling the entire extent of a huge sparse layer.
    let scale = (256.0 / area.width().max(area.height()) as f64).min(1.0);
    let width = (area.width() as f64 * scale).round().max(1.0) as u32;
    let height = (area.height() as f64 * scale).round().max(1.0) as u32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let py = area.y0 + ((y as f64 + 0.5) * area.height() as f64 / height as f64) as i32;
        for x in 0..width {
            let px = area.x0 + ((x as f64 + 0.5) * area.width() as f64 / width as f64) as i32;
            let mut pixel = surface.read_pixel(px, py);
            if let Some(mask) = &doc.selection {
                pixel[3] = (pixel[3] as f32 * mask.coverage_at(px, py)).round() as u8
            }
            rgba.extend(pixel);
        }
    }
    Ok(StampImage { width, height, rgba, color })
}

/// A single-use handoff from a background decoder. Only the path is journaled.
/// CLI and MCP callers can execute the same command without preloading.
#[derive(Clone, Debug, Default)]
pub struct PreparedPng {
    path: std::path::PathBuf,
    image: Option<Arc<StampImage>>,
}
impl PreparedPng {
    pub fn decode(path: std::path::PathBuf) -> Self {
        let image = photon_painter_codecs::load_stamp_image(&path)
            .map(|(width, height, rgba)| Arc::new(StampImage { width, height, rgba, color: false }));
        Self { path, image }
    }
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
    fn take(session: &mut Session, path: String) -> Result<StampImage> {
        let prepared = std::mem::take(session.slot_mut::<Self>()?);
        let ready = if prepared.path == std::path::Path::new(&path) { prepared } else { Self::decode(path.into()) };
        ready
            .image
            .map(Arc::unwrap_or_clone)
            .ok_or_else(|| bad(IMAGE, "Expected a readable PNG up to 4096 pixels per side and 16 MiB"))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    target: String,
    source: String,
    path: Option<String>,
    mode: Option<String>,
}

pub(crate) fn image(session: &mut Session, args: &Value) -> Result<Value> {
    let invalid = || bad(IMAGE, "Expected tip or pattern, source png, sample or clear, and mode grayscale or rgba");
    if ["path", "mode"].iter().any(|key| args.get(*key).is_some_and(Value::is_null)) {
        return Err(invalid());
    }
    let req: Request = serde_json::from_value(args.clone()).map_err(|_| invalid())?;
    let pattern = match req.target.as_str() {
        "tip" => false,
        "pattern" => true,
        _ => return Err(invalid()),
    };
    let color = match req.mode.as_deref() {
        None | Some("grayscale") => false,
        Some("rgba") if !pattern => true,
        _ => return Err(invalid()),
    };
    let image = match (req.source.as_str(), req.path) {
        ("clear", None) if req.mode.is_none() => None,
        ("sample", None) => Some(sample(session, color)?),
        ("png" | "gbr" | "gih" | "abr" | "file", Some(path)) if !path.is_empty() => {
            let mut image = PreparedPng::take(session, path)?;
            image.color = color;
            Some(image)
        }
        _ => return Err(invalid()),
    };
    if image.as_ref().is_some_and(|im| im.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0)) {
        return Err(bad(IMAGE, "Empty brush image"));
    }
    let ws = session.slot_mut::<PainterState>()?;
    if pattern {
        ws.material.texture = if image.is_some() { 1.0 } else { 0.0 };
        ws.material.pattern = image.map(Arc::new);
    } else {
        ws.material.tip = image.map(Arc::new)
    }
    ws.active_brush_preset_id = None;
    set(session, &json!({}))
}
