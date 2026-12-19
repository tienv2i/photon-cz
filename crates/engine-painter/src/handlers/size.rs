use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use super::invalid;
use crate::dimensions::MAX_DPI;
use crate::doc::{
    CanvasAnchor, CanvasBgChoice, MAX_CANVAS_SIDE, PainterDocumentSlot, parse_hex_rgb, preview_canvas_size,
};

fn parse_dim_field(args: &Value, key: &str, fallback: u32) -> u32 {
    args.get(key)
        .and_then(|v| {
            v.as_f64()
                .map(|n| n.round() as u32)
                .or_else(|| v.as_u64().map(|n| n as u32))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
        })
        .unwrap_or(fallback)
        .clamp(1, MAX_CANVAS_SIDE)
}

pub fn handle_doc_resize(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h, cur_dpi) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi)
    };
    let width = parse_dim_field(args, "width", cur_w);
    let height = parse_dim_field(args, "height", cur_h);
    let dpi = parse_dim_field(args, "dpi", u32::from(cur_dpi)).clamp(1, u32::from(MAX_DPI)) as u16;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.resize_image(width, height, dpi);
    Ok(json!({ "width": doc.size.width, "height": doc.size.height, "dpi": doc.dpi }))
}

pub fn handle_doc_canvas_size(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h, cur_bg) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.background_rgba)
    };
    let width = parse_dim_field(args, "width", cur_w);
    let height = parse_dim_field(args, "height", cur_h);
    let anchor = match args.get("anchor") {
        None => CanvasAnchor::Center,
        Some(value) => value
            .as_str()
            .and_then(CanvasAnchor::from_id)
            .ok_or_else(|| invalid("painter.doc.canvasSize", "painter.dialog.invalid_anchor"))?,
    };
    let bg_choice = match args.get("bg_choice") {
        None => CanvasBgChoice::KeepCurrent,
        Some(value) => value
            .as_str()
            .and_then(CanvasBgChoice::from_id)
            .ok_or_else(|| invalid("painter.doc.canvasSize", "painter.dialog.invalid_bg_choice"))?,
    };
    let bg_rgba = if bg_choice == CanvasBgChoice::KeepCurrent {
        None
    } else if bg_choice == CanvasBgChoice::Custom {
        let raw_hex = args
            .get("bg_color")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("painter.doc.canvasSize", "painter.dialog.invalid_bg_color"))?;
        let rgb = parse_hex_rgb(raw_hex)
            .ok_or_else(|| invalid("painter.doc.canvasSize", "painter.dialog.invalid_bg_color"))?;
        Some(bg_choice.resolve_rgba(rgb, cur_bg))
    } else {
        Some(bg_choice.resolve_rgba([255, 255, 255], cur_bg))
    };
    let old_size = crate::geom::PixelSize { width: cur_w, height: cur_h };
    let preview = preview_canvas_size(old_size, width, height, anchor);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.resize_canvas_with_bg(width, height, anchor, bg_rgba);
    Ok(json!({
        "width": doc.size.width,
        "height": doc.size.height,
        "offset_x": preview.offset_x,
        "offset_y": preview.offset_y,
        "bg_rgba": doc.background_rgba,
    }))
}

fn num_field(key: &str, label: &str, label_key: &str, max: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min: 1.0, max, step: 1.0 },
        disabled: false,
    }
}

pub fn handle_dialog_image_size(session: &mut Session, _args: &Value) -> Result<Value> {
    let (w, h, dpi) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi)
    };
    let field_specs = vec![
        num_field("width", "Width (px)", "painter.dialog.width_px", f64::from(MAX_CANVAS_SIDE)),
        num_field("height", "Height (px)", "painter.dialog.height_px", f64::from(MAX_CANVAS_SIDE)),
        num_field("dpi", "Resolution (PPI)", "painter.new_doc.resolution", f64::from(MAX_DPI)),
    ];
    session.execute(photon_painter_engine_core::CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.image_size",
            "title": "Image Size",
            "title_key": "painter.menu.image.size",
            "confirm_command": "painter.doc.resize",
            "fields": { "width": w, "height": h, "dpi": dpi },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "image_size" }))
}

pub fn handle_dialog_canvas_size(session: &mut Session, _args: &Value) -> Result<Value> {
    let (w, h, bg_rgba) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.background_rgba)
    };
    let default_hex = if bg_rgba[3] > 0 {
        format!("#{:02X}{:02X}{:02X}", bg_rgba[0], bg_rgba[1], bg_rgba[2])
    } else {
        "#FFFFFF".to_string()
    };
    let bg_choices = CanvasBgChoice::ALL
        .into_iter()
        .map(|choice| DialogChoice { value: choice.id().to_owned(), label: choice.i18n_key().to_owned() })
        .collect();
    let field_specs = vec![
        num_field("width", "Width (px)", "painter.dialog.width_px", f64::from(MAX_CANVAS_SIDE)),
        num_field("height", "Height (px)", "painter.dialog.height_px", f64::from(MAX_CANVAS_SIDE)),
        DialogFieldSpec {
            key: "anchor".to_string(),
            label: "Anchor".to_string(),
            label_key: Some("painter.dialog.anchor".to_string()),
            kind: DialogFieldKind::AnchorGrid {
                options: Box::new(std::array::from_fn(|i| {
                    let key = CanvasAnchor::ALL[i].id();
                    DialogChoice { value: key.to_owned(), label: format!("painter.transform.anchor.{key}") }
                })),
            },
            disabled: false,
        },
        DialogFieldSpec {
            key: "bg_choice".to_string(),
            label: "Background".to_string(),
            label_key: Some("painter.dialog.bg_fill".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: bg_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "bg_color".to_string(),
            label: "Custom Color (#RRGGBB)".to_string(),
            label_key: Some("painter.dialog.bg_color".to_string()),
            kind: DialogFieldKind::Text,
            disabled: false,
        },
    ];
    session.execute(photon_painter_engine_core::CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.canvas_size",
            "title": "Canvas Size",
            "title_key": "painter.menu.image.canvas_size",
            "confirm_command": "painter.doc.canvasSize",
            "fields": {
                "width": w,
                "height": h,
                "anchor": CanvasAnchor::Center.id(),
                "bg_choice": CanvasBgChoice::KeepCurrent.id(),
                "bg_color": default_hex,
            },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "canvas_size" }))
}
