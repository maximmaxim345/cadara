use icara::menu_item;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::{touch, Event, Font, Pixels, Point, Rectangle, Size, Vector};

#[derive(Debug, Clone, PartialEq)]
enum Pick {
    Look,
    Write,
}

fn keep(message: &Pick) -> bool {
    *message == Pick::Look
}

#[test]
fn an_entry_greys_unless_kept() {
    let look = menu_item("Measure", Some(Pick::Look)).greyed_unless(&keep, "Read only");
    let write = menu_item("Rename", Some(Pick::Write)).greyed_unless(&keep, "Read only");
    assert!(look.is_enabled());
    assert!(!write.is_enabled());
}

#[test]
fn a_submenu_keeping_no_entry_greys_its_entry() {
    let units = menu_item("Length: Millimeters", None)
        .submenu(vec![
            menu_item("Millimeters", Some(Pick::Write)),
            menu_item("Inches", Some(Pick::Write)),
        ])
        .greyed_unless(&keep, "Read only");
    assert!(!units.is_enabled());
}

#[test]
fn a_submenu_keeping_an_entry_stays_open() {
    let view = menu_item("View", None)
        .submenu(vec![
            menu_item("Section", Some(Pick::Look)),
            menu_item("Rename", Some(Pick::Write)),
        ])
        .greyed_unless(&keep, "Read only");
    assert!(view.is_enabled());
}

const REASON: &str = "Pick two edges that lie in one plane and meet at a corner first";

/// What a menu with an entry greyed for `REASON` sends for a press on that entry by a finger or
/// the mouse, and whether its whole reason shows then.
fn press_on_greyed(finger: bool) -> (Vec<&'static str>, bool) {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let window = Size::new(800.0, 600.0);
    let viewport = Rectangle::with_size(window);
    let items = [menu_item("Shell", None).detail(REASON)];
    let mut menu = icara::context_menu(Point::ORIGIN, &items, None, |_| "hover", "dismiss");
    let mut tree = Tree::new(&menu);
    let node = menu.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, window),
    );
    let position = Point::new(60.0, 20.0);
    let id = touch::Finger(1);
    let events = if finger {
        [
            Event::Touch(touch::Event::FingerPressed { id, position }),
            Event::Touch(touch::Event::FingerLifted { id, position }),
        ]
    } else {
        [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]
    };
    let mut messages = Vec::new();
    for event in events {
        menu.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(position),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &viewport,
        );
    }
    let tip = menu.as_widget_mut().overlay(
        &mut tree,
        Layout::new(&node),
        &renderer,
        &viewport,
        Vector::ZERO,
    );
    let shown = tip.is_some();
    drop(tip);
    messages.retain(|message| *message != "hover");
    (messages, shown)
}

#[test]
fn a_press_on_a_greyed_entry_shows_its_whole_reason_and_keeps_the_menu() {
    assert_eq!(press_on_greyed(false), (vec![], true), "by mouse");
    assert_eq!(press_on_greyed(true), (vec![], true), "by finger");
}
