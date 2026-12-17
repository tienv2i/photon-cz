//! Move tool options, Auto-Select hit-testing (`layer.pickAt`), and Layer Alignment (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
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
    DistributeX,
    DistributeY,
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
            "distribute_x" => Some(Self::DistributeX),
            "distribute_y" => Some(Self::DistributeY),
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
        LayerKind::Blend(blend_data) => blend_data.cache.read_pixel(x, y)[3] > 0,
        LayerKind::Text(text_data) => text_data.cache.read_pixel(x, y)[3] > 0,
        LayerKind::GradientFill(grad) => grad.cache.read_pixel(x, y)[3] > 0,
        LayerKind::SolidFill { color } => color.a > 0 && doc_bounds.contains_point(x, y),
        LayerKind::Adjustment(_) => false,
        LayerKind::Group { .. } => false,
    }
}

fn pick_in_stack(layers: &[LayerNode], x: i32, y: i32, doc_bounds: PixelRect, group_mode: bool) -> Option<(u64, bool)> {
    for layer in layers.iter().rev() {
        if !layer_covers_point(layer, x, y) {
            continue;
        }
        if let LayerKind::Group { children, .. } = &layer.kind {
            if let Some((hit, locked)) = pick_in_stack(children, x, y, doc_bounds, group_mode) {
                let id = if group_mode { layer.id } else { hit };
                return Some((id, locked || layer.locked || (group_mode && any_descendant_locked(layer))));
            }
        } else if layer_hits_point(layer, x, y, doc_bounds) {
            return Some((layer.id, layer.locked));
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
    let toggle = args.get("toggle").and_then(Value::as_bool).unwrap_or(false);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let bounds = PixelRect::from_size(doc.size);
    let candidate = bounds
        .contains_point(x, y)
        .then(|| pick_in_stack(&doc.layers, x, y, bounds, target == MoveAutoTarget::Group))
        .flatten();
    let hit = candidate.and_then(|(id, locked)| (!locked).then_some(id));
    if select && let Some(id) = hit {
        if toggle {
            let mut sel = doc.move_layer_ids().to_vec();
            if let Some(pos) = sel.iter().position(|&x| x == id) {
                if sel.len() > 1 {
                    sel.remove(pos);
                }
            } else {
                sel.insert(0, id);
            }
            doc.active_layer_id = sel.first().copied();
            doc.move_layer_selection = if sel.len() > 1 { sel } else { Vec::new() };
            doc.set_edit_target(LayerEditTarget::Content);
        } else if !doc.move_layer_ids().contains(&id) {
            doc.move_layer_selection.clear();
            doc.active_layer_id = Some(id);
            doc.set_edit_target(LayerEditTarget::Content);
        }
    }
    Ok(json!({
        "layer_id": hit,
        "selected": select && hit.is_some(),
        "selected_ids": doc.move_layer_ids(),
        "blocked": candidate.is_some_and(|(_, locked)| locked),
    }))
}

fn collect_marquee_layers(layers: &[LayerNode], rect: PixelRect, groups: bool, ids: &mut Vec<u64>) {
    for layer in layers.iter().rev().filter(|layer| layer.visible && layer.opacity > 0.0 && !layer.locked) {
        if let LayerKind::Group { children, .. } = &layer.kind
            && !groups
        {
            collect_marquee_layers(children, rect, false, ids);
        } else if !any_descendant_locked(layer)
            && layer_content_bounds(layer, false).is_some_and(|bounds| !bounds.intersect(&rect).is_empty())
        {
            ids.push(layer.id);
        }
    }
}

pub fn handle_layer_select_rect(session: &mut Session, args: &Value) -> Result<Value> {
    let rect = crate::selection_handlers::parse_rect_arg(args, "painter.layer.selectRect")?;
    let add = args.get("add").and_then(Value::as_bool).unwrap_or(false);
    let groups = session.slot::<PainterState>()?.move_auto_target == MoveAutoTarget::Group;
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let mut ids = if add { doc.move_layer_ids().to_vec() } else { Vec::new() };
    let mut newly_hit = Vec::new();
    collect_marquee_layers(&doc.layers, rect.intersect(&PixelRect::from_size(doc.size)), groups, &mut newly_hit);
    for id in newly_hit {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if let Some(&id) = ids.first() {
        doc.active_layer_id = Some(id);
        doc.set_edit_target(LayerEditTarget::Content);
    }
    doc.move_layer_selection = if ids.len() > 1 { ids } else { Vec::new() };
    Ok(json!({ "layer_ids": doc.move_layer_ids() }))
}

impl AlignMode {
    fn offset(self, bbox: PixelRect, target: PixelRect) -> (i32, i32) {
        match self {
            Self::Left => (target.x0 - bbox.x0, 0),
            Self::CenterX => (center(target.x0, target.x1) - center(bbox.x0, bbox.x1), 0),
            Self::Right => (target.x1 - bbox.x1, 0),
            Self::Top => (0, target.y0 - bbox.y0),
            Self::CenterY => (0, center(target.y0, target.y1) - center(bbox.y0, bbox.y1)),
            Self::Bottom => (0, target.y1 - bbox.y1),
            Self::DistributeX | Self::DistributeY => (0, 0),
        }
    }
}

fn center(start: i32, end: i32) -> i32 {
    start.midpoint(end)
}

fn arrange_offsets(
    mode: AlignMode,
    mut layers: Vec<(u64, PixelRect)>,
    target: PixelRect,
) -> Result<Vec<(u64, i32, i32)>> {
    let horizontal = match mode {
        AlignMode::DistributeX => true,
        AlignMode::DistributeY => false,
        _ => {
            return Ok(layers
                .into_iter()
                .map(|(id, b)| {
                    let (dx, dy) = mode.offset(b, target);
                    (id, dx, dy)
                })
                .collect());
        }
    };
    if layers.len() < 2 {
        return Err(EngineError::Failed("select at least two nonempty layers to distribute".into()));
    }
    let axis = |rect: PixelRect| if horizontal { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
    layers.sort_by_key(|&(_, bounds)| {
        let (start, end) = axis(bounds);
        center(start, end)
    });
    let (target_start, target_end) = axis(target);
    let total_extent: f64 = layers
        .iter()
        .map(|&(_, b)| {
            let (start, end) = axis(b);
            f64::from(end) - f64::from(start)
        })
        .sum();
    let gap = (f64::from(target_end) - f64::from(target_start) - total_extent) / (layers.len() - 1) as f64;
    let mut next = f64::from(target_start);
    Ok(layers
        .into_iter()
        .map(|(id, bounds)| {
            let (start, end) = axis(bounds);
            let delta = (next - f64::from(start)).round() as i32;
            next += f64::from(end) - f64::from(start) + gap;
            if horizontal { (id, delta, 0) } else { (id, 0, delta) }
        })
        .collect())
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
    let target = doc.selection.as_ref().and_then(SelectionMask::bounds).unwrap_or(canvas);
    let mask_only = doc.edit_target == LayerEditTarget::Mask;
    let dpi = doc.dpi;
    let primary = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
    let mut layers = Vec::new();
    for &id in doc.move_layer_ids() {
        let Some(layer) = doc.layer(id) else {
            continue;
        };
        if any_descendant_locked(layer) {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        if let Some(bounds) = layer_content_bounds(layer, mask_only && layer.mask.is_some()) {
            layers.push((id, bounds));
        }
    }

    let offsets = arrange_offsets(mode, layers, target)?;
    let mut primary_delta = (0, 0);
    let mut changed = false;
    for &(id, dx, dy) in &offsets {
        if id == primary {
            primary_delta = (dx, dy);
        }
        if (dx, dy) != (0, 0)
            && let Some(layer) = doc.layer_mut(id)
        {
            let kind = layer.kind.clone();
            let mask = layer.mask.clone();
            translate_layer_from_base(
                layer,
                &kind,
                mask.as_ref(),
                mask_only && mask.is_some(),
                f64::from(dx),
                f64::from(dy),
                canvas,
                dpi,
                fonts_loaded,
            );
            changed = true;
        }
    }
    if changed {
        doc.touch();
    }
    Ok(json!({ "layer_id": primary, "dx": primary_delta.0, "dy": primary_delta.1, "offsets": offsets }))
}

/// Computes the normalized bounding box of selected Move targets.
pub fn active_layer_bounds_uv(doc: &PainterDocument) -> Option<[f32; 4]> {
    let bbox = doc
        .move_layer_ids()
        .iter()
        .filter_map(|&id| {
            let layer = doc.layer(id)?;
            let mask_only = doc.edit_target == LayerEditTarget::Mask && layer.mask.is_some();
            layer_content_bounds(layer, mask_only)
        })
        .reduce(|a, b| a.union(&b))?;
    Some(layer_bounds_uv(doc, bbox))
}

pub fn layer_bounds_uv(doc: &PainterDocument, bbox: PixelRect) -> [f32; 4] {
    let w = doc.size.width.max(1) as f32;
    let h = doc.size.height.max(1) as f32;
    [bbox.x0 as f32 / w, bbox.y0 as f32 / h, bbox.x1 as f32 / w, bbox.y1 as f32 / h]
}
