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

/// Lays out a numeric field with `label`, `value` and optional `note` in `width` px, returning
/// `(row_height, note_bounds, box_bounds)`.
fn lay_out_number(
    renderer: &iced::Renderer,
    width: f32,
    label: &str,
    value: &str,
    note: Option<&str>,
) -> (f32, iced::Rectangle, iced::Rectangle) {
    let mut field: Element<'_, ()> = icara::value_field(label, value, "mm")
        .on_input(|_| ())
        .note(note)
        .into();
    let mut tree = Tree::new(&field);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 1000.0));
    let node = field.as_widget_mut().layout(&mut tree, renderer, &limits);
    let line = line(&node).expect("a value field lays out a line");
    let [_, note, boxed] = line.children() else {
        panic!("a line has a label, a note and a box");
    };
    (line.bounds().height, note.bounds(), boxed.bounds())
}

#[test]
fn a_box_grows_once_for_a_text_it_would_cut() {
    let renderer = renderer();
    let of = |value, note| lay_out_number(&renderer, 284.0, "Depth", value, note);
    let (height, _, plain) = of("25", None);
    for short in ["-25.5", "1234.56", "wall", "10 mm", "a / 2 + 3"] {
        let (_, _, boxed) = of(short, None);
        assert_eq!(boxed, plain, "{short} fits the box as it is");
    }
    let mut grown = None;
    for (value, note) in [
        ("height-wall-3", None),
        ("height-wall-3", Some("= 25 mm")),
        ("height-wall-3 + width / 2", Some("= -1234.56 mm")),
    ] {
        let (row, note, boxed) = of(value, note);
        assert!(
            boxed.width > plain.width + 40.0,
            "{value} gets the free width: {boxed:?} beside {plain:?}"
        );
        assert_eq!(*grown.get_or_insert(boxed), boxed, "{value} moves the box");
        assert!((row - height).abs() < 0.01, "{value} moves the rows below");
        let label = icara::text_width("Depth", icara::theme::TEXT_SMALL);
        assert!(
            note.x >= label && note.x + note.width <= boxed.x,
            "the note {note:?} lies between the label and the box {boxed:?}"
        );
    }
}

#[test]
fn a_box_grows_beside_a_long_note_without_breaking_it() {
    let renderer = renderer();
    let note = "= 12.5 mm in this part";
    let (_, short, _) = lay_out_number(&renderer, 284.0, "Depth", "25", Some(note));
    let (_, long, boxed) = lay_out_number(&renderer, 284.0, "Depth", "height-wall-3", Some(note));
    assert!(
        (short.height - long.height).abs() < 0.01,
        "the note stays on one line: {short:?}, {long:?}"
    );
    assert!(long.x + long.width <= boxed.x, "{long:?} before {boxed:?}");
}

#[test]
fn a_box_grows_over_its_note_in_a_narrow_row() {
    let renderer = renderer();
    let width = 230.0;
    let of = |value, note| lay_out_number(&renderer, width, "Depth", value, note);
    let (height, _, plain) = of("25", None);
    let (row, note, boxed) = of("height-wall-3", Some("= 25 mm"));
    let label = icara::text_width("Depth", icara::theme::TEXT_SMALL);
    assert!(
        boxed.width > plain.width + 60.0,
        "{boxed:?} gets the width right of the label"
    );
    assert!(
        boxed.x >= label && boxed.x + boxed.width <= width + 0.01,
        "{boxed:?} lies between the label and the edge"
    );
    assert!((row - height).abs() < 0.01, "the rows below stay");
    assert!(
        note.y >= boxed.y + boxed.height,
        "the note {note:?} lies under the box {boxed:?}"
    );
}

#[test]
fn a_box_grows_to_twice_its_width_in_a_wide_sheet() {
    let (_, note, boxed) = lay_out_number(
        &renderer(),
        800.0,
        "Depth",
        "height-wall-3",
        Some("= 25 mm"),
    );
    assert!((boxed.width - 220.0).abs() < 0.01, "{boxed:?}");
    assert!((boxed.x + boxed.width - 800.0).abs() < 0.01, "{boxed:?}");
    assert!(note.x + note.width <= boxed.x, "{note:?} before {boxed:?}");
}
