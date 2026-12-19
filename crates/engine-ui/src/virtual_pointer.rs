//! Pure virtual pointer protocol, reducer, validation, and lifecycle state (`L1`, zero GUI).
//!
//! Provides deterministic headless semantics for `ui.pointer.*` commands with full schema
//! validation, owner binding, `(owner, id, seq)` idempotency, bounded queue, single active
//! write lease (V1), and clean extensibility for V2 multi-pointer / V3 swarm.
//!
//! Headless execution never claims to have clicked a live widget: `dispatch` validates,
//! updates logical pointer state, queues normalized [`ExpandedPointerEvent`] items, and
//! reports `live_required: true` when no live GUI shell is attached.

use std::collections::{BTreeMap, VecDeque};

use photon_painter_engine_core::registry::{CommandSpec, Table, always_enabled, parse_params};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_VIRTUAL_POINTERS: usize = 16;
pub const MAX_ACTIONS_PER_REQUEST: usize = 256;
pub const MAX_QUEUE_DEPTH: usize = 64;
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_WINDOW_ID: &str = "win:1";
pub const DEFAULT_OWNER: &str = "default";
const MAX_IDEMPOTENCY_CACHE: usize = 256;

fn vp_err(command: &str, message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: message.into() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerModifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub meta: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointerAction {
    Move {
        x: f32,
        y: f32,
        #[serde(default)]
        pressure: Option<f32>,
    },
    Down {
        button: PointerButton,
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
        #[serde(default)]
        pressure: Option<f32>,
    },
    Up {
        button: PointerButton,
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
    },
    Click {
        #[serde(default = "default_left")]
        button: PointerButton,
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
        #[serde(default)]
        count: Option<u8>,
    },
    DoubleClick {
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
    },
    RightClick {
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
    },
    Wheel {
        dx: f32,
        dy: f32,
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
    },
    Modifiers {
        modifiers: PointerModifiers,
    },
    Cancel,
}

const fn default_left() -> PointerButton {
    PointerButton::Left
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerDispatchStatus {
    Queued,
    Applied,
    Presented,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointerState {
    pub id: String,
    pub owner: String,
    pub window_id: String,
    pub x: f32,
    pub y: f32,
    pub pressed: Vec<PointerButton>,
    pub modifiers: PointerModifiers,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f32>,
    pub capture: bool,
    pub last_seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_request_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointerDispatchResult {
    pub request_id: u64,
    pub id: String,
    pub seq: u64,
    pub status: PointerDispatchStatus,
    pub executed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub capture: bool,
    pub layout_rev: u64,
    pub frame_id: u64,
    pub live_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerCapabilities {
    pub backend: String,
    pub max_pointers: usize,
    pub max_actions_per_request: usize,
    pub max_queue_depth: usize,
    pub supports_pressure: bool,
    pub supports_overlay: bool,
    pub supports_multi_cursor_display: bool,
    pub supports_concurrent_write: bool,
    pub supports_system_dialog_guard: bool,
    pub supports_widget_inspect: bool,
    pub live_required: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointerInspectTarget {
    pub id: String,
    pub role: String,
    pub bounds: [f32; 4],
    pub visible: bool,
    pub enabled: bool,
    pub layer: String,
    pub layout_rev: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpandedEventKind {
    Move,
    Down,
    Up,
    Wheel,
    Modifiers,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExpandedPointerEvent {
    pub request_id: u64,
    pub step_index: usize,
    pub pointer_id: String,
    pub kind: ExpandedEventKind,
    pub x: f32,
    pub y: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<PointerButton>,
    pub dx: f32,
    pub dy: f32,
    pub modifiers: PointerModifiers,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct IdempotencyKey {
    owner: String,
    id: String,
    seq: u64,
}

#[derive(Clone, Debug)]
struct CachedDispatch {
    payload_hash: u64,
    result: PointerDispatchResult,
}

/// Engine slot storing virtual pointer states, queue, lease, and idempotency history.
#[derive(Clone, Debug)]
pub struct VirtualPointerSlot {
    pub live_attached: bool,
    pub backend_name: String,
    pub window_id: String,
    pub viewport_size: Option<[f32; 2]>,
    pub scale_factor: f32,
    pub layout_rev: u64,
    pub frame_id: u64,
    pub pointers: BTreeMap<String, PointerState>,
    pub active_write_lease: Option<String>,
    pub pending_events: VecDeque<ExpandedPointerEvent>,
    pub last_results: BTreeMap<u64, PointerDispatchResult>,
    pub inspect_targets: Vec<PointerInspectTarget>,
    next_request_id: u64,
    idempotency: BTreeMap<IdempotencyKey, CachedDispatch>,
    idempotency_order: VecDeque<IdempotencyKey>,
}

impl Default for VirtualPointerSlot {
    fn default() -> Self {
        Self {
            live_attached: false,
            backend_name: "headless".to_string(),
            window_id: DEFAULT_WINDOW_ID.to_string(),
            viewport_size: None,
            scale_factor: 1.0,
            layout_rev: 0,
            frame_id: 0,
            pointers: BTreeMap::new(),
            active_write_lease: None,
            pending_events: VecDeque::new(),
            last_results: BTreeMap::new(),
            inspect_targets: Vec::new(),
            next_request_id: 1,
            idempotency: BTreeMap::new(),
            idempotency_order: VecDeque::new(),
        }
    }
}

impl VirtualPointerSlot {
    #[must_use]
    pub fn capabilities(&self) -> PointerCapabilities {
        PointerCapabilities {
            backend: self.backend_name.clone(),
            max_pointers: MAX_VIRTUAL_POINTERS,
            max_actions_per_request: MAX_ACTIONS_PER_REQUEST,
            max_queue_depth: MAX_QUEUE_DEPTH,
            supports_pressure: false,
            supports_overlay: self.live_attached,
            supports_multi_cursor_display: self.live_attached,
            supports_concurrent_write: false,
            supports_system_dialog_guard: self.live_attached,
            supports_widget_inspect: self.live_attached && !self.inspect_targets.is_empty(),
            live_required: !self.live_attached,
        }
    }

    pub fn set_live_context(&mut self, backend: impl Into<String>, viewport: [f32; 2], scale: f32, layout_rev: u64) {
        self.live_attached = true;
        self.backend_name = backend.into();
        self.viewport_size = Some(viewport);
        self.scale_factor = scale.max(0.25);
        self.layout_rev = layout_rev;
    }

    pub fn drain_pending_events(&mut self) -> Vec<ExpandedPointerEvent> {
        self.pending_events.drain(..).collect()
    }

    pub fn record_request_status(
        &mut self,
        request_id: u64,
        status: PointerDispatchStatus,
        error: Option<String>,
        code: Option<String>,
    ) {
        if let Some(res) = self.last_results.get_mut(&request_id) {
            res.status = status;
            res.error = error;
            res.code = code;
            res.frame_id = self.frame_id;
            res.layout_rev = self.layout_rev;
        }
        if matches!(
            status,
            PointerDispatchStatus::Applied
                | PointerDispatchStatus::Presented
                | PointerDispatchStatus::Failed
                | PointerDispatchStatus::Cancelled
        ) {
            let mut release_lease = false;
            for ptr in self.pointers.values_mut() {
                if ptr.active_request_id == Some(request_id) {
                    ptr.active_request_id = None;
                    if status == PointerDispatchStatus::Cancelled || status == PointerDispatchStatus::Failed {
                        ptr.pressed.clear();
                        ptr.capture = false;
                        release_lease = self.active_write_lease.as_deref() == Some(ptr.id.as_str());
                    } else if ptr.pressed.is_empty() {
                        ptr.capture = false;
                        release_lease = self.active_write_lease.as_deref() == Some(ptr.id.as_str());
                    }
                }
            }
            if release_lease {
                self.active_write_lease = None;
            }
        }
    }

    pub fn create(&mut self, id: &str, owner: &str, window_id: Option<&str>) -> Result<PointerState> {
        validate_pointer_id(id)?;
        let owner = normalize_owner(owner)?;
        if let Some(existing) = self.pointers.get(id) {
            if existing.owner != owner {
                return Err(vp_err(
                    "ui.pointer",
                    format!("owner_mismatch: pointer `{id}` is owned by `{}`", existing.owner),
                ));
            }
            return Ok(existing.clone());
        }
        if self.pointers.len() >= MAX_VIRTUAL_POINTERS {
            return Err(vp_err("ui.pointer", format!("pointer_limit_reached: max {MAX_VIRTUAL_POINTERS} pointers")));
        }
        let state = PointerState {
            id: id.to_string(),
            owner,
            window_id: window_id.unwrap_or(&self.window_id).to_string(),
            x: 0.0,
            y: 0.0,
            pressed: Vec::new(),
            modifiers: PointerModifiers::default(),
            pressure: None,
            capture: false,
            last_seq: 0,
            active_request_id: None,
        };
        self.pointers.insert(id.to_string(), state.clone());
        Ok(state)
    }

    pub fn cancel(&mut self, id: &str, owner: Option<&str>) -> Result<PointerState> {
        let state = self.pointers.get_mut(id).ok_or_else(|| vp_err("ui.pointer", format!("unknown pointer `{id}`")))?;
        if let Some(req_owner) = owner
            && state.owner != req_owner
        {
            return Err(vp_err("ui.pointer", format!("owner_mismatch: pointer `{id}` is owned by `{}`", state.owner)));
        }
        let cancelled_req = state.active_request_id.take();
        let held_buttons: Vec<PointerButton> = std::mem::take(&mut state.pressed);
        let (x, y, mods) = (state.x, state.y, state.modifiers);
        state.modifiers = PointerModifiers::default();
        state.pressure = None;
        state.capture = false;
        let snapshot = state.clone();
        self.pending_events.retain(|e| e.pointer_id != id);
        let req_id = cancelled_req.unwrap_or(0);
        self.pending_events.push_back(ExpandedPointerEvent {
            request_id: req_id,
            step_index: 0,
            pointer_id: id.to_string(),
            kind: ExpandedEventKind::Cancel,
            x,
            y,
            button: None,
            dx: 0.0,
            dy: 0.0,
            modifiers: PointerModifiers::default(),
            pressure: None,
        });
        for (i, btn) in held_buttons.into_iter().enumerate() {
            self.pending_events.push_back(ExpandedPointerEvent {
                request_id: req_id,
                step_index: i + 1,
                pointer_id: id.to_string(),
                kind: ExpandedEventKind::Up,
                x,
                y,
                button: Some(btn),
                dx: 0.0,
                dy: 0.0,
                modifiers: mods,
                pressure: None,
            });
        }
        if self.active_write_lease.as_deref() == Some(id) {
            self.active_write_lease = None;
        }
        if let Some(rid) = cancelled_req
            && let Some(res) = self.last_results.get_mut(&rid)
        {
            res.status = PointerDispatchStatus::Cancelled;
            res.code = Some("cancelled".to_string());
            res.capture = false;
        }
        Ok(snapshot)
    }

    pub fn cancel_all(&mut self, reason: &str) -> usize {
        let ids: Vec<String> = self.pointers.keys().cloned().collect();
        let mut count = 0;
        for id in ids {
            let had_activity = self
                .pointers
                .get(&id)
                .is_some_and(|p| p.active_request_id.is_some() || !p.pressed.is_empty() || p.capture);
            if had_activity {
                let _ = self.cancel(&id, None);
                count += 1;
            }
        }
        let _ = reason;
        self.pending_events.clear();
        self.active_write_lease = None;
        count
    }

    pub fn remove(&mut self, id: &str, owner: Option<&str>) -> Result<bool> {
        if let Some(existing) = self.pointers.get(id)
            && let Some(req_owner) = owner
            && existing.owner != req_owner
        {
            return Err(vp_err(
                "ui.pointer",
                format!("owner_mismatch: pointer `{id}` is owned by `{}`", existing.owner),
            ));
        }
        if self.pointers.contains_key(id) {
            let _ = self.cancel(id, owner);
            self.pointers.remove(id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn dispatch(
        &mut self,
        id: &str,
        owner: &str,
        seq: u64,
        layout_rev: Option<u64>,
        actions: &[PointerAction],
    ) -> Result<PointerDispatchResult> {
        let owner = normalize_owner(owner)?;
        if !self.pointers.contains_key(id) {
            return Err(vp_err("ui.pointer", format!("unknown pointer `{id}`")));
        }
        if self.pointers.get(id).is_some_and(|p| p.owner != owner) {
            return Err(vp_err("ui.pointer", format!("owner_mismatch: pointer `{id}` owned by another client")));
        }

        let payload_hash = hash_dispatch_payload(layout_rev, actions);
        let key = IdempotencyKey { owner: owner.clone(), id: id.to_string(), seq };
        if let Some(cached) = self.idempotency.get(&key) {
            if cached.payload_hash == payload_hash {
                return Ok(cached.result.clone());
            }
            return Err(vp_err(
                "ui.pointer",
                format!("conflict: pointer `{id}` seq {seq} already used with different payload"),
            ));
        }

        let last_seq = self.pointers.get(id).map_or(0, |p| p.last_seq);
        if seq <= last_seq {
            return Err(vp_err("ui.pointer", format!("stale_seq: got {seq}, last_seq is {last_seq}")));
        }
        if let Some(expected_rev) = layout_rev
            && expected_rev != self.layout_rev
        {
            return Err(vp_err(
                "ui.pointer",
                format!("stale_layout: expected layout_rev {expected_rev}, current is {}", self.layout_rev),
            ));
        }
        if actions.is_empty() {
            return Err(vp_err("ui.pointer", "actions must not be empty".to_string()));
        }
        if actions.len() > MAX_ACTIONS_PER_REQUEST {
            return Err(vp_err(
                "ui.pointer",
                format!("too_many_actions: max {MAX_ACTIONS_PER_REQUEST}, got {}", actions.len()),
            ));
        }
        if let Some(holder) = self.active_write_lease.as_deref()
            && holder != id
        {
            return Err(vp_err("ui.pointer", format!("busy: write lease held by pointer `{holder}`")));
        }
        if self.pending_events.len() >= MAX_QUEUE_DEPTH {
            return Err(vp_err("ui.pointer", "queue_full: virtual pointer queue is full".to_string()));
        }

        let request_id = self.next_request_id;
        let current = self.pointers.get(id).ok_or_else(|| vp_err("ui.pointer", "pointer missing".to_string()))?;
        let (mut sim_state, expanded) = validate_and_expand(current, request_id, self.viewport_size, actions)?;

        if self.pending_events.len() + expanded.len() > MAX_QUEUE_DEPTH {
            return Err(vp_err("ui.pointer", "queue_full: virtual pointer queue cannot accept batch".to_string()));
        }

        self.next_request_id = self.next_request_id.saturating_add(1);
        sim_state.last_seq = seq;
        sim_state.active_request_id = if self.live_attached { Some(request_id) } else { None };
        let has_down = !sim_state.pressed.is_empty();
        sim_state.capture = has_down;
        if has_down {
            self.active_write_lease = Some(id.to_string());
        } else if self.active_write_lease.as_deref() == Some(id) {
            self.active_write_lease = None;
        }
        self.pointers.insert(id.to_string(), sim_state);

        let executed = expanded.len();
        if self.live_attached {
            self.pending_events.extend(expanded);
        }

        let result = PointerDispatchResult {
            request_id,
            id: id.to_string(),
            seq,
            status: PointerDispatchStatus::Queued,
            executed,
            error_index: None,
            error: None,
            code: if self.live_attached { None } else { Some("live_required".to_string()) },
            capture: has_down,
            layout_rev: self.layout_rev,
            frame_id: self.frame_id,
            live_required: !self.live_attached,
        };

        self.last_results.insert(request_id, result.clone());
        while self.last_results.len() > MAX_IDEMPOTENCY_CACHE {
            let _ = self.last_results.pop_first();
        }
        self.cache_idempotency(key, CachedDispatch { payload_hash, result: result.clone() });
        Ok(result)
    }

    fn cache_idempotency(&mut self, key: IdempotencyKey, val: CachedDispatch) {
        self.idempotency.insert(key.clone(), val);
        self.idempotency_order.push_back(key);
        while self.idempotency_order.len() > MAX_IDEMPOTENCY_CACHE {
            if let Some(old) = self.idempotency_order.pop_front() {
                self.idempotency.remove(&old);
            }
        }
    }
}

fn validate_pointer_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(vp_err("ui.pointer", format!("invalid pointer id `{id}`")));
    }
    Ok(())
}

fn normalize_owner(owner: &str) -> Result<String> {
    let trimmed = owner.trim();
    if trimmed.is_empty() {
        Ok(DEFAULT_OWNER.to_string())
    } else if trimmed.len() > 64 {
        Err(vp_err("ui.pointer", "owner must be at most 64 bytes".to_string()))
    } else {
        Ok(trimmed.to_string())
    }
}

fn validate_coord(x: f32, y: f32, idx: usize, viewport: Option<[f32; 2]>, enforce_bounds: bool) -> Result<()> {
    if !x.is_finite() || !y.is_finite() {
        return Err(vp_err("ui.pointer", format!("invalid_coord at index {idx}: non-finite coordinate")));
    }
    if enforce_bounds
        && let Some([w, h]) = viewport
        && (x < 0.0 || y < 0.0 || x > w || y > h)
    {
        return Err(vp_err(
            "ui.pointer",
            format!("out_of_bounds at index {idx}: ({x}, {y}) outside viewport ({w}x{h})"),
        ));
    }
    Ok(())
}

fn validate_pressure(p: Option<f32>, idx: usize) -> Result<Option<f32>> {
    match p {
        None => Ok(None),
        Some(v) if v.is_finite() && (0.0..=1.0).contains(&v) => Ok(Some(v)),
        Some(_) => Err(vp_err("ui.pointer", format!("invalid_pressure at index {idx}: expected 0.0..=1.0"))),
    }
}

fn push_click_events(
    out: &mut Vec<ExpandedPointerEvent>,
    req_id: u64,
    idx: usize,
    sim: &PointerState,
    button: PointerButton,
    count: u8,
) {
    let n = count.clamp(1, 3);
    for _ in 0..n {
        out.push(ExpandedPointerEvent {
            request_id: req_id,
            step_index: idx,
            pointer_id: sim.id.clone(),
            kind: ExpandedEventKind::Down,
            x: sim.x,
            y: sim.y,
            button: Some(button),
            dx: 0.0,
            dy: 0.0,
            modifiers: sim.modifiers,
            pressure: sim.pressure,
        });
        out.push(ExpandedPointerEvent {
            request_id: req_id,
            step_index: idx,
            pointer_id: sim.id.clone(),
            kind: ExpandedEventKind::Up,
            x: sim.x,
            y: sim.y,
            button: Some(button),
            dx: 0.0,
            dy: 0.0,
            modifiers: sim.modifiers,
            pressure: None,
        });
    }
}

fn validate_and_expand(
    initial: &PointerState,
    request_id: u64,
    viewport: Option<[f32; 2]>,
    actions: &[PointerAction],
) -> Result<(PointerState, Vec<ExpandedPointerEvent>)> {
    let mut sim = initial.clone();
    let mut out = Vec::with_capacity(actions.len());

    for (idx, action) in actions.iter().enumerate() {
        let enforce_bounds = sim.pressed.is_empty();
        match action {
            PointerAction::Move { x, y, pressure } => {
                validate_coord(*x, *y, idx, viewport, enforce_bounds)?;
                sim.x = *x;
                sim.y = *y;
                sim.pressure = validate_pressure(*pressure, idx)?;
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Move,
                    x: sim.x,
                    y: sim.y,
                    button: None,
                    dx: 0.0,
                    dy: 0.0,
                    modifiers: sim.modifiers,
                    pressure: sim.pressure,
                });
            }
            PointerAction::Down { button, x, y, pressure } => {
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, enforce_bounds)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                if sim.pressed.contains(button) {
                    return Err(vp_err(
                        "ui.pointer",
                        format!("duplicate_down at index {idx}: button {button:?} already pressed"),
                    ));
                }
                sim.pressure = validate_pressure(*pressure, idx)?;
                sim.pressed.push(*button);
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Down,
                    x: sim.x,
                    y: sim.y,
                    button: Some(*button),
                    dx: 0.0,
                    dy: 0.0,
                    modifiers: sim.modifiers,
                    pressure: sim.pressure,
                });
            }
            PointerAction::Up { button, x, y } => {
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, false)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                let Some(pos) = sim.pressed.iter().position(|b| b == button) else {
                    return Err(vp_err(
                        "ui.pointer",
                        format!("up_without_down at index {idx}: button {button:?} is not pressed"),
                    ));
                };
                sim.pressed.remove(pos);
                sim.pressure = None;
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Up,
                    x: sim.x,
                    y: sim.y,
                    button: Some(*button),
                    dx: 0.0,
                    dy: 0.0,
                    modifiers: sim.modifiers,
                    pressure: None,
                });
            }
            PointerAction::Click { button, x, y, count } => {
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, true)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                if sim.pressed.contains(button) {
                    return Err(vp_err(
                        "ui.pointer",
                        format!("duplicate_down at index {idx}: button {button:?} already pressed"),
                    ));
                }
                push_click_events(&mut out, request_id, idx, &sim, *button, count.unwrap_or(1));
            }
            PointerAction::DoubleClick { x, y } => {
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, true)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                if sim.pressed.contains(&PointerButton::Left) {
                    return Err(vp_err(
                        "ui.pointer",
                        format!("duplicate_down at index {idx}: button Left already pressed"),
                    ));
                }
                push_click_events(&mut out, request_id, idx, &sim, PointerButton::Left, 2);
            }
            PointerAction::RightClick { x, y } => {
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, true)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                if sim.pressed.contains(&PointerButton::Right) {
                    return Err(vp_err(
                        "ui.pointer",
                        format!("duplicate_down at index {idx}: button Right already pressed"),
                    ));
                }
                push_click_events(&mut out, request_id, idx, &sim, PointerButton::Right, 1);
            }
            PointerAction::Wheel { dx, dy, x, y } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return Err(vp_err("ui.pointer", format!("invalid_wheel at index {idx}: non-finite delta")));
                }
                if let (Some(px), Some(py)) = (x, y) {
                    validate_coord(*px, *py, idx, viewport, true)?;
                    sim.x = *px;
                    sim.y = *py;
                }
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Wheel,
                    x: sim.x,
                    y: sim.y,
                    button: None,
                    dx: *dx,
                    dy: *dy,
                    modifiers: sim.modifiers,
                    pressure: None,
                });
            }
            PointerAction::Modifiers { modifiers } => {
                sim.modifiers = *modifiers;
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Modifiers,
                    x: sim.x,
                    y: sim.y,
                    button: None,
                    dx: 0.0,
                    dy: 0.0,
                    modifiers: sim.modifiers,
                    pressure: None,
                });
            }
            PointerAction::Cancel => {
                sim.pressed.clear();
                sim.modifiers = PointerModifiers::default();
                sim.pressure = None;
                sim.capture = false;
                out.push(ExpandedPointerEvent {
                    request_id,
                    step_index: idx,
                    pointer_id: sim.id.clone(),
                    kind: ExpandedEventKind::Cancel,
                    x: sim.x,
                    y: sim.y,
                    button: None,
                    dx: 0.0,
                    dy: 0.0,
                    modifiers: sim.modifiers,
                    pressure: None,
                });
            }
        }
    }

    Ok((sim, out))
}

