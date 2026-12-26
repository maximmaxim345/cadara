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

/// The first node of more than one child, a row of label and what it labels.
fn row(node: &Node) -> &Node {
    match node.children() {
        [child] => row(child),
        _ => node,
    }
}

#[test]
fn a_wide_box_starts_and_ends_with_the_chip_of_a_selection_field() {
    let renderer = renderer();
    for width in [280.0, 336.0, 366.0, 810.0] {
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, 1000.0));
        let last = |mut field: Element<'_, ()>| {
            let mut tree = Tree::new(&field);
            let node = field.as_widget_mut().layout(&mut tree, &renderer, &limits);
            let last = row(&node).children().last().expect("a row has a box");
            (last.bounds().x, last.bounds().width)
        };
        let chip = last(icara::selection_field("Bodies", Some("Part 1".into()), "Pick").into());
        let name = last(
            icara::value_field("Name", "PLA", "")
                .on_input(|_| ())
                .wide()
                .into(),
        );
        assert!(
            (chip.0 - name.0).abs() < 0.01 && (chip.1 - name.1).abs() < 0.01,
            "chip at {chip:?}, name at {name:?} in {width}"
        );
    }
}
