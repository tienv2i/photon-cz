//! Command handlers for Alpha/Spot channels CRUD & Save/Load Selection (`L2`, zero GUI).

use std::collections::BTreeMap;
use std::sync::Arc;

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec, Rgba8};
use serde_json::{Value, json};

use crate::alpha_channels::{AlphaChannel, ChannelIndicates, SpotInk, selection_from_composite_luminosity};
use crate::channels::ChannelTarget;
use crate::compose::flatten_document;
use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::mask::{LayerEditTarget, LayerMask};
use crate::selection::{SelectOp, SelectionMask};
use crate::sidebar_ops::ChannelMask;
use crate::surface::{TILE_SIZE, TiledSurface};
use crate::tools::PainterState;

fn invalid(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: cmd.to_string(), message: msg.into() }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

fn parse_rgba_field(v: Option<&Value>) -> Option<Rgba8> {
    let arr = v?.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    let r = arr[0].as_u64()?.min(255) as u8;
    let g = arr[1].as_u64()?.min(255) as u8;
    let b = arr[2].as_u64()?.min(255) as u8;
    let a = arr.get(3).and_then(Value::as_u64).unwrap_or(255).min(255) as u8;
    Some(Rgba8::rgba(r, g, b, a))
}

/// Resolves an alpha channel index from `args` (`"id"`, `"index"`, or active `ChannelTarget::Alpha(idx)`).
pub(crate) fn resolve_alpha_index(doc: &PainterDocument, args: &Value) -> Result<usize> {
    if let Some(id) = args.get("id").and_then(Value::as_u64) {
        return doc
            .alpha_channels
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| EngineError::Failed(format!("alpha channel {id} not found")));
    }
    if let Some(idx) = args.get("index").and_then(Value::as_u64) {
        let i = idx as usize;
        if i < doc.alpha_channels.len() {
            return Ok(i);
        }
        return Err(EngineError::Failed(format!("alpha channel index {i} out of bounds")));
    }
    if let ChannelTarget::Alpha(idx) = doc.channel_target
        && idx < doc.alpha_channels.len()
    {
        return Ok(idx);
    }
    Err(EngineError::Failed("no alpha channel specified or selected".to_string()))
}

fn apply_channel_opts(ch: &mut AlphaChannel, args: &Value, cmd: &str) -> Result<()> {
    if let Some(name) = args.get("name").and_then(Value::as_str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(invalid(cmd, "`name` cannot be empty"));
        }
        ch.name = trimmed.to_string();
    }
    if let Some(color) = parse_rgba_field(args.get("color")) {
        ch.color = color;
    }
    if let Some(op) = args.get("opacity").and_then(Value::as_f64) {
        ch.opacity = (op as f32).clamp(0.0, 1.0);
    }
    if let Some(raw_ind) = args.get("indicates").and_then(Value::as_str) {
        ch.indicates =
            ChannelIndicates::parse(raw_ind).ok_or_else(|| invalid(cmd, format!("unknown indicates `{raw_ind}`")))?;
    }
    if let Some(spot_val) = args.get("spot") {
        if spot_val.is_null() {
            ch.spot = None;
        } else {
            let color = parse_rgba_field(spot_val.get("color")).unwrap_or(ch.color);
            let solidity = spot_val.get("solidity").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
            ch.spot = Some(SpotInk { color, solidity });
        }
    }
    Ok(())
}

/// Targets an alpha channel as solo grayscale preview and disables Quick Mask.
pub fn focus_alpha_channel(doc: &mut PainterDocument, idx: usize) {
    for (i, ch) in doc.alpha_channels.iter_mut().enumerate() {
        ch.visible = i == idx;
    }
    doc.channel_target = ChannelTarget::Alpha(idx);
    doc.channel_mask = ChannelMask { r: false, g: false, b: false, a: false };
    doc.edit_target = LayerEditTarget::Content;
}

fn clear_quick_mask_flag(session: &mut Session) {
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.quick_mask = false;
    }
}

