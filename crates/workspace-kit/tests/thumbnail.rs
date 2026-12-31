//! Pixel coverage and work limits of the software model renderer.
#![cfg(not(target_arch = "wasm32"))]

use std::ops::Range;
use workspace_kit::ui::thumbnail::{
    Cut, Frame, Hatch, Layering, Level, OverBudget, Picture, Pictures, Source, BASE,
};

fn frame(width: u32, height: u32) -> Frame {
    Frame {
        width,
        height,
        center: [0.; 2],
        pixels_per_unit: 1.,
        cut: None,
    }
}

// Five-pixel strips use the original rectangular raster loop even with the
// model renderer's one-pixel rim. Every strip samples the same camera.
fn compare_strips(frame: &Frame, image: &[u8], draw: impl Fn([Range<u32>; 2]) -> Vec<u8>) {
    assert_eq!(image.len(), (frame.width * frame.height * 4) as usize);
    for left in (0..frame.width).step_by(5) {
        let right = (left + 5).min(frame.width);
        let strip = draw([left..right, 0..frame.height]);
        let stride = (right - left) as usize * 4;
        assert_eq!(strip.len(), stride * frame.height as usize);
        for (y, row) in strip.chunks_exact(stride).enumerate() {
            let at = (y * frame.width as usize + left as usize) * 4;
            assert_eq!(row, &image[at..at + stride], "column {left}, row {y}");
        }
    }
}

#[test]
fn oblique_slivers_fit_the_frame_budget_and_match_every_reference_pixel() {
    let frame = frame(240, 128);
    let mut positions = Vec::new();
    for i in 0..24 {
        let shift = (f64::from(i) - 11.5) * 0.75;
        positions.extend([
            [-112., -52. + shift, 0.],
            [112., 52. + shift, 0.],
            [112., 53. + shift, 0.],
        ]);
    }
    let indices: Vec<_> = (0..positions.len()).collect();
    let draw =
        |tile, budget| frame.render_model_tile(tile, &positions, &indices, |_| BASE, &[], budget);
    // Two full bounding boxes already exceed this budget.
    let budget = u64::from(frame.width * frame.height * 4);
    let image = draw([0..frame.width, 0..frame.height], budget)
        .expect("all 24 narrow triangles fit at full resolution");
    assert!(image.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    compare_strips(&frame, &image, |tile| draw(tile, u64::MAX).unwrap());
}

#[test]
fn empty_spans_still_cost_work_and_covered_samples_cost_more() {
    let frame = frame(128, 128);
    let positions = [[-60., -60., 0.], [60., 60., 0.], [60., 59., 0.]];
    let indices = [0, 1, 2].repeat(256);
    let draw = |columns, budget| {
        frame.render_tile([columns, 0..64], &positions, &indices, |_| BASE, budget)
    };
    // The top-left tile overlaps the boxes but no sample lies inside the
    // triangles. The top-right tile contains a strip of the same triangles.
    let row_cost = 256 * 120 * 4;
    assert!(draw(0..64, row_cost - 1).is_none());
    assert!(draw(0..64, row_cost).unwrap().iter().all(|&b| b == 0));
    assert!(draw(64..128, row_cost).is_none());
}

#[test]
fn broad_faces_keep_their_full_rectangle_cost() {
    let frame = frame(64, 64);
    let points = [
        [-32., -32., 0.],
        [32., -32., 0.],
        [32., 32., 0.],
        [-32., 32., 0.],
    ];
    let draw = |budget| frame.render(&points, &[0, 1, 2, 0, 2, 3], |_| BASE, budget);
    let cost = 2 * 64 * 64 * 4;
    assert!(draw(cost - 1).is_none());
    assert!(draw(cost)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[3] == 255));
}

