//! Layer management operations: duplicate, merge, flatten, group/ungroup, lock, and reorder/reparent (`L2`, zero GUI).

use crate::color::BlendMode;
use crate::compose::{flatten_document, flatten_slice};
use crate::doc::{LayerKind, LayerLabelColor, LayerNode, PainterDocument};
use crate::effects::LayerEffects;
use crate::mask::LayerEditTarget;
use crate::surface::TiledSurface;

/// Relative drop target position for [`move_layer_relative`] (PhotoCraft `layer.moveTo` parity).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovePosition {
    Above,
    Below,
    Into,
}

/// Reorder / reparent action executed by [`reorder_layer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReorderAction {
    Up,
    Down,
    Top,
    Bottom,
    IntoGroup(Option<u64>),
    OutOfGroup,
    MoveTo { parent_id: Option<u64>, index: Option<usize> },
}

/// Computes the next unique auto-numbered name for a cloned background raster layer.
#[must_use]
pub fn next_background_clone_name(doc: &PainterDocument) -> String {
    fn has_name(layers: &[LayerNode], target: &str) -> bool {
        layers.iter().any(|l| {
            l.name == target
                || match &l.kind {
                    LayerKind::Group { children, .. } => has_name(children, target),
                    _ => false,
                }
        })
    }
    if !has_name(&doc.layers, "Background Layer") {
        return "Background Layer".to_string();
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("Background Layer {n}");
        if !has_name(&doc.layers, &candidate) {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

/// Creates a new editable raster layer filled with `doc.background_rgba`, preserving the hard-locked backdrop.
pub fn clone_background_to_layer(doc: &mut PainterDocument) -> u64 {
    let bg = doc.background_rgba;
    let surf = if bg[3] > 0 {
        TiledSurface::solid_rect(
            crate::geom::PixelRect::from_size(doc.size),
            photon_painter_engine_ui::Rgba8::rgba(bg[0], bg[1], bg[2], bg[3]),
        )
    } else {
        TiledSurface::empty()
    };
    let name = next_background_clone_name(doc);
    let id = doc.alloc_layer_id();
    let layer = LayerNode::new(id, name, LayerKind::Raster(surf));
    insert_layer_above_active(doc, layer);
    doc.touch();
    id
}

/// Inserts `layer` directly above `doc.active_layer_id` in the same container (Photoshop semantics).
///
/// If the active layer is part of a clipping mask chain, `layer` inherits `clipping_mask = true`
/// so pasting/adding above a clipped layer never breaks the clipping stack.
pub(crate) fn insert_layer_above_active(doc: &mut PainterDocument, mut layer: LayerNode) -> u64 {
    let new_id = layer.id;
    if let Some(active_id) = doc.active_layer_id
        && let Some((parent_id, idx)) = find_parent_and_index(&doc.layers, active_id)
    {
        if doc.layer(active_id).is_some_and(|l| l.clip_to_below) {
            layer.clip_to_below = true;
        }
        if let Some(container) = children_vec_mut(&mut doc.layers, parent_id) {
            container.insert(idx + 1, layer);
            doc.active_layer_id = Some(new_id);
            doc.set_edit_target(LayerEditTarget::Content);
            return new_id;
        }
    }
    doc.layers.push(layer);
    doc.active_layer_id = Some(new_id);
    doc.set_edit_target(LayerEditTarget::Content);
    new_id
}

/// Duplicates `target_id` (deep-cloning any group subtree with fresh IDs) directly above the original.
pub fn duplicate_layer(doc: &mut PainterDocument, target_id: u64) -> Result<u64, String> {
    let (parent_id, idx) =
        find_parent_and_index(&doc.layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    let mut cloned = doc.layer(target_id).cloned().ok_or_else(|| format!("layer {target_id} not found"))?;
    reassign_ids_rec(doc, &mut cloned);
    cloned.name = format!("{} copy", cloned.name);
    let new_id = cloned.id;
    let container =
        children_vec_mut(&mut doc.layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
    container.insert(idx + 1, cloned);
    doc.active_layer_id = Some(new_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    Ok(new_id)
}

/// Merges `target_id` into the sibling layer directly below it in the same container.
pub fn merge_down(doc: &mut PainterDocument, target_id: u64) -> Result<u64, String> {
    let (parent_id, idx) =
        find_parent_and_index(&doc.layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    if idx == 0 {
        return Err("cannot merge down: no layer below".to_string());
    }
    let (below, top) = {
        let container = children_vec(&doc.layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
        let below = container.get(idx - 1).ok_or_else(|| "no layer below".to_string())?;
        let top = container.get(idx).ok_or_else(|| format!("layer {target_id} not found"))?;
        if top.locked {
            return Err(format!("layer `{}` is locked", top.name));
        }
        if below.locked {
            return Err(format!("layer `{}` is locked", below.name));
        }
        (below.clone(), top.clone())
    };

    let rgba = flatten_slice(doc.size, &[below.clone(), top]);
    let surface = TiledSurface::from_rgba8(doc.size.width, doc.size.height, &rgba);
    let merged_id = below.id;
    let mut merged = LayerNode::new(merged_id, below.name, LayerKind::Raster(surface));
    merged.clip_to_below = below.clip_to_below;
    merged.lock_alpha = below.lock_alpha;
    merged.blend = BlendMode::Normal;
    merged.opacity = 1.0;
    merged.effects = LayerEffects::default();

    let container =
        children_vec_mut(&mut doc.layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
    container[idx - 1] = merged;
    container.remove(idx);

    doc.active_layer_id = Some(merged_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    Ok(merged_id)
}

/// Flattens all currently visible layers into a single raster layer while keeping hidden layers intact.
pub fn merge_visible(doc: &mut PainterDocument) -> Result<u64, String> {
    let Some(top_vis_idx) = doc.layers.iter().rposition(|l| l.visible) else {
        return Err("no visible layers to merge".to_string());
    };
    let hidden_below = doc.layers[..top_vis_idx].iter().filter(|l| !l.visible).count();
    let rgba = flatten_slice(doc.size, &doc.layers);
    let surface = TiledSurface::from_rgba8(doc.size.width, doc.size.height, &rgba);
    let new_id = doc.alloc_layer_id();
    let merged = LayerNode::new(new_id, "Merged", LayerKind::Raster(surface));

    doc.layers.retain(|l| !l.visible);
    let insert_at = hidden_below.min(doc.layers.len());
    doc.layers.insert(insert_at, merged);

    doc.active_layer_id = Some(new_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    Ok(new_id)
}

/// Flattens the entire document (discarding hidden layers) into a single `"Background"` raster layer.
pub fn flatten_image(doc: &mut PainterDocument) -> u64 {
    let rgba = flatten_document(doc);
    let surface = TiledSurface::from_rgba8(doc.size.width, doc.size.height, &rgba);
    let new_id = doc.alloc_layer_id();
    let bg = LayerNode::new(new_id, "Background", LayerKind::Raster(surface));
    doc.layers = vec![bg];
    doc.active_layer_id = Some(new_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    new_id
}

fn collect_matching_ids_in_paint_order(layers: &[LayerNode], targets: &[u64], out: &mut Vec<u64>) {
    for layer in layers {
        if targets.contains(&layer.id) {
            out.push(layer.id);
            // Once a group itself is selected, its descendants stay inside it untouched.
            continue;
        }
        if let LayerKind::Group { children, .. } = &layer.kind {
            collect_matching_ids_in_paint_order(children, targets, out);
        }
    }
}

/// Wraps one or more selected layers (`ids`, even across parent groups) into a new `LayerKind::Group`
/// (`BlendMode::PassThrough`, `pass_through: true`) placed at the topmost selected layer's position.
pub fn group_layers(doc: &mut PainterDocument, ids: &[u64], name: Option<String>) -> Result<u64, String> {
    if ids.is_empty() {
        return Err("no layers specified to group".to_string());
    }
    let mut ordered_ids = Vec::new();
    collect_matching_ids_in_paint_order(&doc.layers, ids, &mut ordered_ids);
    if ordered_ids.is_empty() {
        return Err("target layers not found in document".to_string());
    }

    let topmost_id = ordered_ids.last().copied().unwrap_or(ordered_ids[0]);
    let (dest_parent, dest_idx) =
        find_parent_and_index(&doc.layers, topmost_id).ok_or_else(|| format!("layer {topmost_id} not found"))?;
    let same_parent_at_or_below = ordered_ids
        .iter()
        .filter(|&&id| find_parent_and_index(&doc.layers, id).is_some_and(|(p, i)| p == dest_parent && i <= dest_idx))
        .count();
    let insert_idx = (dest_idx + 1).saturating_sub(same_parent_at_or_below);

    let mut children = Vec::with_capacity(ordered_ids.len());
    for &id in &ordered_ids {
        if let Some((parent_id, idx)) = find_parent_and_index(&doc.layers, id)
            && let Some(container) = children_vec_mut(&mut doc.layers, parent_id)
        {
            children.push(container.remove(idx));
        }
    }
    if children.is_empty() {
        return Err("target layers not found in container".to_string());
    }

    let group_id = doc.alloc_layer_id();
    let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Group {group_id}"));
    let all_in_vector = !ordered_ids.is_empty() && ordered_ids.iter().all(|&id| doc.is_inside_vector_layer(id));
    let mut group = LayerNode::new(
        group_id,
        label,
        LayerKind::Group { children, pass_through: !all_in_vector, vector_layer: all_in_vector },
    );
    group.blend = BlendMode::PassThrough;

    let dest_container =
        children_vec_mut(&mut doc.layers, dest_parent).ok_or_else(|| "parent container not found".to_string())?;
    dest_container.insert(insert_idx.min(dest_container.len()), group);

    doc.active_layer_id = Some(group_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    Ok(group_id)
}

/// Ungroups `target_id` (or its enclosing parent group if `target_id` is a child inside a group).
pub fn ungroup_layer(doc: &mut PainterDocument, target_id: u64) -> Result<Option<u64>, String> {
    let target_is_group = doc.layer(target_id).is_some_and(|l| matches!(l.kind, LayerKind::Group { .. }));
    let group_id = if target_is_group {
        target_id
    } else if let Some((Some(parent_gid), _)) = find_parent_and_index(&doc.layers, target_id) {
        parent_gid
    } else {
        return Err("layer is not a group".to_string());
    };

    let (parent_id, idx) =
        find_parent_and_index(&doc.layers, group_id).ok_or_else(|| format!("group {group_id} not found"))?;
    let container =
        children_vec_mut(&mut doc.layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
    let removed = container.remove(idx);
    let LayerKind::Group { children, .. } = removed.kind else {
        container.insert(idx, removed);
        return Err("layer is not a group".to_string());
    };

    let next_active = children.last().map(|l| l.id);
    for (offset, child) in children.into_iter().enumerate() {
        container.insert(idx + offset, child);
    }

    doc.active_layer_id = next_active.or_else(|| doc.layers.last().map(|l| l.id));
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    Ok(doc.active_layer_id)
}

/// Sets or toggles full layer lock (`LayerNode.locked`).
pub fn set_layer_lock(doc: &mut PainterDocument, target_id: u64, locked: Option<bool>) -> Result<bool, String> {
    let next = {
        let layer = doc.layer_mut(target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
        layer.locked = locked.unwrap_or(!layer.locked);
        layer.locked
    };
    doc.touch();
    Ok(next)
}

/// Sets or toggles alpha-channel lock (`LayerNode.lock_alpha`).
pub fn set_layer_lock_alpha(
    doc: &mut PainterDocument,
    target_id: u64,
    lock_alpha: Option<bool>,
) -> Result<bool, String> {
    let next = {
        let layer = doc.layer_mut(target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
        layer.lock_alpha = lock_alpha.unwrap_or(!layer.lock_alpha);
        layer.lock_alpha
    };
    doc.touch();
    Ok(next)
}

/// Reorders or reparents `target_id` within `doc.layers` (supports up/down/top/bottom, into/out of groups).
pub fn reorder_layer(doc: &mut PainterDocument, target_id: u64, action: ReorderAction) -> Result<bool, String> {
    let (parent_id, idx) =
        find_parent_and_index(&doc.layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;

    let moved = match action {
        ReorderAction::Up | ReorderAction::Down | ReorderAction::Top | ReorderAction::Bottom => {
            reorder_within_container(&mut doc.layers, parent_id, idx, action)?
        }
        ReorderAction::IntoGroup(explicit_gid) => {
            let gid = resolve_target_group(&doc.layers, parent_id, idx, explicit_gid)?;
            move_layer_to_parent(&mut doc.layers, target_id, Some(gid), None)?
        }
        ReorderAction::OutOfGroup => move_layer_out_of_group(&mut doc.layers, target_id, parent_id)?,
        ReorderAction::MoveTo { parent_id: dest_parent, index } => {
            move_layer_to_parent(&mut doc.layers, target_id, dest_parent, index)?
        }
    };

    if moved {
        doc.touch();
    }
    Ok(moved)
}

/// Returns `true` when `target_id` has a sibling layer below it in its container.
pub fn can_merge_down(doc: &PainterDocument, target_id: u64) -> bool {
    find_parent_and_index(&doc.layers, target_id).is_some_and(|(_, idx)| idx > 0)
}

/// Returns `true` when `target_id` is nested inside a `Group`.
pub fn is_layer_in_group(doc: &PainterDocument, target_id: u64) -> bool {
    find_parent_and_index(&doc.layers, target_id).is_some_and(|(parent_id, _)| parent_id.is_some())
}

/// Returns `true` when `target_id` has an adjacent sibling `Group` it can be moved into.
pub fn can_move_into_group(doc: &PainterDocument, target_id: u64) -> bool {
    let Some((parent_id, idx)) = find_parent_and_index(&doc.layers, target_id) else {
        return false;
    };
    resolve_target_group(&doc.layers, parent_id, idx, None).is_ok()
}

fn reorder_within_container(
    layers: &mut Vec<LayerNode>,
    parent_id: Option<u64>,
    idx: usize,
    action: ReorderAction,
) -> Result<bool, String> {
    let container = children_vec_mut(layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
    let len = container.len();
    match action {
        ReorderAction::Up if idx + 1 < len => {
            container.swap(idx, idx + 1);
            Ok(true)
        }
        ReorderAction::Down if idx > 0 => {
            container.swap(idx, idx - 1);
            Ok(true)
        }
        ReorderAction::Top if idx + 1 < len => {
            let item = container.remove(idx);
            container.push(item);
            Ok(true)
        }
        ReorderAction::Bottom if idx > 0 => {
            let item = container.remove(idx);
            container.insert(0, item);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn resolve_target_group(
    layers: &[LayerNode],
    parent_id: Option<u64>,
    idx: usize,
    explicit_gid: Option<u64>,
) -> Result<u64, String> {
    if let Some(gid) = explicit_gid {
        return Ok(gid);
    }
    let container = children_vec(layers, parent_id).ok_or_else(|| "parent container not found".to_string())?;
    if idx > 0 && matches!(container[idx - 1].kind, LayerKind::Group { .. }) {
        return Ok(container[idx - 1].id);
    }
    if idx + 1 < container.len() && matches!(container[idx + 1].kind, LayerKind::Group { .. }) {
        return Ok(container[idx + 1].id);
    }
    Err("no adjacent group layer found".to_string())
}

fn move_layer_to_parent(
    layers: &mut Vec<LayerNode>,
    target_id: u64,
    dest_parent: Option<u64>,
    dest_index: Option<usize>,
) -> Result<bool, String> {
    if let Some(gid) = dest_parent {
        if gid == target_id {
            return Err("cannot move a group into itself".to_string());
        }
        let target_node = find_node(layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
        if subtree_contains_id(target_node, gid) {
            return Err("cannot move a group into its own descendant".to_string());
        }
        let Some(dest_node) = find_node(layers, gid) else {
            return Err(format!("target group {gid} not found"));
        };
        if !matches!(dest_node.kind, LayerKind::Group { .. }) {
            return Err(format!("layer {gid} is not a group"));
        }
        if dest_node.kind.is_vector_layer() && !target_node.kind.is_vector_child_allowed() {
            return Err("only vector, text, or blend objects can be placed inside a Vector Layer".to_string());
        }
    }

    let (src_parent, src_idx) =
        find_parent_and_index(layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    let node = {
        let src_vec = children_vec_mut(layers, src_parent).ok_or_else(|| "source container not found".to_string())?;
        src_vec.remove(src_idx)
    };
    let dst_vec = children_vec_mut(layers, dest_parent).ok_or_else(|| "destination container not found".to_string())?;
    let insert_at = dest_index.map_or(dst_vec.len(), |i| i.min(dst_vec.len()));
    dst_vec.insert(insert_at, node);
    Ok(true)
}

fn move_layer_out_of_group(
    layers: &mut Vec<LayerNode>,
    target_id: u64,
    parent_id: Option<u64>,
) -> Result<bool, String> {
    let Some(gid) = parent_id else {
        return Ok(false);
    };
    let (grandparent_id, group_idx) =
        find_parent_and_index(layers, gid).ok_or_else(|| format!("parent group {gid} not found"))?;
    let (_, src_idx) =
        find_parent_and_index(layers, target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    let node = {
        let group_children =
            children_vec_mut(layers, Some(gid)).ok_or_else(|| format!("parent group {gid} not found"))?;
        group_children.remove(src_idx)
    };
    let gp_vec =
        children_vec_mut(layers, grandparent_id).ok_or_else(|| "grandparent container not found".to_string())?;
    gp_vec.insert((group_idx + 1).min(gp_vec.len()), node);
    Ok(true)
}

/// Renames `target_id` to `new_name` (non-empty trimmed).
pub fn rename_layer(doc: &mut PainterDocument, target_id: u64, new_name: &str) -> Result<String, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("layer name must not be empty".to_string());
    }
    let layer = doc.layer_mut(target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    layer.name = trimmed.to_string();
    doc.touch();
    Ok(trimmed.to_string())
}

/// Sets or toggles `expanded` on a group or live-blend container layer `target_id`.
pub fn set_layer_expanded(doc: &mut PainterDocument, target_id: u64, expanded: Option<bool>) -> Result<bool, String> {
    let layer = doc.layer_mut(target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    if !matches!(layer.kind, LayerKind::Group { .. } | LayerKind::Blend(_)) {
        return Err(format!("layer {target_id} is not a group"));
    }
    let next = expanded.unwrap_or(!layer.expanded);
    layer.expanded = next;
    Ok(next)
}

/// Expands or collapses every group layer in the document (PhotoCraft `Collapse All Groups`).
pub fn set_all_groups_expanded(doc: &mut PainterDocument, expanded: bool) -> usize {
    fn visit(layers: &mut [LayerNode], expanded: bool) -> usize {
        let mut count = 0;
        for layer in layers {
            if let LayerKind::Group { children, .. } = &mut layer.kind {
                layer.expanded = expanded;
                count += 1;
                count += visit(children, expanded);
            }
        }
        count
    }
    visit(&mut doc.layers, expanded)
}

/// Sets the color label tag on `target_id`.
pub fn set_layer_label_color(
    doc: &mut PainterDocument,
    target_id: u64,
    color: LayerLabelColor,
) -> Result<LayerLabelColor, String> {
    let layer = doc.layer_mut(target_id).ok_or_else(|| format!("layer {target_id} not found"))?;
    layer.label_color = color;
    doc.touch();
    Ok(color)
}

/// Creates a new empty `Group` layer directly above the active layer (or at top of stack).
pub fn add_empty_group(doc: &mut PainterDocument, name: Option<String>) -> u64 {
    let group_id = doc.alloc_layer_id();
    let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Group {group_id}"));
    let mut group = LayerNode::new(
        group_id,
        label,
        LayerKind::Group { children: Vec::new(), pass_through: true, vector_layer: false },
    );
    group.blend = BlendMode::PassThrough;
    if let Some(active) = doc.active_layer_id
        && let Some((parent_id, idx)) = find_parent_and_index(&doc.layers, active)
        && let Some(container) = children_vec_mut(&mut doc.layers, parent_id)
    {
        container.insert((idx + 1).min(container.len()), group);
    } else {
        doc.layers.push(group);
    }
    doc.active_layer_id = Some(group_id);
    doc.edit_target = LayerEditTarget::Content;
    doc.touch();
    group_id
}

/// Moves `source_id` relative to `target_id` (`Above`, `Below`, or `Into` a group).
pub fn move_layer_relative(
    doc: &mut PainterDocument,
    source_id: u64,
    target_id: u64,
    position: MovePosition,
) -> Result<bool, String> {
    if source_id == target_id {
        return Ok(false);
    }
    if let Some(src_node) = find_node(&doc.layers, source_id)
        && subtree_contains_id(src_node, target_id)
    {
        return Err("cannot move a group into itself or its descendant".to_string());
    }
    let (src_parent, src_idx) =
        find_parent_and_index(&doc.layers, source_id).ok_or_else(|| format!("layer {source_id} not found"))?;
    let target_is_group = find_node(&doc.layers, target_id).is_some_and(|n| matches!(n.kind, LayerKind::Group { .. }));
    if position == MovePosition::Into && !target_is_group {
        return Err(format!("target layer {target_id} is not a group"));
    }

    let node = {
        let src_vec =
            children_vec_mut(&mut doc.layers, src_parent).ok_or_else(|| "source container not found".to_string())?;
        src_vec.remove(src_idx)
    };

    let (dst_parent, insert_idx) = match position {
        MovePosition::Into => {
            if let Some(grp) = doc.layer_mut(target_id) {
                grp.expanded = true;
            }
            let dst_len = children_vec(&doc.layers, Some(target_id)).map_or(0, <[LayerNode]>::len);
            (Some(target_id), dst_len)
        }
        MovePosition::Above => {
            let (tp, ti) =
                find_parent_and_index(&doc.layers, target_id).ok_or_else(|| format!("target {target_id} not found"))?;
            (tp, ti + 1)
        }
        MovePosition::Below => {
            let (tp, ti) =
                find_parent_and_index(&doc.layers, target_id).ok_or_else(|| format!("target {target_id} not found"))?;
            (tp, ti)
        }
    };

    let dst_vec =
        children_vec_mut(&mut doc.layers, dst_parent).ok_or_else(|| "destination container not found".to_string())?;
    dst_vec.insert(insert_idx.min(dst_vec.len()), node);
    doc.active_layer_id = Some(source_id);
    doc.touch();
    Ok(true)
}

fn reassign_ids_rec(doc: &mut PainterDocument, node: &mut LayerNode) {
    node.id = doc.alloc_layer_id();
    if let LayerKind::Group { children, .. } = &mut node.kind {
        for child in children {
            reassign_ids_rec(doc, child);
        }
    }
}

pub(crate) fn find_parent_and_index(layers: &[LayerNode], id: u64) -> Option<(Option<u64>, usize)> {
    find_parent_and_index_rec(layers, None, id)
}

fn find_parent_and_index_rec(layers: &[LayerNode], parent_id: Option<u64>, id: u64) -> Option<(Option<u64>, usize)> {
    for (idx, layer) in layers.iter().enumerate() {
        if layer.id == id {
            return Some((parent_id, idx));
        }
        if let LayerKind::Group { children, .. } = &layer.kind
            && let Some(found) = find_parent_and_index_rec(children, Some(layer.id), id)
        {
            return Some(found);
        }
    }
    None
}

fn find_node(layers: &[LayerNode], id: u64) -> Option<&LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        if let LayerKind::Group { children, .. } = &layer.kind
            && let Some(found) = find_node(children, id)
        {
            return Some(found);
        }
    }
    None
}

fn subtree_contains_id(node: &LayerNode, id: u64) -> bool {
    if node.id == id {
        return true;
    }
    if let LayerKind::Group { children, .. } = &node.kind {
        return children.iter().any(|c| subtree_contains_id(c, id));
    }
    false
}

fn children_vec(layers: &[LayerNode], parent_id: Option<u64>) -> Option<&[LayerNode]> {
    let Some(pid) = parent_id else {
        return Some(layers);
    };
    for layer in layers {
        if let LayerKind::Group { children, .. } = &layer.kind {
            if layer.id == pid {
                return Some(children);
            }
            if let Some(found) = children_vec(children, parent_id) {
                return Some(found);
            }
        }
    }
    None
}

fn children_vec_mut(layers: &mut Vec<LayerNode>, parent_id: Option<u64>) -> Option<&mut Vec<LayerNode>> {
    let Some(pid) = parent_id else {
        return Some(layers);
    };
    for layer in layers {
        if let LayerKind::Group { children, .. } = &mut layer.kind {
            if layer.id == pid {
                return Some(children);
            }
            if let Some(found) = children_vec_mut(children, parent_id) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::PainterDocument;
    use crate::geom::PixelSize;
    use crate::mask::LayerMask;
    use photon_painter_engine_ui::Rgba8;

    #[test]
    fn merge_visible_preserves_transparency_without_baking_doc_background() {
        let mut doc = PainterDocument::new(1, "Test", PixelSize { width: 8, height: 8 }, 72, Rgba8::rgb(255, 255, 255));
        let mut surf = TiledSurface::empty();
        surf.write_pixel(0, 0, [200, 10, 20, 255]);
        let lid = doc.alloc_layer_id();
        doc.layers = vec![LayerNode::new(lid, "Paint", LayerKind::Raster(surf))];
        let merged_id = merge_visible(&mut doc).unwrap_or(0);
        assert_ne!(merged_id, 0);
        let merged = doc.layer(merged_id);
        assert!(merged.is_some());
        if let Some(LayerNode { kind: LayerKind::Raster(merged_surf), .. }) = merged {
            assert_eq!(merged_surf.read_pixel(0, 0), [200, 10, 20, 255]);
            assert_eq!(merged_surf.read_pixel(4, 4), [0, 0, 0, 0]);
        }
    }

    #[test]
    fn crop_and_resize_preserve_layer_masks_and_guides() {
        let mut doc =
            PainterDocument::new(1, "CropMask", PixelSize { width: 16, height: 16 }, 72, Rgba8::rgba(0, 0, 0, 0));
        let lid = doc.active_layer_id.unwrap_or(0);
        let mut mask = LayerMask::hide_all();
        mask.write_raw_byte(6, 6, 255);
        if let Some(layer) = doc.layer_mut(lid) {
            layer.mask = Some(mask);
        }
        doc.guides.push(crate::sidebar_ops::Guide { id: 1, horizontal: false, pos_px: 8.0 });
        doc.guides.push(crate::sidebar_ops::Guide { id: 2, horizontal: true, pos_px: 10.0 });

        assert!(doc.crop_to(crate::geom::PixelRect::new(4, 4, 12, 12)));
        assert_eq!(doc.size, PixelSize { width: 8, height: 8 });
        let m = doc.layer(lid).and_then(|l| l.mask.as_ref());
        assert_eq!(m.map(|v| v.raw_byte_at(2, 2)), Some(255));
        assert_eq!(m.map(|v| v.raw_byte_at(6, 6)), Some(0));
        assert_eq!(doc.guides.len(), 2);
        assert!((doc.guides[0].pos_px - 4.0).abs() < 1e-3);
        assert!((doc.guides[1].pos_px - 6.0).abs() < 1e-3);

        doc.resize_image(16, 16, 144);
        assert_eq!(doc.dpi, 144);
        let m2 = doc.layer(lid).and_then(|l| l.mask.as_ref());
        assert!(m2.is_some_and(|v| v.raw_byte_at(4, 4) > 100));
        assert!((doc.guides[0].pos_px - 8.0).abs() < 1e-3);
        assert!((doc.guides[1].pos_px - 12.0).abs() < 1e-3);
    }
}
