//! What wraps a whole page: a press takes the ring away, arrow keys move it, Esc drops it.

use super::announce::Announcer;
use super::walk::{Follow, Seen, Walk};
use super::{
    note_shown, shown, typed, types_formula, types_number, Area, DropRing, Memory, Role, COVERED,
    TOOK_ESC,
};
use crate::pointer::{Phase, Pointer};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::black_box;
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key};
use iced::{window, Element, Event, Length, Rectangle, Size, Vector};

/// Wraps the `content` of a whole window, whose stops can have the ring.
pub fn root<'a, Message>(content: impl Into<Element<'a, Message>>) -> Root<'a, Message> {
    Root {
        content: content.into(),
        on_seen: None,
    }
}

/// The content of a whole window, built with [`root`].
pub struct Root<'a, Message> {
    content: Element<'a, Message>,
    on_seen: Option<fn(Vec<Seen>) -> Message>,
}

impl<Message> Root<'_, Message> {
    /// Sends what `on_seen` makes of the page after each frame that changed it, for a screen reader.
    #[must_use]
    pub fn on_seen_maybe(mut self, on_seen: Option<fn(Vec<Seen>) -> Message>) -> Self {
        self.on_seen = on_seen;
        self
    }
}

impl<'a, Message: 'a> From<Root<'a, Message>> for Element<'a, Message> {
    fn from(root: Root<'a, Message>) -> Self {
        Self::new(root)
    }
}

/// What lasts of the keyboard from one view to the next.
#[derive(Default)]
struct State {
    memory: Memory,
    /// The key pressed with a ring that acts once until it is released.
    held: Option<Key>,
    /// A frame since the last key found no ring, so the next ones needn't look.
    settled: bool,
    /// What a screen reader was told last.
    seen: Option<Vec<Seen>>,
    /// What it says by itself.
    announcer: Announcer,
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
                let presses =
                    shown().is_some() && matches!(key, Key::Named(Named::Space | Named::Enter));
                if *repeat {
                    return presses || self.held.as_ref() == Some(key);
                }
                self.held = (presses && modifiers.is_empty()).then(|| key.clone());
            }
            Event::Keyboard(keyboard::Event::KeyReleased { key, .. })
                if self.held.as_ref() == Some(key) =>
            {
                self.held = None;
            }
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

    /// Tells a screen reader the page if it isn't as told last.
    fn tell(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(on_seen) = self.on_seen else {
            let state = tree.state.downcast_mut::<State>();
            state.seen = None;
            state.announcer.forget();
            return;
        };
        let mut walk = Walk::reading();
        self.visit(tree, layout, renderer, &mut walk);
        let mut page: Vec<Seen> = walk.seen().into_iter().map(|(_, seen)| seen).collect();
        let state = tree.state.downcast_mut::<State>();
        state.announcer.sort(&walk.alerts(), &mut page);
        if state.seen.as_ref() != Some(&page) {
            state.seen = Some(page.clone());
            shell.publish(on_seen(page));
        }
    }

    /// Takes the ring away for a press of the mouse or a finger, and forgets where it was.
    fn pressed(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        if shown().is_some() {
            self.drop_ring(tree, layout, renderer);
            shell.request_redraw();
        }
        let memory = &mut tree.state.downcast_mut::<State>().memory;
        memory.last = None;
        memory.back.clear();
    }

    /// Takes the ring away without a trace.
    fn drop_ring(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) {
        self.visit(
            tree,
            layout,
            renderer,
            &mut black_box(&mut DropRing::default()),
        );
        tree.state.downcast_mut::<State>().memory.last = None;
        note_shown(None);
    }

    /// Finds the ring in a page built anew since, where its control may have moved, then
    /// [notes](Self::note) it.
    fn settle(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) -> Walk {
        if shown().is_some() {
            if let Some(mut place) = self.walk(tree, layout, renderer).moved() {
                self.visit(tree, layout, renderer, &mut black_box(&mut place));
            }
        }
        self.note(tree, layout, renderer)
    }

    /// Notes which stop has the ring now, after taking it into a menu that opened, back from one
    /// that closed, or from a stop it doesn't belong to, and forgets its place once the dialog it
    /// was in is gone.
    fn note(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) -> Walk {
        let mut walk = self.walk(tree, layout, renderer);
        if let Some(follow) = walk.follow() {
            self.go(tree, layout, renderer, follow);
            walk = self.walk(tree, layout, renderer);
        }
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
        let memory = &mut tree.state.downcast_mut::<State>().memory;
        memory.last.take_if(|last| walk.closed(last));
        memory.places.retain(|place| !walk.closed(place));
        walk
    }

    /// Puts the ring where `follow` says and remembers the way back.
    fn go(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        follow: Follow,
    ) {
        tree.state.downcast_mut::<State>().memory.back = follow.back;
        match follow.place {
            Some(mut place) => self.visit(tree, layout, renderer, &mut black_box(&mut place)),
            None => self.visit(
                tree,
                layout,
                renderer,
                &mut black_box(&mut DropRing::default()),
            ),
        }
    }
}

