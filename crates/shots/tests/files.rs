mod common;

use common::{filled, scratch, with_pixel};
use shots::{Info, ReadError, Shot};

#[test]
fn raw_shots_read_as_the_driver_writes_them() {
    let mut raw = Vec::new();
    raw.extend_from_slice(&2u32.to_le_bytes());
    raw.extend_from_slice(&1u32.to_le_bytes());
    raw.extend_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
    let shot = Shot::from_raw(&raw).expect("a whole raw shot");
    assert_eq!((shot.width, shot.height), (2, 1));
    assert_eq!(shot.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    assert_eq!(shot.info, Info::default());
    assert!(matches!(
        Shot::from_raw(&raw[..12]),
        Err(ReadError::Length {
            width: 2,
            height: 1,
            found: 4
        })
    ));
    let mut long = raw.clone();
    long.extend_from_slice(&[0; 8]);
    assert!(
        matches!(
            Shot::from_raw(&long),
            Err(ReadError::Length { found: 16, .. })
        ),
        "trailing bytes are not a whole shot"
    );
}

#[test]
fn pngs_keep_pixels_and_what_they_show() {
    let mut shot = with_pixel(filled(3, 2, [10, 20, 30, 255]), 1, 1, [200, 0, 7, 255]);
    shot.info = Info {
        scale: Some(2.0),
        renderer: Some("ray tracer (Metal)".into()),
        refining: Some(false),
        build: Some("0.1.0 (abc, 2026-12-19)".into()),
    };
    let dir = scratch("png");
    let path = dir.join("shot.png");
    shot.write_png(&path).expect("the folder is writable");
    assert_eq!(Shot::read(&path).expect("written above"), shot);
}
