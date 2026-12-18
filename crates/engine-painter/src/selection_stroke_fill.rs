use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::channels::ChannelWriteMask;
use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::paint::{ActiveStrokeSession, BrushBlendMode, BrushParams};
use crate::paint_handlers::{dirty_json, parse_rgba, resolve_brush_params};
use crate::selection::SelectionMask;
use crate::tools::{PainterState, PainterTool};

pub(crate) mod composite;
mod dialogs;
use composite::{Composite, Target};
pub(crate) mod stroke;
pub(crate) use dialogs::{handle_fill_dialog, handle_stroke_dialog};
use stroke::{Location, extract_contour_loops, line_coverage};

type Enabled = std::result::Result<(), String>;

pub(crate) fn has_selection(session: &Session) -> Enabled {
    if session.slot::<PainterDocumentSlot>().is_ok_and(|slot| {
        slot.active_doc().is_some_and(|doc| doc.selection.as_ref().is_some_and(|mask| !mask.is_empty()))
    }) {
        Ok(())
    } else {
        Err("no active selection".to_string())
    }
}

pub fn can_fill(session: &Session) -> Enabled {
    let slot = session.slot::<PainterDocumentSlot>().map_err(|e| e.to_string())?;
    let doc = slot.active_doc().ok_or_else(|| "no active document".to_string())?;
    let id = doc.active_layer_id.ok_or_else(|| "no active layer".to_string())?;
    if target_layer(&doc.layers, id).is_some_and(|l| doc.is_editing_mask() || matches!(l.kind, LayerKind::Raster(_))) {
        Ok(())
    } else {
        Err("select an unlocked, visible raster layer or layer mask".to_string())
    }
}

pub(crate) fn can_stroke(session: &Session) -> Enabled {
    has_selection(session)?;
    can_fill(session)
}

