//! Lists a finger scrolls from anywhere on them.

use crate::pointer::{claimed, release_claim, TAP_SLOP};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{operation, tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::scrollable::Direction;
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::cell::Cell;
use std::rc::Rc;

/// Shows `content` at its natural height, scrolling when it gets less.
///
/// Every scrolled list, panel and sheet of the app is one of these, built like iced's scrollable
/// of the same name. A finger that travels past the tap slop scrolls it, whatever it went down
/// on, and what it pressed loses the finger. A control that takes the finger's moves, like a row
/// a long press picked up, keeps it, and a list at its end leaves the finger to the list around it.
/// When it gets shorter, as above a keyboard on screen, the field being typed in scrolls into view.
pub fn scrollable<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Scrollable<'a, Message> {
    let passed_on = Rc::new(Cell::new(false));
    Scrollable {
        inner: iced::widget::scrollable(Element::new(Content {
            content: content.into(),
            passed_on: Rc::clone(&passed_on),
        })),
        passed_on,
        covered_bottom: 0.0,
        viewport: None,
    }
}

/// Keep the same fields and caret when the keyboard opens. With room, only the body
/// scrolls. Without room for a field below the pinned rows, the outer list scrolls both.
pub(crate) fn with_pinned<'a, Message: 'a>(
    pinned: Element<'a, Message>,
    body: Scrollable<'a, Message>,
) -> Scrollable<'a, Message> {
    let height = Rc::new(Cell::new(f32::INFINITY));
    let mut column = crate::share_column(vec![pinned, body.into()], 1, 0.0, 0.0, 0.0);
    column.viewport = Some(Rc::clone(&height));
    let mut list = scrollable(column);
    list.viewport = Some(height);
    list
}

/// A list from [`scrollable`].
pub struct Scrollable<'a, Message> {
    inner: iced::widget::Scrollable<'a, Message>,
    /// Whether the last finger event is left to the widgets around, though the list saw it captured.
    passed_on: Rc<Cell<bool>>,
    covered_bottom: f32,
    viewport: Option<Rc<Cell<f32>>>,
}

impl<'a, Message: 'a> Scrollable<'a, Message> {
    #[must_use]
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.inner = self.inner.id(id);
        self
    }

    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.inner = self.inner.width(width);
        self
    }

    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.inner = self.inner.height(height);
        self
    }

    /// Leaves room for controls floating over the bottom of the list when scrolling the
    /// focused field into view above the keyboard.
    #[must_use]
    pub const fn covered_bottom(mut self, height: f32) -> Self {
        self.covered_bottom = height;
        self
    }

    #[must_use]
    pub fn direction(mut self, direction: impl Into<Direction>) -> Self {
        self.inner = self.inner.direction(direction);
        self
    }

    #[must_use]
    pub fn spacing(mut self, spacing: f32) -> Self {
        self.inner = self.inner.spacing(spacing);
        self
    }
}

impl<'a, Message: 'a> From<Scrollable<'a, Message>> for Element<'a, Message> {
    fn from(list: Scrollable<'a, Message>) -> Self {
        Self::new(List {
            scrollable: list.inner.into(),
            passed_on: list.passed_on,
            covered_bottom: list.covered_bottom,
            viewport: list.viewport,
        })
    }
}

/// Whether `content` is larger than the `shown` part of it.
fn overflows(content: Rectangle, shown: Rectangle) -> bool {
    content.width > shown.width || content.height > shown.height
}

/// Whether `content` has more to show beyond `shown` for a finger that traveled by `travel`.
fn scrolls_with(travel: Vector, content: Rectangle, shown: Rectangle) -> bool {
    let more = |travel: f32, before: f32, after: f32| {
        // Offsets are drawn on whole pixels.
        (if travel < 0.0 { after } else { before }) >= 1.0
    };
    let (before, after) = (shown.position() - content.position(), {
        let end = |r: Rectangle| Point::new(r.x + r.width, r.y + r.height);
        end(content) - end(shown)
    });
    if content.height > shown.height {
        more(travel.y, before.y, after.y)
    } else {
        more(travel.x, before.x, after.x)
    }
}