fn hash_dispatch_payload(layout_rev: Option<u64>, actions: &[PointerAction]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let feed = |h: &mut u64, bytes: &[u8]| {
        for b in bytes {
            *h ^= u64::from(*b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    if let Some(rev) = layout_rev {
        feed(&mut hash, &rev.to_le_bytes());
    }
    if let Ok(bytes) = serde_json::to_vec(actions) {
        feed(&mut hash, &bytes);
    }
    hash
}

/// Command table for `ui.pointer.*` (zero GUI, registered in `engine-ui`).
pub fn pointer_table() -> Table {
    ("engine-ui-pointer", pointer_specs)
}

fn pointer_specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "ui.pointer.capabilities",
            label: "Virtual Pointer Capabilities",
            summary: "Report backend capabilities, limits, and live GUI attachment status for virtual pointers",
            params_schema: json!({ "type": "object", "properties": {} }),
            enabled: always_enabled,
            run: |s, _| {
                let slot = s.slot::<VirtualPointerSlot>()?;
                serde_json::to_value(slot.capabilities()).map_err(|e| vp_err("ui.pointer", e.to_string()))
            },
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.create",
            label: "Create Virtual Pointer",
            summary: "Register a virtual pointer ID bound to an owner without capturing the OS mouse",
            params_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string", "minLength": 1, "maxLength": 32 },
                    "owner": { "type": "string", "maxLength": 64 },
                    "window_id": { "type": "string" }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_create,
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.dispatch",
            label: "Dispatch Virtual Pointer Actions",
            summary: "Validate, queue, and dispatch virtual pointer actions (move, down, up, click, double_click, right_click, wheel, modifiers, cancel)",
            params_schema: json!({
                "type": "object",
                "required": ["id", "seq", "actions"],
                "properties": {
                    "id": { "type": "string" },
                    "owner": { "type": "string" },
                    "seq": { "type": "integer", "minimum": 1 },
                    "layout_rev": { "type": "integer", "minimum": 0 },
                    "timeout_ms": { "type": "integer", "minimum": 50, "maximum": 30000 },
                    "actions": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_ACTIONS_PER_REQUEST,
                        "items": {
                            "type": "object",
                            "required": ["kind"],
                            "properties": {
                                "kind": {
                                    "type": "string",
                                    "enum": ["move", "down", "up", "click", "double_click", "right_click", "wheel", "modifiers", "cancel"]
                                },
                                "button": { "type": "string", "enum": ["left", "right", "middle"] },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "dx": { "type": "number" },
                                "dy": { "type": "number" },
                                "count": { "type": "integer", "minimum": 1, "maximum": 3 },
                                "pressure": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                                "modifiers": {
                                    "type": "object",
                                    "properties": {
                                        "shift": { "type": "boolean" },
                                        "ctrl": { "type": "boolean" },
                                        "alt": { "type": "boolean" },
                                        "meta": { "type": "boolean" }
                                    }
                                }
                            }
                        }
                    }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_dispatch,
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.inspect",
            label: "Inspect Virtual Pointer and Layout",
            summary: "Return window geometry, scale, layout_rev, frame_id, pointer state, and inspectable widget targets",
            params_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_inspect,
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.status",
            label: "Virtual Pointer Status",
            summary: "Query status of a virtual pointer request_id or list active virtual pointers",
            params_schema: json!({
                "type": "object",
                "properties": {
                    "request_id": { "type": "integer", "minimum": 1 },
                    "id": { "type": "string" }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_status,
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.cancel",
            label: "Cancel Virtual Pointer Gesture",
            summary: "Cancel queued/active virtual pointer gesture, release pressed buttons, and clear capture",
            params_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "owner": { "type": "string" }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_cancel,
            journal: false,
            undoable: false,
        },
        CommandSpec {
            id: "ui.pointer.remove",
            label: "Remove Virtual Pointer",
            summary: "Cancel any active gesture and remove a virtual pointer ID",
            params_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "owner": { "type": "string" }
                }
            }),
            enabled: always_enabled,
            run: cmd_pointer_remove,
            journal: false,
            undoable: false,
        },
    ]
}

fn cmd_pointer_create(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        owner: String,
        #[serde(default)]
        window_id: Option<String>,
    }
    let p: P = parse_params("ui.pointer.create", params)?;
    let slot = s.slot_mut::<VirtualPointerSlot>()?;
    let state = slot.create(&p.id, &p.owner, p.window_id.as_deref())?;
    serde_json::to_value(state).map_err(|e| vp_err("ui.pointer", e.to_string()))
}

fn cmd_pointer_dispatch(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        owner: String,
        seq: u64,
        #[serde(default)]
        layout_rev: Option<u64>,
        actions: Vec<PointerAction>,
    }
    let p: P = parse_params("ui.pointer.dispatch", params)?;
    let slot = s.slot_mut::<VirtualPointerSlot>()?;
    let res = slot.dispatch(&p.id, &p.owner, p.seq, p.layout_rev, &p.actions)?;
    serde_json::to_value(res).map_err(|e| vp_err("ui.pointer", e.to_string()))
}

