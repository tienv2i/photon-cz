//! Live `iced` 0.14 virtual pointer host widget (`L5`).
//!
//! Wraps the application's live root [`Element`] without creating a second UI tree.
//! Queued virtual events are drained inside [`Widget::update`] on `RedrawRequested`
//! and dispatched through the exact same `overlay` -> `base` pipeline that
//! `iced_runtime::UserInterface::update` uses, sharing the live `widget::Tree`,
//! `layout::Node`, `Renderer`, `Clipboard`, and `Shell`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::event;
use iced::mouse;
use iced::window;
use iced::{Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector};
use photon_painter_engine_ui::PointerInspectTarget;

use crate::inspect::{CollectInspectTargets, InspectLayer, compute_inspect_layout_hash};

/// Resolves a stable widget `id` from an inspection snapshot into a safe hit-test center point.
/// Rejects stale layouts, ambiguous duplicate IDs, hidden, disabled, and empty bounds instead of guessing.
pub fn resolve_inspect_target_point(
    targets: &[PointerInspectTarget],
    id: &str,
    expected_layout_rev: u64,
) -> Result<[f32; 2], &'static str> {
    let mut matched: Option<&PointerInspectTarget> = None;
    for t in targets {
        if t.id == id {
            if matched.is_some() {
                return Err("ambiguous_target");
            }
            matched = Some(t);
        }
    }
    let target = matched.ok_or("target_not_found")?;
    if target.layout_rev != expected_layout_rev {
        return Err("stale_layout");
    }
    if !target.visible {
        return Err("target_hidden");
    }
    if !target.enabled {
        return Err("target_disabled");
    }
    let [x, y, w, h] = target.bounds;
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err("target_hidden");
    }
    Ok([x + w * 0.5, y + h * 0.5])
}

/// Visual state of one active virtual cursor drawn in the non-interactive overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualCursorVisual {
    pub id: String,
    pub position: Point,
    pub pressed: bool,
    pub color: Color,
}

/// Picks a deterministic, high-contrast accent color for an agent/pointer ID.
#[must_use]
pub fn virtual_cursor_color(pointer_id: &str) -> Color {
    const PALETTE: [Color; 6] = [
        Color::from_rgb(0.22, 0.62, 0.98),
        Color::from_rgb(0.95, 0.45, 0.25),
        Color::from_rgb(0.25, 0.80, 0.52),
        Color::from_rgb(0.82, 0.42, 0.96),
        Color::from_rgb(0.98, 0.76, 0.20),
        Color::from_rgb(0.96, 0.36, 0.56),
    ];
    let mut hash: usize = 0;
    for b in pointer_id.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(usize::from(b));
    }
    PALETTE[hash % PALETTE.len()]
}

/// A single queued virtual input event bound to a logical client coordinate.
#[derive(Clone, Debug)]
pub struct QueuedVirtualEvent {
    pub request_id: u64,
    pub step_index: usize,
    pub pointer_id: String,
    pub event: Event,
    pub position: Point,
}

/// Dispatch result reported by the live `iced` widget tree for one virtual event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualEventAck {
    pub request_id: u64,
    pub step_index: usize,
    pub pointer_id: String,
    pub captured_by_overlay: bool,
    pub captured: bool,
}

/// Shared non-blocking state between the control transport and the live `VirtualPointerHost`.
struct BridgeInner {
    queue: VecDeque<QueuedVirtualEvent>,
    acks: VecDeque<VirtualEventAck>,
    cursors: Vec<VirtualCursorVisual>,
    pressed_by_ptr: std::collections::BTreeMap<String, bool>,
    inspect_targets: Vec<PointerInspectTarget>,
    inspect_requested: bool,
    inspect_dirty: bool,
    last_inspect_hash: Option<u64>,
    inspect_collection_count: u64,
    overlay_visible: bool,
    user_intervened: bool,
    last_viewport: Option<Size>,
    layout_rev: u64,
    frame_id: u64,
}

impl Default for BridgeInner {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            acks: VecDeque::new(),
            cursors: Vec::new(),
            pressed_by_ptr: std::collections::BTreeMap::new(),
            inspect_targets: Vec::new(),
            inspect_requested: false,
            inspect_dirty: false,
            last_inspect_hash: None,
            inspect_collection_count: 0,
            overlay_visible: true,
            user_intervened: false,
            last_viewport: None,
            layout_rev: 0,
            frame_id: 0,
        }
    }
}

/// Coalesces consecutive unpressed hover `CursorMoved` events for the same pointer while
/// preserving every non-move boundary AND every intermediate waypoint while a button is pressed
/// (including across frame boundaries via persistent `pressed_by_ptr`).
fn coalesce_moves(
    events: Vec<QueuedVirtualEvent>,
    pressed_by_ptr: &mut std::collections::BTreeMap<String, bool>,
) -> Vec<QueuedVirtualEvent> {
    let mut out: Vec<QueuedVirtualEvent> = Vec::with_capacity(events.len());
    for ev in events {
        match ev.event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                pressed_by_ptr.insert(ev.pointer_id.clone(), true);
                out.push(ev);
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                pressed_by_ptr.insert(ev.pointer_id.clone(), false);
                out.push(ev);
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let is_pressed = pressed_by_ptr.get(&ev.pointer_id).copied().unwrap_or(false);
                if !is_pressed
                    && let Some(last) = out.last_mut()
                    && last.pointer_id == ev.pointer_id
                    && last.request_id == ev.request_id
                    && matches!(last.event, Event::Mouse(mouse::Event::CursorMoved { .. }))
                {
                    *last = ev;
                    continue;
                }
                out.push(ev);
            }
            _ => out.push(ev),
        }
    }
    out
}

