//! A tool's tip, which first names the tool and grows into a drawing with a how-to.

use crate::pointer::Kind;
use crate::theme::{panel_style, INK, OUTLINE, RADIUS_SM, TEXT_BODY, TEXT_SMALL};
use crate::tip_overlay::TipOverlay;
use crate::toolbar::ToolHelp;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::{Duration, Instant};
use iced::widget::{column, container, text, Row};
use iced::{window, Element, Event, Length, Rectangle, Size, Vector};

/// How long the pointer rests on the content before its tip grows.
pub const GROWS_AFTER: Duration = Duration::from_millis(800);
/// Side of a drawing.
const DRAWING: f32 = 72.0;
/// Width of the grown tip's text.
const WIDTH: f32 = 200.0;

/// What a [`help_tip`] says.
pub struct HelpTip {
    /// The tip while the pointer just came, `None` for none until it grows.
    pub hint: Option<String>,
    /// Why the tool can't run or what of the selection it leaves out, which the grown tip starts with.
    pub reason: Option<String>,
    /// The tool with its key.
    pub name: String,
    pub help: ToolHelp,
}

/// Shows the hint of `tip` while `content` is hovered, and all of it once the pointer rested on
/// it for [`GROWS_AFTER`]. A finger's long press opens all of it.
pub fn help_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: HelpTip,
) -> Element<'a, Message> {
    let says = crate::TipOf(tip.hint.clone().unwrap_or_else(|| tip.name.clone()));
    let hint = tip.hint.map(|hint| {
        container(text(hint).size(TEXT_SMALL))
            .style(panel_style)
            .padding([4, 8])
            .into()
    });
    let frames = tip.help.frames.iter().map(|frame| {
        container(crate::icon::drawing(*frame, DRAWING, INK))
            .style(|_theme| container::Style {
                border: iced::Border {
                    color: OUTLINE,
                    width: 1.0,
                    radius: RADIUS_SM.into(),
                },
                ..container::Style::default()
            })
            .padding(4)
            .into()
    });
    let grown = column![]
        .push(tip.reason.map(|reason| text(reason).size(TEXT_SMALL)))
        .push(
            text(tip.name)
                .size(TEXT_BODY)
                .font(crate::fonts::SANS_SEMIBOLD),
        )
        .push(Row::with_children(frames).spacing(8))
        .push(text(tip.help.text).size(TEXT_SMALL))
        .spacing(6)
        .max_width(WIDTH);
    crate::touch_tip::touch_tip(
        says,
        Element::new(Widgets {
            content: content.into(),
            hint,
            grown: container(grown).style(panel_style).padding(8).into(),
        }),
    )
}

struct Widgets<'a, Message> {
    content: Element<'a, Message>,
    hint: Option<Element<'a, Message>>,
    grown: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    /// When the pointer came to the content.
    since: Option<Instant>,
    grown: bool,
    /// A press closed the tip until the pointer comes back.
    closed: bool,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Widgets<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        [&self.content, &self.grown]
            .into_iter()
            .chain(&self.hint)
            .map(Tree::new)
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let children: Vec<_> = [&self.content, &self.grown]
            .into_iter()
            .chain(&self.hint)
            .collect();
        tree.diff_children(&children);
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
        let state = tree.state.downcast_mut::<State>();
        let before = (state.since.is_some(), state.grown);
        match (event, cursor.is_over(layout.bounds())) {
            (_, false) => *state = State::default(),
            (Event::Mouse(mouse::Event::ButtonPressed(_)), true) => {
                *state = State {
                    closed: true,
                    ..State::default()
                };
            }
            (Event::Window(window::Event::RedrawRequested(now)), true) if !state.closed => {
                let since = *state.since.get_or_insert(*now);
                state.grown = now.duration_since(since) >= GROWS_AFTER;
            }
            _ if state.since.is_none() && !state.closed => shell.request_redraw(),
            _ => {}
        }
        if let Some(since) = state.since.filter(|_| !state.grown) {
            shell.request_redraw_at(since + GROWS_AFTER);
        }
        if before != (state.since.is_some(), state.grown) {
            shell.invalidate_layout();
            shell.request_redraw();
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
        let state = tree.state.downcast_ref::<State>();
        let touch = crate::pointer::last_kind() == Kind::Touch;
        let (open, grown) = (state.since.is_some(), state.grown || touch);
        let mut trees = tree.children.iter_mut();
        let content = self.content.as_widget_mut().overlay(
            trees.next()?,
            layout,
            renderer,
            viewport,
            translation,
        );
        let grown_tree = trees.next()?;
        let shown = if grown {
            Some((&mut self.grown, grown_tree))
        } else {
            self.hint.as_mut().zip(trees.next())
        };
        let tip = shown.filter(|_| open).map(|(tip, tree)| {
            overlay::Element::new(Box::new(TipOverlay {
                tip,
                tree,
                anchor: layout.bounds() + translation,
            }))
        });
        if content.is_none() && tip.is_none() {
            return None;
        }
        Some(overlay::Group::with_children(content.into_iter().chain(tip).collect()).overlay())
    }
}
