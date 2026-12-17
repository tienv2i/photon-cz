//! Live Vector Blend command handlers (`L2`, zero GUI).
//!
//! Commands:
//! - `painter.path.blend` (Make Live `LayerKind::Blend` from `>= 2` vector layers or subpaths)
//! - `painter.path.blend.options` (Update `BlendSpec` on active Live Blend)
//! - `painter.path.blend.expand` (Expand Live Blend into editable `LayerKind::Group` of vectors)
//! - `painter.path.blend.release` (Release key vector layers and optional custom spine)
//! - `painter.path.blend.replaceSpine` (Replace Blend spine with another selected vector path)
//! - `painter.path.blend.reverseSpine` (Reverse key order and spine direction)
//! - `painter.path.blend.reverseFrontToBack` (Reverse stacking Z-order of blend steps)
//! - `painter.dialog.path.blend` (Open Blend Options / Make dialog)

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::blend_eval::reverse_vector_path;
use crate::blend_spec::{BlendEase, BlendEaseType, BlendLayerData, BlendOrientation, BlendSpacing, BlendSpec};
use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::shapes::{VectorLayerData, VectorPath};
use crate::vector_ops::{collect_target_vector_ids, remove_layers_by_ids_rec};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn parse_u32_param(args: &Value, key: &str) -> Option<u32> {
    args.get(key).and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round().max(0.0) as u64))).map(|v| v as u32)
}

