//! Move tool options, Auto-Select hit-testing (`layer.pickAt`), and Layer Alignment (`L2`, zero GUI).

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::LayerEditTarget;
use crate::selection::SelectionMask;
use crate::selection_handlers::{any_descendant_locked, layer_content_bounds, translate_layer_from_base};
use crate::tools::{MoveAutoTarget, PainterState};

fn invalid(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: cmd.to_string(), message: msg.into() }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlignMode {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

impl AlignMode {
    fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "center_x" | "center_h" | "hcenter" => Some(Self::CenterX),
            "right" => Some(Self::Right),
            "top" => Some(Self::Top),
            "center_y" | "center_v" | "vcenter" => Some(Self::CenterY),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

pub fn handle_move_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(auto) = args.get("auto_select").and_then(Value::as_bool) {
        ws.move_auto_select = auto;
    }
    if let Some(raw_target) = args.get("target").and_then(Value::as_str) {
        ws.move_auto_target = MoveAutoTarget::from_id(raw_target)
            .ok_or_else(|| invalid("painter.move.options.set", format!("unknown target `{raw_target}`")))?;
    }
    if let Some(show_tf) = args.get("show_transform").and_then(Value::as_bool) {
        ws.move_show_transform = show_tf;
    }
    Ok(json!({
        "auto_select": ws.move_auto_select,
        "target": ws.move_auto_target.id(),
        "show_transform": ws.move_show_transform,
    }))
}

fn layer_covers_point(layer: &LayerNode, x: i32, y: i32) -> bool {
    if !layer.visible || layer.opacity <= 0.0 {
        return false;
    }
    layer.mask.as_ref().filter(|m| m.enabled).is_none_or(|mask| mask.effective_alpha(x, y) != 0)
}

fn layer_hits_point(layer: &LayerNode, x: i32, y: i32, doc_bounds: PixelRect) -> bool {
    match &layer.kind {
        LayerKind::Raster(surf) => surf.read_pixel(x, y)[3] > 0,
        LayerKind::Vector(vec_data) => vec_data.cache.read_pixel(x, y)[3] > 0,
        LayerKind::Text(text_data) => text_data.cache.read_pixel(x, y)[3] > 0,
        LayerKind::SolidFill { color } => color.a > 0 && doc_bounds.contains_point(x, y),
        LayerKind::Adjustment(_) => false,
        LayerKind::Group { .. } => false,
    }
}

fn pick_in_stack(
    layers: &[LayerNode],
    x: i32,
    y: i32,
    doc_bounds: PixelRect,
    group_mode: bool,
    top_group_id: Option<u64>,
) -> Option<u64> {
    for layer in layers.iter().rev() {
        if layer.locked || !layer_covers_point(layer, x, y) {
            continue;
        }
        if let LayerKind::Group { children, .. } = &layer.kind {
            if group_mode && any_descendant_locked(layer) {
                continue;
            }
            let group_id = top_group_id.unwrap_or(layer.id);
            if let Some(hit) = pick_in_stack(children, x, y, doc_bounds, group_mode, Some(group_id)) {
                return Some(if group_mode { group_id } else { hit });
            }
        } else if layer_hits_point(layer, x, y, doc_bounds) {
            return Some(if group_mode { top_group_id.unwrap_or(layer.id) } else { layer.id });
        }
    }
    None
}

pub fn handle_layer_pick_at(session: &mut Session, args: &Value) -> Result<Value> {
    let x = args
        .get("x")
        .and_then(Value::as_f64)
        .ok_or_else(|| invalid("painter.layer.pickAt", "missing numeric `x`"))?
        .floor() as i32;
    let y = args
        .get("y")
        .and_then(Value::as_f64)
        .ok_or_else(|| invalid("painter.layer.pickAt", "missing numeric `y`"))?
        .floor() as i32;
    let default_target = session.slot::<PainterState>().map_or(MoveAutoTarget::Layer, |ws| ws.move_auto_target);
    let target = args.get("target").and_then(Value::as_str).and_then(MoveAutoTarget::from_id).unwrap_or(default_target);
    let select = args.get("select").and_then(Value::as_bool).unwrap_or(true);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let bounds = PixelRect::from_size(doc.size);
    let hit = bounds
        .contains_point(x, y)
        .then(|| pick_in_stack(&doc.layers, x, y, bounds, target == MoveAutoTarget::Group, None))
        .flatten();
    if select
        && let Some(id) = hit
        && doc.active_layer_id != Some(id)
    {
        doc.active_layer_id = Some(id);
        doc.set_edit_target(LayerEditTarget::Content);
    }
    Ok(json!({ "layer_id": hit, "selected": select && hit.is_some() }))
}

pub fn handle_layer_align(session: &mut Session, args: &Value) -> Result<Value> {
    let raw_mode = args
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.align", "missing `mode` string"))?;
    let mode = AlignMode::from_id(raw_mode)
        .ok_or_else(|| invalid("painter.layer.align", format!("unknown align mode `{raw_mode}`")))?;

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let fonts_loaded = slot.fonts.system_loaded;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let canvas = PixelRect::from_size(doc.size);
    let target_rect = doc.selection.as_ref().and_then(SelectionMask::bounds).unwrap_or(canvas);
    let edit_target = doc.edit_target;
    let dpi = doc.dpi;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    if any_descendant_locked(layer) {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let mask_only = edit_target == LayerEditTarget::Mask && layer.mask.is_some();
    let Some(bbox) = layer_content_bounds(layer, mask_only) else {
        return Ok(json!({ "layer_id": layer_id, "dx": 0, "dy": 0 }));
    };

    let (dx, dy) = match mode {
        AlignMode::Left => (target_rect.x0 - bbox.x0, 0),
        AlignMode::CenterX => (((target_rect.x0 + target_rect.x1) - (bbox.x0 + bbox.x1)) / 2, 0),
        AlignMode::Right => (target_rect.x1 - bbox.x1, 0),
        AlignMode::Top => (0, target_rect.y0 - bbox.y0),
        AlignMode::CenterY => (0, ((target_rect.y0 + target_rect.y1) - (bbox.y0 + bbox.y1)) / 2),
        AlignMode::Bottom => (0, target_rect.y1 - bbox.y1),
    };
    if dx != 0 || dy != 0 {
        let base_kind = layer.kind.clone();
        let base_mask = layer.mask.clone();
        translate_layer_from_base(
            layer,
            &base_kind,
            base_mask.as_ref(),
            mask_only,
            f64::from(dx),
            f64::from(dy),
            canvas,
            dpi,
            fonts_loaded,
        );
        doc.touch();
    }
    Ok(json!({ "layer_id": layer_id, "dx": dx, "dy": dy }))
}

/// Computes normalized `[x0, y0, x1, y1]` UV box of the active layer for `Show Transform Controls`.
pub fn active_layer_bounds_uv(doc: &PainterDocument) -> Option<[f32; 4]> {
    let layer = doc.active_layer()?;
    let mask_only = doc.edit_target == LayerEditTarget::Mask && layer.mask.is_some();
    let bbox = layer_content_bounds(layer, mask_only)?;
    Some(layer_bounds_uv(doc, bbox))
}

pub fn layer_bounds_uv(doc: &PainterDocument, bbox: PixelRect) -> [f32; 4] {
    let w = doc.size.width.max(1) as f32;
    let h = doc.size.height.max(1) as f32;
    [bbox.x0 as f32 / w, bbox.y0 as f32 / h, bbox.x1 as f32 / w, bbox.y1 as f32 / h]
}
