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