fn parse_f64_param(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn parse_spec_updates(command: &str, args: &Value, base: &BlendSpec) -> Result<BlendSpec> {
    let mut spec = base.clone();
    if let Some(mode) = args.get("spacing").and_then(Value::as_str) {
        spec.spacing = match mode {
            "smooth" | "smoothColor" => BlendSpacing::SmoothColor,
            "distance" => {
                let d = parse_f64_param(args, "distance").unwrap_or(10.0);
                if d <= 0.0 {
                    return Err(invalid(command, "`distance` must be > 0"));
                }
                BlendSpacing::Distance(d)
            }
            "steps" => {
                let n = parse_u32_param(args, "steps").unwrap_or(5);
                if !(1..=1000).contains(&n) {
                    return Err(invalid(command, "`steps` must be in 1..=1000"));
                }
                BlendSpacing::Steps(n)
            }
            other => return Err(invalid(command, format!("unknown spacing mode `{other}`"))),
        };
    } else if let Some(n) = parse_u32_param(args, "steps") {
        if !(1..=1000).contains(&n) {
            return Err(invalid(command, "`steps` must be in 1..=1000"));
        }
        spec.spacing = BlendSpacing::Steps(n);
    } else if let Some(d) = parse_f64_param(args, "distance") {
        if d <= 0.0 {
            return Err(invalid(command, "`distance` must be > 0"));
        }
        spec.spacing = BlendSpacing::Distance(d);
    }

    if let Some(orient) = args.get("orientation").and_then(Value::as_str) {
        spec.orientation = BlendOrientation::from_id(orient);
    }
    if let Some(et) = args.get("easing_type").or_else(|| args.get("easingType")).and_then(Value::as_str) {
        spec.ease.kind = BlendEaseType::from_id(et);
    }
    if let Some(r) = parse_f64_param(args, "ramp") {
        // Accept both 0..=1 and 0..=100 percentage input.
        spec.ease.ramp = if r > 1.0 { (r / 100.0).clamp(0.0, 1.0) } else { r.clamp(0.0, 1.0) };
    }
    if let Some(cs) = parse_f64_param(args, "color_shift").or_else(|| parse_f64_param(args, "colorShift")) {
        spec.color_shift = cs.clamp(-100.0, 100.0);
    }
    if let Some(ns) = args.get("no_spine").or_else(|| args.get("noSpine")).and_then(Value::as_bool) {
        spec.no_spine = ns;
    }
    Ok(spec)
}

fn replace_layer_in_tree_rec(layers: &mut [LayerNode], target_id: u64, node: LayerNode) -> bool {
    if let Some(pos) = layers.iter().position(|l| l.id == target_id) {
        layers[pos] = node;
        return true;
    }
    for layer in layers.iter_mut() {
        if let LayerKind::Group { children, .. } = &mut layer.kind
            && replace_layer_in_tree_rec(children, target_id, node.clone())
        {
            return true;
        }
    }
    false
}

fn replace_layer_with_many_rec(layers: &mut Vec<LayerNode>, target_id: u64, replacement: Vec<LayerNode>) -> bool {
    if let Some(pos) = layers.iter().position(|l| l.id == target_id) {
        layers.splice(pos..=pos, replacement);
        return true;
    }
    for layer in layers.iter_mut() {
        if let LayerKind::Group { children, .. } = &mut layer.kind
            && replace_layer_with_many_rec(children, target_id, replacement.clone())
        {
            return true;
        }
    }
    false
}

fn blend_label(spec: &BlendSpec) -> String {
    match spec.spacing {
        BlendSpacing::SmoothColor => "Blend (Smooth)".to_string(),
        BlendSpacing::Steps(n) => format!("Blend ({n})"),
        BlendSpacing::Distance(d) => format!("Blend ({d:.0}px)"),
    }
}

/// Returns true if the active document's active layer is a Live [`LayerKind::Blend`].
pub fn has_active_blend(doc: &PainterDocument) -> bool {
    doc.active_layer().is_some_and(|l| matches!(l.kind, LayerKind::Blend(_)))
}

/// Returns true if `Replace Spine` can run (1 Blend + 1 Vector layer selected).
pub fn can_replace_spine(doc: &PainterDocument) -> bool {
    find_blend_and_spine_ids(doc).is_some()
}

fn find_blend_and_spine_ids(doc: &PainterDocument) -> Option<(u64, u64)> {
    let mut ids = Vec::new();
    if let Some(aid) = doc.active_layer_id {
        ids.push(aid);
    }
    for &id in &doc.move_layer_selection {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut blend_id = None;
    let mut vector_id = None;
    for id in ids {
        let Some(layer) = doc.layer(id) else { continue };
        match &layer.kind {
            LayerKind::Blend(_) if blend_id.is_none() => blend_id = Some(id),
            LayerKind::Vector(v) if vector_id.is_none() && !v.path.subpaths.is_empty() => vector_id = Some(id),
            _ => {}
        }
    }
    Some((blend_id?, vector_id?))
}

/// Creates a Live [`LayerKind::Blend`] from `>= 2` selected vector layers (or `>= 2` subpaths).
pub fn handle_path_blend(session: &mut Session, args: &Value) -> Result<Value> {
    let default_spec = BlendSpec { spacing: BlendSpacing::Steps(5), ..BlendSpec::default() };
    let spec = parse_spec_updates("painter.path.blend", args, &default_spec)?;

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let ids = collect_target_vector_ids(doc);
    if ids.is_empty() {
        return Err(EngineError::Failed("no vector layer selected".to_string()));
    }

    let (anchor_id, remove_extra, keys): (u64, Vec<u64>, Vec<LayerNode>) = if ids.len() >= 2 {
        let mut key_nodes = Vec::with_capacity(ids.len());
        for &id in &ids {
            let layer = doc.layer(id).ok_or_else(|| EngineError::Failed("vector layer not found".to_string()))?;
            if !matches!(layer.kind, LayerKind::Vector(_)) {
                return Err(EngineError::Failed("blend inputs must be vector layers".to_string()));
            }
            key_nodes.push(layer.clone());
        }
        (ids[0], ids[1..].to_vec(), key_nodes)
    } else {
        let lid = ids[0];
        let LayerKind::Vector(v) =
            &doc.layer(lid).ok_or_else(|| EngineError::Failed("vector layer not found".to_string()))?.kind
        else {
            return Err(EngineError::Failed("layer is not a vector layer".to_string()));
        };
        if v.path.subpaths.len() < 2 {
            return Err(EngineError::Failed("need at least 2 vector layers or subpaths to blend".to_string()));
        }
        let subpaths = v.path.subpaths.clone();
        let fill = v.fill_color;
        let stroke = v.stroke;
        let fill_rule = v.path.fill_rule;
        let mut key_nodes = Vec::with_capacity(subpaths.len());
        for (i, sub) in subpaths.into_iter().enumerate() {
            let kid = doc.alloc_layer_id();
            let data = VectorLayerData::new(
                VectorPath { subpaths: vec![sub], fill_rule, inverted: false },
                fill,
                stroke,
                bounds,
            );
            key_nodes.push(LayerNode::new(kid, format!("Blend Key {}", i + 1), LayerKind::Vector(data)));
        }
        (lid, Vec::new(), key_nodes)
    };

    let blend_data = BlendLayerData::new(keys, spec.clone(), bounds);
    let step_layers = blend_data.evaluate_steps(bounds).len();
    let blend_id = doc.alloc_layer_id();
    let blend_node = LayerNode::new(blend_id, blend_label(&spec), LayerKind::Blend(Box::new(blend_data)));

    if !remove_extra.is_empty() {
        remove_layers_by_ids_rec(&mut doc.layers, &remove_extra);
    }
    if !replace_layer_in_tree_rec(&mut doc.layers, anchor_id, blend_node) {
        return Err(EngineError::Failed("failed to place blend layer in tree".to_string()));
    }
    doc.active_layer_id = Some(blend_id);
    doc.move_layer_selection.clear();
    doc.touch();
    Ok(json!({
        "blend_id": blend_id,
        "group_id": blend_id,
        "spacing": spec.spacing.mode_id(),
        "layers": step_layers,
    }))
}

/// Updates [`BlendSpec`] on the active Live Blend layer and rebuilds its cache.
pub fn handle_path_blend_options(session: &mut Session, args: &Value) -> Result<Value> {
    let preview_snap = session.slot_mut::<crate::tools::PainterState>()?.active_blend_preview.take();
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let doc_id = doc.id;
    let bounds = PixelRect::from_size(doc.size);
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer_mut(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Blend(blend) = &mut layer.kind else {
        return Err(EngineError::Failed("active layer is not a Blend layer".to_string()));
    };
    if let Some((snap_doc, snap_lid, orig_name, orig_spec)) = preview_snap
        && snap_doc == doc_id
        && snap_lid == active_id
    {
        layer.name = orig_name;
        blend.spec = orig_spec;
    }
    let next_spec = parse_spec_updates("painter.path.blend.options", args, &blend.spec)?;
    blend.spec = next_spec.clone();
    blend.rebuild_cache(bounds);
    layer.name = blend_label(&blend.spec);
    let step_layers = blend.evaluate_steps(bounds).len();
    doc.touch();
    Ok(json!({
        "blend_id": active_id,
        "spacing": next_spec.spacing.mode_id(),
        "orientation": next_spec.orientation.id(),
        "layers": step_layers,
    }))
}

/// Non-undoable live preview of `Blend Options` from the saved pre-dialog snapshot.
pub fn handle_path_blend_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let Some((doc_id, lid, _orig_name, orig_spec)) =
        session.slot::<crate::tools::PainterState>()?.active_blend_preview.clone()
    else {
        return Ok(json!({ "previewed": false }));
    };
    let Ok(next_spec) = parse_spec_updates("painter.path.blend.preview", args, &orig_spec) else {
        return Ok(json!({ "previewed": false }));
    };
    let dirty_info = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let Some(doc) = slot.active_doc_mut().filter(|d| d.id == doc_id) else {
            return Ok(json!({ "previewed": false }));
        };
        let bounds = PixelRect::from_size(doc.size);
        let Some(layer) = doc.layer_mut(lid) else {
            return Ok(json!({ "previewed": false }));
        };
        let LayerKind::Blend(blend) = &mut layer.kind else {
            return Ok(json!({ "previewed": false }));
        };
        blend.spec = next_spec;
        blend.rebuild_cache(bounds);
        layer.name = blend_label(&blend.spec);
        doc.touch();
        (doc.id, doc.revision, bounds)
    };
    session.slot_mut::<crate::tools::PainterState>()?.record_dirty(dirty_info.0, dirty_info.1, Some(dirty_info.2));
    Ok(json!({ "previewed": true, "layer_id": lid }))
}

/// Restores pre-dialog [`BlendSpec`] when canceling the `Blend Options` dialog.
pub fn handle_path_blend_cancel_preview(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some((doc_id, lid, orig_name, orig_spec)) =
        session.slot_mut::<crate::tools::PainterState>()?.active_blend_preview.take()
    else {
        return Ok(json!({ "restored": false }));
    };
    let dirty_info = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let Some(doc) = slot.active_doc_mut().filter(|d| d.id == doc_id) else {
            return Ok(json!({ "restored": false }));
        };
        let bounds = PixelRect::from_size(doc.size);
        let Some(layer) = doc.layer_mut(lid) else {
            return Ok(json!({ "restored": false }));
        };
        let LayerKind::Blend(blend) = &mut layer.kind else {
            return Ok(json!({ "restored": false }));
        };
        blend.spec = orig_spec;
        blend.rebuild_cache(bounds);
        layer.name = orig_name;
        doc.touch();
        (doc.id, doc.revision, bounds)
    };
    session.slot_mut::<crate::tools::PainterState>()?.record_dirty(dirty_info.0, dirty_info.1, Some(dirty_info.2));
    Ok(json!({ "restored": true, "layer_id": lid }))
}