/// Thread-safe handle connecting RPC/app logic to the live `VirtualPointerHost` widget.
#[derive(Clone, Default)]
pub struct VirtualPointerBridge {
    inner: Arc<Mutex<BridgeInner>>,
}

impl VirtualPointerBridge {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, ev: QueuedVirtualEvent) {
        if let Ok(mut g) = self.inner.lock() {
            g.queue.push_back(ev);
        }
    }

    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.inner.lock().map(|g| !g.queue.is_empty()).unwrap_or(false)
    }

    /// Returns `true` whenever a redraw frame is needed to dispatch queued events,
    /// drain completion acks, run an on-demand widget inspection, or propagate a real-user
    /// cancellation back to the engine.
    #[must_use]
    pub fn needs_frame(&self) -> bool {
        self.inner
            .lock()
            .map(|g| {
                !g.queue.is_empty() || !g.acks.is_empty() || g.user_intervened || g.inspect_requested || g.inspect_dirty
            })
            .unwrap_or(false)
    }

    /// Atomically consumes the `inspect_dirty` flag set after an on-demand inspection pass.
    #[must_use]
    pub fn take_inspect_dirty(&self) -> bool {
        self.inner
            .lock()
            .map(|mut g| {
                let v = g.inspect_dirty;
                g.inspect_dirty = false;
                v
            })
            .unwrap_or(false)
    }

    /// Requests a single on-demand `CollectInspectTargets` traversal on the next `RedrawRequested`.
    pub fn request_inspect(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.inspect_requested = true;
        }
    }

    /// Atomically consumes the pending on-demand inspection flag.
    #[must_use]
    pub fn take_inspect_requested(&self) -> bool {
        self.inner
            .lock()
            .map(|mut g| {
                let v = g.inspect_requested;
                g.inspect_requested = false;
                v
            })
            .unwrap_or(false)
    }

    /// Updates inspected targets from a live `Operation` pass, advancing `layout_rev` whenever
    /// the layout fingerprint `(id, rounded_bounds, layer, visible, enabled)` changes.
    pub fn update_inspect_targets(&self, mut targets: Vec<PointerInspectTarget>, content_hash: u64) -> u64 {
        if let Ok(mut g) = self.inner.lock() {
            if g.last_inspect_hash != Some(content_hash) || g.layout_rev == 0 {
                g.layout_rev = g.layout_rev.saturating_add(1);
                g.last_inspect_hash = Some(content_hash);
            }
            let rev = g.layout_rev;
            for t in &mut targets {
                t.layout_rev = rev;
            }
            g.inspect_targets = targets;
            g.inspect_dirty = true;
            g.inspect_collection_count = g.inspect_collection_count.saturating_add(1);
            rev
        } else {
            0
        }
    }

    /// Number of on-demand inspection passes executed by [`VirtualPointerHost`].
    #[must_use]
    pub fn inspect_collection_count(&self) -> u64 {
        self.inner.lock().map(|g| g.inspect_collection_count).unwrap_or(0)
    }

    /// Returns `true` when there are queued events or held virtual buttons (excluding idle visible cursors).
    #[must_use]
    pub fn has_pending_or_held(&self) -> bool {
        self.inner.lock().map(|g| !g.queue.is_empty() || g.pressed_by_ptr.values().any(|&p| p)).unwrap_or(false)
    }

    /// Returns `true` when there are queued events, active cursors, or held virtual buttons.
    #[must_use]
    pub fn has_active_or_pending(&self) -> bool {
        self.inner
            .lock()
            .map(|g| !g.queue.is_empty() || !g.cursors.is_empty() || g.pressed_by_ptr.values().any(|&p| p))
            .unwrap_or(false)
    }

    pub fn pending_count(&self) -> usize {
        self.inner.lock().map(|g| g.queue.len()).unwrap_or(0)
    }

    pub fn drain_queue(&self) -> Vec<QueuedVirtualEvent> {
        let Ok(mut g) = self.inner.lock() else {
            return Vec::new();
        };
        let raw: Vec<QueuedVirtualEvent> = g.queue.drain(..).collect();
        coalesce_moves(raw, &mut g.pressed_by_ptr)
    }

    pub fn set_cursor(&self, id: &str, position: Point, pressed: bool) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(existing) = g.cursors.iter_mut().find(|c| c.id == id) {
                existing.position = position;
                existing.pressed = pressed;
            } else {
                g.cursors.push(VirtualCursorVisual {
                    id: id.to_string(),
                    position,
                    pressed,
                    color: virtual_cursor_color(id),
                });
            }
        }
    }

    pub fn remove_cursor(&self, id: &str) {
        if let Ok(mut g) = self.inner.lock() {
            g.cursors.retain(|c| c.id != id);
            g.pressed_by_ptr.remove(id);
        }
    }

    pub fn clear_cursors(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.cursors.clear();
            g.pressed_by_ptr.clear();
        }
    }

    #[must_use]
    pub fn cursors(&self) -> Vec<VirtualCursorVisual> {
        self.inner.lock().map(|g| g.cursors.clone()).unwrap_or_default()
    }

    pub fn set_overlay_visible(&self, visible: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.overlay_visible = visible;
        }
    }

    #[must_use]
    pub fn overlay_visible(&self) -> bool {
        self.inner.lock().map(|g| g.overlay_visible).unwrap_or(false)
    }

    pub fn bump_frame_id(&self) -> u64 {
        if let Ok(mut g) = self.inner.lock() {
            g.frame_id = g.frame_id.saturating_add(1);
            g.frame_id
        } else {
            0
        }
    }

    #[must_use]
    pub fn frame_id(&self) -> u64 {
        self.inner.lock().map(|g| g.frame_id).unwrap_or(0)
    }

    pub fn set_inspect_targets(&self, targets: Vec<PointerInspectTarget>) {
        if let Ok(mut g) = self.inner.lock() {
            g.inspect_targets = targets;
        }
    }

    #[must_use]
    pub fn inspect_targets(&self) -> Vec<PointerInspectTarget> {
        self.inner.lock().map(|g| g.inspect_targets.clone()).unwrap_or_default()
    }

    pub fn clear_queue(&self) -> usize {
        self.inner
            .lock()
            .map(|mut g| {
                let n = g.queue.len();
                g.queue.clear();
                n
            })
            .unwrap_or(0)
    }

    pub fn push_ack(&self, ack: VirtualEventAck) {
        if let Ok(mut g) = self.inner.lock() {
            g.acks.push_back(ack);
        }
    }

    pub fn drain_acks(&self) -> Vec<VirtualEventAck> {
        self.inner.lock().map(|mut g| g.acks.drain(..).collect()).unwrap_or_default()
    }

    pub fn take_user_intervened(&self) -> bool {
        self.inner
            .lock()
            .map(|mut g| {
                let v = g.user_intervened;
                g.user_intervened = false;
                v
            })
            .unwrap_or(false)
    }

    pub fn set_viewport(&self, size: Size) {
        if let Ok(mut g) = self.inner.lock()
            && g.last_viewport != Some(size)
        {
            g.last_viewport = Some(size);
            g.layout_rev = g.layout_rev.saturating_add(1);
        }
    }

    #[must_use]
    pub fn viewport(&self) -> Option<Size> {
        self.inner.lock().ok().and_then(|g| g.last_viewport)
    }

    #[must_use]
    pub fn layout_rev(&self) -> u64 {
        self.inner.lock().map(|g| g.layout_rev).unwrap_or(0)
    }
}