/// Runs `update` with a shell of its own and hands on what it asked for but whether it captured
/// the event, which it returns.
fn uncaptured<Message>(
    shell: &mut Shell<'_, Message>,
    update: impl FnOnce(&mut Shell<'_, Message>),
) -> bool {
    let (captured, messages) = collect_messages(shell, update);
    for message in messages {
        shell.publish(message);
    }
    captured
}

/// Passes on the requests of an update, leaving its messages and capture to the caller.
pub(crate) fn collect_messages<Message>(
    shell: &mut Shell<'_, Message>,
    update: impl FnOnce(&mut Shell<'_, Message>),
) -> (bool, Vec<Message>) {
    let mut messages = Vec::new();
    let mut inner = Shell::new(&mut messages);
    update(&mut inner);
    let captured = inner.is_event_captured();
    shell.request_redraw_at(inner.redraw_request());
    shell.input_method_mut().merge(inner.input_method());
    if inner.is_layout_invalid() {
        shell.invalidate_layout();
    }
    if inner.are_widgets_invalid() {
        shell.invalidate_widgets();
    }
    (captured, messages)
}

/// Finds the field with the caret in the list it meets first.
#[derive(Default)]
struct TypedField {
    /// The part of the list that shows, and how far it is scrolled.
    list: Option<(Rectangle, Vector)>,
    /// The content of the last list inside it, and how far that is scrolled.
    inner: Option<(Rectangle, Vector)>,
    /// Where the field lies in the unscrolled list.
    field: Option<Rectangle>,
}

impl TypedField {
    /// Show the field with up to half its height to spare. Return `None` if it already fits.
    fn offset(&self, covered_bottom: f32) -> Option<f32> {
        let ((list, scrolled), field) = self.list.zip(self.field)?;
        // On a short sheet the margin must not push the caret out of view.
        let room = (list.height - covered_bottom - field.height).max(0.0);
        let spare = field.height.min(room) / 2.0;
        let top = field.y - spare - list.y;
        let bottom = field.y + field.height + spare - (list.y + list.height - covered_bottom);
        if top < scrolled.y {
            Some(top.max(0.0))
        } else {
            (bottom > scrolled.y).then_some(bottom.min(top))
        }
    }
}

impl Operation for TypedField {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if self.list.is_none() {
            self.list = Some((bounds, translation));
        } else {
            self.inner = Some((content, translation));
        }
    }

    fn focusable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        state: &mut dyn operation::Focusable,
    ) {
        if state.is_focused() {
            let inner = self
                .inner
                .filter(|(content, _)| content.contains(bounds.center()));
            self.field = Some(inner.map_or(bounds, |(_, scrolled)| bounds - scrolled));
        }
    }
}

/// Scrolls the list it meets this far down.
struct ScrollTo(f32);

impl Operation for ScrollTo {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content: Rectangle,
        _translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        state.scroll_to(operation::scrollable::AbsoluteOffset {
            x: None,
            y: Some(self.0),
        });
    }
}

/// After focusing a field, bring it into view even if the keyboard was already open.
/// This runs once so the user can still scroll away while typing.
pub fn show_focused<Message: Send + 'static>() -> iced::Task<Message> {
    iced::advanced::widget::operate(ShowFocused).discard()
}

struct ShowFocused;
struct Reveal(bool);

impl Operation for ShowFocused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(reveal) = state.downcast_mut::<Reveal>() {
            reveal.0 = true;
        }
    }
}

/// Around iced's scrollable, which captures every finger event, also with nothing to scroll.
struct List<'a, Message> {
    scrollable: Element<'a, Message>,
    passed_on: Rc<Cell<bool>>,
    covered_bottom: f32,
    viewport: Option<Rc<Cell<f32>>>,
}