fn cmd_pointer_inspect(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        id: Option<String>,
    }
    let p: P = parse_params("ui.pointer.inspect", params)?;
    let slot = s.slot::<VirtualPointerSlot>()?;
    let pointer = p.id.as_deref().and_then(|id| slot.pointers.get(id)).cloned();
    Ok(json!({
        "window_id": slot.window_id,
        "viewport": slot.viewport_size,
        "scale_factor": slot.scale_factor,
        "layout_rev": slot.layout_rev,
        "frame_id": slot.frame_id,
        "live_attached": slot.live_attached,
        "active_write_lease": slot.active_write_lease,
        "pointer": pointer,
        "targets": slot.inspect_targets,
    }))
}

fn cmd_pointer_status(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        request_id: Option<u64>,
        #[serde(default)]
        id: Option<String>,
    }
    let p: P = parse_params("ui.pointer.status", params)?;
    let slot = s.slot::<VirtualPointerSlot>()?;
    if let Some(rid) = p.request_id {
        let res =
            slot.last_results.get(&rid).ok_or_else(|| vp_err("ui.pointer", format!("unknown request_id {rid}")))?;
        return serde_json::to_value(res).map_err(|e| vp_err("ui.pointer", e.to_string()));
    }
    let pointers: Vec<&PointerState> = match p.id.as_deref() {
        Some(id) => slot.pointers.get(id).into_iter().collect(),
        None => slot.pointers.values().collect(),
    };
    Ok(json!({
        "live_attached": slot.live_attached,
        "layout_rev": slot.layout_rev,
        "frame_id": slot.frame_id,
        "queue_depth": slot.pending_events.len(),
        "active_write_lease": slot.active_write_lease,
        "pointers": pointers,
    }))
}

