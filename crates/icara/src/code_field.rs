//! A field for a short code, with one box per sign.
//!
//! One text input lies under all the boxes, so the keyboard, the clipboard and the system keyboard
//! know a single field. The boxes show its text, its caret and its selection,
//! and a dash between two groups is only drawn.

use crate::one_line::line_input;
use crate::system_keyboard::{input, input_state, selection};
use crate::theme::{ACCENT, DIMMED_INK, INK, OUTLINE, PANEL, RADIUS_SM, TEXT_ROW};
use crate::TEXT_FONT;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, Clipboard, Shell, Widget};
use iced::{touch, Border, Element, Event, Length, Point, Rectangle, Size};
use std::cell::Cell;

/// Between two boxes of a group.
const GAP: f32 = 4.0;
/// Between two groups, where a dash shows.
const GROUP_GAP: f32 = 14.0;
const DASH: Size = Size::new(6.0, 1.5);
/// Width of a box where there is room, unless it is taller.
const BOX_WIDTH: f32 = 28.0;

/// What a code is made of.
#[derive(Debug, Clone, Copy)]
pub struct CodeSigns {
    /// The ASCII characters a code may have. Small letters count as capitals.
    pub allowed: &'static [u8],
    /// How many signs each group has.
    pub groups: &'static [usize],
}

impl CodeSigns {
    /// How many signs a whole code has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.groups.iter().sum()
    }

    fn sign(&self, c: char) -> Option<char> {
        let c = c.to_ascii_uppercase();
        let allowed = u8::try_from(c).is_ok_and(|c| self.allowed.contains(&c));
        allowed.then_some(c)
    }

    fn signs(&self, text: &str) -> String {
        text.chars().filter_map(|c| self.sign(c)).collect()
    }

    /// The signs of a code in `text`, at most as many as a whole one has.
    #[must_use]
    pub fn read(&self, text: &str) -> String {
        text.chars()
            .filter_map(|c| self.sign(c))
            .take(self.count())
            .collect()
    }

    /// Whether [`read`](Self::read) leaves something out of `text` besides spaces and dashes.
    #[must_use]
    pub fn leaves_out(&self, text: &str) -> bool {
        let dash = |c| matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}');
        text.chars()
            .any(|c| !c.is_whitespace() && !dash(c) && self.sign(c).is_none())
    }

    /// What an edit means that turned `old` into `raw` and left the caret at byte `caret`, as a
    /// text to [`read`](Self::read), and how many signs lie before the caret then.
    fn edited(&self, old: &str, raw: &str, caret: usize) -> (String, usize) {
        let (before, after) = raw.split_at(raw.floor_char_boundary(caret));
        let kept = old.len().saturating_sub(after.len());
        let same = old.bytes().zip(before.bytes()).take(kept);
        let same = same.take_while(|(old, new)| old == new).count();
        let whole = self.count();
        let inserted = &before[same..];
        if self.signs(inserted).len() >= whole {
            // Somebody pasted a whole code, whatever stood there.
            return (inserted.to_owned(), whole);
        }
        let head = self.signs(before).len();
        let tail = self.signs(after);
        let over = (head + tail.len()).saturating_sub(whole);
        let text = if over == 0 {
            raw.to_owned()
        } else {
            // In a full code a sign takes the place of the one behind the caret.
            format!("{before}{}", &tail[over.min(tail.len())..])
        };
        (text, head.min(whole))
    }
}

#[derive(Clone)]
enum Inner {
    Typed(String),
    Submit,
}

/// The field `id` with a box for each of `signs`, holding `value`. An edit sends `on_input` with
/// a text for [`CodeSigns::read`], a pasted one with all that came along. Enter sends `on_submit`.
pub fn code_field<'a, Message: Clone + 'a>(
    signs: CodeSigns,
    id: impl Into<iced::widget::Id>,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
) -> Element<'a, Message> {
    let value = signs.read(value);
    let height = crate::density::line(TEXT_ROW);
    let input = line_input("", &value)
        .id(id)
        .on_input(Inner::Typed)
        .on_submit(Inner::Submit)
        .size(TEXT_ROW)
        .padding([crate::density::padding(2.0, height), 0.0]);
    Element::new(CodeField {
        content: crate::system_keyboard(input, &value),
        signs,
        value,
        on_input: Box::new(on_input),
        on_submit,
    })
}

struct CodeField<'a, Message> {
    /// The text input, whose own drawing never shows.
    content: Element<'a, Inner>,
    signs: CodeSigns,
    value: String,
    on_input: Box<dyn Fn(String) -> Message + 'a>,
    on_submit: Message,
}

