//! Shared Move transaction boundaries for desktop, CLI, and MCP.

use photon_painter_engine_core::registry::CommandSpec;
use photon_painter_engine_core::{Result, Session};
use serde_json::json;

use crate::PainterState;
use crate::float_selection::{commit_active_float, handle_select_float_cancel};
use crate::selection_handlers::handle_layer_move_cancel;

pub(crate) fn finish_previous_move(session: &mut Session, command: &CommandSpec) -> Result<()> {
    let ws = session.slot::<PainterState>()?;
    if ws.active_float.is_none() && ws.active_move.is_none() {
        return Ok(());
    }
    let id = command.id;
    let changes_document = command.undoable
        || matches!(
            id,
            "painter.stroke.begin"
                | "painter.retouch.begin"
                | "painter.transform.begin"
                | "painter.layer.moveBegin"
                | "painter.select.outlineMoveBegin"
                | "painter.select.float"
                | "painter.pen.begin"
                | "painter.pen.addPoint"
                | "painter.text.inline.begin"
                | "painter.path.moveNodeBegin"
                | "painter.doc.close"
                | "painter.doc.closeOthers"
                | "painter.doc.closeRight"
                | "painter.doc.closeSaved"
                | "painter.doc.closeAll"
                | "painter.doc.open"
                | "painter.doc.select"
                | "painter.doc.openSplash"
                | "painter.doc.export"
                | "engine.history.undo"
                | "engine.history.redo"
        );
    if !changes_document {
        return Ok(());
    }

    if ws.active_move.is_some() && id != "painter.layer.moveEnd" {
        handle_layer_move_cancel(session, &json!({}))?;
    }
    match id {
        "engine.history.redo" => {
            handle_select_float_cancel(session, &json!({}))?;
        }
        "painter.select.drop" | "painter.select.float" => {}
        _ => commit_active_float(session)?,
    }
    Ok(())
}
