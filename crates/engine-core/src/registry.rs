//! Command registry and modular installation tables.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::session::Session;
use crate::{EngineError, Result};

/// Handler invoked when a command executes.
pub type RunFn = fn(&mut Session, &Value) -> Result<Value>;

/// Precondition predicate returning `Ok(())` when enabled or `Err(reason)` when disabled.
pub type EnabledFn = fn(&Session) -> std::result::Result<(), String>;

/// Module callback for finishing transient state before another command runs.
pub type BeforeCommand = fn(&mut Session, &CommandSpec) -> Result<()>;

/// Always-enabled predicate helper for commands without preconditions.
pub fn always_enabled(_: &Session) -> std::result::Result<(), String> {
    Ok(())
}

/// Metadata + implementation for one registered command.
#[derive(Clone)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
    pub params_schema: Value,
    pub enabled: EnabledFn,
    pub run: RunFn,
    /// Records the command in the session journal when `true` (`false` for read-only queries).
    pub journal: bool,
    /// Captures an undoable history snapshot after successful execution when `true`.
    pub undoable: bool,
}

/// Serializable command metadata exposed to CLI, automation, and UI shells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandInfo {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub params_schema: Value,
    pub journal: bool,
    pub undoable: bool,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
}

/// A named command table contributed by a feature module.
pub type Table = (&'static str, fn() -> Vec<CommandSpec>);

/// Post-install module initializer hook executed once when a [`Session`] is constructed.
pub type InitHook = fn(&mut Session) -> Result<()>;

type SlotMap = BTreeMap<TypeId, Box<dyn Any + Send + Sync>>;
type InitSlotFn = fn() -> Box<dyn Any + Send + Sync>;
type CloneSnapshotFn = fn(&dyn Any) -> Arc<dyn Any + Send + Sync>;
type RestoreSnapshotFn = Arc<dyn Fn(&mut dyn Any, &dyn Any) + Send + Sync>;
type CaptureAuxFn = Arc<dyn Fn(&mut SlotMap) -> Option<Arc<dyn Any + Send + Sync>> + Send + Sync>;
type RestoreAuxFn = Arc<dyn Fn(&mut SlotMap, &dyn Any) + Send + Sync>;

/// Type-erased initializer and optional undo/redo snapshot adapter for a per-session slot.
#[derive(Clone)]
pub struct SlotInit {
    pub(crate) type_id: TypeId,
    pub(crate) init: InitSlotFn,
    pub(crate) clone_snapshot: Option<CloneSnapshotFn>,
    pub(crate) restore_snapshot: Option<RestoreSnapshotFn>,
    pub(crate) capture_aux: Option<CaptureAuxFn>,
    pub(crate) restore_aux: Option<RestoreAuxFn>,
}

impl SlotInit {
    /// Registers a non-undoable session state slot of type `T`.
    pub fn of<T: Default + Send + Sync + 'static>() -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            init: || Box::new(T::default()),
            clone_snapshot: None,
            restore_snapshot: None,
            capture_aux: None,
            restore_aux: None,
        }
    }

    /// Registers an undoable session state slot whose value participates in `History`.
    pub fn undoable<T: Clone + Default + Send + Sync + 'static>() -> Self {
        Self::undoable_with::<T>(|dst, src| *dst = src.clone())
    }

    /// Registers a slot that merges live, non-historical state when restoring a snapshot.
    pub fn undoable_with<T: Clone + Default + Send + Sync + 'static>(restore: fn(&mut T, &T)) -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            init: || Box::new(T::default()),
            clone_snapshot: Some(|any| {
                let val = any.downcast_ref::<T>().cloned().unwrap_or_default();
                Arc::new(val)
            }),
            restore_snapshot: Some(Arc::new(move |dst, src| {
                if let (Some(d), Some(s)) = (dst.downcast_mut::<T>(), src.downcast_ref::<T>()) {
                    restore(d, s);
                }
            })),
            capture_aux: None,
            restore_aux: None,
        }
    }

    /// Registers an undoable slot `T` whose snapshot `Snap` is captured/restored with access to a sibling slot `Aux`.
    pub fn undoable_with_aux<T, Aux, Snap>(capture: fn(&T, &mut Aux) -> Snap, restore: fn(&mut T, &Snap, &Aux)) -> Self
    where
        T: Default + Send + Sync + 'static,
        Aux: Send + Sync + 'static,
        Snap: Send + Sync + 'static,
    {
        let t_id = TypeId::of::<T>();
        let aux_id = TypeId::of::<Aux>();
        Self {
            type_id: t_id,
            init: || Box::new(T::default()),
            clone_snapshot: None,
            restore_snapshot: None,
            capture_aux: Some(Arc::new(move |slots| {
                let mut aux_box = slots.remove(&aux_id)?;
                let snap = slots.get(&t_id).and_then(|t_box| t_box.downcast_ref::<T>()).and_then(|t| {
                    aux_box.downcast_mut::<Aux>().map(|aux| Arc::new(capture(t, aux)) as Arc<dyn Any + Send + Sync>)
                });
                slots.insert(aux_id, aux_box);
                snap
            })),
            restore_aux: Some(Arc::new(move |slots, snap_any| {
                let Some(snap) = snap_any.downcast_ref::<Snap>() else {
                    return;
                };
                let Some(aux_box) = slots.remove(&aux_id) else {
                    return;
                };
                if let (Some(t), Some(aux)) =
                    (slots.get_mut(&t_id).and_then(|b| b.downcast_mut::<T>()), aux_box.downcast_ref::<Aux>())
                {
                    restore(t, snap, aux);
                }
                slots.insert(aux_id, aux_box);
            })),
        }
    }
}