/// Thin wrapper widget that dispatches queued virtual pointer events into its live `content`.
pub struct VirtualPointerHost<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    bridge: VirtualPointerBridge,
    on_modifiers: Option<Box<dyn Fn(iced::keyboard::Modifiers) -> Message + 'a>>,
}

impl<'a, Message, Theme, Renderer> VirtualPointerHost<'a, Message, Theme, Renderer> {
    #[must_use]
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>, bridge: VirtualPointerBridge) -> Self {
        Self { content: content.into(), bridge, on_modifiers: None }
    }

    #[must_use]
    pub fn on_modifiers(mut self, f: impl Fn(iced::keyboard::Modifiers) -> Message + 'a) -> Self {
        self.on_modifiers = Some(Box::new(f));
        self
    }
}

struct DispatchCtx<'a, 'b, Message, Renderer> {
    tree: &'a mut Tree,
    layout: Layout<'a>,
    renderer: &'a Renderer,
    clipboard: &'a mut dyn Clipboard,
    shell: &'a mut Shell<'b, Message>,
    viewport: &'a Rectangle,
}

impl<Message, Theme, Renderer> VirtualPointerHost<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn dispatch_virtual_event(&mut self, ctx: &mut DispatchCtx<'_, '_, Message, Renderer>, item: QueuedVirtualEvent) {
        let Some(child_tree) = ctx.tree.children.first_mut() else {
            return;
        };
        let Some(child_layout) = ctx.layout.children().next() else {
            return;
        };
        if let Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)) = item.event
            && let Some(on_mods) = &self.on_modifiers
        {
            ctx.shell.publish(on_mods(mods));
        }
        let cursor = mouse::Cursor::Available(item.position);
        let bounds = ctx.layout.bounds();

        let mut captured_by_overlay = false;
        let mut messages = Vec::new();
        let mut invalid_layout = false;
        let mut invalid_widgets = false;
        let mut redraw = window::RedrawRequest::Wait;

        {
            let maybe_overlay = self
                .content
                .as_widget_mut()
                .overlay(child_tree, child_layout, ctx.renderer, ctx.viewport, Vector::ZERO)
                .map(overlay::Nested::new);

            if let Some(mut ov) = maybe_overlay {
                let ov_layout = ov.layout(ctx.renderer, bounds.size());
                let mut ov_shell = Shell::new(&mut messages);
                ov.update(&item.event, Layout::new(&ov_layout), cursor, ctx.renderer, ctx.clipboard, &mut ov_shell);
                captured_by_overlay = ov_shell.event_status() == event::Status::Captured;
                invalid_layout |= ov_shell.is_layout_invalid();
                invalid_widgets |= ov_shell.are_widgets_invalid();
                redraw = redraw.min(ov_shell.redraw_request());
            }
        }

        let base_status = if captured_by_overlay {
            event::Status::Ignored
        } else {
            let mut base_shell = Shell::new(&mut messages);
            self.content.as_widget_mut().update(
                child_tree,
                &item.event,
                child_layout,
                cursor,
                ctx.renderer,
                ctx.clipboard,
                &mut base_shell,
                ctx.viewport,
            );
            invalid_layout |= base_shell.is_layout_invalid();
            invalid_widgets |= base_shell.are_widgets_invalid();
            redraw = redraw.min(base_shell.redraw_request());
            base_shell.event_status()
        };

        for msg in messages {
            ctx.shell.publish(msg);
        }
        if invalid_layout {
            ctx.shell.invalidate_layout();
        }
        if invalid_widgets {
            ctx.shell.invalidate_widgets();
        }
        if redraw != window::RedrawRequest::Wait {
            ctx.shell.request_redraw_at(redraw);
        }

        let captured = captured_by_overlay || base_status == event::Status::Captured;
        self.bridge.push_ack(VirtualEventAck {
            request_id: item.request_id,
            step_index: item.step_index,
            pointer_id: item.pointer_id,
            captured_by_overlay,
            captured,
        });
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for VirtualPointerHost<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let Some(child_tree) = tree.children.first_mut() else {
            return layout::Node::new(limits.max());
        };
        let node = self.content.as_widget_mut().layout(child_tree, renderer, limits);
        let size = node.size();
        self.bridge.set_viewport(size);
        layout::Node::with_children(size, vec![node])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let (Some(child_tree), Some(child_layout)) = (tree.children.first(), layout.children().next()) {
            self.content.as_widget().draw(child_tree, renderer, theme, style, child_layout, cursor, viewport);
        }
    }

    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::stateless()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::None
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        if let (Some(child_tree), Some(child_layout)) = (tree.children.first_mut(), layout.children().next()) {
            self.content.as_widget_mut().operate(child_tree, child_layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Real user press or wheel cancels any queued or held virtual interaction and proceeds untouched.
        let is_real_intervention =
            matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }));
        if is_real_intervention && self.bridge.has_active_or_pending() {
            let _ = self.bridge.clear_queue();
            if let Ok(mut g) = self.bridge.inner.lock() {
                g.user_intervened = true;
            }
        }

        // Drain queued virtual events on RedrawRequested so they run on the live tree without
        // requiring real OS cursor movement.
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let _ = self.bridge.bump_frame_id();
            let pending = self.bridge.drain_queue();
            if !pending.is_empty() {
                let mut ctx = DispatchCtx { tree, layout, renderer, clipboard, shell, viewport };
                for item in pending {
                    match item.event {
                        Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                            self.bridge.set_cursor(&item.pointer_id, item.position, true);
                        }
                        Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                            self.bridge.set_cursor(&item.pointer_id, item.position, false);
                        }
                        Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                            let pressed = self
                                .bridge
                                .cursors()
                                .iter()
                                .find(|c| c.id == item.pointer_id)
                                .is_some_and(|c| c.pressed);
                            self.bridge.set_cursor(&item.pointer_id, item.position, pressed);
                        }
                        _ => {}
                    }
                    self.dispatch_virtual_event(&mut ctx, item);
                }
            }

            if self.bridge.take_inspect_requested()
                && let (Some(child_tree), Some(child_layout)) = (tree.children.first_mut(), layout.children().next())
            {
                let mut collector = CollectInspectTargets::new(*viewport);
                self.content.as_widget_mut().operate(child_tree, child_layout, renderer, &mut collector);
                if let Some(mut ov) = self
                    .content
                    .as_widget_mut()
                    .overlay(child_tree, child_layout, renderer, viewport, Vector::ZERO)
                    .map(overlay::Nested::new)
                {
                    let ov_layout = ov.layout(renderer, layout.bounds().size());
                    collector.set_min_layer(InspectLayer::Popover);
                    ov.operate(Layout::new(&ov_layout), renderer, &mut collector);
                }
                let raw_targets = collector.finish_targets(self.bridge.layout_rev());
                let content_hash = compute_inspect_layout_hash(&raw_targets);
                let _ = self.bridge.update_inspect_targets(raw_targets, content_hash);
            }
        }

        if let (Some(child_tree), Some(child_layout)) = (tree.children.first_mut(), layout.children().next()) {
            self.content.as_widget_mut().update(
                child_tree,
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if let (Some(child_tree), Some(child_layout)) = (tree.children.first(), layout.children().next()) {
            self.content.as_widget().mouse_interaction(child_tree, child_layout, cursor, viewport, renderer)
        } else {
            mouse::Interaction::None
        }
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        let child_tree = tree.children.first_mut()?;
        let child_layout = layout.children().next()?;
        let inner_overlay =
            self.content.as_widget_mut().overlay(child_tree, child_layout, renderer, viewport, translation);
        let cursors = if self.bridge.overlay_visible() { self.bridge.cursors() } else { Vec::new() };
        if cursors.is_empty() {
            return inner_overlay;
        }
        let cursor_ov = overlay::Element::new(Box::new(VirtualCursorOverlay { cursors, bounds: viewport.size() }));
        match inner_overlay {
            Some(inner) => Some(overlay::Group::with_children(vec![inner, cursor_ov]).overlay()),
            None => Some(cursor_ov),
        }
    }
}

