//! The point saved with a region is the first of those farthest from its boundary, so picks keep it.

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{build_profile, Profile};
use uuid::Uuid;

fn point(sketch: &mut Sketch, x: f64, y: f64) -> Uuid {
    let id = Uuid::from_u128(sketch.points.len() as u128 + 1);
    let pos = Point2D::new(x, y);
    sketch.points.push((id, SketchPoint { pos, fixed: false }));
    id
}

fn entity(sketch: &mut Sketch, entity: SketchEntity) {
    let id = Uuid::from_u128(1000 + sketch.entities.len() as u128);
    sketch.entities.push((id, entity));
}

fn rectangle(sketch: &mut Sketch, width: f64, height: f64) {
    let corners = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
        .map(|(x, y)| point(sketch, x, y));
    for i in 0..4 {
        let (start, end) = (corners[i], corners[(i + 1) % 4]);
        entity(sketch, SketchEntity::Line { start, end });
    }
}

fn hole(sketch: &mut Sketch, x: f64, y: f64, radius: f64) {
    let center = point(sketch, x, y);
    entity(sketch, SketchEntity::Circle { center, radius });
}

fn profile(sketch: &Sketch) -> Profile {
    build_profile(Uuid::from_u128(9000), sketch)
}

/// The point of the region holding `holes` holes.
fn probe(sketch: &Sketch, holes: usize) -> Point2D {
    let profile = profile(sketch);
    let mut found = profile.regions.iter().filter(|r| r.holes.len() == holes);
    let region = found.next().expect("the region is found");
    assert!(
        found.next().is_none(),
        "only one region holds {holes} holes"
    );
    region.probe
}

#[test]
fn the_lowest_of_equally_free_rows_wins() {
    let mut sketch = Sketch::default();
    rectangle(&mut sketch, 4.0, 8.0);
    // 2 from the left and right edges from y = 2 to y = 6.
    assert_eq!(probe(&sketch, 0), Point2D::new(2.0, 2.0));
}

#[test]
fn the_leftmost_of_equally_free_places_in_a_row_wins() {
    let mut sketch = Sketch::default();
    rectangle(&mut sketch, 16.0, 4.0);
    hole(&mut sketch, 8.0, 2.0, 1.0);
    assert_eq!(probe(&sketch, 1), Point2D::new(3.5, 2.0));
}

#[test]
fn a_hole_above_the_row_takes_room() {
    let mut sketch = Sketch::default();
    rectangle(&mut sketch, 8.0, 8.0);
    hole(&mut sketch, 4.0, 5.0, 2.0);
    let p = probe(&sketch, 1);
    let room = [p.x, 8.0 - p.x, p.y, 8.0 - p.y]
        .into_iter()
        .fold(p.distance(Point2D::new(4.0, 5.0)) - 2.0, f64::min);
    assert!(room > 1.4, "{p:?} has {room} around it");
}