/// Expands the active Live Blend into a `LayerKind::Group` of editable `LayerKind::Vector` layers.
pub fn handle_path_blend_expand(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let (name, steps) = {
        let layer = doc.layer(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        let LayerKind::Blend(blend) = &layer.kind else {
            return Err(EngineError::Failed("active layer is not a Blend layer".to_string()));
        };
        (layer.name.clone(), blend.evaluate_steps(bounds))
    };
    let mut children = Vec::with_capacity(steps.len());
    for (step_name, data) in steps {
        let id = doc.alloc_layer_id();
        children.push(LayerNode::new(id, step_name, LayerKind::Vector(data)));
    }
    let count = children.len();
    let group_id = doc.alloc_layer_id();
    let group = LayerNode::new(group_id, name, LayerKind::Group { children, pass_through: true, vector_layer: false });
    if !replace_layer_in_tree_rec(&mut doc.layers, active_id, group) {
        return Err(EngineError::Failed("failed to replace blend with expanded group".to_string()));
    }
    doc.active_layer_id = Some(group_id);
    doc.touch();
    Ok(json!({ "group_id": group_id, "layers": count }))
}

/// Releases the active Live Blend back into its original key vector layers (plus custom spine if any).
pub fn handle_path_blend_release(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let (mut released, custom_spine) = {
        let layer = doc.layer(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        let LayerKind::Blend(blend) = &layer.kind else {
            return Err(EngineError::Failed("active layer is not a Blend layer".to_string()));
        };
        (blend.keys.clone(), blend.spec.spine.clone())
    };
    if let Some(spine_path) = custom_spine {
        let sid = doc.alloc_layer_id();
        let data = VectorLayerData::new(spine_path, None, None, bounds);
        released.push(LayerNode::new(sid, "Blend Spine".to_string(), LayerKind::Vector(data)));
    }
    let first_id = released.first().map(|l| l.id);
    let count = released.len();
    if !replace_layer_with_many_rec(&mut doc.layers, active_id, released) {
        return Err(EngineError::Failed("failed to release blend layers".to_string()));
    }
    doc.active_layer_id = first_id;
    doc.move_layer_selection.clear();
    doc.touch();
    Ok(json!({ "released": count, "active_layer_id": first_id }))
}

/// Replaces the spine of a selected Live Blend with another selected Vector layer's path.
pub fn handle_path_blend_replace_spine(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let (blend_id, spine_layer_id) = find_blend_and_spine_ids(doc)
        .ok_or_else(|| EngineError::Failed("select one Blend layer and one Vector path layer".to_string()))?;
    let spine_path = match &doc
        .layer(spine_layer_id)
        .ok_or_else(|| EngineError::Failed("spine layer not found".to_string()))?
        .kind
    {
        LayerKind::Vector(v) => v.path.clone(),
        _ => return Err(EngineError::Failed("spine source is not a Vector layer".to_string())),
    };
    remove_layers_by_ids_rec(&mut doc.layers, &[spine_layer_id]);
    let layer = doc.layer_mut(blend_id).ok_or_else(|| EngineError::Failed("blend layer not found".to_string()))?;
    let LayerKind::Blend(blend) = &mut layer.kind else {
        return Err(EngineError::Failed("target is not a Blend layer".to_string()));
    };
    blend.spec.spine = Some(spine_path);
    blend.spec.no_spine = false;
    blend.rebuild_cache(bounds);
    doc.active_layer_id = Some(blend_id);
    doc.move_layer_selection.clear();
    doc.touch();
    Ok(json!({ "blend_id": blend_id, "replaced_spine": true }))
}

/// Reverses key order and custom spine direction on the active Live Blend.
pub fn handle_path_blend_reverse_spine(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer_mut(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Blend(blend) = &mut layer.kind else {
        return Err(EngineError::Failed("active layer is not a Blend layer".to_string()));
    };
    if blend.spec.no_spine {
        return Err(EngineError::Failed("blend has no spine to reverse".to_string()));
    }
    blend.keys.reverse();
    blend.spec.starts.reverse();
    if let Some(spine) = &mut blend.spec.spine {
        reverse_vector_path(spine);
    }
    blend.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "blend_id": active_id, "reversed_spine": true }))
}

