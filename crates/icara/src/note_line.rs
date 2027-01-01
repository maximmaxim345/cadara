//! A field's line of label and box, with a note beside the box where it fits, else under it.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// How wide the box of a [`note_line`] gets.
#[derive(Clone, Copy)]
pub enum BoxWidth {
    /// Keeps its own width, shrunk only when the label leaves less room.
    Natural,
    /// Matches the chip of a [`selection_field`](crate::selection_field()).
    AsChip,
    /// Takes the width the label leaves, and the note `note` wide where it fits beside a box `from`
    /// wide, so a box that grows from that width moves no row.
    Grown { from: f32, note: f32 },
}

/// `label`, `note` and `boxed` on one line where `label_width` and `note_room` fit beside the box,
/// else `note` under the box on a line at least `reserve` tall.
pub fn note_line<'a, Message: 'a>(
    label: Element<'a, Message>,
    note: Element<'a, Message>,
    boxed: Element<'a, Message>,
    label_width: f32,
    note_room: f32,
    reserve: f32,
    box_width: BoxWidth,
) -> Element<'a, Message> {
    Element::new(NoteLine {
        children: [label, note, boxed],
        label_width,
        note_room,
        reserve,
        box_width,
    })
}

const SPACING: f32 = 8.0;
/// The narrowest a box gets beside a long label, still room for a few digits and the unit.
const MIN_BOX_WIDTH: f32 = 64.0;
/// The gap between the box and a note under it.
const BELOW_GAP: f32 = 2.0;
/// How far right of the box's edge a note under it starts, in line with the typed text.
const BELOW_INDENT: f32 = 10.0;

/// Width of the chip in a [`selection_field`](crate::selection_field()) `width` wide, read off one
/// laid out there, so a box on the chips' edge follows whatever rule they have.
fn chip_width(renderer: &iced::Renderer, width: f32) -> f32 {
    let mut field: Element<'_, ()> = crate::selection_field("", None, "").into();
    let mut tree = Tree::new(&field);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
    let node = field.as_widget_mut().layout(&mut tree, renderer, &limits);
    // The row is the first node of more than one child, its label and its chip.
    let mut row = &node;
    while let [child] = row.children() {
        row = child;
    }
    row.children()
        .last()
        .map_or(width, |chip| chip.size().width)
}

struct NoteLine<'a, Message> {
    children: [Element<'a, Message>; 3],
    label_width: f32,
    note_room: f32,
    reserve: f32,
    box_width: BoxWidth,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for NoteLine<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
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
        let width = limits.max().width;
        let [label, note, boxed] = &mut self.children;
        let [label_tree, note_tree, box_tree] = &mut tree.children[..] else {
            unreachable!("a note line has three children");
        };
        let fit =
            |room: f32| layout::Limits::new(Size::ZERO, Size::new(room.max(0.0), f32::INFINITY));
        let available = (width - self.label_width.ceil() - SPACING).max(MIN_BOX_WIDTH.min(width));
        let box_room = match self.box_width {
            BoxWidth::Natural => available,
            BoxWidth::AsChip => chip_width(renderer, width),
            BoxWidth::Grown { from, note } => {
                let free = width - self.label_width - SPACING - SPACING;
                if free - self.note_room >= from {
                    (free - self.note_room.max(note)).floor().max(from)
                } else {
                    available
                }
            }
        };
        let boxed = boxed
            .as_widget_mut()
            .layout(box_tree, renderer, &fit(box_room));
        let slot = (width - boxed.size().width - SPACING).max(0.0);
        let room = slot - self.label_width - SPACING;
        let beside = self.note_room <= room;
        let note = note.as_widget_mut().layout(
            note_tree,
            renderer,
            &fit(if beside { room } else { boxed.size().width }),
        );
        let note_width = if note.size().width > 0.0 {
            note.size().width + SPACING
        } else {
            0.0
        };
        let label = label.as_widget_mut().layout(
            label_tree,
            renderer,
            &fit(if beside { slot - note_width } else { slot }),
        );
        let line = label.size().height.max(boxed.size().height).max(if beside {
            note.size().height
        } else {
            0.0
        });
        let middle = |node: layout::Node, x: f32| {
            let y = (line - node.size().height) / 2.0;
            node.move_to(Point::new(x, y))
        };
        let box_x = slot + SPACING;
        let (note, height) = if beside {
            let x = slot - note.size().width;
            (middle(note, x), line)
        } else {
            let below = if note.size().width > 0.0 {
                note.size().height.max(self.reserve)
            } else {
                self.reserve
            };
            let y = line + BELOW_GAP;
            (
                note.move_to(Point::new(box_x + BELOW_INDENT, y)),
                if below > 0.0 { y + below } else { line },
            )
        };
        layout::Node::with_children(
            Size::new(width, height),
            vec![middle(label, 0.0), note, middle(boxed, box_x)],
        )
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
        for ((child, tree), layout) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(tree, layout, renderer, operation);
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
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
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
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