fn cmd_pointer_cancel(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        owner: Option<String>,
    }
    let p: P = parse_params("ui.pointer.cancel", params)?;
    let slot = s.slot_mut::<VirtualPointerSlot>()?;
    let state = slot.cancel(&p.id, p.owner.as_deref())?;
    serde_json::to_value(state).map_err(|e| vp_err("ui.pointer", e.to_string()))
}

fn cmd_pointer_remove(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        owner: Option<String>,
    }
    let p: P = parse_params("ui.pointer.remove", params)?;
    let slot = s.slot_mut::<VirtualPointerSlot>()?;
    let removed = slot.remove(&p.id, p.owner.as_deref())?;
    Ok(json!({ "id": p.id, "removed": removed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reducer_validates_lifecycle_idempotency_and_errors() {
        let mut slot = VirtualPointerSlot::default();
        slot.set_live_context("iced-wgpu-test", [800.0, 600.0], 1.0, 3);

        // Create & owner binding.
        let p = slot.create("a", "agent1", None).ok();
        assert!(p.is_some());
        assert!(slot.create("a", "agent2", None).is_err());

        // Invalid enum / duplicate down / up without down.
        assert!(
            slot.dispatch(
                "a",
                "agent1",
                1,
                None,
                &[PointerAction::Up { button: PointerButton::Left, x: None, y: None }]
            )
            .is_err()
        );
        assert!(
            slot.dispatch(
                "a",
                "agent1",
                1,
                None,
                &[
                    PointerAction::Down { button: PointerButton::Left, x: Some(10.0), y: Some(10.0), pressure: None },
                    PointerAction::Down { button: PointerButton::Left, x: Some(12.0), y: Some(12.0), pressure: None },
                ]
            )
            .is_err()
        );

        // Non-finite coord & out of bounds.
        assert!(
            slot.dispatch("a", "agent1", 1, None, &[PointerAction::Move { x: f32::NAN, y: 10.0, pressure: None }])
                .is_err()
        );
        assert!(
            slot.dispatch("a", "agent1", 1, None, &[PointerAction::Move { x: 999.0, y: 10.0, pressure: None }])
                .is_err()
        );

        // Bad pressure.
        assert!(
            slot.dispatch("a", "agent1", 1, None, &[PointerAction::Move { x: 10.0, y: 10.0, pressure: Some(1.5) }])
                .is_err()
        );

        // Stale layout.
        assert!(
            slot.dispatch("a", "agent1", 1, Some(99), &[PointerAction::Move { x: 10.0, y: 10.0, pressure: None }])
                .is_err()
        );

        // Valid dispatch + idempotent retry + conflicting payload on same seq.
        let actions = vec![
            PointerAction::Move { x: 20.0, y: 30.0, pressure: Some(0.5) },
            PointerAction::Down { button: PointerButton::Left, x: None, y: None, pressure: Some(0.7) },
        ];
        let r1 = slot.dispatch("a", "agent1", 1, Some(3), &actions).ok();
        let r2 = slot.dispatch("a", "agent1", 1, Some(3), &actions).ok();
        assert_eq!(r1, r2);
        assert!(slot.dispatch("a", "agent1", 1, Some(3), &[PointerAction::Cancel]).is_err());
        assert_eq!(slot.active_write_lease.as_deref(), Some("a"));

        // Second pointer cannot steal active write lease.
        assert!(slot.create("b", "agent2", None).is_ok());
        assert!(
            slot.dispatch("b", "agent2", 1, Some(3), &[PointerAction::Move { x: 5.0, y: 5.0, pressure: None }])
                .is_err()
        );

        // Stale seq rejected.
        assert!(
            slot.dispatch("a", "agent1", 1, Some(3), &[PointerAction::Move { x: 25.0, y: 35.0, pressure: None }])
                .is_err()
        );
        assert!(
            slot.dispatch("a", "agent1", 0, Some(3), &[PointerAction::Move { x: 25.0, y: 35.0, pressure: None }])
                .is_err()
        );

        // Cancel releases buttons, capture, and write lease.
        let cancelled = slot.cancel("a", Some("agent1")).ok();
        assert!(cancelled.is_some_and(|s| s.pressed.is_empty() && !s.capture));
        assert!(slot.active_write_lease.is_none());

        // Now pointer b can dispatch.
        assert!(
            slot.dispatch("b", "agent2", 1, Some(3), &[PointerAction::Move { x: 5.0, y: 5.0, pressure: None }]).is_ok()
        );
    }

    #[test]
    fn headless_dispatch_reports_live_required_without_claiming_applied() {
        let mut slot = VirtualPointerSlot::default();
        assert!(slot.create("a", "cli", None).is_ok());
        let res = slot
            .dispatch(
                "a",
                "cli",
                1,
                None,
                &[PointerAction::Click { button: PointerButton::Left, x: Some(10.0), y: Some(10.0), count: Some(1) }],
            )
            .ok();
        assert!(res.is_some_and(|r| r.live_required
            && r.status == PointerDispatchStatus::Queued
            && r.code.as_deref() == Some("live_required")));
        assert!(slot.pending_events.is_empty());
    }

    #[test]
    fn pointer_limit_and_queue_full_enforced() {
        let mut slot = VirtualPointerSlot::default();
        slot.set_live_context("test", [500.0, 500.0], 1.0, 0);
        for i in 0..MAX_VIRTUAL_POINTERS {
            assert!(slot.create(&format!("p{i}"), "owner", None).is_ok());
        }
        assert!(slot.create("overflow", "owner", None).is_err());

        let many: Vec<PointerAction> =
            (0..MAX_QUEUE_DEPTH).map(|i| PointerAction::Move { x: i as f32, y: 1.0, pressure: None }).collect();
        assert!(slot.dispatch("p0", "owner", 1, None, &many).is_ok());
        assert!(
            slot.dispatch("p0", "owner", 2, None, &[PointerAction::Move { x: 1.0, y: 2.0, pressure: None }]).is_err()
        );
    }
}
