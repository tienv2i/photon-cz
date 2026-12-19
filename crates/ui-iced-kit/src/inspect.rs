//! On-demand semantic widget inspection for `VirtualPointerHost` (`L5`).
//!
//! Wraps any `iced` [`Element`] with [`InspectTarget`] metadata (`id`, `role`, `enabled`,
//! `layer`, optional `value`) and traverses the live widget tree via [`CollectInspectTargets`]
//! (`iced::advanced::widget::Operation`) only when explicitly requested — zero hot-path cost.

use std::any::Any;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse;
use iced::{Element, Event, Length, Rectangle, Size, Vector};
use photon_painter_engine_ui::PointerInspectTarget;

/// Visual Z-order layer used for occlusion checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InspectLayer {
    #[default]
    Base = 0,
    Popover = 1,
    Menu = 2,
    Modal = 3,
}

impl InspectLayer {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Popover => "popover",
            Self::Menu => "menu",
            Self::Modal => "modal",
        }
    }

    #[must_use]
    pub fn from_str_layer(s: &str) -> Self {
        match s {
            "popover" => Self::Popover,
            "menu" => Self::Menu,
            "modal" => Self::Modal,
            _ => Self::Base,
        }
    }
}

/// Semantic metadata attached to an inspected widget or occluding surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectMeta {
    pub id: String,
    pub role: String,
    pub enabled: bool,
    pub layer: InspectLayer,
    pub value: Option<String>,
    /// When `true`, this widget's clipped bounds occlude any target on a strictly lower layer.
    pub occludes: bool,
}

impl InspectMeta {
    #[must_use]
    pub fn new(id: impl Into<String>, role: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            role: role.into(),
            enabled: true,
            layer: InspectLayer::Base,
            value: None,
            occludes: false,
        }
    }

    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn layer(mut self, layer: InspectLayer) -> Self {
        self.layer = layer;
        self
    }

    #[must_use]
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    #[must_use]
    pub fn value_opt(mut self, value: Option<String>) -> Self {
        self.value = value;
        self
    }

    #[must_use]
    pub const fn occludes(mut self, occludes: bool) -> Self {
        self.occludes = occludes;
        self
    }
}

/// Zero-overhead semantic wrapper widget that reports its live layout bounds to
/// [`CollectInspectTargets`] during an on-demand `Operation` traversal.
pub struct InspectTarget<'a, Message, Theme, Renderer> {
    meta: InspectMeta,
    content: Element<'a, Message, Theme, Renderer>,
}

impl<'a, Message, Theme, Renderer> InspectTarget<'a, Message, Theme, Renderer> {
    #[must_use]
    pub fn new(meta: InspectMeta, content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self { meta, content: content.into() }
    }
}

/// Convenience constructor wrapping any `Element` with [`InspectMeta`].
#[must_use]
pub fn inspect_target<'a, Message, Theme, Renderer>(
    meta: InspectMeta,
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    Element::new(InspectTarget::new(meta, content))
}

/// Wraps an overlay surface (such as a modal backdrop, menu card, or popover card) so
/// lower-layer targets behind it are marked `visible: false`.
#[must_use]
pub fn inspect_occluder<'a, Message, Theme, Renderer>(
    id: impl Into<String>,
    layer: InspectLayer,
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    let meta = InspectMeta::new(id, "surface").layer(layer).occludes(true);
    Element::new(InspectTarget::new(meta, content))
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for InspectTarget<'_, Message, Theme, Renderer>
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
            return layout::Node::new(Size::ZERO);
        };
        let node = self.content.as_widget_mut().layout(child_tree, renderer, limits);
        let size = node.size();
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
        let mut payload = self.meta.clone();
        operation.custom(None, layout.bounds(), &mut payload);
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
        self.content.as_widget_mut().overlay(child_tree, child_layout, renderer, viewport, translation)
    }
}

#[derive(Clone, Debug)]
struct OccluderRect {
    layer: InspectLayer,
    bounds: Rectangle,
}

#[derive(Clone, Debug)]
struct RawCollectedTarget {
    meta: InspectMeta,
    effective_bounds: Rectangle,
    clipped_visible: bool,
}

/// `iced::advanced::widget::Operation` collecting live [`PointerInspectTarget`] entries
/// with `Scrollable` viewport clipping, scroll translation, and Z-order occlusion.
pub struct CollectInspectTargets {
    viewport: Rectangle,
    clip_stack: Vec<Rectangle>,
    offset_stack: Vec<Vector>,
    pending_scroll: Option<(Rectangle, Vector)>,
    min_layer: InspectLayer,
    raw_targets: Vec<RawCollectedTarget>,
    occluders: Vec<OccluderRect>,
}

impl CollectInspectTargets {
    #[must_use]
    pub fn new(viewport: Rectangle) -> Self {
        Self {
            viewport,
            clip_stack: vec![viewport],
            offset_stack: vec![Vector::ZERO],
            pending_scroll: None,
            min_layer: InspectLayer::Base,
            raw_targets: Vec::new(),
            occluders: Vec::new(),
        }
    }

