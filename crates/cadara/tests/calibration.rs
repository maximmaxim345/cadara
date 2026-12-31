//! Calibrating a reference image, driven through its widgets: the second click opens the
//! Distance field for typing, Enter scales the image and Esc leaves it as it is.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::{
    reference_image::ReferenceImage,
    sketch::{Plane, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;

const FIELD: &str = "calibration-distance";

/// An open Image dialog on the XY plane, its image 100 mm wide.
fn image() -> WorkspaceHarness {
    let file = std::env::temp_dir().join(format!("cadara-plan-{}.png", uuid::Uuid::new_v4()));
    image::GrayImage::from_pixel(100, 50, image::Luma([200]))
        .save(&file)
        .expect("the picture is written");
    let mut part = WorkspaceHarness::part();
    part.msg(&format!("image:{}", file.display()));
    workspace_kit::background::finish();
    part.settle();
    std::fs::remove_file(&file).expect("the picture is removed");
    part.msg("plane:xy");
    part
}

/// Clicks two points 80 mm apart on the image.
fn click_points(part: &mut WorkspaceHarness) {
    part.msg("calibrate");
    part.click_world([-40.0, 0.0, 0.0]);
    part.click_world([40.0, 0.0, 0.0]);
}

fn width(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    match &data
        .session_data
        .draft
        .as_ref()
        .expect("the dialog is open")
        .item
        .operation
    {
        ModelingOperation::ReferenceImage(image) => image.width,
        other => panic!("expected an image, got {other:?}"),
    }
}

#[test]
fn a_distance_typed_after_the_second_click_scales_the_image() {
    let mut part = image();
    click_points(&mut part);

    part.ui_type("160");
    part.ui_key("Enter");

    assert!((width(&part) - 200.0).abs() < 0.1, "{}", width(&part));
    assert!(part.ui_field(FIELD).is_none(), "Enter ends the calibration");
}

#[test]
fn a_distance_typed_after_a_press_beside_the_field_replaces_the_measured_one() {
    let mut part = image();
    click_points(&mut part);
    let field = part.ui_field(FIELD).expect("the Distance field shows");
    let label = iced::Point::new(field.x - 80.0, field.center_y());
    part.ui_click(label);

    part.ui_type("160");
    part.ui_key("Enter");

    assert!((width(&part) - 200.0).abs() < 0.1, "{}", width(&part));
}

#[test]
fn enter_on_the_measured_distance_keeps_the_size_and_says_so() {
    let mut part = image();
    click_points(&mut part);

    part.ui_key("Enter");

    assert_eq!(width(&part).to_bits(), 100.0_f64.to_bits());
    assert!(part.ui_field(FIELD).is_none(), "Enter ends the calibration");
    assert_eq!(part.notice().as_deref(), Some("The image keeps its size"));
}

#[test]
fn enter_on_text_that_is_no_distance_keeps_the_field_open() {
    let mut part = image();
    click_points(&mut part);

    part.ui_type("0");
    part.ui_key("Enter");

    assert_eq!(width(&part).to_bits(), 100.0_f64.to_bits());
    assert!(part.ui_field(FIELD).is_some(), "the field stays to correct");
}

#[test]
fn one_esc_in_the_field_leaves_the_calibration_and_keeps_the_dialog() {
    let mut part = image();
    click_points(&mut part);
    part.ui_type("16");

    part.ui_key("Escape");

    assert!(part.ui_field(FIELD).is_none(), "Esc ends the calibration");
    assert_eq!(width(&part).to_bits(), 100.0_f64.to_bits());
}

/// The bounds the system keyboard was last shown for.
#[derive(Clone, Default)]
struct Keyboard(std::rc::Rc<std::cell::Cell<Option<iced::Rectangle>>>);

impl icara::system_keyboard::Keyboard for Keyboard {
    fn show(&self, bounds: iced::Rectangle) {
        self.0.set(Some(bounds));
    }

    fn sync(&self, _value: &str, _selection: std::ops::Range<usize>) {}

    fn hide(&self) {}

    fn take(&self) -> Option<icara::system_keyboard::Edit> {
        None
    }
}

#[test]
fn a_finger_on_the_second_point_opens_the_system_keyboard() {
    let keyboard = Keyboard::default();
    icara::system_keyboard::install(keyboard.clone());
    let mut part = image();
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    click_points(&mut part);

    part.ui_move(iced::Point::new(700.0, 500.0));

    assert!(keyboard.0.get().is_some(), "the keyboard opens");
}

/// A Part whose only step is an image of `pixels`, whose file is `image`.
fn part_of_an_image(image: project::AttachmentId, pixels: [u32; 2]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.change_part(ModelingTransaction::Create(Create {
        id: uuid::Uuid::from_u128(1),
        before: None,
        name: "Scan".into(),
        operation: ModelingOperation::ReferenceImage(ReferenceImage {
            image,
            pixels,
            plane: SketchPlane::World(Plane::XY),
            center: [0.0, 0.0],
            rotation_deg: 0.0,
            width: 100.0,
            flipped: false,
            opacity: 100.0,
        }),
        part_number: None,
        joins_touching: false,
        folder: None,
    }));
    part
}

/// Whether the row in the Design tree and the dialog of the only step warn with `text`.
fn warns(part: &mut WorkspaceHarness, text: &str) -> [bool; 2] {
    part.show_side_panels();
    let row = part.ui_tips().iter().any(|tip| tip.starts_with(text));
    part.msg("edit:0");
    assert!(part.has_dialog());
    let dialog = part.ui_texts().iter().any(|(t, _)| t.starts_with(text));
    [row, dialog]
}

#[test]
fn an_image_with_too_many_pixels_that_is_already_there_says_so() {
    const WARNING: &str = "The image has 22000 x 22000 pixels, too many to show";
    let image = project::AttachmentId::of(&[]);
    let mut huge = part_of_an_image(image, [22_000, 22_000]);
    assert_eq!(warns(&mut huge, WARNING), [true, true]);
    let mut photo = part_of_an_image(image, [4000, 3000]);
    assert_eq!(warns(&mut photo, "The image"), [false, false]);
}

#[test]
fn an_image_that_does_not_decode_says_why() {
    const WHY: &str = "Corrupt deflate stream";
    let image = project::AttachmentId::of(b"damaged");
    let warning = format!(
        "The image file can't be read, so only its outline shows. \
         Save it again as PNG or JPEG, then add it again. ({WHY})"
    );
    let mut part = part_of_an_image(image, [4000, 3000]);
    let state = part.view_state();
    let unread = &state.outbox.unread_images;
    assert!(unread.set([(image, WHY.into())].into()));
    assert_eq!(warns(&mut part, &warning), [true, true]);

    let mut other = part_of_an_image(project::AttachmentId::of(&[]), [4000, 3000]);
    let state = other.view_state();
    state.outbox.unread_images.set([(image, WHY.into())].into());
    assert_eq!(warns(&mut other, "The image"), [false, false]);
}
