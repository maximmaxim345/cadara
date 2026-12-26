//! A drum drawn as one circle, with later steps on its faces and edges, and hard edits of its sketch.
#![allow(
    dead_code,
    clippy::disallowed_methods,
    reason = "each test uses some of it, with the platform's math"
)]

use super::add;
use super::datums::{circle, id, messages};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::build_profile;
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

pub const SKETCH: u128 = 1;
pub const DRUM: u128 = 2;
pub const FILLET: u128 = 5;
/// The center and the circle of the drum's sketch.
pub const CENTER: u128 = 100;
pub const CIRCLE: u128 = 101;
pub const R: f64 = 105.0;
pub const HIGH: f64 = 70.0;

/// A new pick of the face or edge of `built` with its middle at `at` and the area or length `size`.
#[track_caller]
pub fn pick(built: &BuiltModel, face: bool, at: [f64; 3], size: f64) -> TopoRef {
    let subs: Vec<Shape> = if face {
        built.shape.faces().map(|f| Shape::from_face(&f)).collect()
    } else {
        built.shape.edges().map(|e| Shape::from_edge(&e)).collect()
    };
    let lies = |sub: &Shape| {
        let found = NameRegistry::fingerprint(sub);
        (0..3).all(|i| (found.centroid[i] - at[i]).abs() < 1e-6)
            && (found.size - size).abs() < 1e-3 * size
    };
    let sub = subs.into_iter().find(lies).expect("it lies there");
    let saved = built.names.reference(&sub, &built.shape);
    built.placing()(&saved.expect("it has a name")).expect("the model has it")
}

pub fn rim(built: &BuiltModel, z: f64, radius: f64) -> TopoRef {
    pick(built, false, [0.0, 0.0, z], TAU * radius)
}

/// Extrudes the first region of `sketch`, a new pick, by `depth`.
pub fn extrude(sketch_id: u128, sketch: &Sketch, depth: f64, taper: f64) -> ModelingOperation {
    let profile = build_profile(id(sketch_id), sketch);
    let region = &profile.regions[0];
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch_id),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::Regions(vec![profile.pick(region, region.probe)]),
        taper,
        ..Extrude::default()
    })
}

/// A drum of `radius`, its sides leaning by `taper`.
pub fn drum(radius: f64, taper: f64) -> PersistentData {
    let sketch = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), radius, CENTER);
    drawn(sketch, taper)
}

pub fn drawn(sketch: Sketch, taper: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let extrude = extrude(SKETCH, &sketch, HIGH, taper);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, DRUM, extrude);
    pd
}

pub fn fillet(pd: &mut PersistentData, edge: TopoRef, radius: f64) {
    let fillet = Fillet {
        radius,
        target: FilletTarget::Edges(vec![edge]),
        more_sets: vec![],
        end: None,
    };
    add(pd, FILLET, ModelingOperation::Fillet(fillet));
}

pub fn sketch(pd: &PersistentData) -> Sketch {
    match &pd.steps()[0].operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("a sketch, not {other:?}"),
    }
}

pub fn edit(pd: &mut PersistentData, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(change),
    });
}

pub fn change_drum(pd: &mut PersistentData, change: ExtrudeChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(DRUM),
        change: ModelingChange::Extrude(change),
    });
}

pub fn resize(pd: &mut PersistentData, circle: u128, radius: f64) {
    let id = id(circle);
    edit(pd, SketchChange::SetCircleRadius { id, radius });
}

/// Draws a line with the ids from `base` on.
pub fn line(pd: &mut PersistentData, base: u128, ends: [(f64, f64); 2]) {
    for (n, (x, y)) in (base..).zip(ends) {
        let pos = Point2D::new(x, y);
        let point = SketchPoint { pos, fixed: false };
        edit(pd, SketchChange::AddPoint { id: id(n), point });
    }
    let entity = SketchEntity::Line {
        start: id(base),
        end: id(base + 1),
    };
    let id = id(base + 2);
    edit(pd, SketchChange::AddEntity { id, entity });
}

/// Draws a closed polygon with its corners `radius` away from `center`.
pub fn polygon(pd: &mut PersistentData, base: u128, sides: u32, radius: f64, center: (f64, f64)) {
    let at = |n: u32| {
        let angle = TAU * f64::from(n) / f64::from(sides);
        (
            radius.mul_add(angle.cos(), center.0),
            radius.mul_add(angle.sin(), center.1),
        )
    };
    for n in 0..sides {
        line(pd, base + 10 * u128::from(n), [at(n), at(n + 1)]);
    }
}

/// Cuts the circle of `radius` around the origin off by `count` lines `off` from its center, which
/// leaves as many arcs of it.
pub fn cut_down(pd: &mut PersistentData, radius: f64, count: u32, off: f64) {
    let half = (off / radius).acos();
    let at = |angle: f64| (radius * angle.cos(), radius * angle.sin());
    let middle = |n: u32| TAU.mul_add(f64::from(n) / f64::from(count), 0.3);
    for n in 0..count {
        let ends = [at(middle(n) - half), at(middle(n) + half)];
        line(pd, 1000 + 10 * u128::from(n), ends);
    }
    let mut fresh: u128 = 5000;
    for n in 0..count {
        let now = sketch(pd);
        let from_center = |point: Uuid| {
            let point = now.points.iter().find(|(id, _)| *id == point);
            point.expect("the sketch holds it").1.pos
        };
        let angle = |point: Uuid| {
            let at = from_center(point);
            at.y.atan2(at.x)
        };
        let cut = now.entities.iter().find(|(_, entity)| match entity {
            SketchEntity::Circle { radius: r, .. } => (r - radius).abs() < 1e-9,
            SketchEntity::Arc { start, end, .. } => {
                let at = from_center(*start);
                let long = (angle(*end) - angle(*start)).rem_euclid(TAU);
                (at.x.hypot(at.y) - radius).abs() < 1e-6
                    && (middle(n) - angle(*start)).rem_euclid(TAU) < long
            }
            _ => false,
        });
        let (x, y) = at(middle(n));
        let entity = cut.expect("an arc runs there").0;
        let changes = trim_changes(&now, entity, Point2D::new(x, y), || {
            fresh += 1;
            id(fresh)
        });
        for change in changes.expect("the piece is trimmable") {
            edit(pd, change);
        }
    }
}

/// The errors of `step`, then its warnings.
pub fn says(built: &BuiltModel, step: u128) -> Vec<String> {
    let warnings = built.warnings.iter().filter(|w| w.step == id(step));
    let warnings = warnings.map(|w| w.message.clone());
    messages(built, step).into_iter().chain(warnings).collect()
}

/// The area of a disc.
pub fn disc(radius: f64) -> f64 {
    PI * radius * radius
}
