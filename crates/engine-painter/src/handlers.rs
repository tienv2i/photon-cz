//! Command handlers mutating [`PainterDocumentSlot`] & [`PainterWorkspaceState`] (`L2`, zero GUI).

use std::path::Path;

use photon_cz_engine_core::{EngineError, Result, Session};
use photon_cz_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::color::BlendMode;
use crate::compose::flatten_document;
use crate::doc::PainterDocumentSlot;
use crate::geom::PixelSize;
use crate::io::{open_document_from_path, save_document_to_path};
use crate::tools::{PainterState, PainterTool};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub fn handle_doc_new(session: &mut Session, args: &Value) -> Result<Value> {
    let width = args.get("width").and_then(Value::as_u64).unwrap_or(1920).clamp(1, 32_768) as u32;
    let height = args.get("height").and_then(Value::as_u64).unwrap_or(1080).clamp(1, 32_768) as u32;
    let dpi = args.get("dpi").and_then(Value::as_u64).unwrap_or(72).clamp(1, 2400) as u16;
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Untitled Canvas")
        .to_string();
    let transparent = args.get("transparent").and_then(Value::as_bool).unwrap_or(false);
    let bg = if transparent { Rgba8::rgba(0, 0, 0, 0) } else { Rgba8::rgb(255, 255, 255) };

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let id = slot.create_document(title.clone(), PixelSize { width, height }, dpi, bg);
    Ok(json!({ "doc_id": id, "width": width, "height": height, "title": title }))
}

pub fn handle_doc_open(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid("painter.doc.open", "missing `path` string"))?;

    let next_id = session.slot::<PainterDocumentSlot>()?.next_doc_id;
    let report = open_document_from_path(Path::new(path_str), next_id)?;
    let (w, h, title) = (report.document.size.width, report.document.size.height, report.document.title.clone());
    let format = report.format.clone();
    let layer_count = report.layer_count;
    let warnings = report.warnings.clone();

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc_id = slot.push_document(report.document);
    Ok(json!({
        "doc_id": doc_id,
        "title": title,
        "width": w,
        "height": h,
        "format": format,
        "layer_count": layer_count,
        "warnings": warnings,
    }))
}

pub fn handle_doc_export(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid("painter.doc.export", "missing `path` string"))?;
    let quality = args.get("quality").and_then(Value::as_u64).unwrap_or(92).clamp(1, 100) as u8;

    let report = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document to export".to_string()))?;
        save_document_to_path(doc, Path::new(path_str), quality)?
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.record_recent(Path::new(&report.path));
    if let Some(doc) = slot.active_doc_mut()
        && report.format == "ora"
    {
        doc.file_path = Some(report.path.clone());
        doc.dirty = false;
    }
    Ok(json!({
        "path": report.path,
        "format": report.format,
        "width": report.width,
        "height": report.height,
        "bytes_written": report.bytes_written,
        "warnings": report.warnings,
    }))
}

pub fn handle_doc_composite(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let rgba = flatten_document(doc);
    Ok(json!({
        "doc_id": doc.id,
        "width": doc.size.width,
        "height": doc.size.height,
        "byte_len": rgba.len(),
        "layer_count": doc.layers.len(),
        "revision": doc.revision,
    }))
}

pub fn handle_doc_close(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let closed = slot.close_active();
    Ok(json!({ "closed": closed, "splash_open": slot.splash_open }))
}

pub fn handle_doc_open_splash(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.open_splash();
    Ok(json!({ "splash_open": true }))
}

pub fn handle_layer_add(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = slot.active_doc_mut() else {
        return Err(EngineError::Failed("no active document".to_string()));
    };
    let layer_id = doc.add_raster_layer(name);
    Ok(json!({ "layer_id": layer_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_select(session: &mut Session, args: &Value) -> Result<Value> {
    let id =
        args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.layer.select", "missing layer `id`"))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if doc.layer(id).is_none() {
        return Err(EngineError::Failed(format!("layer {id} not found")));
    }
    doc.active_layer_id = Some(id);
    Ok(json!({ "active_layer_id": id }))
}

pub fn handle_layer_set_visibility(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))?;
    let next_vis = args.get("visible").and_then(Value::as_bool);
    let visible = {
        let layer = doc.layer_mut(id).ok_or_else(|| EngineError::Failed(format!("layer {id} not found")))?;
        layer.visible = next_vis.unwrap_or(!layer.visible);
        layer.visible
    };
    doc.touch();
    Ok(json!({ "layer_id": id, "visible": visible }))
}

pub fn handle_layer_set_opacity(session: &mut Session, args: &Value) -> Result<Value> {
    let opacity = args
        .get("opacity")
        .and_then(Value::as_f64)
        .map(|v| (v as f32).clamp(0.0, 1.0))
        .ok_or_else(|| invalid("painter.layer.setOpacity", "missing numeric `opacity` (0..=1)"))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))?;
    {
        let layer = doc.layer_mut(id).ok_or_else(|| EngineError::Failed(format!("layer {id} not found")))?;
        layer.opacity = opacity;
    }
    doc.touch();
    Ok(json!({ "layer_id": id, "opacity": opacity }))
}