pub fn handle_channels_new(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.channels.new";
    let from_sel = args.get("from_selection").and_then(Value::as_bool).unwrap_or(false);
    let focus = args.get("target").and_then(Value::as_bool).unwrap_or(true);
    let is_spot = args.get("spot").is_some_and(|v| !v.is_null());

    let (id, index, name) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
        let default_name = doc.next_alpha_channel_name(is_spot);
        let id = doc.alloc_alpha_channel_id();
        let indicates = args
            .get("indicates")
            .and_then(Value::as_str)
            .and_then(ChannelIndicates::parse)
            .unwrap_or(ChannelIndicates::MaskedAreas);
        let surface = if from_sel {
            AlphaChannel::mask_from_selection(doc.selection.as_ref(), doc.size, indicates)
        } else {
            LayerMask::hide_all()
        };
        let mut ch = AlphaChannel::new(id, default_name, surface);
        ch.indicates = indicates;
        apply_channel_opts(&mut ch, args, CMD)?;
        let out_name = ch.name.clone();
        doc.alpha_channels.push(ch);
        let idx = doc.alpha_channels.len() - 1;
        if focus {
            focus_alpha_channel(doc, idx);
        }
        doc.touch();
        (id, idx, out_name)
    };
    if focus {
        clear_quick_mask_flag(session);
    }
    Ok(json!({ "id": id, "index": index, "name": name }))
}

pub fn handle_channels_duplicate(session: &mut Session, args: &Value) -> Result<Value> {
    let (id, index, name) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
        let src_idx = resolve_alpha_index(doc, args)?;
        let new_id = doc.alloc_alpha_channel_id();
        let mut copy = doc.alpha_channels[src_idx].clone();
        copy.id = new_id;
        copy.name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("{} copy", copy.name), ToString::to_string);
        let name = copy.name.clone();
        let dst_idx = src_idx + 1;
        doc.alpha_channels.insert(dst_idx, copy);
        doc.touch();
        (new_id, dst_idx, name)
    };
    Ok(json!({ "id": id, "index": index, "name": name }))
}

pub fn handle_channels_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let (removed_id, count) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
        let idx = resolve_alpha_index(doc, args)?;
        let removed = doc.alpha_channels.remove(idx);
        match doc.channel_target {
            ChannelTarget::Alpha(cur) if cur == idx => {
                doc.channel_target = ChannelTarget::Composite;
                doc.channel_mask = ChannelMask::all();
            }
            ChannelTarget::Alpha(cur) if cur > idx => {
                doc.channel_target = ChannelTarget::Alpha(cur - 1);
            }
            _ => {}
        }
        doc.touch();
        (removed.id, doc.alpha_channels.len())
    };
    Ok(json!({ "deleted_id": removed_id, "remaining": count }))
}

pub fn handle_channels_rename(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.channels.rename";
    let name = args.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Err(invalid(CMD, "missing non-empty `name`"));
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let idx = resolve_alpha_index(doc, args)?;
    doc.alpha_channels[idx].name = name.to_string();
    let id = doc.alpha_channels[idx].id;
    doc.touch();
    Ok(json!({ "id": id, "index": idx, "name": name }))
}

pub fn handle_channels_reorder(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.channels.reorder";
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let from = resolve_alpha_index(doc, args)?;
    let to = args.get("to_index").and_then(Value::as_u64).ok_or_else(|| invalid(CMD, "missing `to_index`"))? as usize;
    let clamped_to = to.min(doc.alpha_channels.len().saturating_sub(1));
    if from != clamped_to {
        let ch = doc.alpha_channels.remove(from);
        doc.alpha_channels.insert(clamped_to, ch);
        if let ChannelTarget::Alpha(cur) = doc.channel_target {
            doc.channel_target = if cur == from {
                ChannelTarget::Alpha(clamped_to)
            } else if from < cur && cur <= clamped_to {
                ChannelTarget::Alpha(cur - 1)
            } else if clamped_to <= cur && cur < from {
                ChannelTarget::Alpha(cur + 1)
            } else {
                ChannelTarget::Alpha(cur)
            };
        }
        doc.touch();
    }
    Ok(json!({ "from": from, "to": clamped_to }))
}

pub fn handle_channels_options(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.channels.options";
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let idx = resolve_alpha_index(doc, args)?;
    apply_channel_opts(&mut doc.alpha_channels[idx], args, CMD)?;
    let ch = &doc.alpha_channels[idx];
    let id = ch.id;
    let name = ch.name.clone();
    let indicates = ch.indicates.key();
    let opacity = ch.opacity;
    doc.touch();
    Ok(json!({ "id": id, "index": idx, "name": name, "indicates": indicates, "opacity": opacity }))
}

