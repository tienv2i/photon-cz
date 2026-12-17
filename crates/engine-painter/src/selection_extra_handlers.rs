//! Magic Wand, Quick Select, selection options, Selection Modify & Modify dialog handlers (`L2`, zero GUI).

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::selection::{SelectOp, SelectionMask};
use crate::selection_wand::{SampleBuffer, combine_selection, magic_wand_mask, quick_select_mask_ex};
use crate::tools::PainterState;

mod options;
mod related;
pub use options::{handle_select_options_set, handle_toggle_selection_edges};
pub use related::{can_reselect, handle_grow, handle_reselect, handle_similar};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

pub(crate) fn selection_result(sel: Option<&SelectionMask>) -> Value {
    match sel.and_then(SelectionMask::bounds) {
        Some(b) => json!({ "active": true, "bounds": { "x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1 } }),
        None => {
            json!({ "active": false, "warning": "No pixels are selected.", "warning_key": "painter.select.warning.empty" })
        }
    }
}

fn parse_op(args: &Value, default: SelectOp) -> SelectOp {
    match args.get("op").or_else(|| args.get("mode")).and_then(Value::as_str) {
        Some(raw) => SelectOp::parse(Some(raw)),
        None => default,
    }
}

pub fn handle_select_magic_wand(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.select.magic_wand";
    let x = args.get("x").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "missing numeric `x`"))?.round() as i32;
    let y = args.get("y").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "missing numeric `y`"))?.round() as i32;
    let (def_tol, def_cont, def_aa, def_all) = {
        let ws = session.slot::<PainterState>()?;
        (ws.quick_select_tolerance, ws.quick_select_contiguous, ws.selection_anti_alias, ws.quick_select_sample_all)
    };
    let tol = args.get("tolerance").and_then(Value::as_u64).map_or(def_tol, |v| v.min(255) as u8);
    let contiguous = args.get("contiguous").and_then(Value::as_bool).unwrap_or(def_cont);
    let anti_alias = args.get("anti_alias").and_then(Value::as_bool).unwrap_or(def_aa);
    let sample_all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(def_all);
    let op = parse_op(args, SelectOp::Replace);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    if !sample_all && doc.active_layer().is_some_and(|l| matches!(l.kind, LayerKind::Group { .. })) {
        return Err(EngineError::Failed(
            "Cannot use Magic Wand on a layer group (enable Sample All Layers or pick a layer).".to_string(),
        ));
    }
    let buf = SampleBuffer::from_document(doc, sample_all);
    let incoming = magic_wand_mask(&buf, (x, y), tol, contiguous, anti_alias);
    let selection = combine_selection(doc.selection.as_ref(), incoming, op, doc.size);
    doc.set_selection(selection, op == SelectOp::Replace);
    Ok(selection_result(doc.selection.as_ref()))
}

fn parse_quick_points(args: &Value, cmd: &str) -> Result<Vec<[f32; 2]>> {
    if let Some(arr) = args.get("points").and_then(Value::as_array) {
        let mut pts = Vec::with_capacity(arr.len());
        for item in arr {
            if let Some(pair) = item.as_array()
                && let (Some(x), Some(y)) = (pair.first().and_then(Value::as_f64), pair.get(1).and_then(Value::as_f64))
            {
                pts.push([x as f32, y as f32]);
            } else if let (Some(x), Some(y)) =
                (item.get("x").and_then(Value::as_f64), item.get("y").and_then(Value::as_f64))
            {
                pts.push([x as f32, y as f32]);
            }
        }
        if !pts.is_empty() {
            return Ok(pts);
        }
    }
    if let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64)) {
        return Ok(vec![[x as f32, y as f32]]);
    }
    Err(invalid(cmd, "expected `points` array or numeric `{ x, y }`"))
}

pub fn handle_select_quick(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.select.quick";
    let pts = parse_quick_points(args, cmd)?;
    let (def_tol, def_all, def_aa) = {
        let ws = session.slot::<PainterState>()?;
        (ws.quick_select_tolerance, ws.quick_select_sample_all, ws.selection_anti_alias)
    };
    let radius = if let Some(r) = args.get("radius").and_then(Value::as_f64) {
        r as f32
    } else if let Some(s) = args.get("size").and_then(Value::as_f64) {
        (s as f32 * 0.5).max(1.0)
    } else {
        15.0
    };
    let tol = args.get("tolerance").and_then(Value::as_u64).map_or(def_tol, |v| v.min(255) as u8);
    let sample_all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(def_all);
    let op = parse_op(args, SelectOp::Add);
    let anti_alias = args.get("anti_alias").and_then(Value::as_bool).unwrap_or(def_aa);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let dw = doc.size.width as f32;
    let dh = doc.size.height as f32;
    let all_off_canvas = pts.iter().all(|&[px, py]| px < 0.0 || py < 0.0 || px >= dw || py >= dh);
    if all_off_canvas {
        doc.set_selection(None, true);
        return Ok(selection_result(None));
    }
    let buf = SampleBuffer::from_document(doc, sample_all);
    let incoming = quick_select_mask_ex(&buf, &pts, radius, tol, anti_alias);
    let selection = combine_selection(doc.selection.as_ref(), incoming, op, doc.size);
    doc.set_selection(selection, op == SelectOp::Replace);
    Ok(selection_result(doc.selection.as_ref()))
}