pub fn handle_layer_set_blend(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("blend")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.setBlend", "missing `blend` string"))?;
    let mode = BlendMode::parse(raw)
        .ok_or_else(|| invalid("painter.layer.setBlend", format!("unknown blend mode `{raw}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))?;
    {
        let layer = doc.layer_mut(id).ok_or_else(|| EngineError::Failed(format!("layer {id} not found")))?;
        layer.blend = mode;
    }
    doc.touch();
    Ok(json!({ "layer_id": id, "blend": mode.key(), "label": mode.label() }))
}

pub fn handle_layer_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))?;
    let deleted = doc.remove_layer(id);
    Ok(json!({ "deleted": deleted, "layer_count": doc.layers.len(), "active_layer_id": doc.active_layer_id }))
}

pub fn handle_tool_select(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.tool.select", "missing `tool` string"))?;
    let tool =
        PainterTool::from_id(raw).ok_or_else(|| invalid("painter.tool.select", format!("unknown tool `{raw}`")))?;

    session.slot_mut::<PainterState>()?.active_tool = tool;

    let fonts_loaded = if tool == PainterTool::Type {
        session.slot_mut::<PainterDocumentSlot>()?.fonts.ensure_system_fonts_loaded()
    } else {
        session.slot::<PainterDocumentSlot>()?.fonts.families.len()
    };

    Ok(json!({
        "tool": tool.id(),
        "lazy_loaded_fonts": fonts_loaded,
    }))
}

pub fn handle_tool_toggle_two_col(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.tool_rail_two_columns = !ws.tool_rail_two_columns;
    Ok(json!({ "two_column_rail": ws.tool_rail_two_columns }))
}

pub fn handle_colors_swap(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    std::mem::swap(&mut ws.fg_color, &mut ws.bg_color);
    sync_chromatic_hue(ws.fg_color, &mut ws.picker_hue_deg);
    Ok(json!({ "fg_color": [ws.fg_color.r, ws.fg_color.g, ws.fg_color.b, ws.fg_color.a] }))
}

pub fn handle_colors_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.fg_color = Rgba8::rgb(0, 0, 0);
    ws.bg_color = Rgba8::rgb(255, 255, 255);
    Ok(json!({}))
}

pub fn handle_colors_set(session: &mut Session, args: &Value) -> Result<Value> {
    let color = args
        .get("color")
        .and_then(crate::paint_handlers::parse_rgba)
        .ok_or_else(|| invalid("painter.colors.set", "missing `color` ([r,g,b,a?] or \"#RRGGBB\")"))?;
    let target_bg = args.get("target").and_then(Value::as_str) == Some("bg");
    let explicit_hue = args.get("hue_deg").and_then(Value::as_f64).map(|h| (h as f32).rem_euclid(360.0));

    let ws = session.slot_mut::<PainterState>()?;
    if target_bg {
        ws.bg_color = color;
    } else {
        ws.fg_color = color;
        if let Some(h) = explicit_hue {
            ws.picker_hue_deg = h;
        } else {
            sync_chromatic_hue(color, &mut ws.picker_hue_deg);
        }
    }
    Ok(json!({
        "target": if target_bg { "bg" } else { "fg" },
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": ws.picker_hue_deg,
    }))
}

pub fn handle_swatches_add(session: &mut Session, args: &Value) -> Result<Value> {
    let custom_color = args.get("color").and_then(crate::paint_handlers::parse_rgba);
    let custom_name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let ws = session.slot_mut::<PainterState>()?;
    let color = custom_color.unwrap_or(ws.fg_color);
    let already_exists = ws.swatches.iter().any(|s| s.color == color);
    if !already_exists {
        let name = custom_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b));
        ws.swatches.push(crate::tools::SwatchColor { name, color });
    }
    Ok(json!({ "added": !already_exists, "count": ws.swatches.len() }))
}

