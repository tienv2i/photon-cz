use std::sync::Arc;

use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_cz_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec, UiState};
use serde_json::{Value, json};

use super::{ColorRange, RangeParams, proxy_size};
use crate::doc::{PainterDocument, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::preview_worker::LatestWinsWorker;
use crate::selection::{SelectOp, SelectionMask};
use crate::selection_extra_handlers::selection_result;
use crate::selection_magnetic::sample_pixel;
use crate::selection_wand::combine_selection;
use crate::tools::PainterState;

pub(crate) const KIND: &str = "painter.select.colorRange";

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub doc_id: u64,
    pub size: PixelSize,
    pub gray: Arc<Vec<u8>>,
}

#[derive(Default)]
pub(crate) struct PreviewWorker(Option<LatestWinsWorker<(PainterDocument, RangeParams), Preview>>);

pub fn poll_color_range_preview(session: &mut Session) -> Option<Preview> {
    let worker = session.slot_mut::<PreviewWorker>().ok()?;
    let (_, preview) = worker.0.as_ref()?.poll_latest()?;
    let doc = session.slot::<PainterDocumentSlot>().ok()?.active_doc()?;
    if doc.id != preview.doc_id {
        return None;
    }
    session.slot_mut::<PainterState>().ok()?.color_range_preview = Some(preview.clone());
    Some(preview)
}

pub(crate) fn handle_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    if let Some(worker) = session.slot::<PreviewWorker>()?.0.as_ref() {
        worker.cancel();
    }
    session.slot_mut::<PainterState>()?.color_range_preview = None;
    Ok(json!({}))
}

pub(crate) fn handle_apply(session: &mut Session, args: &Value) -> Result<Value> {
    let params = parse(args)?;
    let op = params.op.unwrap_or(session.slot::<PainterState>()?.selection_op);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    check_doc(doc, &params)?;
    let incoming = SelectionMask::from_coverage(&coverage(doc, &params, doc.size), doc.size);
    let next = combine_selection(doc.selection.as_ref(), incoming, op, doc.size);
    doc.set_selection(next, op == SelectOp::Replace);
    let result = selection_result(doc.selection.as_ref());
    handle_cancel(session, &Value::Null)?;
    Ok(result)
}

pub(crate) fn handle_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let params = parse(args)?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
    check_doc(doc, &params)?;
    let size = proxy_size(doc.size);
    let mut result = json!({ "width": size.width, "height": size.height });
    if !params.include_pixels && size.width * size.height > 128 * 128 {
        let doc = doc.clone();
        let worker = session.slot_mut::<PreviewWorker>()?.0.get_or_insert_with(|| {
            LatestWinsWorker::spawn("color-range-preview", |(doc, params), cancel| make_preview(&doc, &params, cancel))
        });
        result["generation"] = json!(worker.submit((doc, params)));
        return Ok(result);
    }
    let preview = make_preview(doc, &params, &|| false).ok_or_else(no_doc)?;
    if params.include_pixels {
        result["mask"] = json!(&preview.gray);
    }
    session.slot_mut::<PainterState>()?.color_range_preview = Some(preview);
    Ok(result)
}

fn make_preview(doc: &PainterDocument, params: &RangeParams, cancel: &dyn Fn() -> bool) -> Option<Preview> {
    let size = proxy_size(doc.size);
    let range = ColorRange::new(params);
    let mut gray = Vec::with_capacity(size.width as usize * size.height as usize);
    let sx = doc.size.width as f32 / size.width.max(1) as f32;
    let sy = doc.size.height as f32 / size.height.max(1) as f32;
    for y in 0..size.height {
        if cancel() {
            return None;
        }
        let dy = (y as f32 + 0.5) * sy;
        gray.extend((0..size.width).map(|x| {
            let dx = (x as f32 + 0.5) * sx;
            let pixel = sample_pixel(doc, dx as i32, dy as i32, params.sample_all_layers);
            (range.coverage(pixel, [dx, dy]) * 255.0).round() as u8
        }));
    }
    Some(Preview { doc_id: doc.id, size, gray: Arc::new(gray) })
}

fn parse(args: &Value) -> Result<RangeParams> {
    let params: RangeParams = serde_json::from_value(args.clone())
        .map_err(|err| EngineError::InvalidParams { command: KIND.to_string(), message: err.to_string() })?;
    if params.samples.len().max(params.exclude_samples.len()).max(params.sample_points.len()) > 64 {
        return Err(EngineError::InvalidParams {
            command: KIND.to_string(),
            message: "at most 64 inclusion and exclusion samples are supported".to_string(),
        });
    }
    Ok(params)
}

