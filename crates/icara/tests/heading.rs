use iced::advanced::layout;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::{Element, Font, Pixels, Size};

fn height(label: &str, width: f32) -> f32 {
    let renderer: iced::Renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut heading: Element<'_, ()> = icara::heading(label).into();
    let mut tree = Tree::new(&heading);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 1000.0));
    let node = heading
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    node.size().height
}

#[test]
fn a_name_wider_than_its_dialog_breaks_into_lines() {
    let name = "gearbox_housing_assembly_revision_B_final_2026-12.step";
    let line = height(name, 2000.0);
    assert!(height(name, 200.0) >= 2.0 * line);
}
