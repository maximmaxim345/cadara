//! Sketches that two people changed apart come out of the walk with the positions recorded
//! natively in `data/merged_sketches.txt`, to the last bit on every platform and on the web
//! (`docs/specs/saved-format.md` section 8).
//!
//! A line is a point: which writer held the higher key, the case, the point's place in the
//! sketch and the bits of its x and y. A native run with `CADARA_RECORD=1` writes the file and
//! then fails, so a recording run never passes.

#[path = "../../modules/tests/common/peers.rs"]
mod peers;

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
};
use modeling_module::operation::sketch_fillet::CornerSize;
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use peers::{
    both_orders, bracket_of, commit_all, corner_of, hexagon, plain_rectangle, point, sketch_edit,
    sync, take_control, Draws, POLYGON, SKETCH,
};
use std::fmt::Write;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

fn distance(id: u128, a: u128, b: u128, value: f64) -> Vec<SketchChange> {
    vec![SketchChange::AddConstraint {
        id: Uuid::from_u128(id),
        constraint: SketchConstraint::Distance {
            a: point(a),
            b: point(b),
            value,
            axis: DistanceAxis::Aligned,
        },
    }]
}

fn solved(out: &mut String, case: &str, made: &[SketchChange], does: [Draws; 2]) {
    let reg = modules::registry();
    let mut base = bracket_of(&reg, plain_rectangle());
    commit_all(&mut base, &reg, made.iter().cloned().map(sketch_edit));
    let mut higher = ["robin", "alex"].iter();
    both_orders(&base, &reg, |mut alex, mut robin| {
        for (peer, does) in [&mut alex, &mut robin].into_iter().zip(does) {
            let changes = does(&peer.sketch(&reg));
            commit_all(peer, &reg, changes.into_iter().map(sketch_edit));
        }
        sync(&mut [&mut alex, &mut robin], &reg);
        let data = alex.data(&reg);
        assert!(data.steps()[0].merged);
        let model = data.build();
        assert!(model.errors.iter().all(|error| error.step != SKETCH));
        let (_, sketch) = &model.sketches[0];
        let higher = higher.next().expect("both orders ran");
        for (place, (_, point)) in sketch.points.iter().enumerate() {
            let (x, y) = (point.pos.x.to_bits(), point.pos.y.to_bits());
            writeln!(out, "{higher} {case} {place} {x:016x} {y:016x}").expect("a string takes it");
        }
    });
}

#[wasm_bindgen_test(unsupported = test)]
fn merged_sketches_solve_to_the_recorded_bits() {
    wasm_libc::init();
    let mut out = String::new();
    let drag = |_: &Sketch| {
        vec![SketchChange::MovePoint {
            id: polygon_part(POLYGON, PolygonPart::Corner(0)),
            pos: Point2D::new(97.0, 21.0),
        }]
    };
    solved(&mut out, "polygon", &hexagon(), [&take_control, &drag]);
    solved(
        &mut out,
        "distances",
        &distance(130, 0, 1, 40.0),
        [&|_| distance(131, 1, 2, 31.0), &|_| {
            distance(132, 0, 2, 57.0)
        }],
    );
    solved(
        &mut out,
        "fillet",
        &[],
        [
            &|sketch| corner_of(sketch, point(2), CornerSize::Radius(4.0)),
            &|_| distance(131, 1, 2, 31.0),
        ],
    );
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/merged_sketches.txt"
        );
        std::fs::write(path, out).expect("the record is writable");
        panic!("Wrote merged_sketches.txt, run again without CADARA_RECORD to check it.");
    }
    assert_eq!(out, include_str!("data/merged_sketches.txt"));
}
