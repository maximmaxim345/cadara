use workspace_kit::ui::thumbnail::{material_base, render, BASE};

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

    let pixels = render(&positions, &indices, |_| BASE, width, height);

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

#[test]
fn each_triangle_draws_in_its_own_color() {
    let (positions, indices) = offset_box();
    let (width, height) = (128, 80);
    let red = material_base([255, 0, 0]);
    // The top is the second face, and nothing hides it.
    let pixels = render(
        &positions,
        &indices,
        |n| if matches!(n, 2 | 3) { red } else { BASE },
        width,
        height,
    );

    let shown = |red: bool| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 255 && (p[0] / 2 > p[2]) == red)
            .count()
    };
    assert!(shown(true) > 500, "the top is red");
    assert!(shown(false) > 500, "the sides keep the default color");
}

#[test]
fn a_near_black_material_stays_light_enough_to_tell_its_faces_apart() {
    let [r, g, b] = material_base([0, 0, 0]);
    assert!(r > 50.0 && g > 50.0 && b > 50.0);
    let red = material_base([204, 34, 17]);
    let off = |(shown, own): (f32, f32)| (shown - own).abs();
    let off = red.into_iter().zip([204.0, 34.0, 17.0]).map(off);
    assert!(off.fold(0.0, f32::max) < 3.0, "a lit red face: {red:?}");
    let white = material_base([255, 255, 255]);
    assert!(white.iter().all(|c| (250.0..=255.0).contains(c)));
}

#[test]
fn a_little_lighter_material_never_shows_darker_or_much_lighter() {
    let shown = |gray: u8| material_base([gray; 3])[0];
    for gray in 0..255 {
        let step = shown(gray + 1) - shown(gray);
        assert!((0.0..1.5).contains(&step), "{gray}: {step}");
    }
}