impl<Message> Root<'_, Message> {
    /// Puts the ring into an open menu without one.
    fn enter(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        key: Named,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(follow) = self.walk(tree, layout, renderer).enter(key) else {
            return;
        };
        self.go(tree, layout, renderer, follow);
        self.note(tree, layout, renderer);
        shell.capture_event();
        shell.request_redraw();
    }
}

/// Whether the ring shows, waits to go back to a control or left a place to go on from.
fn remembers(memory: &Memory) -> bool {
    shown().is_some() || memory.last.is_some() || !memory.back.is_empty()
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
        if remembers(&tree.state.downcast_ref::<State>().memory) {
            self.settle(tree, layout, renderer);
        }
        let before = shown().is_some();
        self.visit(tree, layout, renderer, operation);
        self.note(tree, layout, renderer);
        // Something took the ring away, so the next step doesn't go on from it.
        if before && shown().is_none() {
            tree.state.downcast_mut::<State>().memory.last = None;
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
        if tree.state.downcast_mut::<State>().announcer.hear(event) {
            shell.request_redraw();
        }
        let press = Pointer::from_event(event, cursor).is_some_and(|p| p.phase == Phase::Press);
        if press {
            self.pressed(tree, layout, renderer, shell);
        }
        let key = typed(event);
        let key = key.as_ref().map(|(key, modifiers)| (key, *modifiers));
        let redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if key.is_some() || redraw {
            let state = tree.state.downcast_mut::<State>();
            let settled =
                redraw && state.settled && shown().is_none() && state.memory.back.is_empty();
            state.settled = redraw;
            if !settled && remembers(&state.memory) {
                self.settle(tree, layout, renderer);
            }
        }
        if redraw {
            self.tell(tree, layout, renderer, shell);
        }
        if tree.state.downcast_mut::<State>().repeats(event) {
            shell.capture_event();
            return;
        }
        let ring = shown();
        if matches!(key, Some((Key::Named(Named::Escape), _))) {
            TOOK_ESC.set(false);
        }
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
        if ring.is_some() && shell.is_event_captured() && !types_number(key, modifiers) {
            tree.state.downcast_mut::<State>().held = Some(key.clone());
        }
        if types_formula(key, modifiers) {
            COVERED.set(self.walk(tree, layout, renderer).covers_page());
        }
        let digit = types_number(key, modifiers);
        if (digit || *key == Key::Named(Named::Enter))
            && !shell.is_event_captured()
            && self.walk(tree, layout, renderer).keeps_from_dialog(digit)
        {
            shell.capture_event();
            return;
        }
        let Some(ring) = ring else {
            if let Key::Named(
                key @ (Named::ArrowUp | Named::ArrowDown | Named::Home | Named::End),
            ) = key
            {
                if modifiers.is_empty() && !shell.is_event_captured() {
                    self.enter(tree, layout, renderer, *key, shell);
                }
            }
            return;
        };
        let walk = self.note(tree, layout, renderer);
        if shown().is_none() {
            // The key went into a field, where the next step starts.
            tree.state.downcast_mut::<State>().memory.last = None;
            return;
        }
        let Key::Named(key) = key else {
            return;
        };
        if !modifiers.is_empty() || shell.is_event_captured() {
            return;
        }
        if *key == Named::Escape && ring.area < Area::Modal {
            TOOK_ESC.set(true);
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
