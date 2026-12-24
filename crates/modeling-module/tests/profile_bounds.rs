//! Curves cut each other as far apart as the tolerances reach, also where their bounding boxes do not touch.

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::build_profile;
use uuid::Uuid;

fn point(sketch: &mut Sketch, x: f64, y: f64) -> Uuid {
    let id = Uuid::from_u128(sketch.points.len() as u128 + 1);
    let pos = Point2D::new(x, y);
    sketch.points.push((id, SketchPoint { pos, fixed: false }));
    id
}

fn entity(sketch: &mut Sketch, entity: SketchEntity) -> Uuid {
    let id = Uuid::from_u128(1000 + sketch.entities.len() as u128);
    sketch.entities.push((id, entity));
    id
}

fn line(sketch: &mut Sketch, from: (f64, f64), to: (f64, f64)) -> Uuid {
    let (start, end) = (point(sketch, from.0, from.1), point(sketch, to.0, to.1));
    entity(sketch, SketchEntity::Line { start, end })
}

fn circle(sketch: &mut Sketch, x: f64, y: f64, radius: f64) -> Uuid {
    let center = point(sketch, x, y);
    entity(sketch, SketchEntity::Circle { center, radius })
}

/// The fragments of `id` that start where another curve cuts it.
fn pieces(sketch: &Sketch, id: Uuid) -> usize {
    let profile = build_profile(Uuid::from_u128(9000), sketch);
    profile
        .fragments
        .iter()
        .filter(|f| f.key.entity == id)
        .count()
}

#[test]
fn an_end_just_short_of_a_line_cuts_it() {
    let mut sketch = Sketch::default();
    let base = line(&mut sketch, (0.0, 0.0), (10.0, 0.0));
    line(&mut sketch, (4.0, 5e-8), (4.0, 3.0));
    assert_eq!(pieces(&sketch, base), 2);
}

#[test]
fn an_end_further_off_leaves_the_line_whole() {
    let mut sketch = Sketch::default();
    let base = line(&mut sketch, (0.0, 0.0), (10.0, 0.0));
    line(&mut sketch, (4.0, 2e-7), (4.0, 3.0));
    assert_eq!(pieces(&sketch, base), 1);
}

#[test]
fn a_line_just_off_a_circle_touches_it() {
    let mut sketch = Sketch::default();
    circle(&mut sketch, 0.0, 0.0, 5.0);
    let tangent = line(&mut sketch, (-8.0, 5.0 + 5e-8), (8.0, 5.0 + 5e-8));
    assert_eq!(pieces(&sketch, tangent), 2);
}

/// Two parallel lines count as one line by the area between them, which stays small for tiny lines.
#[test]
fn tiny_parallel_lines_cut_each_other_across_a_gap() {
    let mut sketch = Sketch::default();
    let first = line(&mut sketch, (0.0, 0.0), (2e-4, 0.0));
    line(&mut sketch, (1e-4, 4e-4), (3e-4, 4e-4));
    assert_eq!(pieces(&sketch, first), 2);
}
