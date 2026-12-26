//! Which panels of the side column fold and how the open ones share its height.

use iced::advanced::layout;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::widget::space;
use iced::{Element, Font, Pixels, Size};

const TITLE: f32 = 20.0;
const FLOOR: f32 = 100.0;
const GAP: f32 = 10.0;

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn panel(height: f32) -> Element<'static, ()> {
    space().width(100).height(height).into()
}

/// The heights of four panels of 200 px in a column `room` high, the last two of which fold to
/// their title. A child that isn't shown is 0 high, the folded forms follow the panels.
fn heights(room: f32) -> Vec<f32> {
    let panels = vec![panel(200.0), panel(200.0), panel(200.0), panel(200.0)];
    let mut column: Element<'_, ()> = icara::share_column(panels, 0, 0.4, FLOOR, GAP)
        .folding(3, panel(TITLE))
        .folding(2, panel(TITLE))
        .into();
    let mut tree = Tree::new(&column);
    let limits = layout::Limits::new(Size::ZERO, Size::new(100.0, room));
    column
        .as_widget_mut()
        .layout(&mut tree, &renderer(), &limits)
        .children()
        .iter()
        .map(|child| child.size().height)
        .collect()
}

#[test]
fn nothing_folds_while_every_panel_fits() {
    assert_eq!(heights(830.0), [200.0, 200.0, 200.0, 200.0, 0.0, 0.0]);
}

#[test]
fn the_last_panel_folds_first_and_alone_when_that_is_enough() {
    assert_eq!(heights(829.0), [200.0, 200.0, 200.0, 0.0, TITLE, 0.0]);
    assert_eq!(heights(650.0), [200.0, 200.0, 200.0, 0.0, TITLE, 0.0]);
}

#[test]
fn the_other_panel_folds_when_the_last_is_not_enough() {
    assert_eq!(heights(649.0), [200.0, 200.0, 0.0, 0.0, TITLE, TITLE]);
}

#[test]
fn open_panels_give_up_height_down_to_the_floor_once_all_that_can_fold_did() {
    let short = heights(400.0);
    assert_eq!(&short[2..], [0.0, 0.0, TITLE, TITLE]);
    assert!(short[0] < 200.0 && short[1] < 200.0, "{short:?}");
    assert!(short[0] >= FLOOR && short[1] >= FLOOR, "{short:?}");

    assert_eq!(heights(200.0), [FLOOR, FLOOR, 0.0, 0.0, TITLE, TITLE]);
}
