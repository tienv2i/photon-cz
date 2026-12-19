//! Shared Options Toolbar popover primitive (`L5`): trigger wrapper + anchored floating card.
//!
//! Pure positioning math lives in `photon-painter-ui-kit` (`L4`); this module only maps iced layout
//! bounds to an anchor and renders the transparent scrim / elevated card layers.

use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use iced::widget::{container, mouse_area, opaque, space};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Theme, Vector, mouse};
use photon_painter_ui_kit::compute_toolbar_popover_origin;

use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

const CARD_PADDING: u16 = 6;
const MIN_CARD_WIDTH: f32 = 160.0;
const MIN_CARD_HEIGHT: f32 = 80.0;
const MIN_POPOVER_VIEWPORT_H: f32 = 180.0;
const VIEWPORT_INSET: f32 = 12.0;
const BRUSH_POPOVER_CHROME_H: f32 = 96.0;
const BRUSH_POPOVER_MIN_LIST_H: f32 = 96.0;

/// Largest card height that fits beside the trigger on either side, clamped to a usable minimum.
pub fn toolbar_popover_max_height(anchor_y: f32, anchor_h: f32, window_height: f32) -> f32 {
    let below = window_height - anchor_y - anchor_h.max(0.0) - VIEWPORT_INSET;
    let above = anchor_y - VIEWPORT_INSET;
    below.max(above).max(MIN_POPOVER_VIEWPORT_H)
}

/// Brush popover list viewport derived from the card budget; shrink-to-fit until it hits its `96 px` floor.
pub fn brush_popover_list_height(max_popover_h: f32) -> f32 {
    (max_popover_h - BRUSH_POPOVER_CHROME_H).max(BRUSH_POPOVER_MIN_LIST_H)
}

/// Exact anchor of a toolbar trigger: its top-left corner and measured layout height.
fn toolbar_anchor(bounds: Rectangle) -> (Point, f32) {
    (Point::new(bounds.x, bounds.y), bounds.height)
}

fn popover_card_width(width: f32, window_size: Size) -> f32 {
    width.clamp(MIN_CARD_WIDTH, (window_size.width - VIEWPORT_INSET).max(MIN_CARD_WIDTH))
}

fn popover_height_limit(max_height: f32, window_size: Size) -> f32 {
    max_height.min((window_size.height - VIEWPORT_INSET).max(MIN_CARD_HEIGHT)).max(MIN_CARD_HEIGHT)
}

fn popover_card_style(tokens: ThemeTokens) -> container::Style {
    container::Style {
        background: Some(tokens.surface.into()),
        text_color: Some(tokens.text),
        border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_md.into() },
        shadow: Shadow { color: Color { a: 0.18, ..Color::BLACK }, offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
        ..container::Style::default()
    }
}

/// Wraps any Options Toolbar trigger and reports its exact layout bounds on left-click.
pub struct PopoverTriggerWidget<'a> {
    id: String,
    content: Element<'a, StudioEvent>,
}

impl<'a> PopoverTriggerWidget<'a> {
    /// Creates a trigger that emits `ToggleToolbarPopover` with the wrapped widget's bounds.
    pub fn new(id: impl Into<String>, content: Element<'a, StudioEvent>) -> Self {
        Self { id: id.into(), content }
    }
}

