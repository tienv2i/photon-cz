use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use super::invalid;
use crate::dimensions::MAX_DPI;
use crate::doc::{
    CanvasAnchor, CanvasBgChoice, MAX_CANVAS_SIDE, PainterDocumentSlot, parse_hex_rgb, preview_canvas_size,
};
use crate::geom::PixelSize;
use crate::resample::{ImageResizeMode, ResampleFilter, preview_image_size};

fn parse_dim_field(cmd_id: &'static str, args: &Value, key: &str, fallback: u32, max_val: u32) -> Result<u32> {
    let Some(v) = args.get(key) else {
        return Ok(fallback.clamp(1, max_val));
    };
    let num = if let Some(n) = v.as_f64() {
        n
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<f64>().map_err(|_| invalid(cmd_id, format!("invalid {key} '{s}'")))?
    } else {
        return Err(invalid(cmd_id, format!("{key} must be a positive number")));
    };
    if !num.is_finite() || num < 1.0 {
        return Err(invalid(cmd_id, format!("{key} must be >= 1")));
    }
    Ok((num.round() as u32).clamp(1, max_val))
}

fn parse_bg_rgba(cmd_id: &'static str, args: &Value, cur_bg: [u8; 4]) -> Result<Option<[u8; 4]>> {
    let bg_choice = match args.get("bg_choice") {
        None => CanvasBgChoice::KeepCurrent,
        Some(value) => value
            .as_str()
            .and_then(CanvasBgChoice::from_id)
            .ok_or_else(|| invalid(cmd_id, "painter.dialog.invalid_bg_choice"))?,
    };
    if bg_choice == CanvasBgChoice::KeepCurrent {
        return Ok(None);
    }
    if bg_choice == CanvasBgChoice::Custom {
        let raw_hex = args
            .get("bg_color")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid(cmd_id, "painter.dialog.invalid_bg_color"))?;
        let rgb = parse_hex_rgb(raw_hex).ok_or_else(|| invalid(cmd_id, "painter.dialog.invalid_bg_color"))?;
        Ok(Some(bg_choice.resolve_rgba(rgb, cur_bg)))
    } else {
        Ok(Some(bg_choice.resolve_rgba([255, 255, 255], cur_bg)))
    }
}

pub fn handle_doc_resize(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h, cur_dpi, cur_bg) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi, doc.background_rgba)
    };
    let width = parse_dim_field("painter.doc.resize", args, "width", cur_w, MAX_CANVAS_SIDE)?;
    let height = parse_dim_field("painter.doc.resize", args, "height", cur_h, MAX_CANVAS_SIDE)?;
    let dpi = parse_dim_field("painter.doc.resize", args, "dpi", u32::from(cur_dpi), u32::from(MAX_DPI))? as u16;
    let mode = match args.get("mode") {
        None => ImageResizeMode::Exact,
        Some(value) => value
            .as_str()
            .and_then(ImageResizeMode::from_id)
            .ok_or_else(|| invalid("painter.doc.resize", "painter.resize.invalid_mode"))?,
    };
    let filter = match args.get("filter") {
        None => ResampleFilter::Lanczos,
        Some(value) => value
            .as_str()
            .and_then(ResampleFilter::from_id)
            .ok_or_else(|| invalid("painter.doc.resize", "painter.resize.invalid_filter"))?,
    };
    let bg_rgba = parse_bg_rgba("painter.doc.resize", args, cur_bg)?;
    let preview = preview_image_size(PixelSize { width: cur_w, height: cur_h }, width, height, mode);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.resize_image_with_options(width, height, dpi, filter, mode, bg_rgba);
    Ok(json!({
        "width": doc.size.width,
        "height": doc.size.height,
        "dpi": doc.dpi,
        "mode": mode.id(),
        "filter": filter.id(),
        "content_rect": {
            "x": preview.content_rect.x0,
            "y": preview.content_rect.y0,
            "width": preview.content_rect.width(),
            "height": preview.content_rect.height(),
        },
        "bg_rgba": doc.background_rgba,
    }))
}

pub fn handle_doc_canvas_size(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h, cur_bg) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.background_rgba)
    };
    let width = parse_dim_field("painter.doc.canvasSize", args, "width", cur_w, MAX_CANVAS_SIDE)?;
    let height = parse_dim_field("painter.doc.canvasSize", args, "height", cur_h, MAX_CANVAS_SIDE)?;
    let anchor = match args.get("anchor") {
        None => CanvasAnchor::Center,
        Some(value) => value
            .as_str()
            .and_then(CanvasAnchor::from_id)
            .ok_or_else(|| invalid("painter.doc.canvasSize", "painter.dialog.invalid_anchor"))?,
    };
    let bg_rgba = parse_bg_rgba("painter.doc.canvasSize", args, cur_bg)?;
    let old_size = PixelSize { width: cur_w, height: cur_h };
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
    let (w, h, dpi, bg_rgba) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi, doc.background_rgba)
    };
    let default_hex = if bg_rgba[3] > 0 {
        format!("#{:02X}{:02X}{:02X}", bg_rgba[0], bg_rgba[1], bg_rgba[2])
    } else {
        "#FFFFFF".to_string()
    };
    let mode_choices = ImageResizeMode::ALL
        .into_iter()
        .map(|mode| DialogChoice { value: mode.id().to_owned(), label: mode.i18n_key().to_owned() })
        .collect();
    let filter_choices = ResampleFilter::ALL
        .into_iter()
        .map(|filter| DialogChoice { value: filter.id().to_owned(), label: filter.i18n_key().to_owned() })
        .collect();
    let bg_choices = CanvasBgChoice::ALL
        .into_iter()
        .map(|choice| DialogChoice { value: choice.id().to_owned(), label: choice.i18n_key().to_owned() })
        .collect();
    let field_specs = vec![
        num_field("width", "Width (px)", "painter.dialog.width_px", f64::from(MAX_CANVAS_SIDE)),
        num_field("height", "Height (px)", "painter.dialog.height_px", f64::from(MAX_CANVAS_SIDE)),
        num_field("dpi", "Resolution (PPI)", "painter.new_doc.resolution", f64::from(MAX_DPI)),
        DialogFieldSpec {
            key: "mode".to_string(),
            label: "Resize Mode".to_string(),
            label_key: Some("painter.resize.mode".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: mode_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "filter".to_string(),
            label: "Resample Filter".to_string(),
            label_key: Some("painter.resize.filter".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: filter_choices },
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
            "kind": "painter.image_size",
            "title": "Image Size",
            "title_key": "painter.menu.image.size",
            "confirm_command": "painter.doc.resize",
            "fields": {
                "width": w,
                "height": h,
                "dpi": dpi,
                "mode": ImageResizeMode::Exact.id(),
                "filter": ResampleFilter::Lanczos.id(),
                "bg_choice": CanvasBgChoice::KeepCurrent.id(),
                "bg_color": default_hex,
            },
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