fn sync_chromatic_hue(c: Rgba8, hue_out: &mut f32) {
    let r = f32::from(c.r);
    let g = f32::from(c.g);
    let b = f32::from(c.b);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta <= 0.5 {
        return;
    }
    let hue = if (max - r).abs() <= 0.5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 0.5 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    *hue_out = hue.rem_euclid(360.0);
}

pub fn handle_toggle_quick_mask(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.quick_mask = !ws.quick_mask;
    Ok(json!({ "quick_mask": ws.quick_mask }))
}

pub fn handle_cycle_screen_mode(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.screen_mode = ws.screen_mode.next();
    Ok(json!({ "screen_mode": format!("{:?}", ws.screen_mode) }))
}

pub fn handle_view_toggle_sidebar(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    docs.right_sidebar_open = !docs.right_sidebar_open;
    Ok(json!({ "right_sidebar_open": docs.right_sidebar_open }))
}

pub fn handle_view_select_sidebar_tab(session: &mut Session, args: &Value) -> Result<Value> {
    let group_id = args.get("group_id").and_then(Value::as_str).unwrap_or("");
    let tab_index = args.get("tab_index").and_then(Value::as_u64).unwrap_or(0) as usize;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    match group_id {
        "top" => docs.right_active_group_tab[0] = tab_index,
        "bottom" => docs.right_active_group_tab[1] = tab_index,
        _ => {}
    }
    Ok(json!({}))
}

pub fn handle_view_toggle_sidebar_flyout(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_str);
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    docs.right_flyout = match id {
        Some(target) if docs.right_flyout.as_deref() != Some(target) => Some(target.to_string()),
        _ => None,
    };
    Ok(json!({}))
}

pub fn handle_view_zoom_step(session: &mut Session, args: &Value) -> Result<Value> {
    let delta = args.get("delta").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let base_fit = args.get("fit_zoom").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let cur = doc.zoom_override.unwrap_or(base_fit).max(0.05);
    let factor = 2.0f32.powf((delta / 240.0).clamp(-2.0, 2.0));
    let next = (cur * factor).clamp(0.05, 32.0);
    doc.zoom_override = Some(next);
    Ok(json!({ "zoom": next }))
}

pub fn handle_view_zoom_set(session: &mut Session, args: &Value) -> Result<Value> {
    let zoom = args
        .get("zoom")
        .and_then(Value::as_f64)
        .map(|v| (v as f32).clamp(0.05, 32.0))
        .ok_or_else(|| invalid("painter.view.zoomSet", "missing numeric `zoom`"))?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.zoom_override = Some(zoom);
    Ok(json!({ "zoom": zoom }))
}

pub fn handle_view_zoom_reset(session: &mut Session, args: &Value) -> Result<Value> {
    let fit = args.get("fit").and_then(Value::as_bool).unwrap_or(true);
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.zoom_override = if fit { None } else { Some(1.0) };
    doc.pan = [0.0, 0.0];
    Ok(json!({ "fit": fit, "zoom": doc.zoom_override }))
}

pub fn handle_view_pan(session: &mut Session, args: &Value) -> Result<Value> {
    let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.pan[0] += dx;
    doc.pan[1] += dy;
    Ok(json!({ "pan": doc.pan }))
}

pub fn handle_fonts_load_system(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let total = docs.fonts.ensure_system_fonts_loaded();
    Ok(json!({ "system_loaded": docs.fonts.system_loaded, "font_count": total }))
}

pub fn handle_menu_save_stub(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = docs.active_doc_mut() else {
        return Err(EngineError::Failed("no active document to save".to_string()));
    };
    let Some(existing_path) = doc.file_path.clone() else {
        return Err(EngineError::Failed(
            "document has no file path yet; use File > Export (.ora / .png) or `painter.doc.export`".to_string(),
        ));
    };
    let report = save_document_to_path(doc, Path::new(&existing_path), 92)?;
    doc.dirty = false;
    Ok(json!({ "path": report.path, "bytes_written": report.bytes_written }))
}

pub fn handle_menu_placeholder(_session: &mut Session, args: &Value) -> Result<Value> {
    let item = args.get("item").and_then(Value::as_str).unwrap_or("unknown");
    Ok(json!({ "status": "placeholder", "item": item }))
}
