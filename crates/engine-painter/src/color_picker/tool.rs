//! Temporary Eyedropper tool ownership while a foreground/background Color Picker is open (`L2`).
//!
//! Opening the picker makes the Eyedropper the active tool so a canvas click samples into the dialog,
//! and closing it puts the previous tool back. The switch is never a history step. A tool the user
//! picks while the picker is open stands, and a picker opened while a stroke/gesture or an inline
//! text edit is running does not steal the tool from it.

use photon_painter_engine_core::{Result, Session};
use photon_painter_engine_ui::UiState;

use crate::PainterState;
use crate::tools::PainterTool;

use super::fields::{KIND, find_dialog};

fn picker_open(session: &Session) -> Result<bool> {
    let ui = session.slot::<UiState>()?;
    Ok(ui.dialogs.iter().any(|d| d.kind == KIND))
}

fn picker_count(session: &Session) -> Result<usize> {
    let ui = session.slot::<UiState>()?;
    Ok(ui.dialogs.iter().filter(|d| d.kind == KIND).count())
}

/// Tool bookkeeping run when a picker dialog opens. `defer` lets the UI keep a running canvas gesture's
/// tool until its release; [`sync`] then switches.
pub fn on_open(session: &mut Session, defer: bool) -> Result<PainterTool> {
    let ws = session.slot_mut::<PainterState>()?;
    let busy = ws.active_inline_text.is_some() || ws.active_stroke.is_some();
    if ws.active_inline_text.is_some() {
        // Another tool would commit the inline edit: the picker leaves it alone.
        ws.color_picker_tool_restore = None;
        return Ok(ws.active_tool);
    }
    if ws.active_tool == PainterTool::Eyedropper {
        return Ok(ws.active_tool);
    }
    if ws.color_picker_tool_restore.is_none() {
        ws.color_picker_tool_restore = Some(ws.active_tool);
    }
    if defer || busy {
        return Ok(ws.active_tool);
    }
    ws.active_tool = PainterTool::Eyedropper;
    Ok(ws.active_tool)
}

/// Switches to the Eyedropper once a gesture/stroke that deferred the switch has finished.
pub fn sync(session: &mut Session) -> Result<bool> {
    if !picker_open(session)? {
        return Ok(false);
    }
    let ws = session.slot_mut::<PainterState>()?;
    if ws.active_inline_text.is_some() || ws.active_stroke.is_some() {
        return Ok(false);
    }
    let Some(previous) = ws.color_picker_tool_restore else { return Ok(false) };
    if ws.active_tool == previous {
        ws.active_tool = PainterTool::Eyedropper;
        return Ok(true);
    }
    Ok(false)
}

/// A tool the user chooses while the picker is open stands; it is no longer replaced on close.
pub fn on_explicit_select(session: &mut Session) -> Result<()> {
    if !picker_open(session)? {
        return Ok(());
    }
    session.slot_mut::<PainterState>()?.color_picker_tool_restore = None;
    Ok(())
}

/// Restores the tool the picker replaced once no picker dialog remains open.
pub fn on_close(session: &mut Session) -> Result<Option<PainterTool>> {
    if picker_count(session)? > 0 {
        return Ok(None);
    }
    let ws = session.slot_mut::<PainterState>()?;
    let Some(previous) = ws.color_picker_tool_restore.take() else { return Ok(None) };
    if ws.active_tool == PainterTool::Eyedropper {
        ws.active_tool = previous;
        return Ok(Some(previous));
    }
    Ok(None)
}

/// Restores after an OK commit, which closes the dialog only after the command returns.
pub fn on_commit(session: &mut Session, target_bg: bool) -> Result<Option<PainterTool>> {
    let other_open = {
        let ui = session.slot::<UiState>()?;
        ui.dialogs.iter().any(|d| {
            d.kind == KIND && (d.fields.get("target").and_then(serde_json::Value::as_str) == Some("bg")) != target_bg
        })
    };
    if other_open {
        return Ok(None);
    }
    let ws = session.slot_mut::<PainterState>()?;
    let Some(previous) = ws.color_picker_tool_restore.take() else { return Ok(None) };
    if ws.active_tool == PainterTool::Eyedropper {
        ws.active_tool = previous;
        return Ok(Some(previous));
    }
    Ok(None)
}

/// Closes the picker dialog (if still present) and restores the tool.
pub fn close(session: &mut Session, dialog_id: Option<u64>) -> Result<Option<u64>> {
    let removed = {
        let ui = session.slot_mut::<UiState>()?;
        match find_dialog(ui, dialog_id) {
            Some(idx) => {
                let dialog = ui.dialogs.remove(idx);
                ui.bump_revision();
                Some(dialog.id)
            }
            None => None,
        }
    };
    on_close(session)?;
    Ok(removed)
}
