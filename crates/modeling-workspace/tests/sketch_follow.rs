use modeling_module::operation::sketch::{Plane, Point2D, ResolvedFrame, Sketch};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::sketch_follow::follow;
use modeling_workspace::viewport::sketch_mode::{
    place_at_cursor, tool_click, tool_hover, type_size, Cursor,
};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

fn bounds() -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1000.0, 600.0))
}

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: 4.0,
    }
}

/// An empty sketch on XY, looked onto with panels covering the left quarter of the view.
fn sketching() -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    state
        .view
        .camera
        .set_aspect(bounds().width, bounds().height);
    state.inbox.free_frame = Some(iced::Rectangle::new(
        iced::Point::new(0.25, 0.0),
        iced::Size::new(0.75, 1.0),
    ));
    state.inbox.view_size = bounds().size();
    let frame = ResolvedFrame::world(Plane::XY);
    state.align_to_sketch(&frame);
    state.view.last_sketch_frame = Some(frame);
    state
}

/// The rectangle from `start` to `width` by `height` past it, placed with typed sizes.
fn rectangle(start: Point2D, width: f64, height: f64) -> Sketch {
    let mut sketch = Sketch::default();
    let mut tool = Default::default();
    for change in tool_click(
        SketchTool::Rectangle,
        &mut tool,
        at(start.x, start.y),
        &sketch,
    )
    .changes
    {
        sketch.apply_change(change);
    }
    tool_hover(
        SketchTool::Rectangle,
        &mut tool,
        at(start.x + 1.0, start.y + 1.0),
        &sketch,
    );
    type_size(SketchTool::Rectangle, &mut tool, 0, Some(width), &sketch);
    type_size(SketchTool::Rectangle, &mut tool, 1, Some(height), &sketch);
    let placed = place_at_cursor(SketchTool::Rectangle, &mut tool, &sketch).expect("hovered");
    for change in placed.changes {
        sketch.apply_change(change);
    }
    sketch
}

fn screen(state: &ModelingViewportState, x: f64, y: f64) -> iced::Point {
    state
        .view
        .camera
        .world_to_screen([x, y, 0.0], bounds())
        .expect("the sketch plane lies in the view")
}

/// Waits for the rectangle typed into an empty sketch from `start`, holding it still, and ends the zoom.
fn follow_rectangle(state: &mut ModelingViewportState, start: Point2D, width: f64, height: f64) {
    let sketch = Uuid::nil();
    state.follow_sketch_change(sketch, Sketch::default(), Some(start));
    let now = iced::time::Instant::now();
    let after = rectangle(start, width, height);
    follow(
        state,
        Some((sketch, &after)),
        &iced::Event::Window(iced::window::Event::RedrawRequested(now)),
        bounds(),
        now,
    );
    state.animate_view(now);
    state.animate_view(now + std::time::Duration::from_secs(2));
}

#[test]
fn a_typed_shape_leaving_the_free_area_zooms_out_around_its_fixed_point() {
    let mut state = sketching();
    let origin = screen(&state, 0.0, 0.0);

    follow_rectangle(&mut state, Point2D::new(0.0, 0.0), 400.0, 30.0);

    let moved = screen(&state, 0.0, 0.0);
    assert!(
        origin.distance(moved) < 0.5,
        "{origin:?} moved to {moved:?}"
    );
    let free = state.free_rect(bounds());
    for (x, y) in [(400.0, 0.0), (400.0, 30.0), (0.0, 30.0)] {
        let corner = screen(&state, x, y);
        assert!(free.contains(corner), "{corner:?} lies outside {free:?}");
    }
}

#[test]
fn a_typed_shape_inside_the_free_area_keeps_the_view() {
    let mut state = sketching();
    let camera = state.view.camera.clone();

    follow_rectangle(&mut state, Point2D::new(0.0, 0.0), 40.0, 30.0);

    assert_eq!(state.view.camera, camera);
}

#[test]
fn a_fixed_point_near_the_free_area_edge_gives_way_to_its_center() {
    let mut state = sketching();
    let fill = state.free_screen_rect(bounds());
    let px_per_mm = f64::from(bounds().height / state.view.camera.view_height());
    let start_x = f64::from(fill.x + fill.width - 10.0 - screen(&state, 0.0, 0.0).x) / px_per_mm;

    follow_rectangle(&mut state, Point2D::new(start_x, 0.0), 400.0, 30.0);

    let (left, right) = (
        screen(&state, start_x, 0.0),
        screen(&state, start_x + 400.0, 30.0),
    );
    let free = state.free_rect(bounds());
    assert!(
        free.contains(left) && free.contains(right),
        "{left:?} to {right:?} leaves {free:?}"
    );
    assert!(
        right.x - left.x > fill.width / 4.0,
        "the rectangle shrank to {} px",
        right.x - left.x
    );
}