fn target_layer(layers: &[LayerNode], id: u64) -> Option<&LayerNode> {
    for layer in layers.iter().filter(|layer| layer.visible && !layer.locked) {
        if layer.id == id {
            return Some(layer);
        }
        if let LayerKind::Group { children, .. } = &layer.kind
            && let Some(found) = target_layer(children, id)
        {
            return Some(found);
        }
    }
    None
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FillContents {
    #[default]
    Foreground,
    Background,
    Color,
    Pattern,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DrawMode {
    #[default]
    Line,
    Brush,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct EditArgs {
    contents: FillContents,
    mode: DrawMode,
    location: Location,
    color: Option<Value>,
    opacity: Option<f32>,
    blend_mode: Option<BrushBlendMode>,
    preserve_transparency: bool,
    width: Option<f32>,
}

pub(crate) fn handle_fill(session: &mut Session, args: &Value) -> Result<Value> {
    apply_edit(session, args, false)
}

pub(crate) fn handle_stroke(session: &mut Session, args: &Value) -> Result<Value> {
    apply_edit(session, args, true)
}

fn apply_edit(session: &mut Session, args: &Value, stroke: bool) -> Result<Value> {
    let opts: EditArgs = serde_json::from_value(args.clone()).map_err(|err| EngineError::InvalidParams {
        command: if stroke { "painter.edit.stroke" } else { "painter.edit.fill" }.to_string(),
        message: err.to_string(),
    })?;
    let (ink, background, brush) = resolve_ink(session.slot_mut::<PainterState>()?, &opts, stroke)?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let dirty = apply_to_doc(doc, &opts, ink, background, stroke, brush)?;
    if !dirty.is_empty() {
        doc.touch();
    }
    let (id, revision) = (doc.id, doc.revision);
    session.slot_mut::<PainterState>()?.record_dirty(id, revision, Some(dirty));
    Ok(json!({ "dirty": dirty_json(dirty) }))
}

fn resolve_ink(
    ws: &mut PainterState,
    opts: &EditArgs,
    stroke: bool,
) -> Result<(Composite, Rgba8, Option<BrushParams>)> {
    let custom = opts
        .color
        .as_ref()
        .map(|color| {
            parse_rgba(color).ok_or_else(|| EngineError::Failed("expected an RGBA array or hex color".to_string()))
        })
        .transpose()?;
    let color = if stroke {
        custom.unwrap_or(ws.fg_color)
    } else {
        match opts.contents {
            FillContents::Foreground | FillContents::Pattern => ws.fg_color,
            FillContents::Background => ws.bg_color,
            FillContents::Color => custom.unwrap_or(ws.fg_color),
        }
    };
    let brush = if stroke && matches!(opts.mode, DrawMode::Brush) {
        let mut brush = resolve_brush_params(ws, &json!({ "tool": "brush" }));
        brush.color = color;
        Some(brush)
    } else {
        None
    };
    let ink = Composite {
        color,
        opacity: opts.opacity.map_or(brush.as_ref().map_or(1.0, |p| p.opacity), |v| v.clamp(1.0, 100.0) / 100.0),
        blend: opts.blend_mode.unwrap_or(brush.as_ref().map_or(BrushBlendMode::Normal, |p| p.blend_mode)),
        lock_alpha: opts.preserve_transparency,
        channels: ChannelWriteMask::ALL,
    };
    Ok((ink, ws.bg_color, brush))
}

fn apply_to_doc(
    doc: &mut PainterDocument,
    opts: &EditArgs,
    mut ink: Composite,
    background: Rgba8,
    stroke: bool,
    brush: Option<BrushParams>,
) -> Result<PixelRect> {
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let size = doc.size;
    let selection = doc.selection.clone();
    let mask_target = doc.is_editing_mask();
    let id = doc.id;
    ink.channels = doc.channel_write_mask();
    let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    ink.lock_alpha |= layer.lock_alpha && !mask_target;
    let mut target = if mask_target {
        Target::Mask(layer.mask.as_mut().ok_or_else(|| EngineError::Failed("no layer mask".to_string()))?)
    } else if let LayerKind::Raster(surface) = &mut layer.kind {
        Target::Raster(surface)
    } else {
        return Err(EngineError::Failed("active layer is not raster".to_string()));
    };

    if !stroke {
        let bounds = selection.as_ref().and_then(SelectionMask::bounds).unwrap_or_else(|| PixelRect::from_size(size));
        return Ok(paint_region(&mut target, bounds, |pos| {
            let coverage = selection.as_ref().map_or(1.0, |m| m.coverage_at(pos[0], pos[1]));
            let mut source = ink;
            if matches!(opts.contents, FillContents::Pattern) && (pos[0] / 8 + pos[1] / 8) % 2 != 0 {
                source.color = background;
            }
            (source, coverage)
        }));
    }

    let sel = selection.as_ref().ok_or_else(|| EngineError::Failed("no active selection".to_string()))?;
    if let Some(brush) = brush {
        let mut dirty = PixelRect::EMPTY;
        for points in extract_contour_loops(sel, size) {
            let mut stroke = ActiveStrokeSession::begin(id, layer_id, PainterTool::Brush, brush, size, None);
            let bounds = stroke.push_points_to_coverage(&points).union(&stroke.finish_coverage());
            ink.color = stroke.params.color;
            let patch = paint_region(&mut target, bounds, |[x, y]| {
                let location = match opts.location {
                    Location::Inside => sel.coverage_at(x, y),
                    Location::Center => 1.0,
                    Location::Outside => 1.0 - sel.coverage_at(x, y),
                };
                (ink, location * stroke.coverage_at(x, y))
            });
            dirty = dirty.union(&patch);
        }
        Ok(dirty)
    } else {
        let width = opts.width.unwrap_or(2.0).clamp(1.0, 250.0);
        let band = line_coverage(sel, size, width, opts.location);
        Ok(paint_region(&mut target, band.bounds().unwrap_or(PixelRect::EMPTY), |[x, y]| (ink, band.coverage_at(x, y))))
    }
}

pub(crate) fn paint_region(
    target: &mut Target<'_>,
    bounds: PixelRect,
    source: impl Fn([i32; 2]) -> (Composite, f32),
) -> PixelRect {
    let mut dirty = PixelRect::EMPTY;
    for y in bounds.y0..bounds.y1 {
        for x in bounds.x0..bounds.x1 {
            let (ink, coverage) = source([x, y]);
            if target.apply([x, y], ink, coverage) {
                dirty = dirty.union(&PixelRect::new(x, y, x + 1, y + 1));
            }
        }
    }
    dirty
}