fn combine_selection_into_alpha(
    existing: &mut AlphaChannel,
    sel: Option<&SelectionMask>,
    doc_size: crate::geom::PixelSize,
    op: SelectOp,
) {
    if matches!(op, SelectOp::Replace) {
        existing.surface = AlphaChannel::mask_from_selection(sel, doc_size, existing.indicates);
        return;
    }
    let incoming = AlphaChannel::mask_from_selection(sel, doc_size, ChannelIndicates::MaskedAreas);
    let w = doc_size.width as i32;
    let h = doc_size.height as i32;
    for y in 0..h {
        for x in 0..w {
            let cur_s = existing.selection_strength(f32::from(existing.surface.raw_byte_at(x, y)) / 255.0);
            let inc_s = f32::from(incoming.raw_byte_at(x, y)) / 255.0;
            let next_s = match op {
                SelectOp::Add => (cur_s + inc_s).clamp(0.0, 1.0),
                SelectOp::Subtract => (cur_s - inc_s).clamp(0.0, 1.0),
                SelectOp::Intersect => cur_s.min(inc_s),
                SelectOp::Replace => inc_s,
            };
            let stored = existing.selection_strength(next_s);
            existing.surface.write_raw_byte(x, y, (stored * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
}

pub fn handle_select_save_to_channel(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let raw_op = args.get("op").and_then(Value::as_str).unwrap_or("new");
    let has_target = args.get("id").is_some() || args.get("index").is_some();

    let (id, index, name) = if raw_op == "new" || !has_target {
        let indicates = args
            .get("indicates")
            .and_then(Value::as_str)
            .and_then(ChannelIndicates::parse)
            .unwrap_or(ChannelIndicates::MaskedAreas);
        let id = doc.alloc_alpha_channel_id();
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| doc.next_alpha_channel_name(false), ToString::to_string);
        let surface = AlphaChannel::mask_from_selection(doc.selection.as_ref(), doc.size, indicates);
        let mut ch = AlphaChannel::new(id, name.clone(), surface);
        ch.indicates = indicates;
        doc.alpha_channels.push(ch);
        (id, doc.alpha_channels.len() - 1, name)
    } else {
        let idx = resolve_alpha_index(doc, args)?;
        let op = SelectOp::parse(Some(raw_op));
        let sel = doc.selection.clone();
        let doc_size = doc.size;
        combine_selection_into_alpha(&mut doc.alpha_channels[idx], sel.as_ref(), doc_size, op);
        (doc.alpha_channels[idx].id, idx, doc.alpha_channels[idx].name.clone())
    };
    doc.touch();
    Ok(json!({ "id": id, "index": index, "name": name }))
}

pub fn handle_select_load_from_channel(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let op = SelectOp::parse(args.get("op").and_then(Value::as_str));
    let invert = args.get("invert").and_then(Value::as_bool).unwrap_or(false);
    let source_str = args.get("source").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase());
    let loaded = match source_str.as_deref() {
        Some("composite" | "rgb" | "gray" | "luminosity") => {
            let flat = flatten_document(doc);
            selection_from_composite_luminosity(&flat, doc.size, invert)
        }
        Some(ch @ ("r" | "g" | "b" | "c" | "m" | "y" | "k")) => {
            let flat = flatten_document(doc);
            crate::alpha_channels::selection_from_color_channel(&flat, doc.size, ch, invert)
        }
        _ => {
            let idx = resolve_alpha_index(doc, args)?;
            doc.alpha_channels[idx].to_selection(doc.size, invert)
        }
    };

    doc.selection = match (doc.selection.take(), loaded) {
        (_, None) if matches!(op, SelectOp::Replace | SelectOp::Intersect) => None,
        (cur, None) => cur,
        (None, Some(new_mask)) => match op {
            SelectOp::Replace | SelectOp::Add => Some(new_mask),
            SelectOp::Subtract | SelectOp::Intersect => None,
        },
        (Some(cur), Some(new_mask)) => {
            let combined = cur.combine(&new_mask, op, doc.size);
            (!combined.is_empty()).then_some(combined)
        }
    };
    doc.touch_selection();
    Ok(json!({ "has_selection": doc.selection.is_some() }))
}

fn selection_from_tiled_alpha(surf: &TiledSurface, size: PixelSize) -> Option<SelectionMask> {
    if size.is_empty() {
        return None;
    }
    let side = TILE_SIZE as i32;
    let doc_w = size.width as i32;
    let doc_h = size.height as i32;
    let mut tiles = BTreeMap::new();
    let mut tight = PixelRect::EMPTY;
    for (&(tx, ty), tile) in surf.tiles() {
        let left = tx * side;
        let top = ty * side;
        if left >= doc_w || top >= doc_h || left + side <= 0 || top + side <= 0 {
            continue;
        }
        let mut buf = vec![0u8; TILE_SIZE * TILE_SIZE];
        let mut any = false;
        let (mut lx0, mut ly0, mut lx1, mut ly1) = (TILE_SIZE, TILE_SIZE, 0usize, 0usize);
        let y_start = (-top).max(0) as usize;
        let y_end = (doc_h - top).min(side) as usize;
        let x_start = (-left).max(0) as usize;
        let x_end = (doc_w - left).min(side) as usize;
        for ly in y_start..y_end {
            for lx in x_start..x_end {
                let a = tile[(ly * TILE_SIZE + lx) * 4 + 3];
                if a == 0 {
                    continue;
                }
                buf[ly * TILE_SIZE + lx] = a;
                any = true;
                lx0 = lx0.min(lx);
                ly0 = ly0.min(ly);
                lx1 = lx1.max(lx);
                ly1 = ly1.max(ly);
            }
        }
        if !any {
            continue;
        }
        tiles.insert((tx, ty), Arc::new(buf));
        tight = tight.union(&PixelRect::new(
            left + lx0 as i32,
            top + ly0 as i32,
            left + lx1 as i32 + 1,
            top + ly1 as i32 + 1,
        ));
    }
    (!tight.is_empty()).then_some(SelectionMask { tiles, bounds: Some(tight), ..Default::default() })
}

fn selection_from_layer_mask(mask: &LayerMask, size: PixelSize) -> Option<SelectionMask> {
    if size.is_empty() {
        return None;
    }
    let side = TILE_SIZE as i32;
    let doc_w = size.width as i32;
    let doc_h = size.height as i32;
    let tx_end = (doc_w + side - 1) / side;
    let ty_end = (doc_h + side - 1) / side;
    let mut tiles = BTreeMap::new();
    let mut tight = PixelRect::EMPTY;
    for ty in 0..ty_end {
        let top = ty * side;
        let y_end = (doc_h - top).min(side) as usize;
        for tx in 0..tx_end {
            let left = tx * side;
            let x_end = (doc_w - left).min(side) as usize;
            let mut buf = vec![0u8; TILE_SIZE * TILE_SIZE];
            let mut any = false;
            let (mut lx0, mut ly0, mut lx1, mut ly1) = (TILE_SIZE, TILE_SIZE, 0usize, 0usize);
            for ly in 0..y_end {
                let wy = top + ly as i32;
                for lx in 0..x_end {
                    let wx = left + lx as i32;
                    let raw = mask.raw_byte_at(wx, wy);
                    let v = if mask.inverted { 255 - raw } else { raw };
                    if v == 0 {
                        continue;
                    }
                    buf[ly * TILE_SIZE + lx] = v;
                    any = true;
                    lx0 = lx0.min(lx);
                    ly0 = ly0.min(ly);
                    lx1 = lx1.max(lx);
                    ly1 = ly1.max(ly);
                }
            }
            if !any {
                continue;
            }
            tiles.insert((tx, ty), Arc::new(buf));
            tight = tight.union(&PixelRect::new(
                left + lx0 as i32,
                top + ly0 as i32,
                left + lx1 as i32 + 1,
                top + ly1 as i32 + 1,
            ));
        }
    }
    (!tight.is_empty()).then_some(SelectionMask { tiles, bounds: Some(tight), ..Default::default() })
}

fn selection_from_layer_node(layer: &LayerNode, size: PixelSize) -> Option<SelectionMask> {
    match &layer.kind {
        LayerKind::Raster(surf) => selection_from_tiled_alpha(surf, size),
        LayerKind::File(f) => selection_from_tiled_alpha(&f.surface, size),
        LayerKind::Clone { .. } => None,
        LayerKind::Vector(v) => selection_from_tiled_alpha(&v.cache, size),
        LayerKind::Text(t) => selection_from_tiled_alpha(&t.cache, size),
        LayerKind::Blend(b) => selection_from_tiled_alpha(&b.cache, size),
        LayerKind::SolidFill { color } => (color.a > 0 && !size.is_empty()).then(|| SelectionMask::select_all(size)),
        LayerKind::GradientFill(_) | LayerKind::Adjustment(_) => {
            (!size.is_empty()).then(|| SelectionMask::select_all(size))
        }
        LayerKind::Group { children, .. } => {
            let mut acc: Option<SelectionMask> = None;
            for child in children {
                if !child.visible {
                    continue;
                }
                if let Some(m) = selection_from_layer_node(child, size) {
                    acc = Some(match acc {
                        Some(cur) => cur.combine(&m, SelectOp::Add, size),
                        None => m,
                    });
                }
            }
            acc
        }
    }
}

pub fn handle_select_from_layer(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| invalid("painter.select.fromLayer", "no target layer"))?;
    let target = args.get("target").and_then(Value::as_str).unwrap_or("content");
    let op = SelectOp::parse(args.get("op").and_then(Value::as_str));
    let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;

    let loaded = if target.eq_ignore_ascii_case("mask") {
        let mask = layer.mask.as_ref().ok_or_else(|| EngineError::Failed(format!("layer {lid} has no mask")))?;
        selection_from_layer_mask(mask, doc.size)
    } else {
        selection_from_layer_node(layer, doc.size)
    };

    doc.selection = match (doc.selection.take(), loaded) {
        (_, None) if matches!(op, SelectOp::Replace | SelectOp::Intersect) => None,
        (cur, None) => cur,
        (None, Some(new_mask)) => match op {
            SelectOp::Replace | SelectOp::Add => Some(new_mask),
            SelectOp::Subtract | SelectOp::Intersect => None,
        },
        (Some(cur), Some(new_mask)) => {
            let combined = cur.combine(&new_mask, op, doc.size);
            (!combined.is_empty()).then_some(combined)
        }
    };
    doc.touch_selection();
    Ok(json!({ "layer_id": lid, "target": target, "has_selection": doc.selection.is_some() }))
}

fn dialog_field(key: &str, label: &str, label_key: &str, kind: DialogFieldKind) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind,
        disabled: false,
    }
}

