//! Sketches of crossing splines draw the same curves and regions natively and on the web, bit
//! for bit: a region saved in one is found again in the other by its key and probe.
//!
//! `data/free-curves.json` holds the numbers as recorded, each as the hexadecimal of its bits.
//! A native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test free_curves`) writes them and then
//! fails, so a recording run never passes.

use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_solve::{converged_moves, solve_drag};
use modeling_module::operation::sketch_spline::{add_point_changes, SplinePoint};
use modeling_module::operation::Operation;
use modeling_module::profile::build_profile;
use serde_json::{Map, Value};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const RECORD: &str = include_str!("data/free-curves.json");

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A closed spline with an arm, an open one crossing it and an arc and a line across both.
fn crossing() -> Sketch {
    let mut sketch = Sketch::default();
    let point = |n: u128, x: f64, y: f64| {
        let pos = Point2D::new(x, y);
        (id(n), SketchPoint { pos, fixed: false })
    };
    let outline = [
        (0.3, 0.7),
        (17.9, -6.1),
        (33.3, 2.9),
        (29.1, 21.7),
        (11.3, 26.9),
        (-5.7, 14.3),
    ];
    let wave = [
        (-12.1, 9.7),
        (4.7, 18.9),
        (15.1, 3.3),
        (24.7, 17.1),
        (41.9, 8.3),
    ];
    let mut place = |from: u128, points: &[(f64, f64)]| -> Vec<SplinePoint> {
        (from..)
            .zip(points)
            .map(|(n, (x, y))| {
                sketch.points.push(point(n, *x, *y));
                SplinePoint::new(id(n))
            })
            .collect()
    };
    let mut closed = place(1, &outline);
    let open = place(11, &wave);
    place(
        21,
        &[(36.1, 24.3), (20.9, 25.1), (13.7, -9.3), (31.7, 28.1)],
    );
    closed[2].handle = Some(id(21));
    closed[2].back = Some(8.3);
    sketch.entities = vec![
        (
            id(0x51),
            SketchEntity::Spline {
                through: closed,
                closed: true,
            },
        ),
        (
            id(0x52),
            SketchEntity::Spline {
                through: open,
                closed: false,
            },
        ),
        (
            id(0x53),
            SketchEntity::Line {
                start: id(23),
                end: id(24),
            },
        ),
        (
            id(0x54),
            SketchEntity::Arc {
                center: id(22),
                start: id(11),
                end: id(15),
            },
        ),
    ];
    sketch
}

/// Two closed splines without arms that cross each other four times.
fn rounds() -> Sketch {
    let outline = [
        (20.3, 0.7),
        (9.1, 17.9),
        (-10.7, 16.3),
        (-19.9, -1.3),
        (-8.9, -18.1),
        (11.3, -16.7),
    ];
    let flat = [
        (27.1, 9.7),
        (3.7, 15.1),
        (-20.9, 4.1),
        (-26.3, -8.3),
        (-2.9, -14.3),
        (21.1, -5.3),
    ];
    let mut sketch = Sketch::default();
    for (curve, first, outline) in [(0x51, 1, outline), (0x52, 11, flat)] {
        let mut through = vec![];
        for (n, (x, y)) in (first..).zip(outline) {
            let pos = Point2D::new(x, y);
            sketch
                .points
                .push((id(n), SketchPoint { pos, fixed: false }));
            through.push(SplinePoint::new(id(n)));
        }
        let closed = true;
        let spline = SketchEntity::Spline { through, closed };
        sketch.entities.push((id(curve), spline));
    }
    sketch
}

/// The crossing splines after someone pulled the arm in the middle of the open one and typed the length of a line between two of its points.
fn pulled_and_solved() -> Sketch {
    let mut sketch = crossing();
    let changes = [
        SketchChange::AddPoint {
            id: id(25),
            point: SketchPoint {
                pos: Point2D::new(19.3, 5.9),
                fixed: false,
            },
        },
        SketchChange::SetSplineHandle {
            entity: id(0x52),
            point: id(13),
            handle: Some(id(25)),
            back: Some(6.7),
        },
        SketchChange::AddConstraint {
            id: id(200),
            constraint: SketchConstraint::Distance {
                a: id(12),
                b: id(13),
                value: 21.3,
                axis: DistanceAxis::Aligned,
            },
        },
    ];
    for change in changes {
        sketch.apply_change(change);
    }
    let moves = converged_moves(&sketch);
    assert!(!moves.is_empty(), "the typed length moves the sketch");
    for change in moves {
        sketch.apply_change(change);
    }
    sketch
}

/// What the test compares, as the hexadecimal of the bits of each number.
fn numbers() -> Map<String, Value> {
    wasm_libc::init();
    let bits = |points: Vec<Point2D>| -> Value {
        points
            .into_iter()
            .map(|p| format!("{:016x} {:016x}", p.x.to_bits(), p.y.to_bits()))
            .collect()
    };
    let mut out = Map::new();
    let mut sketch = crossing();
    let mut record = |name: &str, sketch: &Sketch| {
        let curves = [0x51, 0x52]
            .into_iter()
            .filter_map(|curve| Chain::of_spline(sketch, id(curve)))
            .flat_map(|chain| chain.pieces().to_vec())
            .flat_map(|piece| piece.control)
            .collect();
        let profile = build_profile(id(1), sketch);
        let regions: Value = profile
            .regions
            .iter()
            .map(|region| {
                let around: Vec<String> = region
                    .key
                    .boundary
                    .iter()
                    .map(|key| format!("{key:?}"))
                    .collect();
                format!(
                    "{:016x} {:016x} {}",
                    region.probe.x.to_bits(),
                    region.probe.y.to_bits(),
                    around.join(" ")
                )
            })
            .collect();
        let made = profile.regions.len();
        assert!(made > 3, "{name}: the splines cross, {made} regions");
        out.insert(
            name.to_owned(),
            serde_json::json!({ "curves": bits(curves), "regions": regions }),
        );
    };
    record("drawn", &sketch);

    let mut next = 100;
    let added = add_point_changes(&sketch, id(0x52), 1.37, || {
        next += 1;
        id(next)
    });
    for change in added.expect("the spline takes a point") {
        sketch.apply_change(change);
    }
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(200),
        constraint: SketchConstraint::Horizontal { line: id(21) },
    });
    let moved = solve_drag(&sketch, id(3), Point2D::new(35.9, 5.3), &[], &[])
        .expect("the dragged sketch solves");
    for (id, pos) in moved.positions {
        sketch.apply_change(SketchChange::MovePoint { id, pos });
    }
    record("dragged", &sketch);

    let mut sketch = rounds();
    record("closed", &sketch);
    // An arm stored without the length of its other side.
    sketch.apply_change(SketchChange::AddPoint {
        id: id(21),
        point: SketchPoint {
            pos: Point2D::new(-4.1, 21.7),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::SetSplineHandle {
        entity: id(0x51),
        point: id(3),
        handle: Some(id(21)),
        back: None,
    });
    record("one length", &sketch);
    record("solved", &pulled_and_solved());
    out
}

#[test]
#[wasm_bindgen_test]
fn splines_and_their_regions_come_out_as_recorded() {
    let now = Value::Object(numbers());
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/free-curves.json");
        let text = serde_json::to_string_pretty(&now).expect("the numbers serialize");
        std::fs::write(path, text + "\n").expect("the record is writable");
        panic!("wrote {path}, run the test again without CADARA_RECORD");
    }
    let recorded: Value = serde_json::from_str(RECORD).expect("the record is JSON");
    assert_eq!(now, recorded);
}
