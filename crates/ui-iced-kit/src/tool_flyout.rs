//! ToolRail flyout trigger (right-click + long-press) and sub-tool popover (`L5`).

use std::time::{Duration, Instant};

use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use iced::widget::{button, column, container, mouse_area, opaque, pin, row, scrollable, space, stack, text};
use iced::{Alignment, Element, Event, Length, Point, Rectangle, Size, Theme, Vector, mouse, window};
use photon_painter_engine_ui::IconId;
use photon_painter_ui_kit::{StudioChromeMetrics, ToolItemSpec, ToolRailSpec, ToolSlotSpec};

use crate::kit::divider;
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

const LONG_PRESS_DURATION: Duration = Duration::from_millis(300);

fn icon_flyout_anchor(bounds: Rectangle) -> Point {
    Point::new(bounds.x + bounds.width + 2.0, bounds.y)
}

#[derive(Default)]
struct TriggerState {
    pressed_at: Option<Instant>,
    flyout_opened: bool,
}

/// Wraps a grouped ToolRail slot button to open its flyout on right-click or 350 ms long-press.
pub(crate) struct ToolSlotTrigger<'a> {
    slot_id: String,
    content: Element<'a, StudioEvent>,
}

impl<'a> ToolSlotTrigger<'a> {
    pub(crate) fn new(slot_id: impl Into<String>, content: Element<'a, StudioEvent>) -> Self {
        Self { slot_id: slot_id.into(), content }
    }
}