/// Non-interactive overlay drawing active virtual pointer markers on top of all UI layers.
struct VirtualCursorOverlay {
    cursors: Vec<VirtualCursorVisual>,
    bounds: Size,
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer> for VirtualCursorOverlay
where
    Renderer: iced::advanced::Renderer,
{
    fn layout(&mut self, _renderer: &Renderer, _bounds: Size) -> layout::Node {
        layout::Node::new(self.bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        for c in &self.cursors {
            let size = if c.pressed { 14.0 } else { 12.0 };
            let ring =
                Rectangle::new(Point::new(c.position.x - size * 0.5, c.position.y - size * 0.5), Size::new(size, size));
            renderer.fill_quad(
                renderer::Quad {
                    bounds: ring,
                    border: Border { color: Color::WHITE, width: 1.5, radius: (size * 0.5).into() },
                    shadow: Shadow::default(),
                    snap: false,
                },
                Background::Color(Color { a: if c.pressed { 0.92 } else { 0.72 }, ..c.color }),
            );
            let dot = Rectangle::new(Point::new(c.position.x - 2.0, c.position.y - 2.0), Size::new(4.0, 4.0));
            renderer.fill_quad(
                renderer::Quad {
                    bounds: dot,
                    border: Border { radius: 2.0.into(), ..Border::default() },
                    shadow: Shadow::default(),
                    snap: false,
                },
                Background::Color(Color::WHITE),
            );
        }
    }

    fn mouse_interaction(
        &self,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::None
    }
}

impl<'a, Message, Theme, Renderer> From<VirtualPointerHost<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(host: VirtualPointerHost<'a, Message, Theme, Renderer>) -> Self {
        Self::new(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Theme;
    use iced::advanced::widget::tree;
    use iced::widget::{button, text};
    use std::time::Instant;

    /// Minimal live-tree driver matching `iced_runtime::UserInterface::update`.
    fn run_live_update<Message>(
        mut host: VirtualPointerHost<'_, Message, Theme, ()>,
        tree: &mut Option<Tree>,
        bounds: Size,
        event: Event,
        real_cursor: mouse::Cursor,
    ) -> Vec<Message> {
        let renderer = ();
        let mut clipboard = NoopClipboard;
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let viewport = Rectangle::with_size(bounds);

        let live_tree = match tree.as_mut() {
            Some(t) => {
                host.diff(t);
                t
            }
            None => {
                let t = Tree::new(Element::new(host));
                *tree = Some(t);
                // Caller rebuilds host before update; unreachable only if missing.
                return Vec::new();
            }
        };
        let node = host.layout(live_tree, &renderer, &limits);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        host.update(
            live_tree,
            &event,
            Layout::new(&node),
            real_cursor,
            &renderer,
            &mut clipboard,
            &mut shell,
            &viewport,
        );
        messages
    }

    fn init_live_tree<Message>(host: VirtualPointerHost<'_, Message, Theme, ()>, bounds: Size) -> Tree {
        let mut tree = Tree::new(&host.content);
        let mut outer = Tree::new(Element::new(host));
        // Rebuild cleanly: outer children[0] matches content.
        if let Some(child) = outer.children.first_mut() {
            std::mem::swap(child, &mut tree);
        }
        let _ = bounds;
        outer
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Msg {
        BaseClicked,
        OverlayClicked,
        DragDown,
        DragMove,
        DragUp,
    }

    struct DragWidget {
        bounds: Rectangle,
    }

    #[derive(Default)]
    struct DragState {
        dragging: bool,
    }

    impl Widget<Msg, Theme, ()> for DragWidget {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fixed(self.bounds.width), Length::Fixed(self.bounds.height))
        }

        fn layout(&mut self, _tree: &mut Tree, _renderer: &(), _limits: &layout::Limits) -> layout::Node {
            layout::Node::new(self.bounds.size())
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }

        fn tag(&self) -> tree::Tag {
            tree::Tag::of::<DragState>()
        }

        fn state(&self) -> tree::State {
            tree::State::new(DragState::default())
        }

        fn update(
            &mut self,
            tree: &mut Tree,
            event: &Event,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            _renderer: &(),
            _clipboard: &mut dyn Clipboard,
            shell: &mut Shell<'_, Msg>,
            _viewport: &Rectangle,
        ) {
            let st = tree.state.downcast_mut::<DragState>();
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(layout.bounds()) => {
                    st.dragging = true;
                    shell.publish(Msg::DragDown);
                    shell.capture_event();
                }
                Event::Mouse(mouse::Event::CursorMoved { .. }) if st.dragging => {
                    shell.publish(Msg::DragMove);
                    shell.capture_event();
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if st.dragging => {
                    st.dragging = false;
                    shell.publish(Msg::DragUp);
                    shell.capture_event();
                }
                _ => {}
            }
        }
    }

