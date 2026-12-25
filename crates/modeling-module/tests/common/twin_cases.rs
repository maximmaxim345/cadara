//! Models whose steps make subshapes that once shared a name, each followed
//! by a cut or a fuse across them, so derived names number pieces of both.

use super::add;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::{build_profile, RegionRef};
use std::f64::consts::TAU;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// Whether two printed places name the same kind at the same numbers, up to the rounding noise platforms differ by.
pub fn same_place(a: &str, b: &str) -> bool {
    fn parts(place: &str) -> (&str, Vec<f64>) {
        let (kind, rest) = place.split_once('(').unwrap_or((place, ""));
        let numbers = rest
            .split(['(', ',', ')', '=', ' '])
            .filter_map(|n| n.parse().ok())
            .collect();
        (kind, numbers)
    }
    let (kind_a, a) = parts(a);
    let (kind_b, b) = parts(b);
    kind_a == kind_b
        && a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(a, b)| (a - b).abs() <= 1e-3 + 1e-5 * b.abs())
}

fn sketch(
    plane: SketchPlane,
    points: &[(u128, f64, f64)],
    entities: Vec<(u128, SketchEntity)>,
) -> Sketch {
    Sketch {
        plane,
        points: points
            .iter()
            .map(|&(n, x, y)| {
                (
                    id(n),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities.into_iter().map(|(n, e)| (id(n), e)).collect(),
        ..Sketch::default()
    }
}

pub fn circle(plane: SketchPlane, base: u128, (x, y): (f64, f64), radius: f64) -> Sketch {
    sketch(
        plane,
        &[(base, x, y)],
        vec![(
            base + 1,
            SketchEntity::Circle {
                center: id(base),
                radius,
            },
        )],
    )
}

fn ring(plane: SketchPlane, base: u128, (x, y): (f64, f64), outer: f64, inner: f64) -> Sketch {
    sketch(
        plane,
        &[(base, x, y)],
        vec![
            (
                base + 1,
                SketchEntity::Circle {
                    center: id(base),
                    radius: outer,
                },
            ),
            (
                base + 2,
                SketchEntity::Circle {
                    center: id(base),
                    radius: inner,
                },
            ),
        ],
    )
}

/// Two arcs between (`x`, `y` - 4) and (`x`, `y` + 4), bulging 2.47 to each side.
fn lens(plane: SketchPlane, base: u128, (x, y): (f64, f64)) -> Sketch {
    sketch(
        plane,
        &[
            (base, x, y - 4.0),
            (base + 1, x, y + 4.0),
            (base + 2, x - 2.0, y),
            (base + 3, x + 2.0, y),
        ],
        vec![
            (
                base + 4,
                SketchEntity::Arc {
                    center: id(base + 2),
                    start: id(base),
                    end: id(base + 1),
                },
            ),
            (
                base + 5,
                SketchEntity::Arc {
                    center: id(base + 3),
                    start: id(base + 1),
                    end: id(base),
                },
            ),
        ],
    )
}

fn rect(plane: SketchPlane, base: u128, min: (f64, f64), max: (f64, f64)) -> Sketch {
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    sketch(
        plane,
        &(0..4)
            .map(|i| (base + i as u128, corners[i].0, corners[i].1))
            .collect::<Vec<_>>(),
        (0..4u128)
            .map(|i| {
                (
                    base + 10 + i,
                    SketchEntity::Line {
                        start: id(base + i),
                        end: id(base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
    )
}

fn region_at(sketch_id: u128, sketch: &Sketch, (x, y): (f64, f64)) -> RegionSelection {
    let region = build_profile(id(sketch_id), sketch)
        .region_containing(Point2D::new(x, y))
        .expect("a region holds the probe")
        .clone();
    RegionSelection::Regions(vec![RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe: region.probe,
        pattern: None,
        accepted: Vec::new(),
    }])
}

fn extrude(
    sketch: u128,
    depth: f64,
    mode: ExtrudeMode,
    regions: RegionSelection,
) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        owns_faces: false,
        regions,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

fn add_sketch(pd: &mut PersistentData, n: u128, sketch: Sketch) {
    add(pd, n, ModelingOperation::Sketch(sketch));
}

const XY: SketchPlane = SketchPlane::World(Plane::XY);
const XZ: SketchPlane = SketchPlane::World(Plane::XZ);
const YZ: SketchPlane = SketchPlane::World(Plane::YZ);

/// A thin tube of 26.3 and 25.5 mm extruded from `sketch` step `n`, 40 mm high.
fn thin_tube(pd: &mut PersistentData, n: u128, height: f64) {
    let tube = ring(XY, 100, (0.0, 0.0), 26.3, 25.5);
    let regions = region_at(n, &tube, (25.9, 0.0));
    add_sketch(pd, n, tube);
    add(pd, n + 1, extrude(n, height, ExtrudeMode::Add, regions));
}

/// Every model with its name.
pub fn twin_cases() -> Vec<(&'static str, PersistentData)> {
    let mut cases = Vec::new();

    let mut pd = PersistentData::default();
    thin_tube(&mut pd, 1, 20.0);
    add_sketch(
        &mut pd,
        3,
        circle(XY.with_offset(8.0), 200, (0.0, 0.0), 30.0),
    );
    add(
        &mut pd,
        4,
        extrude(3, 2.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    add_sketch(
        &mut pd,
        5,
        rect(XY.with_offset(14.0), 300, (-40.0, -3.0), (40.0, 3.0)),
    );
    add(
        &mut pd,
        6,
        extrude(5, 2.0, ExtrudeMode::Add, RegionSelection::All),
    );
    cases.push(("ring cut and bar", pd));

    let mut pd = PersistentData::default();
    thin_tube(&mut pd, 1, 40.0);
    add_sketch(
        &mut pd,
        3,
        circle(YZ.with_offset(-30.0), 200, (0.0, 20.0), 3.0),
    );
    add(
        &mut pd,
        4,
        extrude(3, 60.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("tube cross hole", pd));

    let mut pd = PersistentData::default();
    let lens_sketch = lens(XY, 100, (0.0, 0.0));
    add_sketch(&mut pd, 1, lens_sketch);
    add(
        &mut pd,
        2,
        extrude(1, 20.0, ExtrudeMode::Add, RegionSelection::All),
    );
    add_sketch(
        &mut pd,
        3,
        rect(XY.with_offset(-5.0), 200, (-10.0, -0.5), (10.0, 0.5)),
    );
    add(
        &mut pd,
        4,
        extrude(3, 30.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("lens split in two", pd));

    let mut pd = PersistentData::default();
    let profile = ring(XZ, 100, (40.0, 0.0), 6.0, 5.2);
    let regions = region_at(1, &profile, (45.6, 0.0));
    add_sketch(&mut pd, 1, profile);
    add(
        &mut pd,
        2,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(1),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions,
            extent: RevolveExtent::OneSide,
        }),
    );
    add_sketch(
        &mut pd,
        3,
        rect(XY.with_offset(-10.0), 200, (30.0, -2.0), (60.0, 2.0)),
    );
    add(
        &mut pd,
        4,
        extrude(3, 20.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("revolved ring cut", pd));

    let mut pd = PersistentData::default();
    add_sketch(&mut pd, 1, lens(XZ, 100, (40.0, 0.0)));
    add(
        &mut pd,
        2,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(1),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: TAU / 4.0,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    add_sketch(
        &mut pd,
        3,
        rect(XY.with_offset(1.0), 200, (-60.0, -60.0), (60.0, 60.0)),
    );
    add(
        &mut pd,
        4,
        extrude(3, 1.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("revolved lens sliced", pd));

    let mut pd = PersistentData::default();
    let profile = ring(XY, 100, (0.0, 0.0), 6.0, 5.2);
    let regions = region_at(1, &profile, (5.6, 0.0));
    add_sketch(&mut pd, 1, profile);
    add_sketch(
        &mut pd,
        2,
        sketch(
            XZ,
            &[(150, 0.0, 0.0), (151, 0.0, 40.0)],
            vec![(
                152,
                SketchEntity::Line {
                    start: id(150),
                    end: id(151),
                },
            )],
        ),
    );
    add(
        &mut pd,
        3,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: id(1),
            regions,
            path_sketch: id(2),
            path: vec![id(152)],
            chain: true,
            mode: ExtrudeMode::Add,
            start_on_profile: false,
            ..Sweep::default()
        }),
    );
    add_sketch(
        &mut pd,
        4,
        circle(YZ.with_offset(-20.0), 200, (0.0, 20.0), 2.0),
    );
    add(
        &mut pd,
        5,
        extrude(4, 40.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("swept ring cross hole", pd));

    let mut pd = PersistentData::default();
    add_sketch(&mut pd, 1, lens(XY, 100, (0.0, 0.0)));
    add_sketch(&mut pd, 2, lens(XY.with_offset(20.0), 150, (0.0, 0.0)));
    add(
        &mut pd,
        3,
        ModelingOperation::Loft(Loft {
            sections: vec![id(1), id(2)],
            mode: ExtrudeMode::Add,
            ..Loft::default()
        }),
    );
    add_sketch(
        &mut pd,
        4,
        circle(XZ.with_offset(-10.0), 200, (0.0, 10.0), 1.0),
    );
    add(
        &mut pd,
        5,
        extrude(4, 20.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("lofted lens cross hole", pd));

    let mut pd = PersistentData::default();
    add_sketch(&mut pd, 1, lens(XY, 100, (0.0, 0.0)));
    add_sketch(&mut pd, 2, lens(XY.with_offset(20.0), 150, (0.0, 0.0)));
    add(
        &mut pd,
        3,
        ModelingOperation::Loft(Loft {
            sections: vec![id(1), id(2)],
            mode: ExtrudeMode::Add,
            ..Loft::default()
        }),
    );
    add_sketch(
        &mut pd,
        4,
        rect(XY.with_offset(-5.0), 200, (-0.3, -10.0), (0.3, 10.0)),
    );
    add(
        &mut pd,
        5,
        extrude(4, 30.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("lofted lens split through its spines", pd));

    let mut pd = PersistentData::default();
    add_sketch(&mut pd, 1, lens(XY, 100, (0.0, 0.0)));
    add_sketch(
        &mut pd,
        2,
        circle(XY.with_offset(20.0), 150, (0.0, 0.0), 5.0),
    );
    add(
        &mut pd,
        3,
        ModelingOperation::Loft(Loft {
            sections: vec![id(1), id(2)],
            mode: ExtrudeMode::Add,
            ..Loft::default()
        }),
    );
    add_sketch(
        &mut pd,
        4,
        rect(XY.with_offset(-5.0), 200, (-10.0, -0.3), (10.0, 0.3)),
    );
    add(
        &mut pd,
        5,
        extrude(4, 30.0, ExtrudeMode::Subtract, RegionSelection::All),
    );
    cases.push(("lens lofted into a circle split across", pd));

    cases
}
