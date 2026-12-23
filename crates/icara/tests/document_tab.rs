//! The name on a document tab takes the room its tab has before the close button.

use iced::advanced::layout::{self, Node};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::{Element, Font, Pixels, Rectangle, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font {
            family: icara::theme::SANS,
            ..Font::DEFAULT
        },
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// The row's parts, the children of the first node with more than one side by side.
fn parts(node: &Node) -> Option<Vec<Node>> {
    let children = node.children();
    if children.len() > 1 && children[1].bounds().x > 0.0 {
        return Some(children.to_vec());
    }
    children.iter().find_map(parts)
}

/// How many parts a tab `width` wide named `name` shows, the bounds of its name and where its
/// close button starts, all in its row.
fn laid_out(name: &str, width: f32) -> (usize, Rectangle, f32) {
    let renderer = renderer();
    let lead = iced::widget::space().width(26.0).height(16.0);
    let mut tab: Element<'_, ()> = icara::document_tab(name, (), ())
        .lead(lead)
        .width(width)
        .into();
    let mut tree = Tree::new(&tab);
    let limits = layout::Limits::new(Size::ZERO, Size::new(1000.0, 100.0));
    let node = tab.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let parts = parts(&node).expect("a tab lays its parts out in a row");
    let [.., label, close] = &parts[..] else {
        panic!("a tab shows its name and its close button");
    };
    let text = label.children()[0].bounds() + (label.bounds().position() - iced::Point::ORIGIN);
    (parts.len(), text, close.bounds().x)
}

#[test]
fn a_name_that_does_not_fit_reaches_to_the_close_button() {
    for width in [120.0, 142.0, 180.0, 240.0] {
        for name in [
            "6 cylinder inline engine from grabcad",
            "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
            "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii",
        ] {
            let (_, text, close) = laid_out(name, width);
            let left = close - (text.x + text.width);
            assert!(
                (0.0..32.0).contains(&left),
                "{name} at {width}: {left} px before the close button"
            );
        }
    }
}

#[test]
fn the_narrowest_tab_shows_a_new_documents_name_whole() {
    let (parts, text, close) = laid_out("Untitled 12", icara::tab::TAB_MIN_WIDTH);
    let whole = icara::text_width("Untitled 12", icara::theme::TEXT_ROW);

    assert_eq!(parts, 2, "the lead makes room for the name");
    assert!(
        (text.width - whole).abs() < 0.5,
        "{} px of {whole}",
        text.width
    );
    assert!(text.x + text.width <= close);
}

#[test]
fn a_wide_tab_shows_its_lead() {
    assert_eq!(laid_out("Plate", icara::tab::TAB_MAX_WIDTH).0, 3);
}