    /// Raises the minimum layer for subsequent targets (e.g. when traversing `content.overlay(...)`).
    pub fn set_min_layer(&mut self, layer: InspectLayer) {
        self.min_layer = layer;
    }

    /// Registers an explicit occluding rectangle on `layer` (e.g. an overlay bounding box).
    pub fn push_occluder(&mut self, layer: InspectLayer, bounds: Rectangle) {
        if bounds.width > 0.0 && bounds.height > 0.0 {
            self.occluders.push(OccluderRect { layer, bounds });
        }
    }

    fn current_clip(&self) -> Rectangle {
        self.clip_stack.last().copied().unwrap_or(self.viewport)
    }

    fn current_offset(&self) -> Vector {
        self.offset_stack.last().copied().unwrap_or(Vector::ZERO)
    }

    /// Finalizes collected targets, applying Z-order occlusion against higher-layer occluders.
    #[must_use]
    pub fn finish_targets(self, layout_rev: u64) -> Vec<PointerInspectTarget> {
        let mut out = Vec::with_capacity(self.raw_targets.len());
        for raw in self.raw_targets {
            if raw.meta.occludes && raw.meta.role == "surface" {
                continue;
            }
            let b = raw.effective_bounds;
            let cx = b.x + b.width * 0.5;
            let cy = b.y + b.height * 0.5;
            let occluded =
                self.occluders.iter().any(|occ| occ.layer > raw.meta.layer && rect_contains_point(occ.bounds, cx, cy));
            let visible = raw.clipped_visible && !occluded;
            out.push(PointerInspectTarget {
                id: raw.meta.id,
                role: raw.meta.role,
                bounds: [b.x, b.y, b.width, b.height],
                visible,
                enabled: raw.meta.enabled,
                layer: raw.meta.layer.as_str().to_string(),
                layout_rev,
                value: raw.meta.value,
            });
        }
        out
    }
}

fn rect_contains_point(rect: Rectangle, x: f32, y: f32) -> bool {
    x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height
}

impl Operation for CollectInspectTargets {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        if let Some((scroll_bounds, translation)) = self.pending_scroll.take() {
            let parent_clip = self.current_clip();
            let next_clip = parent_clip.intersection(&scroll_bounds).unwrap_or(Rectangle {
                x: scroll_bounds.x,
                y: scroll_bounds.y,
                width: 0.0,
                height: 0.0,
            });
            let next_offset = self.current_offset() + translation;
            self.clip_stack.push(next_clip);
            self.offset_stack.push(next_offset);
            operate(self);
            let _ = self.clip_stack.pop();
            let _ = self.offset_stack.pop();
        } else {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&widget::Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn widget::operation::Scrollable,
    ) {
        let off = self.current_offset();
        let visual_bounds =
            Rectangle { x: bounds.x - off.x, y: bounds.y - off.y, width: bounds.width, height: bounds.height };
        self.pending_scroll = Some((visual_bounds, translation));
    }

    fn custom(&mut self, _id: Option<&widget::Id>, bounds: Rectangle, state: &mut dyn Any) {
        let Some(meta) = state.downcast_ref::<InspectMeta>() else {
            return;
        };
        let off = self.current_offset();
        let visual_bounds =
            Rectangle { x: bounds.x - off.x, y: bounds.y - off.y, width: bounds.width, height: bounds.height };
        let clip = self.current_clip();
        let clipped = visual_bounds.intersection(&clip);
        let (effective_bounds, clipped_visible) = match clipped {
            Some(r) if r.width > 0.0 && r.height > 0.0 => (r, true),
            _ => (Rectangle { x: visual_bounds.x, y: visual_bounds.y, width: 0.0, height: 0.0 }, false),
        };
        let effective_layer = meta.layer.max(self.min_layer);
        if meta.occludes && clipped_visible {
            self.occluders.push(OccluderRect { layer: effective_layer, bounds: effective_bounds });
        }
        let mut normalized = meta.clone();
        normalized.layer = effective_layer;
        self.raw_targets.push(RawCollectedTarget { meta: normalized, effective_bounds, clipped_visible });
    }
}

/// Computes a deterministic layout fingerprint from collected targets (`id`, rounded bounds,
/// `layer`, `visible`, `enabled`) so `layout_rev` advances whenever UI geometry or visibility changes.
#[must_use]
pub fn compute_inspect_layout_hash(targets: &[PointerInspectTarget]) -> u64 {
    let mut hasher = DefaultHasher::new();
    targets.len().hash(&mut hasher);
    for t in targets {
        t.id.hash(&mut hasher);
        for v in t.bounds {
            let quantized = if v.is_finite() { (v * 2.0).round() as i64 } else { i64::MIN };
            quantized.hash(&mut hasher);
        }
        t.layer.hash(&mut hasher);
        t.visible.hash(&mut hasher);
        t.enabled.hash(&mut hasher);
    }
    hasher.finish()
}
