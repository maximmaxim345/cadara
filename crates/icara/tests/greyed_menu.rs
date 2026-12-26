use icara::{context_menu, menu_item, MenuItem};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size};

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

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// Where the texts of a menu of `items` lie, each with what it reads.
fn texts(items: &[MenuItem<Pick>]) -> Vec<(String, Rectangle)> {
    struct Texts(Vec<(String, Rectangle)>);
    impl Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.to_owned(), bounds));
        }
    }
    let renderer = renderer();
    let mut menu: Element<'_, Pick> =
        context_menu(Point::ORIGIN, items, None, |_| Pick::Look, Pick::Look);
    let mut tree = Tree::new(&menu);
    let node = menu.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(400.0, 400.0)),
    );
    let mut texts = Texts(Vec::new());
    menu.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
    texts.0
}

#[test]
fn a_reason_on_two_lines_ends_above_the_next_entry_and_beside_its_shortcut() {
    const LONG: &str = "Open Gearbox to edit its parts in place";
    let greyed = |label: &str, reason: &str| menu_item(label, None).detail(reason);
    let items = [
        greyed("Edit in place", LONG).shortcut("Ctrl+E"),
        greyed("Delete", "Read only"),
    ];
    let texts = texts(&items);
    let bounds = |text: &str| {
        let found = texts.iter().find(|(shown, _)| shown == text);
        found.unwrap_or_else(|| panic!("no {text} in {texts:?}")).1
    };
    let (long, next, shortcut) = (bounds(LONG), bounds("Read only"), bounds("Ctrl+E"));
    assert!(long.height > 1.5 * next.height, "two lines: {texts:?}");
    assert!(long.x + long.width < shortcut.x, "{texts:?}");
    // The next entry starts with its name, a line above its own reason.
    assert!(long.y + long.height <= next.y - next.height, "{texts:?}");
    assert!(
        next.y + next.height <= icara::menu::menu_height(&items),
        "{texts:?}"
    );
}

#[test]
fn a_press_on_a_greyed_entry_keeps_the_menu() {
    let id = touch::Finger(1);
    let position = Point::new(60.0, 20.0);
    let presses = [
        Event::Touch(touch::Event::FingerPressed { id, position }),
        Event::Touch(touch::Event::FingerLifted { id, position }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ];
    let window = Size::new(800.0, 600.0);
    let renderer = renderer();
    let items = [menu_item("Shell", None).detail("Pick a face first")];
    let mut menu = context_menu(Point::ORIGIN, &items, None, |_| "hover", "dismiss");
    let mut tree = Tree::new(&menu);
    let limits = layout::Limits::new(Size::ZERO, window);
    let node = menu.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    for event in presses {
        menu.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(position),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(window),
        );
    }
    messages.retain(|message| *message != "hover");
    assert_eq!(messages, Vec::<&str>::new());
}