/// Assembly manifest collecting command tables and state slots from independent modules.
#[derive(Default)]
pub struct Install {
    pub tables: Vec<Table>,
    pub slots: Vec<SlotInit>,
    pub init_hooks: Vec<InitHook>,
    pub(crate) before_commands: Vec<BeforeCommand>,
}

impl Install {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_table(&mut self, table: Table) {
        if !self.tables.iter().any(|(name, _)| *name == table.0) {
            self.tables.push(table);
        }
    }

    pub fn add_init(&mut self, hook: InitHook) {
        if !self.init_hooks.iter().any(|h| std::ptr::fn_addr_eq(*h, hook)) {
            self.init_hooks.push(hook);
        }
    }

    pub fn add_before_command(&mut self, hook: BeforeCommand) {
        if !self.before_commands.iter().any(|registered| std::ptr::fn_addr_eq(*registered, hook)) {
            self.before_commands.push(hook);
        }
    }

    pub fn add_slot<T: Default + Send + Sync + 'static>(&mut self) {
        self.push_slot(SlotInit::of::<T>());
    }

    pub fn add_undoable_slot<T: Clone + Default + Send + Sync + 'static>(&mut self) {
        self.push_slot(SlotInit::undoable::<T>());
    }

    pub fn push_slot(&mut self, slot: SlotInit) {
        if let Some(existing) = self.slots.iter_mut().find(|s| s.type_id == slot.type_id) {
            if slot.clone_snapshot.is_some() || slot.capture_aux.is_some() {
                *existing = slot;
            }
            return;
        }
        self.slots.push(slot);
    }
}

/// Lookup table of installed commands.
#[derive(Default)]
pub struct CommandRegistry {
    commands: BTreeMap<&'static str, CommandSpec>,
}

impl CommandRegistry {
    pub fn from_install(install: &Install) -> Self {
        let mut reg = Self::default();
        for (_, build_specs) in &install.tables {
            for spec in build_specs() {
                reg.commands.insert(spec.id, spec);
            }
        }
        reg
    }

    pub fn find(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.get(id)
    }

    pub fn specs(&self) -> impl Iterator<Item = &CommandSpec> {
        self.commands.values()
    }

    /// Detects duplicate command IDs across installed module tables.
    pub fn find_duplicate_ids(install: &Install) -> Vec<&'static str> {
        let mut seen = std::collections::BTreeSet::new();
        let mut dups = Vec::new();
        for (_, build_specs) in &install.tables {
            for spec in build_specs() {
                if !seen.insert(spec.id) {
                    dups.push(spec.id);
                }
            }
        }
        dups.sort_unstable();
        dups.dedup();
        dups
    }
}

/// Parses a `serde_json::Value` into a typed parameter struct with structured error reporting.
pub fn parse_params<T: for<'de> Deserialize<'de>>(cmd_id: &str, params: &Value) -> Result<T> {
    let val = if params.is_null() { Value::Object(serde_json::Map::new()) } else { params.clone() };
    serde_json::from_value(val)
        .map_err(|e| EngineError::InvalidParams { command: cmd_id.to_string(), message: e.to_string() })
}
