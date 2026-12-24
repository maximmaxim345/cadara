use iced::advanced::layout::{self, Node};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::{Element, Font, Pixels, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// The line of label, note and box, the first node with three children.
fn line(node: &Node) -> Option<&Node> {
    if node.children().len() == 3 {
        Some(node)
    } else {
        node.children().iter().find_map(line)
    }
}

#[test]
fn a_box_starts_after_its_label_on_a_line_too_narrow_for_both() {
    let renderer = renderer();
    let width = 138.0;
    let mut field: Element<'_, ()> = icara::value_field("Length", "xy", "mm")
        .on_input(|_| ())
        .into();
    let mut tree = Tree::new(&field);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 1000.0));
    let node = field.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let line = line(&node).expect("a value field lays out a line");
    let boxed = line.children()[2].bounds();
    let label = icara::text_width("Length", icara::theme::TEXT_SMALL);
    assert!(
        boxed.x >= label,
        "box at {} over a label {label} wide",
        boxed.x
    );
    assert!(
        boxed.x + boxed.width <= width,
        "box reaches {}",
        boxed.x + boxed.width
    );
}

#[test]
fn a_long_note_beside_the_box_wraps_before_it_reaches_the_label() {
    let renderer = renderer();
    let note = "In Plate: 0.315 in. Stored as 12 in, as older steps take a length here.";
    let mut field: Element<'_, ()> = icara::value_field("thick", "12", "in")
        .on_input(|_| ())
        .note(Some(note))
        .into();
    let mut tree = Tree::new(&field);
    let limits = layout::Limits::new(Size::ZERO, Size::new(290.0, 1000.0));
    let node = field.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let line = line(&node).expect("a value field lays out a line");
    let label = icara::text_width("thick", icara::theme::TEXT_SMALL);
    let [_, note, boxed] = line.children() else {
        panic!("a line has a label, a note and a box");
    };
    let (note, boxed) = (note.bounds(), boxed.bounds());
    assert!(
        note.x >= label,
        "note at {} over a label {label} wide",
        note.x
    );
    assert!(
        note.x + note.width <= boxed.x,
        "the note ends before the box"
    );
    assert!(
        note.y + note.height <= line.bounds().height,
        "the line is as tall as its note"
    );
}
