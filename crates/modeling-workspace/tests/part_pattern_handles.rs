//! Where the handles of a pattern of placed parts sit and which values they show.

use glam::Vec3;
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::camera::{Camera, Projection, StandardView};
use modeling_workspace::viewport::pattern_handles::{part_pattern_handles, PartPattern};
use modeling_workspace::viewport::value_handle::{HandleTarget, ValueHandle};

/// How tall the view is, in pixels.
const HEIGHT: f32 = 1000.0;

/// A top view that spans `height` millimeters.
fn top(height: f32) -> Camera {
    let mut camera = Camera::default();
    camera.set_view(StandardView::Top);
    camera.projection = Projection::Orthographic { height };
    camera
}

fn handle(handles: &[ValueHandle], value: PatternValue) -> ValueHandle {
    handles
        .iter()
        .find(|h| h.target == HandleTarget::Pattern(value))
        .cloned()
        .expect("the value has a handle")
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-3, "{a} is not at {b}");
}

fn row(spacing: f64, count: u32) -> PartPattern {
    PartPattern::Linear {
        at: Vec3::new(10.0, 0.0, 5.0),
        direction: Vec3::X,
        spacing,
        count,
    }
}

fn ring(angle: f64, step: f32, count: u32) -> PartPattern {
    PartPattern::Circular {
        center: Vec3::new(0.0, 0.0, 3.0),
        axis: Vec3::Z,
        at: Vec3::new(50.0, 0.0, 5.0),
        angle,
        step,
        count,
    }
}

#[test]
fn the_spacing_arrow_sits_on_the_first_copy_and_the_count_knob_past_the_last() {
    let handles = part_pattern_handles(&row(30.0, 4), &top(200.0), HEIGHT);
    let spacing = handle(&handles, PatternValue::Spacing);
    near(spacing.at(30.0), Vec3::new(40.0, 0.0, 5.0));
    near(spacing.at(50.0), Vec3::new(60.0, 0.0, 5.0));
    let count = handle(&handles, PatternValue::Count);
    // Copies up to x 100, half a spacing past them.
    near(count.at(4.0), Vec3::new(115.0, 0.0, 5.0));
    near(count.at(5.0), Vec3::new(145.0, 0.0, 5.0));
}

#[test]
fn a_negative_spacing_runs_the_handles_the_other_way() {
    let handles = part_pattern_handles(&row(-30.0, 4), &top(200.0), HEIGHT);
    let spacing = handle(&handles, PatternValue::Spacing);
    near(spacing.at(-30.0), Vec3::new(-20.0, 0.0, 5.0));
    let count = handle(&handles, PatternValue::Count);
    near(count.at(4.0), Vec3::new(-95.0, 0.0, 5.0));
}

#[test]
fn zoomed_out_the_count_knob_keeps_clear_of_the_spacing_arrow() {
    let camera = top(4000.0);
    let handles = part_pattern_handles(&row(30.0, 2), &camera, HEIGHT);
    let at = |value| {
        let handle = handle(&handles, value);
        handle.at(handle.value).x
    };
    let apart = at(PatternValue::Count) - at(PatternValue::Spacing);
    assert!(apart / 4.0 > 60.0, "{} px apart", apart / 4.0);
}

#[test]
fn a_circular_pattern_turns_its_angle_and_counts_by_steps_of_the_circle() {
    let handles = part_pattern_handles(&ring(180.0, 60.0, 4), &top(200.0), HEIGHT);
    let angle = handle(&handles, PatternValue::Angle);
    near(angle.at(180.0), Vec3::new(-50.0, 0.0, 5.0));
    let count = handle(&handles, PatternValue::Count);
    // Half a step past the last copy at 180 degrees.
    let past = 210_f32.to_radians();
    near(
        count.at(4.0),
        Vec3::new(50.0 * past.cos(), 50.0 * past.sin(), 5.0),
    );
}

#[test]
fn a_pattern_without_a_direction_or_a_reach_shows_no_handles() {
    let camera = top(200.0);
    assert!(part_pattern_handles(&row(0.0, 3), &camera, HEIGHT).is_empty());
    let on_axis = PartPattern::Circular {
        center: Vec3::ZERO,
        axis: Vec3::Z,
        at: Vec3::new(0.0, 0.0, 8.0),
        angle: 360.0,
        step: 60.0,
        count: 6,
    };
    assert!(part_pattern_handles(&on_axis, &camera, HEIGHT).is_empty());
}