impl<Message> CodeField<'_, Message> {
    /// What the gaps between all boxes take.
    fn gaps(&self) -> f32 {
        let groups = self.signs.groups.len();
        let wide = groups.saturating_sub(1);
        let narrow = self.signs.count().saturating_sub(groups);
        #[expect(clippy::cast_precision_loss, reason = "a code has a few signs")]
        let (wide, narrow) = (wide as f32, narrow as f32);
        wide.mul_add(GROUP_GAP, narrow * GAP)
    }

    #[expect(clippy::cast_precision_loss, reason = "a code has a few signs")]
    fn count(&self) -> f32 {
        self.signs.count() as f32
    }

    fn boxes(&self, bounds: Rectangle) -> impl Iterator<Item = Rectangle> + '_ {
        let width = (bounds.width - self.gaps()) / self.count();
        let mut x = bounds.x;
        self.signs.groups.iter().flat_map(move |group| {
            let start = x;
            #[expect(clippy::cast_precision_loss, reason = "a group has a few signs")]
            let at = move |i: usize| (i as f32).mul_add(width + GAP, start);
            x = at(*group) - GAP + GROUP_GAP;
            (0..*group).map(move |i| Rectangle {
                x: at(i),
                width,
                ..bounds
            })
        })
    }

    /// The dash behind each group but the last.
    fn dashes(&self, bounds: Rectangle) -> impl Iterator<Item = Rectangle> + '_ {
        let ends = self.signs.groups.iter().scan(0, |end, group| {
            *end += group;
            Some(*end)
        });
        let count = self.signs.count();
        let last = ends.filter(move |end| *end < count).map(|end| end - 1);
        last.filter_map(move |i| self.boxes(bounds).nth(i))
            .map(move |last| Rectangle {
                x: last.x + last.width + (GROUP_GAP - DASH.width) / 2.0,
                y: last.center_y() - DASH.height / 2.0,
                width: DASH.width,
                height: DASH.height,
            })
    }

    /// Where the text input has the sign of the box at `x`, or the end of its text.
    fn aim(&self, bounds: Rectangle, x: f32) -> f32 {
        let before = |r: &Rectangle| r.x + r.width + GAP / 2.0 < x;
        let index = self.boxes(bounds).take_while(before).count();
        let before = &self.value[..index.min(self.value.len())];
        bounds.x + crate::text_width(before, TEXT_ROW)
    }
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for CodeField<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = BOX_WIDTH.max(crate::density::height(0.0));
        let limits = limits.max_width(self.count().mul_add(width, self.gaps()));
        let content = self.content.as_widget_mut();
        let node = content.layout(&mut tree.children[0], renderer, &limits);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let selected = input(tree)
            .filter(|input| input.is_focused())
            .map(|input| selection(input, &self.value));
        // The last box stays marked behind a whole code.
        let caret = selected.clone().filter(std::ops::Range::is_empty);
        let marked = caret.map(|at| at.start.min(self.signs.count() - 1));
        for bounds in self.dashes(layout.bounds()) {
            let quad = Quad {
                bounds,
                ..Quad::default()
            };
            renderer.fill_quad(quad, DIMMED_INK);
        }
        for (i, bounds) in self.boxes(layout.bounds()).enumerate() {
            let is_marked = marked == Some(i);
            let background = if selected.as_ref().is_some_and(|range| range.contains(&i)) {
                theme.extended_palette().primary.weak.color
            } else {
                PANEL
            };
            let border = Border {
                color: if is_marked { ACCENT } else { OUTLINE },
                width: if is_marked { 2.0 } else { 1.0 },
                radius: RADIUS_SM.into(),
            };
            let quad = Quad {
                bounds,
                border,
                ..Quad::default()
            };
            renderer.fill_quad(quad, background);
            let sign = self.value.get(i..=i).unwrap_or_default();
            renderer.fill_text(
                text::Text {
                    content: sign.to_owned(),
                    bounds: bounds.size(),
                    size: TEXT_ROW.into(),
                    line_height: text::LineHeight::default(),
                    font: TEXT_FONT,
                    align_x: text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Center,
                    shaping: text::Shaping::Basic,
                    wrapping: text::Wrapping::None,
                },
                bounds.center(),
                INK,
                *viewport,
            );
            if is_marked {
                let half = crate::text_width(sign, TEXT_ROW) / 2.0;
                let side = match (sign, self.value.len() == self.signs.count()) {
                    ("", _) => 0.0,
                    (_, true) if selected.as_ref().is_some_and(|at| at.start > i) => half + 2.0,
                    _ => -half - 2.0,
                };
                let height = crate::density::line(TEXT_ROW);
                let line = Rectangle {
                    x: (bounds.center_x() + side).round(),
                    y: bounds.center_y() - height / 2.0,
                    width: 1.0,
                    height,
                };
                let quad = Quad {
                    bounds: line,
                    ..Quad::default()
                };
                renderer.fill_quad(quad, INK);
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let below = layout
            .children()
            .next()
            .expect("the text input is laid out");
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], below, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        mut cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let aimed = |at: Point| Point::new(self.aim(bounds, at.x), at.y);
        let mut moved = None;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if let Some(at) = cursor.position_over(bounds) {
                    cursor = mouse::Cursor::Available(aimed(at));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let position = aimed(cursor.position().unwrap_or(*position));
                moved = Some(Event::Mouse(mouse::Event::CursorMoved { position }));
            }
            _ => {}
        }
        let below = layout
            .children()
            .next()
            .expect("the text input is laid out");
        let mut messages = Vec::new();
        let mut inner = Shell::new(&mut messages);
        if shell.is_event_captured() {
            inner.capture_event();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            moved.as_ref().unwrap_or(event),
            below,
            cursor,
            renderer,
            clipboard,
            &mut inner,
            viewport,
        );
        let caret = Cell::new(None);
        shell.merge(inner, |message| match message {
            Inner::Submit => self.on_submit.clone(),
            Inner::Typed(raw) => {
                let at = input(tree).map_or(raw.len(), |input| selection(input, &raw).end);
                let (text, signs) = self.signs.edited(&self.value, &raw, at);
                caret.set(Some(signs));
                (self.on_input)(text)
            }
        });
        if let (Some(at), Some(input)) = (caret.get(), input_state(tree)) {
            input.move_cursor_to(at);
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
        let below = layout
            .children()
            .next()
            .expect("the text input is laid out");
        let content = self.content.as_widget();
        content.mouse_interaction(&tree.children[0], below, cursor, viewport, renderer)
    }
}