    struct BaseWithOverlay<'a> {
        base: Element<'a, Msg, Theme, ()>,
        overlay_rect: Rectangle,
    }

    impl Widget<Msg, Theme, ()> for BaseWithOverlay<'_> {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fill)
        }

        fn layout(&mut self, tree: &mut Tree, renderer: &(), limits: &layout::Limits) -> layout::Node {
            let child = self.base.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
            layout::Node::with_children(limits.max(), vec![child])
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }

        fn children(&self) -> Vec<Tree> {
            vec![Tree::new(&self.base)]
        }

        fn diff(&self, tree: &mut Tree) {
            tree.diff_children(std::slice::from_ref(&self.base));
        }

        fn update(
            &mut self,
            tree: &mut Tree,
            event: &Event,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            renderer: &(),
            clipboard: &mut dyn Clipboard,
            shell: &mut Shell<'_, Msg>,
            viewport: &Rectangle,
        ) {
            if let Some(child_layout) = layout.children().next() {
                self.base.as_widget_mut().update(
                    &mut tree.children[0],
                    event,
                    child_layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
            }
        }

        fn overlay<'a>(
            &'a mut self,
            _tree: &'a mut Tree,
            _layout: Layout<'a>,
            _renderer: &(),
            _viewport: &Rectangle,
            _translation: Vector,
        ) -> Option<overlay::Element<'a, Msg, Theme, ()>> {
            Some(overlay::Element::new(Box::new(TestMenuOverlay { rect: self.overlay_rect })))
        }
    }

    struct TestMenuOverlay {
        rect: Rectangle,
    }

    impl overlay::Overlay<Msg, Theme, ()> for TestMenuOverlay {
        fn layout(&mut self, _renderer: &(), _bounds: Size) -> layout::Node {
            layout::Node::new(self.rect.size()).move_to(self.rect.position())
        }

        fn draw(
            &self,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
        ) {
        }

        fn update(
            &mut self,
            event: &Event,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            _renderer: &(),
            _clipboard: &mut dyn Clipboard,
            shell: &mut Shell<'_, Msg>,
        ) {
            if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
                && cursor.is_over(layout.bounds())
            {
                shell.publish(Msg::OverlayClicked);
                shell.capture_event();
            }
        }
    }

    struct NoopClipboard;
    impl Clipboard for NoopClipboard {
        fn read(&self, _kind: iced::advanced::clipboard::Kind) -> Option<String> {
            None
        }
        fn write(&mut self, _kind: iced::advanced::clipboard::Kind, _contents: String) {}
    }

    fn push_click(bridge: &VirtualPointerBridge, req: u64, pos: Point) {
        bridge.push(QueuedVirtualEvent {
            request_id: req,
            step_index: 0,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::CursorMoved { position: pos }),
            position: pos,
        });
        bridge.push(QueuedVirtualEvent {
            request_id: req,
            step_index: 1,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            position: pos,
        });
        bridge.push(QueuedVirtualEvent {
            request_id: req,
            step_index: 2,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            position: pos,
        });
    }

    #[test]
    fn phase0_stock_button_click_with_real_cursor_unavailable() {
        let bridge = VirtualPointerBridge::new();
        let bounds = Size::new(400.0, 300.0);

        let build = || {
            let btn: Element<'_, Msg, Theme, ()> =
                button(text("OK")).width(80.0).height(32.0).on_press(Msg::BaseClicked).into();
            VirtualPointerHost::new(btn, bridge.clone())
        };

        let mut tree = Some(init_live_tree(build(), bounds));

        push_click(&bridge, 1, Point::new(20.0, 12.0));
        let messages = run_live_update(
            build(),
            &mut tree,
            bounds,
            Event::Window(window::Event::RedrawRequested(Instant::now())),
            mouse::Cursor::Unavailable,
        );

        assert_eq!(messages, vec![Msg::BaseClicked]);
        let acks = bridge.drain_acks();
        assert_eq!(acks.len(), 3);
        assert!(acks.iter().all(|a| !a.captured_by_overlay));
    }

    #[test]
    fn phase0_overlay_receives_before_base_and_fires_once() {
        let bridge = VirtualPointerBridge::new();
        let bounds = Size::new(400.0, 300.0);

        let build = || {
            let base: Element<'_, Msg, Theme, ()> = button(text("Under")).on_press(Msg::BaseClicked).into();
            let root: Element<'_, Msg, Theme, ()> = Element::new(BaseWithOverlay {
                base,
                overlay_rect: Rectangle::new(Point::ORIGIN, Size::new(120.0, 40.0)),
            });
            VirtualPointerHost::new(root, bridge.clone())
        };

        let mut tree = Some(init_live_tree(build(), bounds));

        push_click(&bridge, 2, Point::new(20.0, 12.0));
        let messages = run_live_update(
            build(),
            &mut tree,
            bounds,
            Event::Window(window::Event::RedrawRequested(Instant::now())),
            mouse::Cursor::Unavailable,
        );

        assert_eq!(messages, vec![Msg::OverlayClicked]);
        let acks = bridge.drain_acks();
        assert!(acks.iter().any(|a| a.captured_by_overlay));
    }

    #[test]
    fn phase0_drag_preserves_widget_state_across_down_move_up() {
        let bridge = VirtualPointerBridge::new();
        let bounds = Size::new(400.0, 300.0);

        let build = || {
            let drag: Element<'_, Msg, Theme, ()> =
                Element::new(DragWidget { bounds: Rectangle::new(Point::ORIGIN, Size::new(200.0, 200.0)) });
            VirtualPointerHost::new(drag, bridge.clone())
        };

        let mut tree = Some(init_live_tree(build(), bounds));

        bridge.push(QueuedVirtualEvent {
            request_id: 3,
            step_index: 0,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            position: Point::new(50.0, 50.0),
        });
        bridge.push(QueuedVirtualEvent {
            request_id: 3,
            step_index: 1,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::CursorMoved { position: Point::new(90.0, 80.0) }),
            position: Point::new(90.0, 80.0),
        });
        bridge.push(QueuedVirtualEvent {
            request_id: 3,
            step_index: 2,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            position: Point::new(90.0, 80.0),
        });

        let messages = run_live_update(
            build(),
            &mut tree,
            bounds,
            Event::Window(window::Event::RedrawRequested(Instant::now())),
            mouse::Cursor::Unavailable,
        );

        assert_eq!(messages, vec![Msg::DragDown, Msg::DragMove, Msg::DragUp]);
    }

    #[test]
    fn phase0_real_user_press_cancels_pending_virtual_queue() {
        let bridge = VirtualPointerBridge::new();
        let bounds = Size::new(400.0, 300.0);

        let build = || {
            let btn: Element<'_, Msg, Theme, ()> =
                button(text("OK")).width(80.0).height(32.0).on_press(Msg::BaseClicked).into();
            VirtualPointerHost::new(btn, bridge.clone())
        };

        let mut tree = Some(init_live_tree(build(), bounds));
        push_click(&bridge, 4, Point::new(20.0, 12.0));
        assert!(bridge.has_pending());

        let _ = run_live_update(
            build(),
            &mut tree,
            bounds,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            mouse::Cursor::Available(Point::new(20.0, 12.0)),
        );
        assert!(!bridge.has_pending());
        assert!(bridge.take_user_intervened());
    }

    #[test]
    fn phase2_move_coalescing_preserves_endpoints_and_button_boundaries() {
        let bridge = VirtualPointerBridge::new();
        let mv = |idx, x| QueuedVirtualEvent {
            request_id: 7,
            step_index: idx,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::CursorMoved { position: Point::new(x, 10.0) }),
            position: Point::new(x, 10.0),
        };
        bridge.push(mv(0, 1.0));
        bridge.push(mv(1, 2.0));
        bridge.push(mv(2, 3.0));
        bridge.push(QueuedVirtualEvent {
            request_id: 7,
            step_index: 3,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            position: Point::new(3.0, 10.0),
        });
        bridge.push(mv(4, 10.0));
        bridge.push(mv(5, 20.0));
        bridge.push(QueuedVirtualEvent {
            request_id: 7,
            step_index: 6,
            pointer_id: "a".to_string(),
            event: Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            position: Point::new(20.0, 10.0),
        });

        let drained = bridge.drain_queue();
        // Unpressed hover moves (0,1,2) coalesce to 2; pressed drag waypoints (4,5) are ALL kept!
        assert_eq!(drained.len(), 5);
        assert_eq!(drained[0].position, Point::new(3.0, 10.0));
        assert!(matches!(drained[1].event, Event::Mouse(mouse::Event::ButtonPressed(_))));
        assert_eq!(drained[2].position, Point::new(10.0, 10.0));
        assert_eq!(drained[3].position, Point::new(20.0, 10.0));
        assert!(matches!(drained[4].event, Event::Mouse(mouse::Event::ButtonReleased(_))));
    }

    #[test]
    fn phase2_overlay_toggle_and_non_interactive_cursor() {
        let bridge = VirtualPointerBridge::new();
        bridge.set_cursor("a", Point::new(50.0, 60.0), true);
        assert!(bridge.overlay_visible());
        assert_eq!(bridge.cursors().len(), 1);
        bridge.set_overlay_visible(false);
        assert!(!bridge.overlay_visible());
        bridge.remove_cursor("a");
        assert!(bridge.cursors().is_empty());
    }

    #[test]
    fn phase3_resolve_inspect_target_rejects_ambiguous_hidden_disabled_and_stale() {
        let mk = |id: &str, visible, enabled, w, rev| PointerInspectTarget {
            id: id.to_string(),
            role: "button".to_string(),
            bounds: [10.0, 20.0, w, 30.0],
            visible,
            enabled,
            layer: "toolbar".to_string(),
            layout_rev: rev,
            value: None,
        };
        let targets = vec![
            mk("tool.brush", true, true, 28.0, 5),
            mk("dup", true, true, 28.0, 5),
            mk("dup", true, true, 28.0, 5),
            mk("hidden", false, true, 28.0, 5),
            mk("disabled", true, false, 28.0, 5),
            mk("clipped", true, true, 0.0, 5),
        ];

        assert_eq!(resolve_inspect_target_point(&targets, "tool.brush", 5), Ok([24.0, 35.0]));
        assert_eq!(resolve_inspect_target_point(&targets, "tool.brush", 4), Err("stale_layout"));
        assert_eq!(resolve_inspect_target_point(&targets, "dup", 5), Err("ambiguous_target"));
        assert_eq!(resolve_inspect_target_point(&targets, "hidden", 5), Err("target_hidden"));
        assert_eq!(resolve_inspect_target_point(&targets, "disabled", 5), Err("target_disabled"));
        assert_eq!(resolve_inspect_target_point(&targets, "clipped", 5), Err("target_hidden"));
        assert_eq!(resolve_inspect_target_point(&targets, "missing", 5), Err("target_not_found"));
    }

    #[test]
    fn wave1_inspect_collects_bounds_clips_scrollable_occludes_modal_and_skips_when_not_requested() {
        use crate::inspect::{InspectLayer, InspectMeta, inspect_occluder, inspect_target};

        let bridge = VirtualPointerBridge::new();
        let bounds = Size::new(320.0, 200.0);

        let build_scene = |show_modal: bool| -> VirtualPointerHost<'_, Msg, Theme, ()> {
            let top_btn = inspect_target(
                InspectMeta::new("tool.brush", "button").value("active"),
                iced::widget::button(iced::widget::Space::new().width(60.0).height(24.0)).on_press(Msg::BaseClicked),
            );
            let scroll_items = iced::widget::column![
                inspect_target(
                    InspectMeta::new("layer.0.row", "row"),
                    iced::widget::Space::new().width(120.0).height(30.0),
                ),
                iced::widget::Space::new().width(120.0).height(160.0),
                inspect_target(
                    InspectMeta::new("layer.offscreen.row", "row"),
                    iced::widget::Space::new().width(120.0).height(30.0),
                ),
            ];
            let scroll = iced::widget::scrollable(scroll_items).width(Length::Fixed(140.0)).height(Length::Fixed(60.0));
            let base = iced::widget::column![top_btn, scroll].spacing(8.0);

            let root: Element<'_, Msg, Theme, ()> = if show_modal {
                let backdrop = inspect_occluder(
                    "dialog.size.backdrop",
                    InspectLayer::Modal,
                    iced::widget::Space::new().width(Length::Fill).height(Length::Fill),
                );
                let ok_btn = inspect_target(
                    InspectMeta::new("dialog.size.ok", "button").layer(InspectLayer::Modal),
                    iced::widget::button(iced::widget::Space::new().width(64.0).height(28.0))
                        .on_press(Msg::OverlayClicked),
                );
                iced::widget::stack![base, backdrop, ok_btn].into()
            } else {
                base.into()
            };
            VirtualPointerHost::new(root, bridge.clone())
        };

        let mut tree: Option<Tree> = None;
        let redraw = Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()));
        // Prime initial tree (first run_live_update initializes Tree).
        let _ = run_live_update(build_scene(false), &mut tree, bounds, redraw.clone(), mouse::Cursor::Unavailable);

        // 1. Without inspect_requested, Operation MUST NOT run (zero hot-path cost).
        let _ = run_live_update(build_scene(false), &mut tree, bounds, redraw.clone(), mouse::Cursor::Unavailable);
        assert_eq!(bridge.inspect_collection_count(), 0);
        assert!(bridge.inspect_targets().is_empty());

        // 2. Request inspect once -> collects base + scrollable clipping accurately.
        bridge.request_inspect();
        assert!(bridge.needs_frame());
        let _ = run_live_update(build_scene(false), &mut tree, bounds, redraw.clone(), mouse::Cursor::Unavailable);
        assert_eq!(bridge.inspect_collection_count(), 1);
        let rev1 = bridge.layout_rev();
        assert!(rev1 >= 1);

        let targets = bridge.inspect_targets();
        let brush = targets.iter().find(|t| t.id == "tool.brush");
        assert!(brush.is_some_and(|t| t.visible && t.enabled && t.bounds[2] >= 60.0 && t.bounds[3] >= 24.0));
        assert_eq!(brush.and_then(|t| t.value.as_deref()), Some("active"));

        let row0 = targets.iter().find(|t| t.id == "layer.0.row");
        assert!(row0.is_some_and(|t| t.visible));

        let offscreen = targets.iter().find(|t| t.id == "layer.offscreen.row");
        assert!(offscreen.is_some_and(|t| !t.visible), "off-screen scrollable item must be marked visible: false");

        // 3. Subsequent frame without request_inspect must not re-run Operation.
        let _ = run_live_update(build_scene(false), &mut tree, bounds, redraw.clone(), mouse::Cursor::Unavailable);
        assert_eq!(bridge.inspect_collection_count(), 1);

        // 4. Same layout inspected again keeps layout_rev unchanged.
        bridge.request_inspect();
        let _ = run_live_update(build_scene(false), &mut tree, bounds, redraw.clone(), mouse::Cursor::Unavailable);
        assert_eq!(bridge.layout_rev(), rev1);

        // 5. Showing a modal occluder marks base targets visible: false and advances layout_rev.
        bridge.request_inspect();
        let _ = run_live_update(build_scene(true), &mut tree, bounds, redraw, mouse::Cursor::Unavailable);
        let rev2 = bridge.layout_rev();
        assert!(rev2 > rev1, "layout_rev must advance when modal visibility changes");
        let modal_targets = bridge.inspect_targets();
        assert!(modal_targets.iter().find(|t| t.id == "tool.brush").is_some_and(|t| !t.visible));
        assert!(
            modal_targets.iter().find(|t| t.id == "dialog.size.ok").is_some_and(|t| t.visible && t.layer == "modal")
        );
    }
}
