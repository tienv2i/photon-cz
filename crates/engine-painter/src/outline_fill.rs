//! Outline Fill tool (`painter.tool.outlineFill`) — fill and/or stroke a drawn polygon in one step (`L2`, zero GUI).
//!
//! Reuses `SelectionMask::polygon_ex` / `feathered` and `selection_stroke_fill`'s `Composite`,
//! `Target`, `paint_region`, and `line_coverage` so raster layers, layer masks, `lock_alpha`,
//! channel write masks, and active selection clipping behave identically to `Edit > Fill/Stroke`.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::channels::ChannelWriteMask;
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::paint::BrushBlendMode;
use crate::paint_handlers::{dirty_json, parse_rgba};
use crate::selection::SelectionMask;
use crate::selection_stroke_fill::composite::{Composite, Target};
use crate::selection_stroke_fill::paint_region;
use crate::selection_stroke_fill::stroke::{Location, line_coverage};
use crate::tools::{OutlineFillMode, PainterState};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn parse_points(args: &Value) -> Result<Vec<[f64; 2]>> {
    let arr = args
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("painter.tool.outlineFill", "missing `points` array"))?;
    let mut pts = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(pair) = item.as_array()
            && let (Some(x), Some(y)) = (pair.first().and_then(Value::as_f64), pair.get(1).and_then(Value::as_f64))
            && x.is_finite()
            && y.is_finite()
        {
            pts.push([x, y]);
        } else if let (Some(x), Some(y)) =
            (item.get("x").and_then(Value::as_f64), item.get("y").and_then(Value::as_f64))
            && x.is_finite()
            && y.is_finite()
        {
            pts.push([x, y]);
        }
    }
    Ok(pts)
}

pub(crate) fn handle_outline_fill(session: &mut Session, args: &Value) -> Result<Value> {
    let pts = parse_points(args)?;
    if pts.len() < 3 {
        return Ok(json!({ "dirty": dirty_json(PixelRect::EMPTY), "painted": false }));
    }
    let (mode, stroke_width, opacity, feather, anti_alias, fill_color, stroke_color) = {
        let ws = session.slot::<PainterState>()?;
        let mode = match args.get("mode").and_then(Value::as_str) {
            Some(raw) => OutlineFillMode::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
                command: "painter.tool.outlineFill".to_string(),
                message: format!("unknown outline fill mode `{raw}`"),
            })?,
            None => ws.outline_fill_mode,
        };
        let stroke_width = args
            .get("stroke_width")
            .and_then(Value::as_f64)
            .map_or(ws.outline_fill_stroke_width, |v| v as f32)
            .clamp(1.0, 250.0);
        let opacity =
            args.get("opacity").and_then(Value::as_f64).map_or(ws.brush_opacity, |v| v as f32).clamp(1.0, 100.0)
                / 100.0;
        let feather =
            args.get("feather").and_then(Value::as_f64).map_or(ws.outline_fill_feather, |v| v as f32).clamp(0.0, 250.0);
        let anti_alias = args.get("anti_alias").and_then(Value::as_bool).unwrap_or(ws.outline_fill_anti_alias);
        let fill_color = args.get("fill_color").and_then(parse_rgba).unwrap_or(ws.fg_color);
        let default_stroke = if mode == OutlineFillMode::Stroke { ws.fg_color } else { ws.bg_color };
        let stroke_color = args.get("stroke_color").and_then(parse_rgba).unwrap_or(default_stroke);
        (mode, stroke_width, opacity, feather, anti_alias, fill_color, stroke_color)
    };

    let (doc_id, revision, dirty) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let size = doc.size;
        let clip_sel = doc.selection.clone();
        let mask_target = doc.is_editing_mask();
        let channels = doc.channel_write_mask();
        let mut poly = SelectionMask::polygon_ex(&pts, size, anti_alias);
        if mode == OutlineFillMode::Enclose {
            poly = crate::lineart::enclosed(doc, &poly);
        }
        if feather > 0.0 {
            poly = poly.feathered(feather, size);
        }
        let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked || !layer.visible {
            return Err(EngineError::Failed("active layer is locked or hidden".to_string()));
        }
        let lock_alpha = layer.lock_alpha && !mask_target;
        let mut target = if mask_target {
            Target::Mask(layer.mask.as_mut().ok_or_else(|| EngineError::Failed("no layer mask".to_string()))?)
        } else if let LayerKind::Raster(surface) = &mut layer.kind {
            Target::Raster(surface)
        } else {
            return Err(EngineError::Failed("active layer is not raster".to_string()));
        };
        let mut dirty = PixelRect::EMPTY;
        if matches!(mode, OutlineFillMode::Fill | OutlineFillMode::Enclose | OutlineFillMode::FillAndStroke)
            && let Some(bounds) = poly.bounds()
        {
            let ink = Composite { color: fill_color, opacity, blend: BrushBlendMode::Normal, lock_alpha, channels };
            let patch = paint_region(&mut target, bounds, |[x, y]| {
                let cov = poly.coverage_at(x, y) * clip_sel.as_ref().map_or(1.0, |s| s.coverage_at(x, y));
                (ink, cov)
            });
            dirty = dirty.union(&patch);
        }
        if matches!(mode, OutlineFillMode::Stroke | OutlineFillMode::FillAndStroke) {
            let band = line_coverage(&poly, size, stroke_width, Location::Center);
            if let Some(bounds) = band.bounds() {
                let ink =
                    Composite { color: stroke_color, opacity, blend: BrushBlendMode::Normal, lock_alpha, channels };
                let patch = paint_region(&mut target, bounds, |[x, y]| {
                    let cov = band.coverage_at(x, y) * clip_sel.as_ref().map_or(1.0, |s| s.coverage_at(x, y));
                    (ink, cov)
                });
                dirty = dirty.union(&patch);
            }
        }
        if !dirty.is_empty() {
            doc.touch();
        }
        (doc.id, doc.revision, dirty)
    };
    let _ = ChannelWriteMask::ALL;
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, (!dirty.is_empty()).then_some(dirty));
    Ok(json!({ "dirty": dirty_json(dirty), "painted": !dirty.is_empty(), "mode": mode.id() }))
}

