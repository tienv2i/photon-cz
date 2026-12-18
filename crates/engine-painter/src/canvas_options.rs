//! View preferences and layer isolation shared by UI, CLI and MCP.
use crate::{
    doc::{LayerKind, LayerLabelColor, LayerNode, PainterDocumentSlot},
    tools::PainterState,
};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

fn invalid(command: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: "invalid option".into() }
}
pub(crate) fn grid(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let read = |key, default| match args.get(key) {
        Some(v) => v.as_bool().ok_or_else(|| invalid("painter.view.grid")),
        None => Ok(default),
    };
    let pixel = read("pixel", ws.pixel_grid)?;
    let iso = read("isometric", ws.show_grid)?;
    ws.pixel_grid = pixel;
    ws.show_grid = iso;
    Ok(json!({"pixel":pixel,"isometric":iso,"pixel_threshold":8}))
}

pub(crate) fn filter(session: &mut Session, args: &Value) -> Result<Value> {
    let bad = || invalid("painter.layer.filterLabel");
    let key = args.get("color").and_then(Value::as_str).ok_or_else(bad)?;
    let color =
        if key == "all" { None } else { Some(LayerLabelColor::parse(key).filter(|v| v.key() == key).ok_or_else(bad)?) };
    session.slot_mut::<PainterState>()?.layer_label_filter = color;
    let mut ids = vec![];
    if let Some(doc) = session.slot::<PainterDocumentSlot>()?.active_doc() {
        collect(&doc.layers, color, &mut ids);
    }
    Ok(json!({"color":key,"ids":ids}))
}
fn collect(nodes: &[LayerNode], color: Option<LayerLabelColor>, ids: &mut Vec<u64>) {
    for l in nodes.iter().rev() {
        if color.is_none_or(|v| v == l.label_color) {
            ids.push(l.id);
        }
        match &l.kind {
            LayerKind::Group { children, .. } => collect(children, color, ids),
            LayerKind::Blend(b) => collect(&b.keys, color, ids),
            _ => {}
        }
    }
}

// Change only siblings at each level of the path. Descendants of a
// hidden group keep their individual eye states.
fn isolate_path(nodes: &mut [LayerNode], id: u64, saved: &mut Vec<(u64, bool)>) -> bool {
    let Some(index) = nodes.iter_mut().position(|l| {
        l.id == id
            || match &mut l.kind {
                LayerKind::Group { children, .. } => isolate_path(children, id, saved),
                LayerKind::Blend(b) => isolate_path(&mut b.keys, id, saved),
                _ => false,
            }
    }) else {
        return false;
    };
    for (i, l) in nodes.iter_mut().enumerate() {
        saved.push((l.id, l.visible));
        l.visible = i == index;
    }
    true
}

pub(crate) fn isolate(session: &mut Session, args: &Value) -> Result<Value> {
    let doc = session
        .slot_mut::<PainterDocumentSlot>()?
        .active_doc_mut()
        .ok_or_else(|| EngineError::Failed("missing document".into()))?;
    let id = args
        .get("id")
        .map_or(doc.active_layer_id, Value::as_u64)
        .filter(|&id| doc.layer(id).is_some())
        .ok_or_else(|| invalid("painter.layer.isolate"))?;
    let mut restore = false;
    if let Some((old, saved)) = doc.isolation.take() {
        for (lid, visible) in saved {
            if let Some(layer) = doc.layer_mut(lid) {
                layer.visible = visible;
            }
        }
        restore = old == id;
    }
    if !restore {
        let mut saved = vec![];
        isolate_path(&mut doc.layers, id, &mut saved);
        doc.isolation = Some((id, saved));
    }
    doc.touch();
    Ok(json!({"id":id,"isolated":!restore}))
}