fn localized_select(options: &[(&str, &str)]) -> DialogFieldKind {
    DialogFieldKind::LocalizedSelect {
        options: options
            .iter()
            .map(|&(value, label)| DialogChoice { value: value.to_string(), label: label.to_string() })
            .collect(),
    }
}

fn indicates_field() -> DialogFieldSpec {
    dialog_field(
        "indicates",
        "Color Indicates",
        "painter.channels.indicates",
        localized_select(&[
            ("masked_areas", "painter.channels.indicates.masked_areas"),
            ("selected_areas", "painter.channels.indicates.selected_areas"),
        ]),
    )
}

pub fn handle_dialog_save_selection(session: &mut Session, _args: &Value) -> Result<Value> {
    let default_name = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(no_doc)?;
        doc.next_alpha_channel_name(false)
    };
    let field_specs = vec![
        dialog_field("name", "Name", "painter.dialog.name", DialogFieldKind::Text),
        dialog_field(
            "op",
            "Operation",
            "painter.channels.op",
            localized_select(&[
                ("new", "painter.channels.op.new"),
                ("replace", "painter.channels.op.replace"),
                ("add", "painter.channels.op.add"),
                ("subtract", "painter.channels.op.subtract"),
                ("intersect", "painter.channels.op.intersect"),
            ]),
        ),
        indicates_field(),
    ];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "save_selection",
            "title": "Save Selection",
            "title_key": "painter.menu.select.save_selection",
            "confirm_command": "painter.select.save_to_channel",
            "fields": { "name": default_name, "op": "new", "indicates": "masked_areas" },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "save_selection" }))
}

