use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, mouse};

use crate::studio::StudioEvent;
use iced::advanced::Renderer as _;
use photon_painter_ui_kit::LayerRowSpec;
use serde_json::json;

pub(super) fn list<'a>(
    content: Element<'a, StudioEvent>,
    rows: &'a [LayerRowSpec],
    accent: iced::Color,
) -> Element<'a, StudioEvent> {
    Element::new(List { content, rows, accent })
}
struct List<'a> {
    content: Element<'a, StudioEvent>,
    rows: &'a [LayerRowSpec],
    accent: iced::Color,
}
#[derive(Default)]
struct Drag {
    source: Option<u64>,
    hover: Option<u64>,
}

impl Drag {
    fn finish(&mut self, target: Option<u64>, above: bool) -> Option<StudioEvent> {
        self.hover = None;
        let source = self.source.take()?;
        let target = target.filter(|&id| id != source)?;
        Some(StudioEvent::RunCommand {
            command_id: "painter.layer.reorder".into(),
            params: json!({"id":source,"drop_at":target,"drop_above":above}),
        })
    }
}

impl Widget<StudioEvent, Theme, iced::Renderer> for List<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Drag>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Drag::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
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
        let st = tree.state.downcast_mut::<Drag>();
        let hit = || {
            layout
                .children()
                .zip(self.rows)
                .find(|(node, _)| cursor.is_over(node.bounds()) && cursor.is_over(*viewport))
                .map(|(_, row)| row.id)
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                *st = Drag::default();
                let mut messages = vec![];
                let mut local = Shell::new(&mut messages);
                self.content.as_widget_mut().update(
                    &mut tree.children[0],
                    event,
                    layout,
                    cursor,
                    renderer,
                    clipboard,
                    &mut local,
                    viewport,
                );
                let source = std::cell::Cell::new(None);
                shell.merge(local, |ev| {
                    if let StudioEvent::SelectLayer(id) = ev {
                        source.set(Some(id));
                    }
                    ev
                });
                st.source = source.get();
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if st.source.is_some() => {
                let next = hit().filter(|&id| Some(id) != st.source);
                if next != st.hover {
                    st.hover = next;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if st.source.is_some() => {
                let target = hit();
                let position = |id| self.rows.iter().position(|row| Some(row.id) == id);
                let above = position(st.source) > position(target);
                if let Some(ev) = st.finish(target, above) {
                    shell.publish(ev);
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            Event::Window(iced::window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft) => {
                *st = Drag::default();
                shell.request_redraw();
            }
            _ => {}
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
        if tree.state.downcast_ref::<Drag>().source.is_some() {
            return mouse::Interaction::Grabbing;
        }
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

        let drag = tree.state.downcast_ref::<Drag>();
        if let Some(id) = drag.hover
            && let Some((node, index)) =
                layout.children().zip(0..).find(|(_, i)| self.rows.get(*i).is_some_and(|r| r.id == id))
        {
            let mut bounds = node.bounds();
            if self.rows.iter().position(|r| Some(r.id) == drag.source).is_some_and(|s| s < index) {
                bounds.y += bounds.height;
            }
            bounds.height = 2.0;
            renderer.fill_quad(renderer::Quad { bounds, ..Default::default() }, self.accent);
        }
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

#[cfg(test)]
mod tests {
    use super::{Drag, StudioEvent};
    #[test]
    fn drop_only_once_on_different_row() {
        let mut d = Drag { source: Some(7), hover: None };
        assert!(d.finish(Some(7), false).is_none());
        d.source = Some(7);
        assert!(d.finish(None, false).is_none());
        d.source = Some(7);
        assert!(
            matches!(d.finish(Some(9),true),Some(StudioEvent::RunCommand{params,..}) if params["id"]==7 && params["drop_at"]==9)
        );
        assert!(d.finish(Some(9), true).is_none());
    }
}
