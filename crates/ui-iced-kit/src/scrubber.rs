//! Compact horizontal drag-to-scrub numeric control (`L5`, `photon-painter` Pattern A).
//!
//! Renders a `24 px`-tall `surface_alt` pill with `1 px` border, subtle bottom fill track,
//! left-aligned muted label, and right-aligned value text. Dragging horizontally or scrolling
//! the mouse wheel adjusts the value smoothly while respecting `enabled: false`.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget};
use iced::widget::{container, row, space, text};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Theme, mouse,
};

use crate::theme::ThemeTokens;

#[derive(Default)]
struct ScrubberState {
    dragging: bool,
    last_emitted_val: Option<f32>,
    drag_start_x: f32,
    drag_start_val: f32,
}

/// Pure `iced` compact numeric scrubber (`24 px` tall, `82–96 px` wide).
pub struct CompactScrubber<'a, Message> {
    tokens: ThemeTokens,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    width: f32,
    enabled: bool,
    on_change: Box<dyn Fn(f32) -> Message + 'a>,
    on_release: Option<Box<dyn Fn() -> Message + 'a>>,
    content: Element<'a, Message>,
}

impl<'a, Message: 'a> CompactScrubber<'a, Message> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tokens: ThemeTokens,
        label: impl Into<String>,
        value_text: impl Into<String>,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        width: f32,
        enabled: bool,
        on_change: impl Fn(f32) -> Message + 'a,
    ) -> Self {
        let lbl_col = if enabled { tokens.text_muted } else { Color { a: 0.45, ..tokens.text_muted } };
        let val_col = if enabled { tokens.text } else { Color { a: 0.55, ..tokens.text_muted } };
        let w_len = if width > 0.0 { Length::Fixed(width) } else { Length::Fill };
        let content: Element<'a, Message> = container(
            row![
                text(label.into()).size(11.0).color(lbl_col).wrapping(text::Wrapping::None),
                space::horizontal(),
                text(value_text.into()).size(11.5).color(val_col).wrapping(text::Wrapping::None),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(w_len)
        .height(Length::Fixed(24.0))
        .padding([0, 7])
        .clip(true)
        .into();

        Self {
            tokens,
            value,
            min,
            max: max.max(min + 1e-4),
            step: step.max(1e-4),
            width,
            enabled,
            on_change: Box::new(on_change),
            on_release: None,
            content,
        }
    }

    /// Sets an optional callback invoked when a scrubber drag finishes (or a scroll step commits).
    #[must_use]
    pub fn on_release(mut self, f: impl Fn() -> Message + 'a) -> Self {
        self.on_release = Some(Box::new(f));
        self
    }

    fn quantize(&self, raw: f32) -> f32 {
        let clamped = raw.clamp(self.min, self.max);
        let steps = ((clamped - self.min) / self.step).round();
        (self.min + steps * self.step).clamp(self.min, self.max)
    }

    fn process_event(
        &self,
        state: &mut ScrubberState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (bool, Option<f32>, bool) {
        if !self.enabled {
            state.dragging = false;
            state.last_emitted_val = None;
            return (false, None, false);
        }

        if let Event::Window(iced::window::Event::Unfocused) = event {
            if state.dragging {
                state.dragging = false;
                let released = state.last_emitted_val.take().is_some();
                return (false, None, released);
            }
            return (false, None, false);
        }

        let Event::Mouse(mev) = event else {
            return (false, None, false);
        };

        match mev {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    state.dragging = true;
                    state.last_emitted_val = None;
                    state.drag_start_x = bounds.x + pos.x;
                    state.drag_start_val = self.value;
                    return (true, None, false);
                }
            }
            mouse::Event::CursorMoved { position } if state.dragging => {
                let dx = position.x - state.drag_start_x;
                let span = self.max - self.min;
                let drag_px = (bounds.width * 1.4).max(120.0);
                let next = self.quantize(state.drag_start_val + (dx / drag_px) * span);
                let prev = state.last_emitted_val.unwrap_or(self.value);
                if (next - prev).abs() >= self.step * 0.5 {
                    state.last_emitted_val = Some(next);
                    return (true, Some(next), false);
                }
                return (true, None, false);
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging => {
                state.dragging = false;
                let released = state.last_emitted_val.take().is_some();
                return (true, None, released);
            }
            mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                let dy = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 24.0,
                };
                if dy.abs() > 0.01 {
                    let span = self.max - self.min;
                    let mult = if span >= 200.0 { 5.0 } else { 1.0 };
                    let next = self.quantize(self.value + dy.signum() * self.step * mult);
                    if (next - self.value).abs() >= self.step * 0.5 {
                        return (true, Some(next), true);
                    }
                    return (true, None, false);
                }
            }
            _ => {}
        }
        (false, None, false)
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for CompactScrubber<'a, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<ScrubberState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(ScrubberState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        let w = if self.width > 0.0 { Length::Fixed(self.width) } else { Length::Fill };
        Size::new(w, Length::Fixed(24.0))
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        let w = if self.width > 0.0 { self.width } else { limits.max().width.max(72.0) };
        let fixed = limits.width(w).height(24.0);
        let child = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &fixed);
        layout::Node::with_children(Size::new(w, 24.0), vec![child])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<ScrubberState>();
        let (captured, changed, released) = self.process_event(state, event, layout.bounds(), cursor);
        if let Some(next) = changed {
            shell.publish((self.on_change)(next));
        }
        if released && let Some(on_release) = &self.on_release {
            shell.publish(on_release());
        }
        if captured {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if !self.enabled {
            return mouse::Interaction::default();
        }
        let state = tree.state.downcast_ref::<ScrubberState>();
        if state.dragging || cursor.is_over(layout.bounds()) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::default()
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
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<ScrubberState>();
        let hovered = self.enabled && (state.dragging || cursor.is_over(bounds));

        let bg = if !self.enabled { Color { a: 0.4, ..self.tokens.surface_alt } } else { self.tokens.surface_alt };
        let border_col = if hovered {
            self.tokens.accent
        } else if !self.enabled {
            Color { a: 0.4, ..self.tokens.border }
        } else {
            self.tokens.border
        };

        renderer.fill_quad(
            Quad {
                bounds,
                border: Border { color: border_col, width: 1.0, radius: self.tokens.raw.radius_sm.into() },
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(bg),
        );

        // Subtle proportional progress track along the bottom inner edge.
        let frac = ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0);
        let track_w = ((bounds.width - 2.0) * frac).max(0.0);
        if track_w >= 1.0 {
            let track_col = if self.enabled {
                Color { a: 0.35, ..self.tokens.accent }
            } else {
                Color { a: 0.18, ..self.tokens.text_muted }
            };
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + 1.0, bounds.y + bounds.height - 3.0),
                        Size::new(track_w, 2.0),
                    ),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(track_col),
            );
        }

        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child_layout, cursor, viewport);
        }
    }
}