fn apply_modify(
    session: &mut Session,
    f: impl FnOnce(&SelectionMask, crate::geom::PixelSize) -> SelectionMask,
) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let Some(cur) = doc.selection.as_ref().filter(|m| !m.is_empty()) else {
        return Ok(selection_result(None));
    };
    let next = f(cur, doc.size);
    doc.selection = (!next.is_empty()).then_some(next);
    doc.touch_selection();
    Ok(selection_result(doc.selection.as_ref()))
}

pub fn handle_select_modify_feather(session: &mut Session, args: &Value) -> Result<Value> {
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(4.0).clamp(0.1, 500.0) as f32;
    apply_modify(session, |m, sz| m.feathered(radius, sz))
}

pub fn handle_select_modify_expand(session: &mut Session, args: &Value) -> Result<Value> {
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(4.0).round().clamp(1.0, 500.0) as u32;
    apply_modify(session, |m, sz| m.expanded(radius, sz))
}

pub fn handle_select_modify_contract(session: &mut Session, args: &Value) -> Result<Value> {
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(4.0).round().clamp(1.0, 500.0) as u32;
    apply_modify(session, |m, sz| m.contracted(radius, sz))
}

pub fn handle_select_modify_smooth(session: &mut Session, args: &Value) -> Result<Value> {
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(4.0).round().clamp(1.0, 500.0) as u32;
    apply_modify(session, |m, sz| m.smoothed(radius, sz))
}

pub fn handle_select_modify_border(session: &mut Session, args: &Value) -> Result<Value> {
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(4.0).round().clamp(1.0, 200.0) as u32;
    apply_modify(session, |m, sz| m.bordered(radius, sz))
}

struct ModifyDialogSpec {
    kind: &'static str,
    title: &'static str,
    title_key: &'static str,
    confirm_command: &'static str,
    min: f64,
    max: f64,
    step: f64,
    default: f64,
}

fn open_modify_dialog(session: &mut Session, spec: ModifyDialogSpec) -> Result<Value> {
    let field_specs = vec![DialogFieldSpec {
        key: "radius".to_string(),
        label: "Radius (px)".to_string(),
        label_key: Some("painter.dialog.radius_px".to_string()),
        kind: DialogFieldKind::Number { min: spec.min, max: spec.max, step: spec.step },
        disabled: false,
    }];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": spec.kind,
            "title": spec.title,
            "title_key": spec.title_key,
            "confirm_command": spec.confirm_command,
            "fields": { "radius": spec.default },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": spec.kind }))
}

pub fn handle_dialog_select_feather(session: &mut Session, _args: &Value) -> Result<Value> {
    open_modify_dialog(
        session,
        ModifyDialogSpec {
            kind: "painter.select.feather",
            title: "Feather Selection",
            title_key: "painter.menu.select.modify.feather",
            confirm_command: "painter.select.modify.feather",
            min: 0.1,
            max: 500.0,
            step: 0.5,
            default: 4.0,
        },
    )
}

pub fn handle_dialog_select_expand(session: &mut Session, _args: &Value) -> Result<Value> {
    open_modify_dialog(
        session,
        ModifyDialogSpec {
            kind: "painter.select.expand",
            title: "Expand Selection",
            title_key: "painter.menu.select.modify.expand",
            confirm_command: "painter.select.modify.expand",
            min: 1.0,
            max: 500.0,
            step: 1.0,
            default: 4.0,
        },
    )
}

pub fn handle_dialog_select_contract(session: &mut Session, _args: &Value) -> Result<Value> {
    open_modify_dialog(
        session,
        ModifyDialogSpec {
            kind: "painter.select.contract",
            title: "Contract Selection",
            title_key: "painter.menu.select.modify.contract",
            confirm_command: "painter.select.modify.contract",
            min: 1.0,
            max: 500.0,
            step: 1.0,
            default: 4.0,
        },
    )
}

pub fn handle_dialog_select_smooth(session: &mut Session, _args: &Value) -> Result<Value> {
    open_modify_dialog(
        session,
        ModifyDialogSpec {
            kind: "painter.select.smooth",
            title: "Smooth Selection",
            title_key: "painter.menu.select.modify.smooth",
            confirm_command: "painter.select.modify.smooth",
            min: 1.0,
            max: 500.0,
            step: 1.0,
            default: 4.0,
        },
    )
}

pub fn handle_dialog_select_border(session: &mut Session, _args: &Value) -> Result<Value> {
    open_modify_dialog(
        session,
        ModifyDialogSpec {
            kind: "painter.select.border",
            title: "Border Selection",
            title_key: "painter.menu.select.modify.border",
            confirm_command: "painter.select.modify.border",
            min: 1.0,
            max: 200.0,
            step: 1.0,
            default: 4.0,
        },
    )
}
