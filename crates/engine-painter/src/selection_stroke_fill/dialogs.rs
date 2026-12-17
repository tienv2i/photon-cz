use photon_painter_engine_core::{CommandInvocation, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::paint::BrushBlendMode;

pub(crate) fn handle_fill_dialog(session: &mut Session, _args: &Value) -> Result<Value> {
    let contents = choices(
        "contents",
        "painter.edit.contents",
        &[
            ("foreground", "painter.edit.foreground"),
            ("background", "painter.edit.background"),
            ("color", "painter.edit.color_choice"),
            ("pattern", "painter.edit.pattern"),
        ],
    );
    open(session, "painter.edit.fill", "painter.menu.edit.fill", vec![contents], json!({ "contents": "foreground" }))
}

pub(crate) fn handle_stroke_dialog(session: &mut Session, _args: &Value) -> Result<Value> {
    let location = choices(
        "location",
        "painter.edit.stroke.location",
        &[
            ("inside", "painter.edit.stroke.inside"),
            ("center", "painter.edit.stroke.center"),
            ("outside", "painter.edit.stroke.outside"),
        ],
    );
    let mode = choices(
        "mode",
        "painter.edit.stroke.mode",
        &[("line", "painter.edit.stroke.line"), ("brush", "painter.tool.brush")],
    );
    let width = field("width", "painter.select.width", DialogFieldKind::Number { min: 1.0, max: 250.0, step: 1.0 });
    open(
        session,
        "painter.edit.stroke",
        "painter.menu.edit.stroke",
        vec![width, location, mode],
        json!({ "location": "center", "width": 2, "mode": "line" }),
    )
}

fn choices(key: &str, label: &str, options: &[(&str, &str)]) -> DialogFieldSpec {
    field(
        key,
        label,
        DialogFieldKind::LocalizedSelect {
            options: options
                .iter()
                .map(|&(value, label)| DialogChoice { value: value.to_string(), label: label.to_string() })
                .collect(),
        },
    )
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

fn open(
    session: &mut Session,
    command: &str,
    title_key: &str,
    mut specs: Vec<DialogFieldSpec>,
    mut fields: Value,
) -> Result<Value> {
    let fg = session.slot::<crate::PainterState>()?.fg_color;
    fields["color"] = json!(format!("#{:02x}{:02x}{:02x}", fg.r, fg.g, fg.b));
    fields["opacity"] = json!(100.0);
    fields["blend_mode"] = json!("normal");
    fields["preserve_transparency"] = json!(false);
    specs.extend([
        field("color", "painter.edit.color", DialogFieldKind::Text),
        field("opacity", "painter.options.opacity", DialogFieldKind::Number { min: 1.0, max: 100.0, step: 1.0 }),
        field(
            "blend_mode",
            "painter.edit.blend",
            DialogFieldKind::LocalizedSelect {
                options: BrushBlendMode::ALL
                    .iter()
                    .map(|mode| DialogChoice {
                        value: mode.id().to_string(),
                        label: format!("painter.brush.blend.{}", mode.id()),
                    })
                    .collect(),
            },
        ),
        field("preserve_transparency", "painter.edit.preserve_transparency", DialogFieldKind::Toggle),
    ]);
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": command, "title_key": title_key, "confirm_command": command, "fields": fields, "field_specs": specs,
        }),
    ))?;
    Ok(json!({ "opened": command }))
}