impl Widget<StudioEvent, Theme, iced::Renderer> for PopoverTriggerWidget<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StudioEvent>,
        viewport: &Rectangle,
    ) {
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && cursor.is_over(layout.bounds())
        {
            let (anchor, anchor_h) = toolbar_anchor(layout.bounds());
            shell.publish(StudioEvent::ToggleToolbarPopover {
                id: self.id.clone(),
                anchor_x: anchor.x,
                anchor_y: anchor.y,
                anchor_h,
            });
            shell.capture_event();
            return;
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

impl<'a> From<PopoverTriggerWidget<'a>> for Element<'a, StudioEvent> {
    fn from(trigger: PopoverTriggerWidget<'a>) -> Self {
        Element::new(trigger)
    }
}

/// Positions the measured popover card using the pure `L4` anchor/clamp formula.
struct PopoverCardPin<'a, Message> {
    content: Element<'a, Message>,
    anchor: Point,
    anchor_h: f32,
    window_size: Size,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for PopoverCardPin<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn size(&self) -> Size<Length> {
        Size { width: Length::Shrink, height: Length::Shrink }
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        let node = self.content.as_widget_mut().layout(tree, renderer, limits);
        let measured = node.size();
        let [x, y] = compute_toolbar_popover_origin(
            [self.anchor.x, self.anchor.y],
            self.anchor_h,
            [measured.width, measured.height],
            [self.window_size.width, self.window_size.height],
        );
        node.move_to(Point::new(x, y))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, op);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<PopoverCardPin<'a, Message>> for Element<'a, Message> {
    fn from(pin: PopoverCardPin<'a, Message>) -> Self {
        Element::new(pin)
    }
}

/// Renders a titlebar-free, close-button-free toolbar popover over `base`.
///
/// A transparent scrim dismisses on left/right press outside the card. Presses inside the card are
/// captured by `opaque`, so scrubbers, text inputs and buttons keep the popover open.
#[allow(clippy::too_many_arguments)] // Shared primitive signature fixed by the toolbar popover plan.
pub fn toolbar_popover_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    anchor_h: f32,
    width: f32,
    max_height: f32,
    content: Element<'a, Message>,
    window_size: Size,
    on_dismiss: Message,
) -> Element<'a, Message> {
    let card = container(content)
        .width(Length::Fixed(popover_card_width(width, window_size)))
        .max_height(popover_height_limit(max_height, window_size))
        .padding(CARD_PADDING)
        .clip(true)
        .style(move |_| popover_card_style(tokens));

    let dismiss: Element<'a, Message> = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(on_dismiss.clone())
        .on_right_press(on_dismiss)
        .into();
    let positioned: Element<'a, Message> = PopoverCardPin {
        content: crate::inspect::inspect_occluder(
            "popover.surface",
            crate::inspect::InspectLayer::Popover,
            opaque(card),
        ),
        anchor,
        anchor_h,
        window_size,
    }
    .into();

    iced::widget::stack![base, dismiss, positioned].width(Length::Fill).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_anchor_uses_exact_widget_layout_bounds() {
        let bounds = Rectangle::new(Point::new(31.5, 58.0), Size::new(148.0, 24.0));
        let (anchor, anchor_h) = toolbar_anchor(bounds);
        assert_eq!(anchor, Point::new(31.5, 58.0));
        assert_eq!(anchor_h, 24.0);

        let origin = compute_toolbar_popover_origin([anchor.x, anchor.y], anchor_h, [300.0, 180.0], [640.0, 420.0]);
        assert_eq!(origin, [31.5, 84.0]);
    }

    #[test]
    fn popover_height_limit_clamps_to_window_without_artificial_cap() {
        assert_eq!(popover_height_limit(240.0, Size::new(640.0, 420.0)), 240.0);
        assert_eq!(popover_height_limit(800.0, Size::new(640.0, 420.0)), 408.0);
        assert_eq!(popover_height_limit(1056.0, Size::new(1920.0, 1080.0)), 1056.0);
    }

    #[test]
    fn brush_popover_budget_tracks_viewport_and_clamps_on_compact_windows() {
        let desktop = toolbar_popover_max_height(60.0, 24.0, 1080.0);
        assert_eq!(desktop, 984.0);
        assert!(desktop > 440.0);
        assert_eq!(brush_popover_list_height(desktop), 888.0);

        let compact = toolbar_popover_max_height(60.0, 24.0, 420.0);
        assert_eq!(compact, 324.0);
        assert!(compact <= 420.0);
        assert_eq!(brush_popover_list_height(compact), 228.0);

        assert_eq!(brush_popover_list_height(100.0), 96.0);
    }
}
