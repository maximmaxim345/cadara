//! Image files that decode for a picture without a view, and which of them stay in memory.
#[path = "common/claimed_png.rs"]
mod claimed_png;

use image::imageops::{resize, FilterType};
use image::{ColorType, DynamicImage, ImageEncoder, RgbaImage};
use modeling_workspace::viewport::reference_images::{
    decodable, hold_decoding, KeptImage, KeptImages,
};
use project::Attachment;
use std::sync::Arc;
use std::time::Duration;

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

#[test]
fn an_image_waits_until_the_one_the_window_decodes_is_done() {
    let held = hold_decoding();
    let (send, done) = std::sync::mpsc::channel();
    let picture = std::thread::spawn(move || {
        let read = KeptImages::new(usize::MAX).of(&plain(16, 0)).0.is_ok();
        send.send(read).unwrap();
    });
    let early = done.recv_timeout(Duration::from_millis(300));
    assert!(early.is_err(), "two images decode at once");
    drop(held);
    assert_eq!(done.recv_timeout(Duration::from_secs(20)), Ok(true));
    picture.join().unwrap();
}

/// The levels `image` had when the image crate scaled them.
fn scaled_by_the_crate(image: &DynamicImage) -> Vec<RgbaImage> {
    let scale = |image: &RgbaImage, w, h| resize(image, w, h, FilterType::Triangle);
    let base = image.to_rgba8();
    let (w, h) = base.dimensions();
    let long = f64::from(w.max(h));
    let side = |side: u32| ((f64::from(side) * 2048.0 / long).round() as u32).max(1);
    let mut levels = vec![if long > 2048.0 {
        scale(&base, side(w), side(h))
    } else {
        base
    }];
    while levels.last().unwrap().dimensions() != (1, 1) {
        let last = levels.last().unwrap();
        let (w, h) = last.dimensions();
        levels.push(scale(last, (w / 2).max(1), (h / 2).max(1)));
    }
    levels
}

/// An image of `kind` that no two neighboring pixels of are alike, like the finest lines of a plan.
fn busy(kind: ColorType, width: u32, height: u32) -> DynamicImage {
    let mut seed = 1_u64;
    let bytes: Vec<u8> =
        (0..width as usize * height as usize * usize::from(kind.bytes_per_pixel()))
            .map(|_| {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                // Mostly white or black, as a scan is.
                match (seed >> 40) % 4 {
                    0 => 0,
                    1 => 255,
                    _ => (seed >> 48) as u8,
                }
            })
            .collect();
    let mut file = std::io::Cursor::new(Vec::new());
    image::codecs::png::PngEncoder::new(&mut file)
        .write_image(&bytes, width, height, kind.into())
        .unwrap();
    image::load_from_memory(file.get_ref()).unwrap()
}

#[test]
fn every_size_has_the_pixels_the_image_crate_would_give_it() {
    use ColorType::{La16, La8, Rgb16, Rgb8, Rgba16, Rgba8, L16, L8};
    let kept = KeptImages::new(usize::MAX);
    let cases = [
        // Larger than a picture takes, by a ratio that is no whole number.
        (L8, 2900, 611),
        (Rgb8, 701, 2503),
        // Sides that halve to odd ones, and strips a pixel wide.
        (La8, 333, 127),
        (Rgba8, 255, 256),
        (L16, 97, 33),
        (La16, 1, 77),
        (Rgb16, 77, 1),
        (Rgba16, 41, 58),
    ];
    for (kind, width, height) in cases {
        let image = busy(kind, width, height);
        let mut file = std::io::Cursor::new(Vec::new());
        image.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let levels = kept.of(&Arc::new(Attachment::new(file.into_inner())));
        let expected = scaled_by_the_crate(&image);
        let levels = levels.0.as_ref().unwrap();
        assert_eq!(levels.len(), expected.len(), "{kind:?}");
        for (level, expected) in levels.iter().zip(&expected) {
            assert_eq!(level.dimensions(), expected.dimensions(), "{kind:?}");
            let differ = level
                .pixels()
                .zip(expected.pixels())
                .filter(|(a, b)| a != b);
            assert_eq!(differ.count(), 0, "{kind:?} {:?}", level.dimensions());
        }
    }
}
