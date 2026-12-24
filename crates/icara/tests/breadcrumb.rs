use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Id, Operation};
use iced::advanced::{layout, widget::Tree, Layout};
use iced::{Element, Font, Pixels, Rectangle, Size};

struct Texts(Vec<(String, Rectangle)>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.0.push((text.to_owned(), bounds));
    }
}

/// The texts of a path of `names` laid out in `width`, but its separators.
fn path(names: &[&str], width: f32) -> Vec<(String, Rectangle)> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let segments = names.iter().map(|name| ((*name).to_owned(), ())).collect();
    let root = (
        "All projects",
        iced::widget::space().width(40).height(10).into(),
        (),
    );
    let mut path: Element<'_, ()> = icara::breadcrumb(root, segments, None);
    let mut tree = Tree::new(&path);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 100.0));
    let node = path.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut texts = Texts(Vec::new());
    path.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
    texts.0.retain(|(text, _)| text != "/");
    // A cut name says the whole one behind what it shows.
    texts
        .0
        .dedup_by_key(|(_, bounds)| (bounds.x.to_bits(), bounds.y.to_bits()));
    texts.0
}

#[test]
fn a_path_that_fits_shows_every_name_whole() {
    let shown = path(&["Personal", "Engine", "Parts"], 600.0);
    let shown: Vec<_> = shown.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(shown, ["Personal", "Engine", "Parts"]);
}

#[test]
fn the_longest_names_of_a_path_give_way() {
    let names = [
        "Personal",
        "Six cylinder inline engine with a turbo",
        "Parts turned on the lathe in the garage",
    ];
    let shown = path(&names, 440.0);
    assert_eq!(shown[0].0, "Personal");
    for ((text, _), name) in shown.iter().zip(names).skip(1) {
        let start = text.strip_suffix('\u{2026}').expect("the name is cut");
        assert!(start.len() > 5 && name.starts_with(start), "{text}");
    }
    let end = shown[2].1.x + shown[2].1.width;
    assert!((390.0..=440.0).contains(&end), "the path ends at {end}");
}

#[test]
fn a_deep_path_keeps_a_start_of_each_name_in_view() {
    let shown = path(
        &["Workbenches", "Drawers", "Runners", "Bearings", "Seals"],
        420.0,
    );
    assert_eq!(shown.len(), 5);
    for (text, bounds) in shown {
        assert!(text.chars().count() > 1, "{text}");
        assert!(bounds.x + bounds.width <= 420.0, "{text} at {bounds:?}");
    }
}

#[test]
fn the_last_name_keeps_its_start_before_the_others() {
    let shown = path(&["Workbenches at home", "Engine stand 2"], 300.0);
    let last = shown[1].0.trim_end_matches('\u{2026}');
    assert!(last.chars().count() >= 10, "{shown:?}");
    let first = &shown[0].0;
    assert!(
        first.ends_with('\u{2026}') && first.chars().count() > 2,
        "{shown:?}"
    );
    assert!(shown[1].1.x + shown[1].1.width <= 300.0, "{shown:?}");
}