impl Widget<StudioEvent, Theme, iced::Renderer> for ToolSlotTrigger<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<TriggerState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(TriggerState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        let st = tree.state.downcast_mut::<TriggerState>();
        let over = cursor.is_over(layout.bounds());

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && over
        {
            st.pressed_at = None;
            st.flyout_opened = false;
            shell.publish(StudioEvent::OpenToolFlyout {
                slot_id: self.slot_id.clone(),
                anchor: icon_flyout_anchor(layout.bounds()),
            });
            shell.capture_event();
            return;
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && over
        {
            let now = Instant::now();
            st.pressed_at = Some(now);
            st.flyout_opened = false;
            shell.request_redraw_at(now + LONG_PRESS_DURATION);
        }

        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(start) = st.pressed_at
            && !st.flyout_opened
        {
            if !over {
                st.pressed_at = None;
            } else if now.saturating_duration_since(start) >= LONG_PRESS_DURATION {
                st.flyout_opened = true;
                shell.publish(StudioEvent::OpenToolFlyout {
                    slot_id: self.slot_id.clone(),
                    anchor: icon_flyout_anchor(layout.bounds()),
                });
                shell.request_redraw();
            } else {
                shell.request_redraw_at(start + LONG_PRESS_DURATION);
            }
        }

        if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) = event
            && st.pressed_at.is_some()
        {
            st.pressed_at = None;
            if st.flyout_opened {
                st.flyout_opened = false;
                shell.capture_event();
                return;
            }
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
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, StudioEvent, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a> From<ToolSlotTrigger<'a>> for Element<'a, StudioEvent> {
    fn from(trigger: ToolSlotTrigger<'a>) -> Self {
        Element::new(trigger)
    }
}

/// Renders the sub-tool flyout popover directly adjacent to the active ToolRail icon.
pub fn tool_flyout_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    spec: &'a ToolRailSpec,
    open_slot_id: &'a str,
    anchor: Option<Point>,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let Some((slot, fallback_pos)) = find_slot_and_pos(spec, open_slot_id) else {
        return base;
    };
    if slot.group_items.len() <= 1 {
        return base;
    }

    let flyout_rows: Vec<(&str, &str, bool)> =
        slot.group_items.iter().map(|it| (it.label.as_str(), it.shortcut.as_str(), true)).collect();
    let pop_w = photon_painter_ui_kit::compute_menu_rows_width(
        &flyout_rows,
        tokens.raw.font_size_sm,
        photon_painter_ui_kit::MENU_WIDTH_MIN_PX,
        photon_painter_ui_kit::MENU_WIDTH_MAX_PX,
        window_size.width,
    );
    let row_h = 26.0_f32;

    let mut list = column![].spacing(2).width(Length::Fill);
    let mut prev_was_tool = false;
    let mut sep_count = 0usize;
    for item in &slot.group_items {
        let is_cmd = item.is_command_action();
        if is_cmd && prev_was_tool {
            list = list.push(container(divider(tokens)).padding([2, 6]).width(Length::Fill));
            sep_count += 1;
        }
        prev_was_tool = !is_cmd;
        list = list.push(flyout_item_row(tokens, slot, item));
    }
    let max_h = (window_size.height - 16.0).max(80.0);
    let pop_h = (slot.group_items.len() as f32 * row_h + sep_count as f32 * 5.0 + 10.0).min(max_h);
    let (pos_x, pos_y) = compute_flyout_origin(anchor, fallback_pos, pop_w, pop_h, window_size);
    let inner_max_h = (window_size.height - pos_y - 16.0).min((max_h - 8.0).max(48.0)).max(48.0);

    let scrolled_list = container(
        scrollable(list)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height(inner_max_h);

    let card = container(scrolled_list).width(Length::Fixed(pop_w)).padding(4).style(move |_| tokens.popup_style());
    let dismiss = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(map_event(StudioEvent::ToggleToolFlyout(None)))
        .on_right_press(map_event(StudioEvent::ToggleToolFlyout(None)));

    stack![base, dismiss, pin(opaque(card).map(map_event)).x(pos_x).y(pos_y)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn flyout_item_row<'a>(
    tokens: ThemeTokens,
    slot: &'a ToolSlotSpec,
    item: &'a ToolItemSpec,
) -> Element<'a, StudioEvent> {
    let selected =
        !item.is_command_action() && item.id == slot.active_item.id && item.sub_mode == slot.active_item.sub_mode;
    let fg = if selected { tokens.text } else { tokens.text_muted };
    let check_el: Element<'a, StudioEvent> = if selected {
        container(vector_icon_widget(IconId::Check, 10.0, tokens.text))
            .width(Length::Fixed(12.0))
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    } else {
        space().width(Length::Fixed(12.0)).into()
    };
    let mut row_items = row![
        check_el,
        vector_icon_widget(item.icon, 14.0, fg),
        container(
            text(item.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None)
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .clip(true),
    ]
    .spacing(6)
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center);
    if !item.shortcut.is_empty() {
        let sc_color = if selected { tokens.text } else { tokens.text_muted };
        row_items = row_items.push(
            text(item.shortcut.clone())
                .size((tokens.raw.font_size_sm - 1.0).max(10.0))
                .color(sc_color)
                .wrapping(text::Wrapping::None),
        );
    }

    let ev = if let Some((cmd, params)) = item.flyout_command() {
        StudioEvent::RunCommand { command_id: cmd.to_string(), params }
    } else {
        StudioEvent::SelectToolItem { id: item.id.clone(), sub_mode: item.sub_mode.clone() }
    };
    let is_cmd = item.is_command_action();
    let ev_right = ev.clone();
    let ev_release = (!is_cmd).then(|| ev.clone());
    let b = button(row_items)
        .width(Length::Fill)
        .height(Length::Fixed(24.0))
        .padding([0, 6])
        .style(move |_, st| match st {
            button::Status::Hovered | button::Status::Pressed => button::Style {
                background: Some(to_iced_color(tokens.raw.surface_hover).into()),
                text_color: tokens.text,
                border: iced::Border { radius: tokens.raw.radius_sm.into(), ..iced::Border::default() },
                ..button::Style::default()
            },
            _ => button::Style {
                background: if selected { Some(to_iced_color(tokens.raw.surface_selected).into()) } else { None },
                text_color: tokens.text,
                border: iced::Border { radius: tokens.raw.radius_sm.into(), ..iced::Border::default() },
                ..button::Style::default()
            },
        })
        .on_press(ev);
    let area = mouse_area(b).on_right_press(ev_right);
    match ev_release {
        Some(rel) => area.on_release(rel).into(),
        None => area.into(),
    }
}

fn compute_flyout_origin(
    anchor: Option<Point>,
    fallback: Point,
    pop_w: f32,
    pop_h: f32,
    window_size: Size,
) -> (f32, f32) {
    let raw = anchor.unwrap_or(fallback);
    let pos_x = raw.x.clamp(4.0, (window_size.width - pop_w - 6.0).max(4.0));
    let min_y = 58.0_f32.min((window_size.height - pop_h - 8.0).max(8.0));
    let max_y = (window_size.height - pop_h - 8.0).max(min_y);
    let pos_y = raw.y.clamp(min_y, max_y);
    (pos_x, pos_y)
}

fn find_slot_and_pos<'a>(spec: &'a ToolRailSpec, slot_id: &str) -> Option<(&'a ToolSlotSpec, Point)> {
    let m = StudioChromeMetrics::default();
    let btn = m.tool_button_size;
    let mut y = 90.0_f32;
    for (s_idx, sec) in spec.sections.iter().enumerate() {
        if s_idx > 0 {
            y += 9.0;
        }
        let cols = if spec.two_columns { 2 } else { 1 };
        for (idx, slot) in sec.slots.iter().enumerate() {
            let row_y = y + (idx / cols) as f32 * 32.0;
            let col = idx % cols;
            let icon_x = if spec.two_columns { 5.0 + col as f32 * (btn + 4.0) } else { 6.0 };
            if slot.active_item.id == slot_id || slot.group_items.iter().any(|g| g.id == slot_id) {
                return Some((slot, Point::new(icon_x + btn + 2.0, row_y)));
            }
        }
        let rows = sec.slots.len().div_ceil(cols);
        y += rows as f32 * 32.0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyout_anchors_directly_adjacent_to_icon_bounds() {
        let col0 = Rectangle::new(Point::new(5.0, 120.0), Size::new(28.0, 28.0));
        let col1 = Rectangle::new(Point::new(37.0, 120.0), Size::new(28.0, 28.0));
        let a0 = icon_flyout_anchor(col0);
        let a1 = icon_flyout_anchor(col1);
        assert_eq!(a0, Point::new(35.0, 120.0));
        assert_eq!(a1, Point::new(67.0, 120.0));

        let (x0, y0) = compute_flyout_origin(Some(a0), Point::new(71.0, 90.0), 228.0, 100.0, Size::new(1280.0, 720.0));
        assert_eq!((x0, y0), (35.0, 120.0));

        // Clamps cleanly inside a compact 640x420 window
        let (xc, yc) =
            compute_flyout_origin(Some(Point::new(35.0, 390.0)), Point::ORIGIN, 228.0, 100.0, Size::new(640.0, 420.0));
        assert_eq!(xc, 35.0);
        assert_eq!(yc, 312.0);
    }
}