/// Reverses front-to-back stacking order of the active Live Blend's generated steps.
pub fn handle_path_blend_reverse_stack(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer_mut(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Blend(blend) = &mut layer.kind else {
        return Err(EngineError::Failed("active layer is not a Blend layer".to_string()));
    };
    blend.spec.reverse_stack = !blend.spec.reverse_stack;
    let reversed = blend.spec.reverse_stack;
    blend.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "blend_id": active_id, "reverse_stack": reversed }))
}

/// Opens the Blend Options dialog (updates active Live Blend or creates a new Live Blend).
pub fn handle_dialog_path_blend(session: &mut Session, _args: &Value) -> Result<Value> {
    let (is_edit, spec, preview_snap) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        match slot.active_doc().and_then(|d| d.active_layer().map(|l| (d.id, l))) {
            Some((doc_id, layer)) if matches!(layer.kind, LayerKind::Blend(_)) => {
                let LayerKind::Blend(b) = &layer.kind else {
                    return Err(EngineError::Failed("unreachable blend match".to_string()));
                };
                (true, b.spec.clone(), Some((doc_id, layer.id, layer.name.clone(), b.spec.clone())))
            }
            _ => (
                false,
                BlendSpec { spacing: BlendSpacing::Steps(5), ease: BlendEase::default(), ..BlendSpec::default() },
                None,
            ),
        }
    };
    session.slot_mut::<crate::tools::PainterState>()?.active_blend_preview = preview_snap;
    let (steps_val, dist_val) = match spec.spacing {
        BlendSpacing::Steps(n) => (f64::from(n), 10.0),
        BlendSpacing::Distance(d) => (5.0, d),
        BlendSpacing::SmoothColor => (5.0, 10.0),
    };
    let opt = |val: &str, key: &str| DialogChoice { value: val.to_string(), label: key.to_string() };
    let field_specs = vec![
        DialogFieldSpec {
            key: "spacing".to_string(),
            label: "Spacing".to_string(),
            label_key: Some("painter.dialog.path.blend_spacing".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    opt("smooth", "painter.dialog.path.blend_spacing_smooth"),
                    opt("steps", "painter.dialog.path.blend_spacing_steps"),
                    opt("distance", "painter.dialog.path.blend_spacing_distance"),
                ],
            },
            disabled: false,
        },
        DialogFieldSpec {
            key: "steps".to_string(),
            label: "Steps".to_string(),
            label_key: Some("painter.dialog.path.blend_steps".to_string()),
            kind: DialogFieldKind::Number { min: 1.0, max: 1000.0, step: 1.0 },
            disabled: false,
        },
        DialogFieldSpec {
            key: "distance".to_string(),
            label: "Distance (px)".to_string(),
            label_key: Some("painter.dialog.path.blend_distance".to_string()),
            kind: DialogFieldKind::Number { min: 1.0, max: 500.0, step: 1.0 },
            disabled: false,
        },
        DialogFieldSpec {
            key: "orientation".to_string(),
            label: "Orientation".to_string(),
            label_key: Some("painter.dialog.path.blend_orientation".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    opt("page", "painter.dialog.path.blend_orient_page"),
                    opt("path", "painter.dialog.path.blend_orient_path"),
                ],
            },
            disabled: false,
        },
        DialogFieldSpec {
            key: "easing_type".to_string(),
            label: "Easing".to_string(),
            label_key: Some("painter.dialog.path.blend_easing".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    opt("easeIn", "painter.dialog.path.blend_ease_in"),
                    opt("easeOut", "painter.dialog.path.blend_ease_out"),
                    opt("easeInOut", "painter.dialog.path.blend_ease_in_out"),
                    opt("easeOutIn", "painter.dialog.path.blend_ease_out_in"),
                ],
            },
            disabled: false,
        },
        DialogFieldSpec {
            key: "ramp".to_string(),
            label: "Ramp (%)".to_string(),
            label_key: Some("painter.dialog.path.blend_ramp".to_string()),
            kind: DialogFieldKind::Number { min: 0.0, max: 100.0, step: 5.0 },
            disabled: false,
        },
        DialogFieldSpec {
            key: "color_shift".to_string(),
            label: "Color Shift".to_string(),
            label_key: Some("painter.dialog.path.blend_color_shift".to_string()),
            kind: DialogFieldKind::Number { min: -100.0, max: 100.0, step: 5.0 },
            disabled: false,
        },
    ];
    let confirm_cmd = if is_edit { "painter.path.blend.options" } else { "painter.path.blend" };
    let mut open_args = json!({
        "kind": "painter.path.blend",
        "title": "Blend Options",
        "title_key": "painter.menu.path.blend_options",
        "confirm_command": confirm_cmd,
        "fields": {
            "spacing": spec.spacing.mode_id(),
            "steps": steps_val,
            "distance": dist_val,
            "orientation": spec.orientation.id(),
            "easing_type": spec.ease.kind.id(),
            "ramp": (spec.ease.ramp * 100.0).round(),
            "color_shift": spec.color_shift,
        },
        "field_specs": field_specs,
    });
    if is_edit {
        open_args["preview_command"] = json!("painter.path.blend.preview");
        open_args["cancel_command"] = json!("painter.path.blend.cancelPreview");
        open_args["live_preview"] = json!(true);
    }
    session.execute(CommandInvocation::new("ui.dialog.open", open_args))?;
    Ok(json!({ "opened": "painter.path.blend", "target": if is_edit { "blend" } else { "make" } }))
}
