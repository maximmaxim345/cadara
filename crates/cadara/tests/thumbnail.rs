use workspace_kit::ui::thumbnail::render;

/// A box far off the origin, so fitting has to move and scale it.
fn offset_box() -> (Vec<[f64; 3]>, Vec<usize>) {
    let corners: Vec<[f64; 3]> = (0..8)
        .map(|i| {
            [
                f64::from(i & 1) * 40.0 + 500.0,
                f64::from((i >> 1) & 1) * 20.0 - 300.0,
                f64::from((i >> 2) & 1) * 10.0 + 80.0,
            ]
        })
        .collect();
    let faces = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let indices = faces
        .iter()
        .flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d])
        .collect();
    (corners, indices)
}

fn alpha(pixels: &[u8], width: u32, x: u32, y: u32) -> u8 {
    pixels[((y * width + x) * 4 + 3) as usize]
}

#[test]
fn model_fills_the_center_and_leaves_corners_transparent() {
    let (positions, indices) = offset_box();
    let (width, height) = (128, 80);

    let pixels = render(&positions, &indices, width, height);

    assert_eq!(pixels.len(), (width * height * 4) as usize);
    assert_eq!(alpha(&pixels, width, width / 2, height / 2), 255);
    for (x, y) in [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
    ] {
        assert_eq!(alpha(&pixels, width, x, y), 0);
    }
}