fn coverage(doc: &PainterDocument, params: &RangeParams, size: PixelSize) -> Vec<f32> {
    let range = ColorRange::new(params);
    let sx = doc.size.width as f32 / size.width.max(1) as f32;
    let sy = doc.size.height as f32 / size.height.max(1) as f32;
    (0..size.height)
        .flat_map(|y| {
            let range = &range;
            (0..size.width).map(move |x| {
                let dx = (x as f32 + 0.5) * sx;
                let dy = (y as f32 + 0.5) * sy;
                range.coverage(sample_pixel(doc, dx as i32, dy as i32, params.sample_all_layers), [dx, dy])
            })
        })
        .collect()
}

fn check_doc(doc: &PainterDocument, params: &RangeParams) -> Result<()> {
    if params.doc_id.is_some_and(|id| id != doc.id) {
        return Err(EngineError::Failed("Color Range document changed".to_string()));
    }
    Ok(())
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

pub(crate) fn handle_dialog(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot::<PainterState>()?;
    let rgb = [ws.fg_color.r, ws.fg_color.g, ws.fg_color.b];
    let doc_id = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?.id;
    let fields = json!({
        "doc_id": doc_id,
        "preset": "sampled_colors", "samples": [rgb], "exclude_samples": [], "sample_points": [],
        "fuzziness": 40, "localized": false, "range_px": 100, "invert": false, "include_pixels": false,
    });
    let presets = [
        "sampled_colors",
        "reds",
        "yellows",
        "greens",
        "cyans",
        "blues",
        "magentas",
        "highlights",
        "midtones",
        "shadows",
        "skin_tones",
    ];
    let field_specs = [
        field(
            "preset",
            "painter.color_range.preset",
            DialogFieldKind::LocalizedSelect {
                options: presets
                    .into_iter()
                    .map(|id| DialogChoice { value: id.to_string(), label: format!("painter.color_range.{id}") })
                    .collect(),
            },
        ),
        field(
            "fuzziness",
            "painter.color_range.fuzziness",
            DialogFieldKind::Number { min: 0.0, max: 200.0, step: 1.0 },
        ),
        field("localized", "painter.color_range.localized", DialogFieldKind::Toggle),
        field("range_px", "painter.color_range.range", DialogFieldKind::Number { min: 1.0, max: 500.0, step: 1.0 }),
        field("invert", "painter.menu.select.inverse", DialogFieldKind::Toggle),
    ];
    session.execute(CommandInvocation::new("painter.select.colorRange.preview", fields.clone()))?;
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": KIND, "title_key": "painter.menu.select.color_range", "confirm_command": KIND,
            "fields": fields, "field_specs": field_specs, "live_preview": true,
            "preview_command": "painter.select.colorRange.preview",
        "cancel_command": "painter.select.colorRange.cancel",
        }),
    ))?;
    Ok(json!({ "opened": KIND }))
}

fn field(key: &str, label: &str, kind: DialogFieldKind) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: String::new(),
        label_key: Some(label.to_string()),
        kind,
        disabled: false,
    }
}

pub(crate) fn handle_pick(session: &mut Session, args: &Value) -> Result<Value> {
    let xy = |key| {
        args.get(key).and_then(Value::as_f64).ok_or_else(|| EngineError::InvalidParams {
            command: "painter.select.colorRange.pick".to_string(),
            message: format!("missing {key}"),
        })
    };
    let [x, y] = [xy("x")?, xy("y")?];
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("replace");
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
    if x < 0.0 || y < 0.0 || x >= f64::from(doc.size.width) || y >= f64::from(doc.size.height) {
        return Ok(json!({ "picked": false }));
    }
    let doc_id = doc.id;
    let [r, g, b, _] = sample_pixel(doc, x as i32, y as i32, true);
    let ui = session.slot_mut::<UiState>()?;
    let dlg = ui
        .dialogs
        .last_mut()
        .filter(|d| d.kind == KIND)
        .ok_or_else(|| EngineError::Failed("Color Range dialog is closed".to_string()))?;
    if dlg.fields.get("doc_id").and_then(Value::as_u64) != Some(doc_id) {
        return Err(EngineError::Failed("Color Range document changed".to_string()));
    }
    let mut fields = dlg.fields.clone();
    let append = |key: &str, value: Value, fields: &mut std::collections::BTreeMap<String, Value>| {
        let mut items = fields.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        if items.len() < 64 {
            items.push(value);
        }
        fields.insert(key.to_string(), Value::Array(items));
    };
    match mode {
        "add" => {
            append("samples", json!([r, g, b]), &mut fields);
            append("sample_points", json!([x, y]), &mut fields);
        }
        "subtract" => append("exclude_samples", json!([r, g, b]), &mut fields),
        _ => {
            fields.insert("samples".to_string(), json!([[r, g, b]]));
            fields.insert("exclude_samples".to_string(), json!([]));
            fields.insert("sample_points".to_string(), json!([[x, y]]));
        }
    }
    fields.insert("preset".to_string(), json!("sampled_colors"));
    dlg.fields = fields.clone();
    ui.bump_revision();
    session.execute(CommandInvocation::new("painter.select.colorRange.preview", json!(fields)))?;
    Ok(json!({ "picked": true, "rgb": [r, g, b] }))
}