pub fn handle_dialog_load_selection(session: &mut Session, _args: &Value) -> Result<Value> {
    let (default_source, max_idx) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(no_doc)?;
        let src = if doc.alpha_channels.is_empty() { "composite" } else { "channel" };
        (src, doc.alpha_channels.len().saturating_sub(1) as f64)
    };
    let field_specs = vec![
        dialog_field(
            "source",
            "Source",
            "painter.channels.source",
            localized_select(&[
                ("channel", "painter.channels.source.channel"),
                ("composite", "painter.channels.source.composite"),
            ]),
        ),
        dialog_field(
            "index",
            "Channel Index",
            "painter.channels.index",
            DialogFieldKind::Number { min: 0.0, max: max_idx, step: 1.0 },
        ),
        dialog_field(
            "op",
            "Operation",
            "painter.channels.op",
            localized_select(&[
                ("replace", "painter.select.op.replace"),
                ("add", "painter.select.op.add"),
                ("subtract", "painter.select.op.subtract"),
                ("intersect", "painter.select.op.intersect"),
            ]),
        ),
        dialog_field("invert", "Invert", "painter.channels.invert", DialogFieldKind::Toggle),
    ];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "load_selection",
            "title": "Load Selection",
            "title_key": "painter.menu.select.load_selection",
            "confirm_command": "painter.select.load_from_channel",
            "fields": { "source": default_source, "index": 0, "op": "replace", "invert": false },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "load_selection" }))
}

