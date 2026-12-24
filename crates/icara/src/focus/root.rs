//! What wraps a whole page: a press takes the ring away, arrow keys move it, Esc drops it.

use super::walk::Walk;
use super::{note_shown, shown, types_number, Area, DropRing, Memory, Role};
use crate::pointer::{Phase, Pointer};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::black_box;
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key};
use iced::{window, Element, Event, Length, Rectangle, Size, Vector};

/// Wraps the `content` of a whole window, whose stops can have the ring.
pub fn root<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Root {
        content: content.into(),
    })
}

struct Root<'a, Message> {
    content: Element<'a, Message>,
}

/// What lasts of the keyboard from one view to the next.
#[derive(Default)]
struct State {
    memory: Memory,
    /// The Space or Enter pressed with a ring and not released yet.
    held: Option<Named>,
}

impl State {
    /// Whether `event` only repeats a key the ring took, which acts once.
    fn repeats(&mut self, event: &Event) -> bool {
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            }) => {
                let named = match key {
                    Key::Named(named @ (Named::Space | Named::Enter)) => Some(*named),
                    _ => None,
                };
                let ring = shown().is_some();
                if *repeat {
                    return named.is_some() && (ring || named == self.held);
                }
                self.held = named.filter(|_| ring && modifiers.is_empty());
            }
            Event::Keyboard(keyboard::Event::KeyReleased {
                key: Key::Named(key),
                ..
            }) if self.held == Some(*key) => self.held = None,
            _ => {}
        }
        false
    }
}

impl<Message> Root<'_, Message> {
    /// Runs `operation` over the content, the memory of the last ring first.
    fn visit(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let memory = &mut tree.state.downcast_mut::<State>().memory;
        operation.custom(None, layout.bounds(), memory);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn walk(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) -> Walk {
        let mut walk = Walk::default();
        self.visit(tree, layout, renderer, &mut walk);
        walk
    }

    /// Takes the ring away without a trace.
    fn drop_ring(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) {
        self.visit(
            tree,
            layout,
            renderer,
            &mut black_box(&mut DropRing::default()),
        );
        tree.state.downcast_mut::<State>().memory.0 = None;
        note_shown(None);
    }

    /// Notes which stop has the ring now, takes it from a stop it doesn't belong to and forgets
    /// its place once the dialog it was in is gone.
    fn note(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) -> Walk {
        let walk = self.walk(tree, layout, renderer);
        let ring = walk.ring();
        if ring.is_none() && walk.has_ring() {
            self.visit(
                tree,
                layout,
                renderer,
                &mut black_box(&mut DropRing::default()),
            );
        }
        note_shown(ring.and_then(|ring| walk.shown(ring)));
        if walk.left_area() {
            tree.state.downcast_mut::<State>().memory.0 = None;
        }
        walk
    }
}

/// Whether the ring shows, or the page remembers where it was.
fn remembers(tree: &Tree) -> bool {
    shown().is_some() || tree.state.downcast_ref::<State>().memory.0.is_some()
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Root<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if remembers(tree) {
            self.note(tree, layout, renderer);
        }
        let before = shown().is_some();
        self.visit(tree, layout, renderer, operation);
        self.note(tree, layout, renderer);
        // Something took the ring away, so the next step doesn't go on from it.
        if before && shown().is_none() {
            tree.state.downcast_mut::<State>().memory.0 = None;
        }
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
        let press = Pointer::from_event(event, cursor).is_some_and(|p| p.phase == Phase::Press);
        if press {
            if shown().is_some() {
                self.drop_ring(tree, layout, renderer);
                shell.request_redraw();
            }
            tree.state.downcast_mut::<State>().memory.0 = None;
        }
        let key = match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                Some((key, *modifiers))
            }
            _ => None,
        };
        let redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if remembers(tree) && (key.is_some() || redraw) {
            self.note(tree, layout, renderer);
        }
        if tree.state.downcast_mut::<State>().repeats(event) {
            shell.capture_event();
            return;
        }
        let ring = shown();
        // The next number opens right away, so another key of the same frame doesn't press the control.
        if ring.as_ref().is_some_and(|ring| ring.role != Role::Number)
            && key.is_some_and(|(key, modifiers)| types_number(key, modifiers))
        {
            if let Some(mut place) = self.walk(tree, layout, renderer).to_number() {
                self.visit(tree, layout, renderer, &mut black_box(&mut place));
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
        let Some((key, modifiers)) = key else {
            return;
        };
        let digit = types_number(key, modifiers);
        if (digit || *key == Key::Named(Named::Enter))
            && !shell.is_event_captured()
            && self.walk(tree, layout, renderer).keeps_from_dialog(digit)
        {
            shell.capture_event();
            return;
        }
        let Some(ring) = ring else {
            return;
        };
        let walk = self.note(tree, layout, renderer);
        if shown().is_none() {
            // The key went into a field, where the next step starts.
            tree.state.downcast_mut::<State>().memory.0 = None;
            return;
        }
        let Key::Named(key) = key else {
            return;
        };
        if !modifiers.is_empty() || shell.is_event_captured() {
            return;
        }
        if *key == Named::Escape && ring.area < Area::Modal {
            self.drop_ring(tree, layout, renderer);
        } else if let Some(mut place) = walk.along(*key) {
            self.visit(tree, layout, renderer, &mut black_box(&mut place));
            self.note(tree, layout, renderer);
        } else {
            return;
        }
        shell.capture_event();
        shell.request_redraw();
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
