//! Image files that decode for a picture without a view, and which of them stay in memory.
#[path = "common/claimed_png.rs"]
mod claimed_png;

use modeling_workspace::viewport::reference_images::{decodable, KeptImage, KeptImages};
use project::Attachment;
use std::sync::Arc;

fn file(image: &image::RgbImage) -> Arc<Attachment> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    Arc::new(Attachment::new(bytes.into_inner()))
}

fn plain(side: u32, shade: u8) -> Arc<Attachment> {
    file(&image::RgbImage::from_pixel(
        side,
        side,
        image::Rgb([shade; 3]),
    ))
}

fn refusal(kept: &KeptImages, width: u32, height: u32) -> String {
    let file = Arc::new(Attachment::new(claimed_png::claiming(width, height)));
    kept.of(&file).0.as_ref().unwrap_err().clone()
}

#[test]
fn a_file_with_too_many_pixels_is_refused_by_its_header() {
    let kept = KeptImages::new(usize::MAX);
    for [width, height] in [[22_000, 22_000], [200_000_000, 1], [10_001, 10_000]] {
        let why = refusal(&kept, width, height);
        assert!(why.contains(&format!("{width} x {height}")), "{why}");
    }
    // The largest ones get as far as their missing pixels.
    for [width, height] in [[10_000, 10_000], [65_535, 1]] {
        let why = refusal(&kept, width, height);
        assert!(!why.contains("too many pixels"), "{why}");
    }
    assert_eq!(kept.bytes(), 0);
}

#[test]
fn the_view_shows_images_twice_as_large() {
    // The last two are the largest ones, the first a sheet of A0 scanned at 300 dots per inch.
    for size in [[9_933, 14_043], [20_000, 10_000], [65_535, 3_051]] {
        assert!(decodable(size), "{size:?}");
    }
    for size in [[20_001, 10_000], [65_535, 3_052], [65_536, 1]] {
        assert!(!decodable(size), "{size:?}");
    }
}

#[test]
fn only_the_images_asked_for_last_stay() {
    // An image of 256 pixels with its smaller sizes takes 350 KB.
    let one = {
        let kept = KeptImages::new(usize::MAX);
        kept.of(&plain(256, 0));
        kept.bytes()
    };
    assert!((256 * 256 * 4..256 * 256 * 6).contains(&one));
    let most = 3 * one;
    let kept = KeptImages::new(most);
    let files: Vec<_> = (0..5).map(|shade| plain(256, shade)).collect();
    let first = kept.of(&files[0]);
    for file in &files[1..3] {
        kept.of(file);
    }
    assert!(Arc::ptr_eq(&first, &kept.of(&files[0])), "it decoded again");
    for file in &files[3..] {
        kept.of(file);
        assert_eq!(kept.bytes(), most);
    }
    // The first one was asked for after the second and third.
    assert!(Arc::ptr_eq(&first, &kept.of(&files[0])));
    drop(first);

    // One larger than all that may stay is there for its picture only.
    let wide = file(&image::RgbImage::new(4100, 41));
    let shown = kept.of(&wide);
    assert_eq!(
        shown.0.as_ref().unwrap()[0].dimensions(),
        (KeptImage::MAX_SIDE, 20)
    );
    let small = KeptImages::new(one / 2);
    assert!(small.of(&files[0]).0.is_ok());
    assert_eq!(small.bytes(), 0);
}

#[test]
fn an_image_goes_with_its_file() {
    let kept = KeptImages::new(usize::MAX);
    let (closed, open) = (plain(64, 1), plain(64, 2));
    kept.of(&closed);
    let one = kept.bytes();
    drop(closed);
    kept.of(&open);
    assert_eq!(kept.bytes(), one);
}