pub fn handle_dialog_channel_options(session: &mut Session, args: &Value) -> Result<Value> {
    let (id, name, opacity, indicates) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(no_doc)?;
        let idx = resolve_alpha_index(doc, args)?;
        let ch = &doc.alpha_channels[idx];
        (ch.id, ch.name.clone(), f64::from(ch.opacity), ch.indicates.key().to_string())
    };
    let field_specs = vec![
        dialog_field("name", "Name", "painter.dialog.name", DialogFieldKind::Text),
        dialog_field(
            "opacity",
            "Opacity",
            "painter.layers.opacity_label",
            DialogFieldKind::Number { min: 0.0, max: 1.0, step: 0.05 },
        ),
        indicates_field(),
    ];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "channel_options",
            "title": "Channel Options",
            "title_key": "painter.channels.options",
            "confirm_command": "painter.channels.options",
            "fields": { "id": id, "name": name, "opacity": opacity, "indicates": indicates },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "channel_options", "id": id }))
}

#[cfg(test)]
mod select_from_layer_tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    use crate::doc::PainterDocumentSlot;

    #[test]
    fn select_from_layer_loads_vector_alpha_and_mask_with_boolean_ops() {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        assert!(
            session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 }))).is_ok()
        );
        let shape = session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "x0": 20.0, "y0": 20.0, "x1": 80.0, "y1": 80.0 }),
        ));
        assert!(shape.is_ok());
        let lid = shape.ok().and_then(|o| o.data.get("layer_id").and_then(serde_json::Value::as_u64));
        assert!(lid.is_some());

        // Select from vector layer alpha
        let sel = session.execute(CommandInvocation::new(
            "painter.select.fromLayer",
            json!({ "id": lid, "target": "content", "op": "replace" }),
        ));
        assert!(sel.is_ok(), "select.fromLayer content failed: {sel:?}");
        let (inside, outside) = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|s| s.active_doc())
            .and_then(|d| d.selection.as_ref())
            .map_or((0, 0), |m| (m.byte_at(50, 50), m.byte_at(5, 5)));
        assert!(inside > 200, "inside shape must be selected, got {inside}");
        assert_eq!(outside, 0, "outside shape must not be selected");

        // Attach a hide_all mask, then select from mask -> empty selection
        assert!(
            session
                .execute(CommandInvocation::new("painter.mask.add", json!({ "id": lid, "mode": "hide_all" })))
                .is_ok()
        );
        let mask_sel = session.execute(CommandInvocation::new(
            "painter.select.fromLayer",
            json!({ "id": lid, "target": "mask", "op": "replace" }),
        ));
        assert!(mask_sel.is_ok());
        assert_eq!(
            session.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc()).map(|d| d.selection.is_some()),
            Some(false)
        );
    }
}