impl<Message> List<'_, Message> {
    fn reveal(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) {
        let list = self.scrollable.as_widget_mut();
        let mut typed = TypedField::default();
        list.operate(tree, layout, renderer, &mut typed);
        if let Some(offset) = typed.offset(self.covered_bottom) {
            list.operate(tree, layout, renderer, &mut ScrollTo(offset));
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for List<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.scrollable.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.scrollable.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.scrollable.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.scrollable.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.scrollable.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.scrollable.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        if let Some(viewport) = &self.viewport {
            viewport.set(limits.max().height);
        }
        let node = self
            .scrollable
            .as_widget_mut()
            .layout(tree, renderer, limits);
        let height = node.size().height;
        let shown = &mut tree.children[0].state.downcast_mut::<State>().height;
        if height < std::mem::replace(shown, height) - 0.5 {
            self.reveal(tree, Layout::new(&node), renderer);
        }
        node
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
        self.scrollable
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.scrollable
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
        // Reveal nested lists first, so the drawer sees the updated row position.
        let mut reveal = Reveal(false);
        operation.custom(None, layout.bounds(), &mut reveal);
        if reveal.0 {
            self.reveal(tree, layout, renderer);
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
        let Event::Touch(touch) = event else {
            self.scrollable.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
            return;
        };
        // iced has one scroll origin. A second press would replace it, and after
        // a scroll the content has lost the first finger and could take the
        // second for a fresh tap. Stop until all the fingers actually lift.
        let state = tree.children[0].state.downcast_mut::<State>();
        let stopped = !state.stopped.is_empty();
        let cancel = state.stop(*touch);
        if stopped || cancel.is_some() {
            if let Some(first) = cancel {
                let lost = Event::Touch(touch::Event::FingerLost {
                    id: first.finger,
                    position: first.start,
                });
                self.scrollable.as_widget_mut().update(
                    tree, &lost, layout, cursor, renderer, clipboard, shell, viewport,
                );
            }
            if cursor.is_over(layout.bounds()) {
                shell.capture_event();
            }
            return;
        }
        if shell.is_event_captured() {
            self.scrollable.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
            return;
        }
        self.passed_on.set(false);
        let captured = uncaptured(shell, |shell| {
            self.scrollable.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        });
        if captured && !self.passed_on.get() {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.scrollable
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.scrollable
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

/// Who a finger down on a list moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moves {
    /// Nobody yet, it is still within the tap slop.
    Open,
    /// What it pressed.
    Content,
    /// The list, and what it pressed has lost it.
    List,
    /// The list around this one, which had nothing more to show that way.
    Around,
}

#[derive(Debug, Clone, Copy)]
struct Down {
    finger: touch::Finger,
    start: Point,
    moves: Moves,
}

#[derive(Default)]
struct State {
    /// The finger down on the content of a list that scrolls.
    down: Option<Down>,
    /// Physical fingers remaining after cancelling a scroll with a second finger.
    stopped: Vec<touch::Finger>,
    /// Height of the list at the last layout.
    height: f32,
}

impl State {
    /// Returns the press to cancel when the fingers first overlap.
    fn stop(&mut self, touch: touch::Event) -> Option<Down> {
        match touch {
            touch::Event::FingerPressed { id, .. } if self.stopped.is_empty() => {
                let first = self.down.filter(|first| first.finger != id)?;
                self.stopped.extend([first.finger, id]);
                return Some(first);
            }
            touch::Event::FingerPressed { id, .. } => {
                if !self.stopped.contains(&id) {
                    self.stopped.push(id);
                }
            }
            touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. } => {
                self.stopped.retain(|finger| *finger != id);
            }
            touch::Event::FingerMoved { .. } => {}
        }
        None
    }
}

/// Inside iced's scrollable, deciding which finger events it sees captured.
struct Content<'a, Message> {
    content: Element<'a, Message>,
    passed_on: Rc<Cell<bool>>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Content<'_, Message> {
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
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let State { down, .. } = tree.state.downcast_mut::<State>();
        // Outside the list around this one iced takes the cursor away, which the finger still moves.
        let cursor = match event {
            Event::Touch(touch::Event::FingerMoved { id, .. })
                if down.is_some_and(|down| down.finger == *id) =>
            {
                cursor.land()
            }
            _ => cursor,
        };
        let content = &mut self.content;
        let child = &mut tree.children[0];
        let mut send = |event: &Event, shell: &mut Shell<'_, Message>| {
            content.as_widget_mut().update(
                child, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        };
        if shell.is_event_captured() {
            send(event, shell);
            return;
        }
        match *event {
            Event::Touch(touch::Event::FingerPressed { id, position })
                if cursor.is_over(layout.bounds()) =>
            {
                let captured = uncaptured(shell, |shell| send(event, shell));
                if !overflows(layout.bounds(), *viewport) {
                    shell.capture_event();
                    self.passed_on.set(!captured);
                    return;
                }
                // The lift of an earlier press may have ended in a layer above.
                release_claim(id);
                *down = Some(Down {
                    finger: id,
                    start: position,
                    moves: Moves::Open,
                });
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                let Some(down) = down.as_mut().filter(|down| down.finger == id) else {
                    send(event, shell);
                    return;
                };
                if matches!(down.moves, Moves::Open | Moves::Content) {
                    let captured = uncaptured(shell, |shell| send(event, shell));
                    if captured || claimed(id) {
                        down.moves = Moves::Content;
                    }
                }
                let travel = position - down.start;
                if down.moves == Moves::Open && down.start.distance(position) > TAP_SLOP {
                    down.moves = if scrolls_with(travel, layout.bounds(), *viewport) {
                        Moves::List
                    } else {
                        Moves::Around
                    };
                    let lost = Event::Touch(touch::Event::FingerLost { id, position });
                    uncaptured(shell, |shell| send(&lost, shell));
                }
                match down.moves {
                    Moves::Open | Moves::Content => shell.capture_event(),
                    Moves::List => {}
                    Moves::Around => self.passed_on.set(true),
                }
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => {
                let lifted = down.take_if(|down| down.finger == id);
                if lifted.is_none_or(|down| matches!(down.moves, Moves::Open | Moves::Content)) {
                    send(event, shell);
                }
            }
            _ => send(event, shell),
        }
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
