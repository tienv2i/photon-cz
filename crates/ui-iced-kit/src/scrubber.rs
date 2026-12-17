//! Compact horizontal drag-to-scrub numeric control (`L5`, `photon-painter` Pattern A).
//!
//! Renders a `24 px`-tall `surface_alt` pill with `1 px` border, subtle bottom fill track,
//! left-aligned muted label, and right-aligned value text. Dragging horizontally or scrolling
//! the mouse wheel adjusts the value smoothly while respecting `enabled: false`.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget};
use iced::alignment::Vertical;
use iced::widget::{container, row, space, text};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Shadow, Size, Theme,
    keyboard, mouse,
};

use crate::theme::ThemeTokens;

const DRAG_THRESHOLD_PX: f32 = 3.0;

#[derive(Default)]
struct ScrubberState {
    dragging: bool,
    moved_during_drag: bool,
    last_emitted_val: Option<f32>,
    drag_start_x: f32,
    drag_start_val: f32,
    editing: bool,
    draft: String,
    select_all: bool,
}

/// Pure `iced` compact numeric scrubber (`24 px` tall, `82–96 px` wide).
///
/// Supports drag-to-scrub, mouse-wheel stepping, and click-to-type inline numeric entry.
pub struct CompactScrubber<'a, Message> {
    tokens: ThemeTokens,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    display_scale: f32,
    width: f32,
    enabled: bool,
    on_change: Box<dyn Fn(f32) -> Message + 'a>,
    on_release: Option<Box<dyn Fn() -> Message + 'a>>,
    content: Element<'a, Message>,
}

fn infer_display_scale(value_text: &str, max: f32) -> f32 {
    if value_text.contains('%') && max <= 10.0 { 100.0 } else { 1.0 }
}

