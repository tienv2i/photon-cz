//! Session-local quick slots and reversible per-preset overrides.
use crate::tools::{BrushPreset, PainterState, default_brush_presets};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushWorkflow {
    pub slots: [Option<String>; 10],
    pub recent: Vec<String>,
    pub tweaks: BTreeMap<String, BrushPreset>,
    pub remember: bool,
}

impl Default for BrushWorkflow {
    fn default() -> Self {
        let presets = default_brush_presets();
        Self {
            slots: std::array::from_fn(|i| presets.get(i).map(|p| p.id.clone())),
            recent: vec!["hard_round".into()],
            tweaks: BTreeMap::new(),
            remember: false,
        }
    }
}
impl BrushWorkflow {
    pub fn visit(&mut self, id: &str) {
        self.recent.retain(|v| v != id);
        self.recent.insert(0, id.into());
        self.recent.truncate(8);
    }
    pub fn forget(&mut self, id: &str) {
        self.recent.retain(|v| v != id);
        self.tweaks.remove(id);
        for slot in &mut self.slots {
            if slot.as_deref() == Some(id) {
                *slot = None;
            }
        }
    }
}
fn invalid(cmd: &str, msg: &str) -> EngineError {
    EngineError::InvalidParams { command: cmd.into(), message: msg.into() }
}
pub fn current(ws: &PainterState) -> Option<&str> {
    ws.active_brush_preset_id.as_deref().or_else(|| ws.workflow.recent.first().map(String::as_str))
}
pub(crate) fn remember(ws: &mut PainterState) {
    if let Some(p) = ws.brush_presets.iter().find(|p| Some(p.id.as_str()) == current(ws)) {
        let mut saved = BrushPreset::capture_from_state(&p.id, &p.name, p.builtin, ws);
        saved.tags.clone_from(&p.tags);
        ws.workflow.tweaks.insert(p.id.clone(), saved);
    }
}

pub(crate) fn slot(session: &mut Session, args: &Value) -> Result<Value> {
    let bad = || invalid("painter.brushes.slot", "expected slot 1..10, assign or select, and a valid preset");
    let n = args.get("slot").and_then(Value::as_u64).filter(|v| (1..=10).contains(v)).ok_or_else(bad)?;
    let i = n as usize - 1;
    let ws = session.slot_mut::<PainterState>()?;
    match args.get("action").and_then(Value::as_str) {
        Some("assign") => {
            let id = args
                .get("id")
                .map_or_else(|| current(ws), Value::as_str)
                .filter(|id| ws.brush_presets.iter().any(|p| p.id == *id))
                .ok_or_else(bad)?
                .to_owned();
            ws.workflow.slots[i] = Some(id.clone());
            Ok(json!({"slot":n,"id":id}))
        }
        Some("select") if args.get("id").is_none() => {
            let id = ws.workflow.slots[i].clone().ok_or_else(bad)?;
            crate::paint_handlers::handle_brushes_select(session, &json!({"id":id}))
        }
        _ => Err(bad()),
    }
}

pub(crate) fn tweaks(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let bad = || invalid("painter.brushes.tweaks", "expected save, reset or remember with enabled");
    let id = current(ws).ok_or_else(bad)?.to_owned();
    match args.get("action").and_then(Value::as_str) {
        Some("save") => remember(ws),
        Some("reset") => {
            let p = ws.brush_presets.iter().find(|p| p.id == id).cloned().ok_or_else(bad)?;
            ws.workflow.tweaks.remove(&id);
            p.apply_to_state(ws, false);
        }
        Some("remember") => ws.workflow.remember = args.get("enabled").and_then(Value::as_bool).ok_or_else(bad)?,
        _ => return Err(bad()),
    }
    Ok(
        json!({"id":id,"remember":ws.workflow.remember,"recent":ws.workflow.recent,"slots":ws.workflow.slots,"saved":ws.workflow.tweaks.contains_key(&id)}),
    )
}
