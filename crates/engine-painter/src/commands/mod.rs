//! Painter command registry split by domain submodule.

mod color_picker;
mod doc;
mod filter;
mod layer;
mod paint;
mod selection;
mod selection_edit;
mod selection_object;
mod selection_refine;
mod selection_smart;
mod vector;

use photon_painter_engine_core::Session;
use photon_painter_engine_core::registry::{CommandSpec, EnabledFn, RunFn};
use serde_json::{Value, json};

use crate::{PainterDocumentSlot, retouch_handlers};

pub(super) fn has_active_doc(s: &Session) -> std::result::Result<(), String> {
    if s.slot::<PainterDocumentSlot>().is_ok_and(|d| d.active_doc().is_some()) {
        Ok(())
    } else {
        Err("no active painter document".to_string())
    }
}

pub(super) fn empty_schema() -> Value {
    json!({ "type": "object" })
}

pub(super) fn cmd(
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    enabled: EnabledFn,
    run: RunFn,
    undoable: bool,
) -> CommandSpec {
    CommandSpec { id, label, summary, params_schema: empty_schema(), enabled, run, journal: true, undoable }
}

pub(super) fn cmd_schema(
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    params_schema: Value,
    enabled: EnabledFn,
    run: RunFn,
    undoable: bool,
) -> CommandSpec {
    CommandSpec { id, label, summary, params_schema, enabled, run, journal: true, undoable }
}

/// Non-undoable, non-journaled command for high-frequency picker field edits.
pub(super) fn cmd_quiet_schema(
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    params_schema: Value,
    enabled: EnabledFn,
    run: RunFn,
) -> CommandSpec {
    CommandSpec { id, label, summary, params_schema, enabled, run, journal: false, undoable: false }
}

/// Registers Painter slots, commands, controls, and EN/VI i18n translations into `Install`.
pub(crate) fn build_painter_commands() -> Vec<CommandSpec> {
    let mut cmds = Vec::new();
    cmds.extend(color_picker::commands());
    cmds.extend(doc::commands());
    cmds.extend(layer::commands());
    cmds.extend(paint::commands());
    cmds.extend(selection::commands());
    cmds.extend(selection_edit::commands());
    cmds.extend(selection_object::commands());
    cmds.extend(selection_refine::commands());
    cmds.extend(selection_smart::commands());
    cmds.extend(filter::commands());
    cmds.extend(vector::commands());
    cmds.extend(retouch_handlers::build_retouch_commands());
    cmds
}