fn format_edit_number(val: f32, step: f32) -> String {
    let decimals = if step < 0.05 {
        2
    } else if step < 1.0 {
        1
    } else {
        0
    };
    let s = format!("{val:.decimals$}");
    if decimals > 0 { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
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
        let value_text_str = value_text.into();
        let max_clamped = max.max(min + 1e-4);
        let display_scale = infer_display_scale(&value_text_str, max_clamped);
        let lbl_col = if enabled { tokens.text_muted } else { Color { a: 0.45, ..tokens.text_muted } };
        let val_col = if enabled { tokens.text } else { Color { a: 0.55, ..tokens.text_muted } };
        let w_len = if width > 0.0 { Length::Fixed(width) } else { Length::Fill };
        let content: Element<'a, Message> = container(
            row![
                text(label.into()).size(11.0).color(lbl_col).wrapping(text::Wrapping::None),
                space::horizontal(),
                text(value_text_str).size(11.5).color(val_col).wrapping(text::Wrapping::None),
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
            max: max_clamped,
            step: step.max(1e-4),
            display_scale,
            width,
            enabled,
            on_change: Box::new(on_change),
            on_release: None,
            content,
        }
    }

    /// Sets an optional callback invoked when a scrubber drag finishes (or a scroll/edit commits).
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

    fn begin_editing(&self, state: &mut ScrubberState) {
        state.editing = true;
        state.select_all = true;
        state.draft = format_edit_number(self.value * self.display_scale, self.step * self.display_scale);
    }

    fn commit_editing(&self, state: &mut ScrubberState) -> (Option<f32>, bool) {
        state.editing = false;
        state.select_all = false;
        let normalized = state.draft.trim().replace(',', ".");
        let Ok(parsed) = normalized.parse::<f32>() else {
            state.draft.clear();
            return (None, false);
        };
        state.draft.clear();
        if !parsed.is_finite() {
            return (None, false);
        }
        let next = self.quantize(parsed / self.display_scale);
        if (next - self.value).abs() >= self.step * 0.25 { (Some(next), true) } else { (None, false) }
    }

    fn handle_edit_key(
        &self,
        state: &mut ScrubberState,
        key: &keyboard::Key,
        modifiers: keyboard::Modifiers,
        text: Option<&str>,
    ) -> (bool, Option<f32>, bool) {
        if let keyboard::Key::Named(named) = key {
            match named {
                keyboard::key::Named::Enter | keyboard::key::Named::Tab => {
                    let (chg, rel) = self.commit_editing(state);
                    return (true, chg, rel);
                }
                keyboard::key::Named::Escape => {
                    state.editing = false;
                    state.select_all = false;
                    state.draft.clear();
                    return (true, None, false);
                }
                keyboard::key::Named::Backspace | keyboard::key::Named::Delete => {
                    if state.select_all {
                        state.draft.clear();
                        state.select_all = false;
                    } else {
                        state.draft.pop();
                    }
                    return (true, None, false);
                }
                _ => return (true, None, false),
            }
        }
        if modifiers.command() {
            if matches!(key.as_ref(), keyboard::Key::Character("a" | "A")) {
                state.select_all = true;
            }
            return (true, None, false);
        }
        let raw_chars = text.or_else(|| match key.as_ref() {
            keyboard::Key::Character(c) => Some(c),
            _ => None,
        });
        if let Some(chars) = raw_chars {
            for ch in chars.chars() {
                let c = if ch == ',' { '.' } else { ch };
                let allowed = c.is_ascii_digit()
                    || (c == '.' && (state.select_all || !state.draft.contains('.')))
                    || (c == '-' && self.min < 0.0 && (state.select_all || state.draft.is_empty()));
                if allowed {
                    if state.select_all {
                        state.draft.clear();
                        state.select_all = false;
                    }
                    if state.draft.len() < 12 {
                        state.draft.push(c);
                    }
                }
            }
        }
        (true, None, false)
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
            state.moved_during_drag = false;
            state.editing = false;
            state.last_emitted_val = None;
            return (false, None, false);
        }

        if let Event::Window(iced::window::Event::Unfocused) = event {
            if state.editing {
                let (chg, rel) = self.commit_editing(state);
                return (false, chg, rel);
            }
            if state.dragging {
                state.dragging = false;
                state.moved_during_drag = false;
                let released = state.last_emitted_val.take().is_some();
                return (false, None, released);
            }
            return (false, None, false);
        }

        if state.editing {
            match event {
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, text, .. }) => {
                    return self.handle_edit_key(state, key, *modifiers, text.as_deref());
                }
                Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                    if cursor.is_over(bounds) {
                        state.select_all = false;
                        return (true, None, false);
                    }
                    let (chg, rel) = self.commit_editing(state);
                    return (false, chg, rel);
                }
                Event::Touch(iced::touch::Event::FingerPressed { position, .. }) => {
                    if bounds.contains(*position) {
                        state.select_all = false;
                        return (true, None, false);
                    }
                    let (chg, rel) = self.commit_editing(state);
                    return (false, chg, rel);
                }
                _ => return (false, None, false),
            }
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    state.dragging = true;
                    state.moved_during_drag = false;
                    state.last_emitted_val = None;
                    state.drag_start_x = bounds.x + pos.x;
                    state.drag_start_val = self.value;
                    return (true, None, false);
                }
            }
            Event::Touch(iced::touch::Event::FingerPressed { position, .. }) => {
                if bounds.contains(*position) {
                    state.dragging = true;
                    state.moved_during_drag = false;
                    state.last_emitted_val = None;
                    state.drag_start_x = position.x;
                    state.drag_start_val = self.value;
                    return (true, None, false);
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position })
            | Event::Touch(iced::touch::Event::FingerMoved { position, .. })
                if state.dragging =>
            {
                let dx = position.x - state.drag_start_x;
                if !state.moved_during_drag && dx.abs() < DRAG_THRESHOLD_PX {
                    return (true, None, false);
                }
                state.moved_during_drag = true;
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
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. })
                if state.dragging =>
            {
                state.dragging = false;
                let moved = state.moved_during_drag;
                state.moved_during_drag = false;
                let released = state.last_emitted_val.take().is_some();
                if !moved && !released {
                    self.begin_editing(state);
                }
                return (true, None, released);
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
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
        let was_editing = state.editing;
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
        if captured || was_editing != state.editing {
            shell.request_redraw();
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
        if state.editing && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else if state.dragging || cursor.is_over(layout.bounds()) {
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
        let hovered = self.enabled && (state.editing || state.dragging || cursor.is_over(bounds));

        let bg = if !self.enabled {
            Color { a: 0.4, ..self.tokens.surface_alt }
        } else if state.editing {
            self.tokens.surface
        } else {
            self.tokens.surface_alt
        };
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

        if state.editing {
            let inner_pad = 6.0;
            let text_w = (state.draft.chars().count() as f32 * 6.8).min((bounds.width - inner_pad * 2.0).max(0.0));
            if state.select_all && text_w > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + inner_pad - 1.0, bounds.y + 4.0),
                            Size::new(text_w + 2.0, bounds.height - 8.0),
                        ),
                        border: Border { radius: 2.0.into(), ..Border::default() },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(Color { a: 0.28, ..self.tokens.accent }),
                );
            }
            let display_str = if state.select_all { state.draft.clone() } else { format!("{}|", state.draft) };
            renderer.fill_text(
                adv_text::Text {
                    content: display_str,
                    bounds: Size::new((bounds.width - inner_pad * 2.0).max(1.0), bounds.height),
                    size: Pixels(11.5),
                    line_height: adv_text::LineHeight::default(),
                    font: self.tokens.font(),
                    align_x: adv_text::Alignment::Left,
                    align_y: Vertical::Center,
                    shaping: adv_text::Shaping::Basic,
                    wrapping: adv_text::Wrapping::None,
                },
                Point::new(bounds.x + inner_pad, bounds.center_y()),
                self.tokens.text,
                bounds,
            );
            return;
        }

        // Subtle proportional progress track along the bottom inner edge.
        let frac = ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0);
        let track_w = ((bounds.width - 2.0) * frac).max(0.0);
        if self.enabled && track_w >= 1.0 {
            let track_col = Color { a: 0.35, ..self.tokens.accent };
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
    use photon_painter_engine_ui::UiThemeMode;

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

        // Bare release without moving enters inline edit mode and does not trigger drag commit
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let (cap, chg, rel) =
            scrubber.process_event(&mut state, &release, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        assert!(cap);
        assert_eq!(chg, None);
        assert!(!rel);
        assert!(!state.dragging);
        assert!(state.editing);

        // Escape exits edit mode cleanly without emitting a change
        let esc = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let (cap, chg, rel) = scrubber.process_event(&mut state, &esc, bounds, mouse::Cursor::Unavailable);
        assert!(cap);
        assert_eq!(chg, None);
        assert!(!rel);
        assert!(!state.editing);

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

    #[test]
    fn click_to_type_commits_scaled_and_direct_values_and_outside_click() {
        use iced::keyboard;

        let key_char = |s: &'static str| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(s.into()),
                modified_key: keyboard::Key::Character(s.into()),
                physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: Some(s.into()),
                repeat: false,
            })
        };
        let key_enter = Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Enter),
            modified_key: keyboard::Key::Named(keyboard::key::Named::Enter),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });

        // 1. Scaled percentage scrubber (0.05..8.0 displayed as "100%"): typing "250" + Enter commits 2.5
        let scrubber = test_scrubber();
        let bounds = Rectangle::new(Point::new(10.0, 10.0), Size::new(96.0, 24.0));
        let mut state = ScrubberState::default();
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        scrubber.process_event(&mut state, &press, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        scrubber.process_event(&mut state, &release, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        assert!(state.editing);
        assert_eq!(state.draft, "100");

        for ch in ["2", "5", "0"] {
            let (cap, chg, _) = scrubber.process_event(&mut state, &key_char(ch), bounds, mouse::Cursor::Unavailable);
            assert!(cap);
            assert_eq!(chg, None);
        }
        assert_eq!(state.draft, "250");
        let (cap, chg, rel) = scrubber.process_event(&mut state, &key_enter, bounds, mouse::Cursor::Unavailable);
        assert!(cap);
        assert_eq!(chg, Some(2.5));
        assert!(rel);
        assert!(!state.editing);

        // 2. Direct px scrubber + clicking outside commits without stealing outside click
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let px_scrubber =
            CompactScrubber::new(tokens, "Size", "24 px", 24.0, 1.0, 1000.0, 1.0, 92.0, true, Some).on_release(|| None);
        let mut st2 = ScrubberState::default();
        px_scrubber.process_event(&mut st2, &press, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        px_scrubber.process_event(&mut st2, &release, bounds, mouse::Cursor::Available(Point::new(40.0, 20.0)));
        assert!(st2.editing);
        px_scrubber.process_event(&mut st2, &key_char("6"), bounds, mouse::Cursor::Unavailable);
        px_scrubber.process_event(&mut st2, &key_char("4"), bounds, mouse::Cursor::Unavailable);
        let (cap, chg, rel) =
            px_scrubber.process_event(&mut st2, &press, bounds, mouse::Cursor::Available(Point::new(300.0, 200.0)));
        assert!(!cap, "outside click must not be stolen");
        assert_eq!(chg, Some(64.0));
        assert!(rel);
        assert!(!st2.editing);
    }

    #[test]
    fn touch_drag_updates_scrubber_and_releases_cleanly() {
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let scrubber = CompactScrubber::new(tokens, "Opacity", "50%", 50.0, 0.0, 100.0, 1.0, 100.0, true, Some);
        let mut state = ScrubberState::default();
        let bounds = Rectangle::new(Point::new(10.0, 10.0), Size::new(100.0, 24.0));
        let finger = iced::touch::Finger(1);
        let press = Event::Touch(iced::touch::Event::FingerPressed { id: finger, position: Point::new(40.0, 20.0) });
        let moved = Event::Touch(iced::touch::Event::FingerMoved { id: finger, position: Point::new(90.0, 20.0) });
        let lifted = Event::Touch(iced::touch::Event::FingerLifted { id: finger, position: Point::new(90.0, 20.0) });

        let (cap, _, _) = scrubber.process_event(&mut state, &press, bounds, mouse::Cursor::Unavailable);
        assert!(cap && state.dragging);
        let (cap, chg, rel) = scrubber.process_event(&mut state, &moved, bounds, mouse::Cursor::Unavailable);
        assert!(cap && chg.is_some_and(|v| v > 50.0) && !rel);
        let (cap, _, rel) = scrubber.process_event(&mut state, &lifted, bounds, mouse::Cursor::Unavailable);
        assert!(cap && rel && !state.dragging);
    }
}
