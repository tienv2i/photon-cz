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

fn normalize_deg(deg: f32) -> f32 {
    let mut d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

pub(crate) fn split_view(session: &mut Session, args: &Value) -> Result<Value> {
    let bad = || invalid("painter.view.splitView");
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(v) = args.get("enabled") {
        ws.split_view = v.as_bool().ok_or_else(bad)?;
    } else if let Some(v) = args.get("toggle")
        && v.as_bool().ok_or_else(bad)?
    {
        ws.split_view = !ws.split_view;
    }
    if let Some(v) = args.get("orientation") {
        ws.split_view_horizontal = match v.as_str().ok_or_else(bad)? {
            "vertical" => false,
            "horizontal" => true,
            _ => return Err(bad()),
        };
    }
    if let Some(v) = args.get("reset")
        && v.as_bool().ok_or_else(bad)?
    {
        ws.split_view_zoom = None;
        ws.split_view_pan = [0.0, 0.0];
        ws.split_view_rotation_deg = 0.0;
    }
    if let Some(v) = args.get("zoom") {
        if v.is_null() {
            ws.split_view_zoom = None;
        } else {
            let z = v.as_f64().ok_or_else(bad)? as f32;
            if !z.is_finite() || !(0.05..=32.0).contains(&z) {
                return Err(bad());
            }
            ws.split_view_zoom = Some(z);
        }
    }
    if let Some(v) = args.get("pan") {
        let arr = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
        let x = arr[0].as_f64().ok_or_else(bad)? as f32;
        let y = arr[1].as_f64().ok_or_else(bad)? as f32;
        if !x.is_finite() || !y.is_finite() {
            return Err(bad());
        }
        ws.split_view_pan = [x, y];
    }
    if let Some(v) = args.get("rotation_deg") {
        let deg = v.as_f64().ok_or_else(bad)? as f32;
        if !deg.is_finite() {
            return Err(bad());
        }
        ws.split_view_rotation_deg = normalize_deg(deg);
    }
    let orientation = if ws.split_view_horizontal { "horizontal" } else { "vertical" };
    Ok(json!({
        "enabled": ws.split_view,
        "orientation": orientation,
        "zoom": ws.split_view_zoom,
        "pan": ws.split_view_pan,
        "rotation_deg": ws.split_view_rotation_deg,
    }))
}

#[cfg(test)]
mod split_view_tests {
    use photon_painter_engine_core::{CommandInvocation, Session, registry::Install};
    use serde_json::json;

    fn setup() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        Session::from_install(install)
    }

    fn run(
        session: &mut photon_painter_engine_core::Session,
        params: serde_json::Value,
    ) -> photon_painter_engine_core::Result<serde_json::Value> {
        session.execute(CommandInvocation::new("painter.view.splitView", params)).map(|o| o.data)
    }

    #[test]
    fn toggle_orient_transform_and_reset() {
        let mut s = setup();
        let initial = run(&mut s, json!({})).ok();
        assert_eq!(initial.as_ref().and_then(|v| v.get("enabled")), Some(&json!(false)));
        assert_eq!(initial.as_ref().and_then(|v| v.get("orientation")), Some(&json!("vertical")));

        let toggled = run(&mut s, json!({"toggle": true, "orientation": "horizontal", "zoom": 2.5, "pan": [12.0, -8.0], "rotation_deg": 405.0})).ok();
        assert_eq!(toggled.as_ref().and_then(|v| v.get("enabled")), Some(&json!(true)));
        assert_eq!(toggled.as_ref().and_then(|v| v.get("orientation")), Some(&json!("horizontal")));
        assert_eq!(toggled.as_ref().and_then(|v| v.get("zoom")), Some(&json!(2.5)));
        assert_eq!(toggled.as_ref().and_then(|v| v.get("pan")), Some(&json!([12.0, -8.0])));
        assert_eq!(toggled.as_ref().and_then(|v| v.get("rotation_deg")), Some(&json!(45.0)));

        let reset = run(&mut s, json!({"reset": true})).ok();
        assert_eq!(reset.as_ref().and_then(|v| v.get("zoom")), Some(&json!(null)));
        assert_eq!(reset.as_ref().and_then(|v| v.get("pan")), Some(&json!([0.0, 0.0])));
        assert_eq!(reset.as_ref().and_then(|v| v.get("rotation_deg")), Some(&json!(0.0)));
    }

    #[test]
    fn rejects_invalid_params() {
        let mut s = setup();
        assert!(run(&mut s, json!({"orientation": "diagonal"})).is_err());
        assert!(run(&mut s, json!({"zoom": 0.01})).is_err());
        assert!(run(&mut s, json!({"zoom": 64.0})).is_err());
        assert!(run(&mut s, json!({"pan": [1.0]})).is_err());
    }
}
