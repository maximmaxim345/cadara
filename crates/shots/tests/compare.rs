mod common;

use common::{filled, with_pixel};
use shots::{compare, CompareError};

const GREY: [u8; 4] = [128, 128, 128, 255];

#[test]
fn identical_shots_match() {
    let shot = filled(4, 3, GREY);
    let difference = compare(&shot, &shot.clone(), 0).expect("same size");
    assert_eq!((difference.differing, difference.largest), (0, 0));
    assert!(difference.matches());
}

#[test]
fn counts_pixels_and_the_largest_channel_difference() {
    let base = filled(4, 3, GREY);
    let tip = with_pixel(base.clone(), 1, 0, [130, 128, 127, 255]);
    let tip = with_pixel(tip, 3, 2, [128, 128, 128, 0]);
    let difference = compare(&base, &tip, 0).expect("same size");
    assert_eq!((difference.differing, difference.largest), (2, 255));
    assert_eq!(difference.region, Some([1, 0, 3, 2]));
    let within = compare(
        &base,
        &with_pixel(base.clone(), 1, 0, [130, 128, 127, 255]),
        2,
    )
    .expect("same size");
    assert_eq!(
        (within.differing, within.largest, within.region),
        (0, 2, None)
    );
    assert!(within.matches());
}

#[test]
fn difference_image_marks_differing_pixels() {
    let base = filled(3, 1, GREY);
    let tip = with_pixel(base.clone(), 0, 0, [129, 128, 128, 255]);
    let tip = with_pixel(tip, 2, 0, [0, 0, 0, 255]);
    let image = compare(&base, &tip, 1).expect("same size").image;
    let pixel = |x: usize| &image.rgba[x * 4..x * 4 + 4];
    assert_eq!(pixel(0), [255, 170, 0, 255], "within the tolerance");
    assert_eq!(pixel(1), [223, 223, 223, 255], "equal, faded");
    assert_eq!(pixel(2), [220, 0, 0, 255], "above the tolerance");
}

#[test]
fn refuses_shots_that_cannot_match() {
    let base = filled(4, 3, GREY);
    assert!(matches!(
        compare(&base, &filled(3, 4, GREY), 0),
        Err(CompareError::Size(..))
    ));
    let mut retina = base.clone();
    retina.info.scale = Some(2.0);
    let mut plain = base.clone();
    plain.info.scale = Some(1.0);
    assert!(matches!(
        compare(&retina, &plain, 0),
        Err(CompareError::Scale(..))
    ));
    assert!(
        compare(&retina, &base, 0).is_ok(),
        "a raw shot has no scale"
    );
    let mut metal = base.clone();
    metal.info.renderer = Some("ray tracer (Metal)".into());
    let mut compute = base;
    compute.info.renderer = Some("ray tracer (compute)".into());
    assert!(matches!(
        compare(&metal, &compute, 0),
        Err(CompareError::Renderer(..))
    ));
}