impl<'a, Message: 'a> From<CompactScrubber<'a, Message>> for Element<'a, Message> {
    fn from(s: CompactScrubber<'a, Message>) -> Self {
        Self::new(s)
    }
}

#[cfg(test)]
mod tests {
    use iced::{Event, Point, Rectangle, Size, mouse, window};
    use photon_cz_engine_ui::UiThemeMode;

    use super::{CompactScrubber, ScrubberState};
    use crate::theme::ThemeTokens;

    fn test_scrubber<'a>() -> CompactScrubber<'a, Option<f32>> {
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        CompactScrubber::new(tokens, "W", "100%", 1.0, 0.05, 8.0, 0.05, 96.0, true, Some).on_release(|| None)
    }

    #[test]
    fn drag_emits_changes_and_release_only_after_value_change() {
        let scrubber = test_scrubber();
        let bounds = Rectangle::new(Point::new(10.0, 10.0), Size::new(96.0, 24.0));
        let mut state = ScrubberState::default();

        // Press inside bounds
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &press, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        assert!(cap);
        assert_eq!(chg, None);
        assert!(!rel);
        assert!(state.dragging);

        // Bare release without moving should not trigger commit
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &release, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        assert!(cap);
        assert_eq!(chg, None);
        assert!(!rel);
        assert!(!state.dragging);

        // Drag and release outside bounds still triggers commit
        scrubber.process_event(&mut state, &press, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        let move_right = Event::Mouse(mouse::Event::CursorMoved { position: Point::new(80.0, 20.0) });
        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &move_right, bounds, mouse::Cursor::Available(Point::new(80.0, 20.0)));
        assert!(cap);
        assert!(chg.is_some());
        assert!(!rel);

        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &release, bounds, mouse::Cursor::Available(Point::new(220.0, 20.0)));
        assert!(cap);
        assert_eq!(chg, None);
        assert!(rel);
        assert!(!state.dragging);
    }

    #[test]
    fn wheel_scroll_commits_immediately_and_unfocus_flushes_active_drag() {
        let scrubber = test_scrubber();
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(96.0, 24.0));
        let mut state = ScrubberState::default();

        let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 } });
        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &wheel, bounds, mouse::Cursor::Available(Point::new(20.0, 12.0)));
        assert!(cap);
        assert!(chg.is_some());
        assert!(rel);

        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        scrubber.process_event(&mut state, &press, bounds, mouse::Cursor::Available(Point::new(20.0, 12.0)));
        let move_right = Event::Mouse(mouse::Event::CursorMoved { position: Point::new(50.0, 12.0) });
        scrubber.process_event(&mut state, &move_right, bounds, mouse::Cursor::Available(Point::new(50.0, 12.0)));

        let unfocus = Event::Window(window::Event::Unfocused);
        let (_, chg, rel) = scrubber.process_event(&mut state, &unfocus, bounds, mouse::Cursor::Unavailable);
        assert_eq!(chg, None);
        assert!(rel);
        assert!(!state.dragging);
    }
}
