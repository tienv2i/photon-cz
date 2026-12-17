//! Exact text-measured menu & submenu popover positioning for `themed_menubar`.

use iced::advanced::layout::{Limits, Node};
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use iced::alignment::Vertical;
use iced::{Element, Event, Length, Pixels, Point, Rectangle, Size, Vector, mouse};
use photon_painter_ui_kit::MenuBarMetrics;

/// Positions a dropdown menu (or secondary submenu) at the exact measured X coordinate
/// of its parent [`themed_menubar`](crate::studio::themed_menubar) button.
pub(crate) struct AnchoredMenuPin<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    preceding_labels: Vec<String>,
    metrics: MenuBarMetrics,
    strip_left_pad: f32,
    item_spacing: f32,
    pos_y: f32,
    main_w: f32,
    sub_w: f32,
    is_submenu: bool,
}

impl<'a, Message, Theme, Renderer> AnchoredMenuPin<'a, Message, Theme, Renderer> {
    pub(crate) fn main_menu(
        content: Element<'a, Message, Theme, Renderer>,
        preceding_labels: Vec<String>,
        metrics: MenuBarMetrics,
        pos_y: f32,
        main_w: f32,
    ) -> Self {
        Self {
            content,
            preceding_labels,
            metrics,
            strip_left_pad: 8.0,
            item_spacing: 2.0,
            pos_y,
            main_w,
            sub_w: main_w,
            is_submenu: false,
        }
    }

    pub(crate) fn submenu(
        content: Element<'a, Message, Theme, Renderer>,
        preceding_labels: Vec<String>,
        metrics: MenuBarMetrics,
        pos_y: f32,
        main_w: f32,
        sub_w: f32,
    ) -> Self {
        Self {
            content,
            preceding_labels,
            metrics,
            strip_left_pad: 8.0,
            item_spacing: 2.0,
            pos_y,
            main_w,
            sub_w,
            is_submenu: true,
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for AnchoredMenuPin<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer + text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        Size { width: Length::Fill, height: Length::Fill }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let limits = limits.width(Length::Fill).height(Length::Fill);
        let bounds = limits.max();

        let mut btn_x = self.strip_left_pad;
        for lbl in &self.preceding_labels {
            let para = Renderer::Paragraph::with_text(text::Text {
                content: lbl.as_str(),
                bounds: Size::INFINITE,
                size: Pixels(self.metrics.font_size),
                line_height: text::LineHeight::default(),
                font: renderer.default_font(),
                align_x: text::Alignment::Default,
                align_y: Vertical::Top,
                shaping: text::Shaping::default(),
                wrapping: text::Wrapping::None,
            });
            let text_w = para.min_bounds().width;
            btn_x += text_w + 2.0 * self.metrics.item_pad_x + self.item_spacing;
        }

        let max_main_x = (bounds.width - self.main_w - 8.0).max(self.strip_left_pad);
        let main_x = btn_x.clamp(self.strip_left_pad, max_main_x);
        let raw_x = if self.is_submenu {
            let right_x = main_x + self.main_w - 2.0;
            if right_x + self.sub_w <= bounds.width - 8.0 { right_x } else { (main_x - self.sub_w + 2.0).max(8.0) }
        } else {
            main_x
        };

        let pos_x = raw_x.clamp(4.0, (bounds.width - 40.0).max(4.0));
        let pos_y = self.pos_y.clamp(4.0, (bounds.height - 40.0).max(4.0));
        let position = Point::new(pos_x, pos_y);
        let available = Size::new((bounds.width - pos_x - 4.0).max(1.0), (bounds.height - pos_y - 4.0).max(1.0));
        let node =
            self.content.as_widget_mut().layout(tree, renderer, &Limits::new(Size::ZERO, available)).move_to(position);
        let size = limits.resolve(Length::Fill, Length::Fill, node.size());
        Node::with_children(size, vec![node])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().operate(tree, child_layout, renderer, operation);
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
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                tree,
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
        layout.children().next().map_or(mouse::Interaction::default(), |child| {
            self.content.as_widget().mouse_interaction(tree, child, cursor, viewport, renderer)
        })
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
        let bounds = layout.bounds();
        if let (Some(clipped), Some(child)) = (bounds.intersection(viewport), layout.children().next()) {
            self.content.as_widget().draw(tree, renderer, theme, style, child, cursor, &clipped);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child = layout.children().next()?;
        self.content.as_widget_mut().overlay(tree, child, renderer, viewport, translation)
    }
}

impl<'a, Message, Theme, Renderer> From<AnchoredMenuPin<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + text::Renderer + 'a,
{
    fn from(pin: AnchoredMenuPin<'a, Message, Theme, Renderer>) -> Self {
        Element::new(pin)
    }
}
