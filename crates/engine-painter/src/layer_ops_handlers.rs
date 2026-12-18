//! Command handlers for full layer management (`L2`, zero GUI):
//! duplicate, merge down/visible, flatten, group/ungroup, lock layer/alpha, and reorder/reparent.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerLabelColor, PainterDocumentSlot};
use crate::layer_ops::{
    MovePosition, ReorderAction, add_empty_group, duplicate_layer, flatten_image, group_layers, merge_down,
    merge_visible, move_layer_relative, rename_layer, reorder_layer, set_all_groups_expanded, set_layer_expanded,
    set_layer_label_color, set_layer_lock, set_layer_lock_alpha, ungroup_layer,
};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn resolve_target_id(args: &Value, active_id: Option<u64>) -> Result<u64> {
    args.get("id").and_then(Value::as_u64).or(active_id).ok_or_else(|| EngineError::Failed("no layer selected".into()))
}

pub fn handle_layer_duplicate(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    if let Some(id) = args.get("id").and_then(Value::as_u64) {
        let new_id = duplicate_layer(doc, id).map_err(EngineError::Failed)?;
        return Ok(json!({ "layer_id": new_id, "source_id": id, "layer_count": doc.layers.len() }));
    }
    let sel = doc.move_layer_ids().to_vec();
    if sel.len() <= 1 {
        let id = resolve_target_id(args, doc.active_layer_id)?;
        let new_id = duplicate_layer(doc, id).map_err(EngineError::Failed)?;
        return Ok(json!({ "layer_id": new_id, "source_id": id, "layer_count": doc.layers.len() }));
    }
    let mut new_ids = Vec::with_capacity(sel.len());
    for &id in &sel {
        if let Ok(nid) = duplicate_layer(doc, id) {
            new_ids.push(nid);
        }
    }
    if new_ids.is_empty() {
        return Err(EngineError::Failed("no layers duplicated".into()));
    }
    doc.active_layer_id = new_ids.first().copied();
    doc.move_layer_selection = new_ids.clone();
    Ok(json!({ "layer_id": new_ids[0], "layer_ids": new_ids, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_merge_down(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let merged_id = merge_down(doc, id).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": merged_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_merge_visible(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let merged_id = merge_visible(doc).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": merged_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_flatten_image(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let bg_id = flatten_image(doc);
    Ok(json!({ "layer_id": bg_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_group(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let ids: Vec<u64> = if let Some(arr) = args.get("ids").and_then(Value::as_array) {
        arr.iter().filter_map(Value::as_u64).collect()
    } else if let Some(id) = args.get("id").and_then(Value::as_u64) {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() { vec![resolve_target_id(args, doc.active_layer_id)?] } else { sel }
    };
    let group_id = group_layers(doc, &ids, name).map_err(EngineError::Failed)?;
    doc.move_layer_selection.clear();
    Ok(json!({ "group_id": group_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_ungroup(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let active_id = ungroup_layer(doc, id).map_err(EngineError::Failed)?;
    Ok(json!({ "active_layer_id": active_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_toggle_lock(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() { vec![resolve_target_id(args, doc.active_layer_id)?] } else { sel }
    };
    let primary_id = ids[0];
    let locked = args.get("locked").and_then(Value::as_bool);
    let next = set_layer_lock(doc, primary_id, locked).map_err(EngineError::Failed)?;
    for &id in ids.iter().skip(1) {
        let _ = set_layer_lock(doc, id, Some(next));
    }
    Ok(json!({ "layer_id": primary_id, "layer_ids": ids, "locked": next }))
}

pub fn handle_layer_toggle_lock_alpha(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() { vec![resolve_target_id(args, doc.active_layer_id)?] } else { sel }
    };
    let primary_id = ids[0];
    let lock_alpha = args.get("lock_alpha").and_then(Value::as_bool);
    let next = set_layer_lock_alpha(doc, primary_id, lock_alpha).map_err(EngineError::Failed)?;
    for &id in ids.iter().skip(1) {
        let _ = set_layer_lock_alpha(doc, id, Some(next));
    }
    Ok(json!({ "layer_id": primary_id, "layer_ids": ids, "lock_alpha": next }))
}

pub fn handle_layer_reorder(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let action = if let Some(value) = args.get("drop_at") {
        let (parent_id, index) = value
            .as_u64()
            .and_then(|target| crate::layer_ops::find_parent_and_index(&doc.layers, target))
            .ok_or_else(|| invalid("painter.layer.reorder", "invalid drop target"))?;
        let index = if let Some(above) = args.get("drop_above") {
            let above =
                above.as_bool().ok_or_else(|| invalid("painter.layer.reorder", "drop_above must be boolean"))?;
            let shift = crate::layer_ops::find_parent_and_index(&doc.layers, id)
                .is_some_and(|(parent, i)| parent == parent_id && i < index);
            index - usize::from(shift) + usize::from(above)
        } else {
            index
        };
        ReorderAction::MoveTo { parent_id, index: Some(index) }
    } else {
        parse_reorder_action(args)?
    };
    let moved = reorder_layer(doc, id, action).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": id, "moved": moved }))
}

fn parse_reorder_action(args: &Value) -> Result<ReorderAction> {
    if let Some(dir) = args.get("direction").and_then(Value::as_str) {
        return match dir.trim().to_ascii_lowercase().as_str() {
            "up" | "forward" => Ok(ReorderAction::Up),
            "down" | "backward" => Ok(ReorderAction::Down),
            "top" | "front" => Ok(ReorderAction::Top),
            "bottom" | "back" => Ok(ReorderAction::Bottom),
            "into_group" | "in" => Ok(ReorderAction::IntoGroup(args.get("target_group_id").and_then(Value::as_u64))),
            "out_of_group" | "out" => Ok(ReorderAction::OutOfGroup),
            other => Err(invalid("painter.layer.reorder", format!("unknown reorder direction `{other}`"))),
        };
    }
    if let Some(target_gid) = args.get("target_group_id").and_then(Value::as_u64) {
        return Ok(ReorderAction::IntoGroup(Some(target_gid)));
    }
    if args.get("parent_id").is_some() || args.get("index").is_some() {
        let parent_id = args.get("parent_id").and_then(Value::as_u64);
        let index = args.get("index").and_then(Value::as_u64).map(|v| v as usize);
        return Ok(ReorderAction::MoveTo { parent_id, index });
    }
    Err(invalid("painter.layer.reorder", "missing `direction`, `target_group_id`, or `parent_id`/`index`"))
}

pub fn handle_layer_rename(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.rename", "missing string `name`"))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let saved = rename_layer(doc, id, name).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": id, "name": saved }))
}

pub fn handle_layer_set_expanded(session: &mut Session, args: &Value) -> Result<Value> {
    let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
    let expanded = args.get("expanded").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    if all {
        let next = expanded.unwrap_or(false);
        let count = set_all_groups_expanded(doc, next);
        return Ok(json!({ "all": true, "expanded": next, "count": count }));
    }
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let next = set_layer_expanded(doc, id, expanded).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": id, "expanded": next }))
}

pub fn handle_layer_set_label_color(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("color")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.setLabelColor", "missing string `color`"))?;
    let color = LayerLabelColor::parse(raw)
        .ok_or_else(|| invalid("painter.layer.setLabelColor", format!("unknown label color `{raw}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let saved = set_layer_label_color(doc, id, color).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": id, "color": saved.key() }))
}

pub fn handle_layer_add_group(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let group_id = add_empty_group(doc, name);
    Ok(json!({ "group_id": group_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_move_to(session: &mut Session, args: &Value) -> Result<Value> {
    let target_id = args
        .get("target_id")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("painter.layer.moveTo", "missing integer `target_id`"))?;
    let pos_raw = args
        .get("position")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.moveTo", "missing string `position` (`above`|`below`|`into`)"))?;
    let pos = match pos_raw.trim().to_ascii_lowercase().as_str() {
        "above" | "before" => MovePosition::Above,
        "below" | "after" => MovePosition::Below,
        "into" | "inside" => MovePosition::Into,
        other => return Err(invalid("painter.layer.moveTo", format!("unknown position `{other}`"))),
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let id = resolve_target_id(args, doc.active_layer_id)?;
    let moved = move_layer_relative(doc, id, target_id, pos).map_err(EngineError::Failed)?;
    Ok(json!({ "layer_id": id, "target_id": target_id, "position": pos_raw, "moved": moved }))
}