#[test]
fn scanlines_preserve_steps_cut_faces_and_hatches_across_tile_seams() {
    let mut frame = frame(128, 96);
    let positions = [
        [-64., -48., 0.],
        [64., -48., 0.],
        [64., 48., 0.],
        [-64., 48., 0.],
        [-64., -40., 1.],
        [64., 40., 1.],
        [64., 35., 1.],
        [-64., -45., 1.],
        [-58., 36., 2.],
        [60., -38., 0.],
        [60., -35., 0.],
        [-58., 39., 2.],
    ];
    let indices = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 8, 10, 9, 8, 11, 10];
    let hatches = [0, 0, 9, 9, 18, 18].map(Hatch::for_body);
    let base = |i| if i < 4 { BASE } else { [255., 122., 40.] };
    for cut in [
        None,
        Some(Cut {
            normal: [0., 0., 1.],
            distance: 1.5,
            hatch: true,
        }),
    ] {
        frame.cut = cut;
        let draw = |tile| {
            frame
                .render_model_tile(tile, &positions, &indices, base, &hatches, u64::MAX)
                .unwrap()
        };
        let full = draw([0..frame.width, 0..frame.height]);
        compare_strips(&frame, &full, draw);
        let crop = draw([19..101, 13..87]);
        for (y, row) in crop.as_chunks::<{ 82 * 4 }>().0.iter().enumerate() {
            let at = ((13 + y) * frame.width as usize + 19) * 4;
            assert_eq!(row, &full[at..at + 82 * 4]);
        }
        let plain = frame.render(&positions, &indices, base, u64::MAX).unwrap();
        assert!(plain != full);
    }
}

#[test]
fn on_edge_samples_survive_winding_clipping_and_nearly_degenerate_triangles() {
    let frame = frame(128, 128);
    for points in [
        [[-64., -64., 0.], [64., 64., 0.], [64., 64. - 1e-8, 0.]],
        [[-64., -64., 0.], [64., 64., 0.], [64., 64., 0.]],
        [[-80., 49.25, 0.], [65., -40.25, 0.], [67., -40.25, 0.]],
        [[-250., 121., 0.], [240., -115., 0.], [0.25, -0.75, 0.]],
        [[-1e9, -1e9, 0.], [1e9, 1e9, 0.], [0., 1e-6, 0.]],
    ] {
        for indices in [[0, 1, 2], [1, 0, 2], [2, 0, 1], [2, 1, 0]] {
            let full = frame.render(&points, &indices, |_| BASE, u64::MAX).unwrap();
            compare_strips(&frame, &full, |tile| {
                frame
                    .render_tile(tile, &points, &indices, |_| BASE, u64::MAX)
                    .unwrap()
            });
        }
    }
}

#[test]
fn exactly_two_samples_per_diagonal_pixel_lie_on_a_subpixel_strip() {
    let frame = frame(128, 128);
    let points = [[-64., -64., 0.], [64., 64., 0.], [64., 64. - 1e-8, 0.]];
    let full = frame
        .render(&points, &[0, 1, 2], |_| BASE, u64::MAX)
        .unwrap();
    for (i, pixel) in full.as_chunks::<4>().0.iter().enumerate() {
        let on_diagonal = i / 128 + i % 128 == 127;
        assert_eq!(pixel[3], if on_diagonal { 128 } else { 0 });
    }
}

#[test]
fn a_rounded_intersection_cannot_discard_an_accepted_sample() {
    // At the distant vertex two adjacent x values round together. The
    // extrapolated end of the first row is zero but its first sample fits.
    let frame = frame(128, 128);
    let far = (2_f64.powi(54) - 128.) / 2.;
    let points = [
        [-64., 64., 0.],
        [-63.5, 63.5 - 2_f64.powi(-41), 0.],
        [far, -far, 0.],
    ];
    let indices = [0, 1, 2];
    let full = frame.render(&points, &indices, |_| BASE, u64::MAX).unwrap();
    assert!(full[3] > 0);
    compare_strips(&frame, &full, |tile| {
        frame
            .render_tile(tile, &points, &indices, |_| BASE, u64::MAX)
            .unwrap()
    });
}