pub(crate) fn handle_outline_fill_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(raw) = args.get("mode").and_then(Value::as_str) {
        let mode = OutlineFillMode::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
            command: "painter.outlineFill.set".to_string(),
            message: format!("unknown outline fill mode `{raw}`"),
        })?;
        ws.outline_fill_mode = mode;
    }
    if let Some(w) = args.get("stroke_width").and_then(Value::as_f64) {
        ws.outline_fill_stroke_width = (w as f32).clamp(1.0, 250.0);
    }
    if let Some(f) = args.get("feather").and_then(Value::as_f64) {
        ws.outline_fill_feather = (f as f32).clamp(0.0, 250.0);
    }
    if let Some(aa) = args.get("anti_alias").and_then(Value::as_bool) {
        ws.outline_fill_anti_alias = aa;
    }
    Ok(json!({
        "mode": ws.outline_fill_mode.id(),
        "stroke_width": ws.outline_fill_stroke_width,
        "feather": ws.outline_fill_feather,
        "anti_alias": ws.outline_fill_anti_alias,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register;
    use photon_painter_engine_core::{CommandInvocation, Install};

    fn session() -> Result<Session> {
        let mut install = Install::new();
        register(&mut install);
        let mut s = Session::from_install(install);
        s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Paint" })))?;
        Ok(s)
    }

    fn read_px(s: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
        let slot = s.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no layer".into()))?;
        let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed("no layer".into()))?;
        match &layer.kind {
            LayerKind::Raster(surf) => Ok(surf.read_pixel(x, y)),
            _ => Err(EngineError::Failed("not raster".into())),
        }
    }

    #[test]
    fn outline_fill_supports_fill_stroke_and_both_modes() -> Result<()> {
        let mut s = session()?;
        let sq = json!([[16.0, 16.0], [48.0, 16.0], [48.0, 48.0], [16.0, 48.0]]);
        s.execute(CommandInvocation::new(
            "painter.tool.outlineFill",
            json!({ "points": sq, "mode": "fill", "fill_color": [220, 10, 20, 255] }),
        ))?;
        assert_eq!(read_px(&s, 32, 32)?, [220, 10, 20, 255]);
        assert_eq!(read_px(&s, 4, 4)?[3], 0);

        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Stroke" })))?;
        s.execute(CommandInvocation::new(
            "painter.tool.outlineFill",
            json!({ "points": sq, "mode": "stroke", "stroke_width": 4.0, "stroke_color": [0, 120, 255, 255] }),
        ))?;
        assert_eq!(read_px(&s, 32, 32)?[3], 0, "stroke-only leaves center transparent");
        assert!(read_px(&s, 16, 32)?[3] > 200, "stroke-only paints perimeter");

        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Both" })))?;
        s.execute(CommandInvocation::new(
            "painter.tool.outlineFill",
            json!({
                "points": sq,
                "mode": "fill_and_stroke",
                "stroke_width": 4.0,
                "fill_color": [20, 200, 40, 255],
                "stroke_color": [10, 10, 10, 255]
            }),
        ))?;
        assert_eq!(read_px(&s, 32, 32)?, [20, 200, 40, 255]);
        assert_eq!(read_px(&s, 16, 32)?[0], 10);
        Ok(())
    }

    #[test]
    fn outline_fill_options_roundtrip_and_clips_to_selection() -> Result<()> {
        let mut s = session()?;
        s.execute(CommandInvocation::new(
            "painter.outlineFill.set",
            json!({ "mode": "fill_and_stroke", "stroke_width": 6.0, "feather": 2.0, "anti_alias": false }),
        ))?;
        let ws = s.slot::<PainterState>()?;
        assert_eq!(ws.outline_fill_mode, OutlineFillMode::FillAndStroke);
        assert!((ws.outline_fill_stroke_width - 6.0).abs() < 1e-4);
        assert!((ws.outline_fill_feather - 2.0).abs() < 1e-4);
        assert!(!ws.outline_fill_anti_alias);

        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x": 0, "y": 0, "width": 32, "height": 64 })))?;
        let sq = json!([[10.0, 10.0], [54.0, 10.0], [54.0, 54.0], [10.0, 54.0]]);
        s.execute(CommandInvocation::new(
            "painter.tool.outlineFill",
            json!({ "points": sq, "mode": "fill", "feather": 0.0, "fill_color": [255, 0, 0, 255] }),
        ))?;
        assert_eq!(read_px(&s, 20, 32)?, [255, 0, 0, 255]);
        assert_eq!(read_px(&s, 44, 32)?[3], 0, "must clip to active selection");
        Ok(())
    }
}