#[test]
fn a_picture_lands_on_its_pixels_in_every_tile_and_counts_toward_the_budget() {
    // Each pixel of the picture is one of the frame, turned a quarter to the left.
    let frame = frame(64, 48);
    let (width, height) = (12_u8, 8_u8);
    let rgba: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x * 20, y * 30, 90, 255]))
        .collect();
    let level = Level {
        width: width.into(),
        height: height.into(),
        rgba: &rgba,
    };
    let levels = vec![level];
    let picture = Picture {
        source: &levels,
        top_left: [-4., -6., 0.],
        right: [0., 12., 0.],
        down: [8., 0., 0.],
        opacity: 1.,
    };
    let draw = |tile, budget| {
        let pictures = Pictures {
            list: std::slice::from_ref(&picture),
            layering: Layering::Depth,
        };
        frame.render_scene_tile(tile, (&[], &[], &[]), |_| BASE, pictures, budget)
    };
    let whole = draw([0..64, 0..48], u64::MAX).unwrap();
    let at = |x: usize, y: usize| &whole[(y * 64 + x) * 4..][..4];
    // The top left corner of the picture is the lower left one here, and it runs up from there.
    for (column, row) in [(0_u8, 0_u8), (11, 0), (0, 7), (5, 3)] {
        let (x, y) = (28 + usize::from(row), 29 - usize::from(column));
        let found = at(x, y);
        for (found, wanted) in found.iter().zip([column * 20, row * 30, 90, 255]) {
            // At its rim a picture blends with nothing, so the rim is an eighth nearer to it.
            assert!(found.abs_diff(wanted) <= 4, "{column}, {row}: {found}");
        }
    }
    assert_eq!(
        [at(27, 25)[3], at(36, 25)[3], at(30, 17)[3], at(30, 30)[3]],
        [0; 4]
    );
    compare_strips(&frame, &whole, |tile| draw(tile, u64::MAX).unwrap());
    // Every sample each of many pictures covers counts.
    let many = vec![picture.clone(); 40];
    let pictures = Pictures {
        list: &many,
        layering: Layering::Depth,
    };
    let tile = || [0..64, 0..48];
    let limit =
        |budget| frame.render_scene_tile(tile(), (&[], &[], &[]), |_| BASE, pictures, budget);
    let samples = 40 * 8 * 12 * 4;
    assert!(limit(samples).is_ok());
    assert_eq!(limit(samples - 1), Err(OverBudget::Pictures));
}

/// Counts how often a picture was asked for.
struct Counted(std::cell::Cell<u32>);

impl Source for Counted {
    fn read(&self, draw: &mut dyn FnMut(&[Level<'_>])) {
        self.0.set(self.0.get() + 1);
        draw(&[Level {
            width: 1,
            height: 1,
            rgba: &[9, 9, 9, 255],
        }]);
    }
}

#[test]
fn a_picture_that_does_not_show_is_not_asked_for_and_costs_nothing() {
    let frame = frame(64, 48);
    for (opacity, x, right, asked) in [
        (1., -4., [8., 0., 0.], 1),
        (0., -4., [8., 0., 0.], 0),
        (1., 400., [8., 0., 0.], 0),
        // From its edge.
        (1., -4., [0., 0., 8.], 0),
    ] {
        let source = Counted(std::cell::Cell::new(0));
        let picture = Picture {
            source: &source,
            top_left: [x, 4., 0.],
            right,
            down: [0., -8., 0.],
            opacity,
        };
        let pictures = Pictures {
            list: &[picture],
            layering: Layering::Depth,
        };
        // Enough for the samples of the tile and nothing on top.
        let budget = if asked == 0 { 66 * 50 * 4 } else { u64::MAX };
        let mesh = (&[][..], &[][..], &[][..]);
        let drawn = frame.render_scene_tile([0..64, 0..48], mesh, |_| BASE, pictures, budget);
        let shown = drawn.unwrap().iter().any(|channel| *channel != 0);
        assert_eq!(
            (source.0.get(), shown),
            (asked, asked == 1),
            "{opacity} {x}"
        );
    }
}
