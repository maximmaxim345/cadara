//! What ordinary edits of a sketch do to a region picked before them, as a new and as a saved pick.
//!
//! `data/region_edits.txt` records the area each builds beside the one the user means, with `!` where the
//! step warns and `lost` where it asks to pick again. `CADARA_RECORD=1` writes it and then fails, so a
//! recording run never passes. New shapes inside a pick fill (`docs/specs/naming.md` section 12).

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::X_AXIS;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane,
};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::PersistentData;
use std::f64::consts::{PI, TAU};
use std::fmt::Write;
use uuid::Uuid;

mod common;
use common::picks::{
    draw_line, edit_sketch, lost, model_with_selected_region, pt, saved_before, DEPTH, SKETCH_STEP,
};
use common::rect_sketch;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn sketch(pd: &PersistentData) -> Sketch {
    let step = pd.steps().iter().find(|s| s.id == id(SKETCH_STEP)).unwrap();
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        panic!("a sketch");
    };
    sketch.clone()
}

fn apply(pd: &mut PersistentData, changes: Vec<SketchChange>) {
    for change in changes {
        edit_sketch(pd, change);
    }
}

fn new_ids(from: u128) -> impl FnMut() -> Uuid {
    let mut next = from;
    move || {
        next += 1;
        id(next)
    }
}

fn delete(pd: &mut PersistentData, entity: u128) {
    edit_sketch(pd, SketchChange::DeleteEntity { id: id(entity) });
}

fn move_to(pd: &mut PersistentData, point: u128, x: f64, y: f64) {
    let pos = Point2D::new(x, y);
    edit_sketch(pd, SketchChange::MovePoint { id: id(point), pos });
}

fn trim(pd: &mut PersistentData, entity: u128, x: f64, y: f64) {
    let ids = new_ids(3000 + 100 * entity);
    let changes = trim_changes(&sketch(pd), id(entity), Point2D::new(x, y), ids);
    apply(pd, changes.expect("there is a piece to trim"));
}

/// Lines `n + 2` with ends `n` and `n + 1`.
fn line(pd: &mut PersistentData, n: u128, from: (f64, f64), to: (f64, f64)) {
    draw_line(pd, n, from, to);
}

fn circle(pd: &mut PersistentData, n: u128, at: (f64, f64), radius: f64) {
    let point = pt(at.0, at.1);
    edit_sketch(pd, SketchChange::AddPoint { id: id(n), point });
    let entity = SketchEntity::Circle {
        center: id(n),
        radius,
    };
    edit_sketch(
        pd,
        SketchChange::AddEntity {
            id: id(n + 10),
            entity,
        },
    );
}

fn corner(pd: &mut PersistentData, points: &[u128], size: CornerSize) {
    let sketch = sketch(pd);
    let corners: Vec<_> = points
        .iter()
        .map(|p| sketch.corner_at(id(*p)).unwrap())
        .collect();
    let changes = fillet_changes(&sketch, id(0xf111e7), &corners, size).unwrap();
    apply(pd, changes);
}

fn mirror(pd: &mut PersistentData, sources: &[u128], x: f64) {
    line(pd, 600, (x, -4.0), (x, 14.0));
    edit_sketch(
        pd,
        SketchChange::SetConstruction {
            id: id(602),
            construction: true,
        },
    );
    let pattern = SketchPattern {
        sources: sources.iter().map(|s| id(*s)).collect(),
        kind: PatternKind::Mirror { axis: id(602) },
    };
    edit_sketch(
        pd,
        SketchChange::SetPattern {
            id: id(610),
            pattern,
        },
    );
}

/// Puts the drawn rectangle's corners, points 101 to 104, at `min` and `max`.
fn place(pd: &mut PersistentData, min: (f64, f64), max: (f64, f64)) {
    for (point, (x, y)) in (101..).zip([min, (max.0, min.1), max, (min.0, max.1)]) {
        move_to(pd, point, x, y);
    }
}

fn shift(pd: &mut PersistentData, dx: f64, dy: f64) {
    for (point, p) in sketch(pd).points {
        if point >= id(101) && point != id(602) && !(id(901)..=id(904)).contains(&point) {
            edit_sketch(
                pd,
                SketchChange::MovePoint {
                    id: point,
                    pos: Point2D::new(p.pos.x + dx, p.pos.y + dy),
                },
            );
        }
    }
}

fn trim_right(pd: &mut PersistentData, x: f64) {
    line(pd, 500, (x, 3.0), (x, 7.0));
    trim(pd, 111, 6.9, 3.0);
    trim(pd, 113, 6.9, 7.0);
    delete(pd, 112);
}

fn trim_left(pd: &mut PersistentData, x: f64) {
    line(pd, 500, (x, 3.0), (x, 7.0));
    trim(pd, 111, 3.1, 3.0);
    trim(pd, 113, 3.1, 7.0);
    delete(pd, 114);
}

fn cut_corner(pd: &mut PersistentData) {
    line(pd, 500, (3.0, 5.0), (5.0, 3.0));
    trim(pd, 111, 3.1, 3.0);
    trim(pd, 114, 3.0, 3.1);
}

fn cross(pd: &mut PersistentData) {
    line(pd, 520, (5.5, -5.0), (5.5, 15.0));
    line(pd, 530, (-5.0, 5.5), (15.0, 5.5));
}

type Edit = (&'static str, f64, f64, fn(&mut PersistentData));

/// An edit after which the whole shape lies on the plate, if there is one.
const fn on(name: &'static str, area: f64, edit: fn(&mut PersistentData)) -> Edit {
    (name, area, area, edit)
}

const ROUND: CornerSize = CornerSize::Radius(1.0);

/// Edits of the 4 x 4 rectangle at (3, 3), its area after them and how much of that lies on the plate.
fn rectangle_edits() -> Vec<Edit> {
    let round = 1.0 - PI / 4.0;
    vec![
        on("fillet a corner", 16.0 - round, |pd| {
            corner(pd, &[101], ROUND)
        }),
        on("fillet all corners", 16.0 - 4.0 * round, |pd| {
            corner(pd, &[101, 102, 103, 104], ROUND)
        }),
        on("chamfer a corner", 15.5, |pd| {
            corner(pd, &[101], CornerSize::Equal(1.0))
        }),
        on("trim a corner off", 14.0, cut_corner),
        on("trim a small part off", 12.0, |pd| trim_right(pd, 6.0)),
        on("trim the picked point off", 4.0, |pd| trim_left(pd, 6.0)),
        on("line across", 16.0, |pd| {
            line(pd, 500, (5.0, -5.0), (5.0, 15.0))
        }),
        on("two lines across", 16.0, cross),
        on("line across a corner", 16.0, |pd| {
            line(pd, 500, (2.0, 6.0), (6.0, 2.0))
        }),
        on("circle inside", 16.0, |pd| circle(pd, 500, (5.0, 5.0), 1.0)),
        on("circle over a side", 16.0, |pd| {
            circle(pd, 500, (7.0, 5.0), 1.0)
        }),
        on("move a little", 16.0, |pd| shift(pd, 0.3, 0.3)),
        on("move elsewhere", 16.0, |pd| shift(pd, 2.5, 2.5)),
        on("move to the edge", 16.0, |pd| shift(pd, 3.0, 0.0)),
        ("move over the edge", 16.0, 8.0, |pd| shift(pd, -5.0, 0.0)),
        ("move over a corner", 16.0, 4.0, |pd| shift(pd, 5.0, 5.0)),
        ("resize over the edge", 36.0, 28.0, |pd| {
            place(pd, (3.0, 3.0), (12.0, 7.0))
        }),
        on("resize away from the point", 4.0, |pd| {
            place(pd, (5.0, 5.0), (7.0, 7.0))
        }),
        on("delete a side", 0.0, |pd| delete(pd, 112)),
        on("draw a side again", 16.0, |pd| {
            delete(pd, 112);
            let entity = SketchEntity::Line {
                start: id(102),
                end: id(103),
            };
            edit_sketch(
                pd,
                SketchChange::AddEntity {
                    id: id(700),
                    entity,
                },
            );
        }),
        on("draw all sides again", 16.0, |pd| {
            for side in 0..4 {
                delete(pd, 111 + side);
                let (start, end) = (id(101 + side), id(101 + (side + 1) % 4));
                let entity = SketchEntity::Line { start, end };
                edit_sketch(
                    pd,
                    SketchChange::AddEntity {
                        id: id(700 + side),
                        entity,
                    },
                );
            }
        }),
        on("mirror beside it", 16.0, |pd| {
            mirror(pd, &[111, 112, 113, 114], 7.25)
        }),
        on("mirror over it", 16.0, |pd| {
            mirror(pd, &[111, 112, 113, 114], 6.5)
        }),
        on("fillet, move elsewhere", 16.0 - round, |pd| {
            corner(pd, &[101], ROUND);
            shift(pd, 2.5, 2.5);
        }),
        ("fillet, move over the edge", 16.0 - round, 8.0, |pd| {
            corner(pd, &[101], ROUND);
            shift(pd, -5.0, 0.0);
        }),
        on("fillet, line across", 16.0 - round, |pd| {
            corner(pd, &[101], ROUND);
            line(pd, 500, (5.0, -5.0), (5.0, 15.0));
        }),
        on("trim a corner off, two lines across", 14.0, |pd| {
            cut_corner(pd);
            cross(pd);
        }),
        on("trim a part off, line across", 12.0, |pd| {
            trim_right(pd, 6.0);
            line(pd, 520, (-5.0, 5.0), (15.0, 5.0));
        }),
        on("move elsewhere, line across", 16.0, |pd| {
            shift(pd, 2.5, 2.5);
            line(pd, 500, (7.0, 5.5), (7.0, 9.5));
        }),
        ("move over the edge, line across", 16.0, 8.0, |pd| {
            shift(pd, -5.0, 0.0);
            line(pd, 500, (-5.0, 5.0), (15.0, 5.0));
        }),
    ]
}

fn chord(pd: &mut PersistentData, x: f64) {
    let half = (4.0 - (x - 5.0).powi(2)).sqrt();
    line(pd, 500, (x, 5.0 - half), (x, 5.0 + half));
}

/// The area of a disc of radius 2 beyond a line at `x` from its center.
fn beyond(x: f64) -> f64 {
    4.0f64.mul_add((x / 2.0).acos(), -(x * (4.0 - x * x).sqrt()))
}

/// Edits of the circle of radius 2 around (5, 5).
fn circle_edits() -> Vec<Edit> {
    let whole = 4.0 * PI;
    vec![
        on("trim a small part off", whole - beyond(1.0), |pd| {
            chord(pd, 6.0);
            trim(pd, 211, 7.0, 5.0);
        }),
        on("trim the picked point off", beyond(1.0), |pd| {
            chord(pd, 6.0);
            trim(pd, 211, 3.0, 5.0);
        }),
        on("line across", whole, |pd| {
            line(pd, 500, (5.5, -5.0), (5.5, 15.0))
        }),
        on("two lines across", whole, cross),
        on("circle inside", whole, |pd| {
            circle(pd, 500, (5.0, 5.0), 0.5)
        }),
        on("circle over it", whole, |pd| {
            circle(pd, 500, (7.0, 5.0), 1.0)
        }),
        on("move a little", whole, |pd| shift(pd, 0.3, 0.3)),
        on("move elsewhere", whole, |pd| shift(pd, 2.5, 2.5)),
        ("move over the edge", whole, beyond(1.0), |pd| {
            shift(pd, 6.0, 0.0)
        }),
        ("resize over the edges", 36.0 * PI, 100.0, |pd| {
            edit_sketch(
                pd,
                SketchChange::SetCircleRadius {
                    id: id(211),
                    radius: 6.0,
                },
            );
        }),
        on("resize small", 0.25 * PI, |pd| {
            edit_sketch(
                pd,
                SketchChange::SetCircleRadius {
                    id: id(211),
                    radius: 0.5,
                },
            );
        }),
        on("delete it", 0.0, |pd| delete(pd, 211)),
        on("draw it again", whole, |pd| {
            delete(pd, 211);
            circle(pd, 700, (5.0, 5.0), 2.0);
        }),
        on("mirror over it", whole, |pd| mirror(pd, &[211], 6.0)),
        on("trim, move elsewhere", whole - beyond(1.0), |pd| {
            chord(pd, 6.0);
            trim(pd, 211, 7.0, 5.0);
            shift(pd, 2.5, 2.5);
        }),
        on("line across, move elsewhere", whole, |pd| {
            shift(pd, 2.5, 2.5);
            line(pd, 500, (7.0, -5.0), (7.0, 15.0));
        }),
    ]
}

fn plate(ids: u128) -> Sketch {
    rect_sketch(SketchPlane::World(Plane::XY), ids, (0.0, 0.0), (10.0, 10.0))
}

fn with(mut sketch: Sketch, other: Sketch) -> Sketch {
    sketch.points.extend(other.points);
    sketch.entities.extend(other.entities);
    sketch
}

/// What the step builds as a new and as a saved pick.
fn built(pd: &PersistentData) -> [String; 2] {
    [pd.clone(), saved_before(pd)].map(|pd| {
        let built = pd.build();
        if lost(&built) {
            return "lost".into();
        }
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let warned = if built.warnings.is_empty() { "" } else { "!" };
        format!("{:.2}{warned}", built.shape.volume() / DEPTH)
    })
}

/// A line of the table, `meant` zero when the edit leaves nothing of the region.
fn row(table: &mut String, pick: &str, edit: &str, meant: f64, [new, saved]: [String; 2]) {
    let meant = if meant == 0.0 {
        "nothing".into()
    } else {
        format!("{meant:.2}")
    };
    writeln!(
        table,
        "{pick:<24} {edit:<36} {meant:>8} {new:>9} {saved:>9}"
    )
    .unwrap();
}

fn shapes(table: &mut String) {
    let rect = || rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0));
    let disc = || {
        let mut sketch = Sketch::default();
        sketch.points.push((id(201), pt(5.0, 5.0)));
        let entity = SketchEntity::Circle {
            center: id(201),
            radius: 2.0,
        };
        sketch.entities.push((id(211), entity));
        sketch
    };
    let (inside, around) = (Point2D::new(4.5, 4.7), Point2D::new(1.4, 1.2));
    for (drawn, edits, shape) in [
        (&rect as &dyn Fn() -> Sketch, rectangle_edits(), "rectangle"),
        (&disc, circle_edits(), "circle"),
    ] {
        for (edit, area, _, apply) in &edits {
            let mut pd = model_with_selected_region(drawn(), inside);
            apply(&mut pd);
            row(table, &format!("{shape} alone"), edit, *area, built(&pd));
        }
        for (pick, at) in [
            (format!("{shape} on a plate"), inside),
            (format!("plate around {shape}"), around),
        ] {
            for (edit, area, overlap, apply) in &edits {
                // The ids say which was drawn first, which names the pieces where they cross.
                let [first, last] = [1, 901].map(|ids| {
                    let mut pd = model_with_selected_region(with(plate(ids), drawn()), at);
                    apply(&mut pd);
                    built(&pd)
                });
                assert_eq!(first[0], last[0], "{pick}, {edit}");
                let meant = if at == inside { *area } else { 100.0 - overlap };
                row(table, &pick, edit, meant, first);
            }
        }
    }
}

fn rings_and_cells(table: &mut String) {
    // A washer, its hole over (5, 5) with radius 2 and its rim with radius 4.
    let washer = |on_plate: bool| {
        let mut sketch = if on_plate {
            plate(1)
        } else {
            Sketch::default()
        };
        for n in [201, 202] {
            sketch.points.push((id(n), pt(5.0, 5.0)));
        }
        for (n, center, radius) in [(211, 201, 2.0), (212, 202, 4.0)] {
            sketch.entities.push((
                id(n),
                SketchEntity::Circle {
                    center: id(center),
                    radius,
                },
            ));
        }
        sketch
    };
    let ring = 12.0 * PI;
    // The circles 3.5 apart cross 3.464 from the center of the rim, 0.036 short of the hole's.
    let x = 24.25f64 / 7.0;
    let half = (16.0 - x * x).sqrt();
    let lens =
        16.0 * (x / 4.0).acos() - x * half + 4.0 * ((3.5 - x) / 2.0).acos() - (3.5 - x) * half;
    let edits = [
        on("line across", ring, |pd| {
            line(pd, 500, (5.5, -5.0), (5.5, 15.0))
        }),
        // Of the hole, the parts beyond where the circles cross stay cut out.
        on("move the hole over the rim", 16.0 * PI - lens, |pd| {
            move_to(pd, 201, 8.5, 5.0)
        }),
        on("resize the hole", 7.0 * PI, |pd| {
            edit_sketch(
                pd,
                SketchChange::SetCircleRadius {
                    id: id(211),
                    radius: 3.0,
                },
            );
        }),
        on("draw the rim again", ring, |pd| {
            delete(pd, 212);
            circle(pd, 700, (5.0, 5.0), 4.0);
        }),
        on("draw the hole again", ring, |pd| {
            delete(pd, 211);
            circle(pd, 700, (5.0, 5.0), 2.0);
        }),
        on("delete the rim", 0.0, |pd| delete(pd, 212)),
        on("delete the hole", 16.0 * PI, |pd| delete(pd, 211)),
        on(
            "trim a part of the rim off",
            ring - 16.0 * 0.75f64.acos() + 3.0 * 7f64.sqrt(),
            |pd| {
                line(pd, 500, (8.0, 5.0 - 7f64.sqrt()), (8.0, 5.0 + 7f64.sqrt()));
                trim(pd, 212, 9.0, 5.0);
            },
        ),
    ];
    for on_plate in [false, true] {
        for (edit, wanted, _, apply) in &edits {
            let mut pd = model_with_selected_region(washer(on_plate), Point2D::new(2.2, 5.0));
            apply(&mut pd);
            row(
                table,
                if on_plate {
                    "washer on a plate"
                } else {
                    "washer alone"
                },
                edit,
                *wanted,
                built(&pd),
            );
        }
    }
    // The left of two cells sharing a wall, line 14 of the right one is its right side.
    let cells = || {
        let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0));
        let right = rect_sketch(SketchPlane::World(Plane::XY), 1, (7.0, 3.0), (12.0, 7.0));
        sketch.points.extend(right.points);
        sketch.entities.extend(right.entities);
        sketch.entities.retain(|(e, _)| *e != id(14));
        sketch
    };
    for (edit, area, _, apply) in rectangle_edits() {
        let mut pd = model_with_selected_region(cells(), Point2D::new(4.5, 4.7));
        apply(&mut pd);
        row(table, "left of two cells", edit, area, built(&pd));
    }
}

fn counted(pd: &mut PersistentData, count: u32) {
    let mut pattern = sketch(pd).pattern(id(610)).unwrap().clone();
    match &mut pattern.kind {
        PatternKind::Linear { first, .. } => first.count = count,
        PatternKind::Circular { count: c, .. } => *c = count,
        _ => panic!("a counted pattern"),
    }
    edit_sketch(
        pd,
        SketchChange::SetPattern {
            id: id(610),
            pattern,
        },
    );
}

fn patterns(table: &mut String) {
    let long = || rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (140.0, 40.0));
    let along = |count| PatternKind::Linear {
        first: PatternRow {
            direction: X_AXIS,
            count,
            spacing: 11.0,
        },
        second: None,
    };
    let around = |count| PatternKind::Circular {
        center: id(301),
        count,
        angle: TAU,
        spread: AngleSpread::Total,
    };
    let half = PI * 9.0 / 2.0;
    let mut disc = Sketch::default();
    disc.points.push((id(301), pt(0.0, 0.0)));
    disc.entities.push((
        id(311),
        SketchEntity::Circle {
            center: id(301),
            radius: 20.0,
        },
    ));
    // Where a circle of radius 2 around a point of the rim lies on the disc.
    let bite = {
        let (big, small) = ((1.0 - 4.0 / 800.0f64).acos(), 0.05f64.acos());
        400.0f64.mul_add(big, 4.0 * small) - 0.5 * (4.0f64 * 1596.0).sqrt()
    };
    for (pick, base, at, radius, kind, gone, probe) in [
        (
            "plate with notches",
            long(),
            (10.0, 0.0),
            3.0,
            along as fn(u32) -> PatternKind,
            half,
            (60.0, 20.0),
        ),
        (
            "plate with holes",
            long(),
            (10.0, 20.0),
            3.0,
            along,
            2.0 * half,
            (60.0, 30.0),
        ),
        (
            "disc with notches",
            disc,
            (20.0, 0.0),
            2.0,
            around,
            bite,
            (1.0, 1.0),
        ),
    ] {
        let whole = if pick.starts_with("disc") {
            400.0 * PI
        } else {
            5600.0
        };
        for (from, to) in [(8, 1), (11, 2), (10, 9), (12, 3), (6, 2), (2, 6), (3, 12)] {
            let mut sketch = base.clone();
            sketch.points.push((id(401), pt(at.0, at.1)));
            sketch.entities.push((
                id(411),
                SketchEntity::Circle {
                    center: id(401),
                    radius,
                },
            ));
            let pattern = SketchPattern {
                sources: vec![id(411)],
                kind: kind(from),
            };
            sketch.apply_change(SketchChange::SetPattern {
                id: id(610),
                pattern,
            });
            let mut pd = model_with_selected_region(sketch, Point2D::new(probe.0, probe.1));
            row(
                table,
                pick,
                &format!("{from} as picked"),
                whole - f64::from(from) * gone,
                built(&pd),
            );
            counted(&mut pd, to);
            row(
                table,
                pick,
                &format!("{from} to {to}"),
                whole - f64::from(to) * gone,
                built(&pd),
            );
        }
    }
    // Half of a part up to a line, which is then mirrored.
    for (edit, wanted, apply) in [
        ("mirror", 12.0, None::<bool>),
        ("mirror, line made construction", 24.0, Some(true)),
        ("mirror, line deleted", 0.0, Some(false)),
    ] {
        let sketch = rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (6.0, 7.0));
        let mut pd = model_with_selected_region(sketch, Point2D::new(4.4, 4.7));
        let kind = PatternKind::Mirror { axis: id(112) };
        let sources = vec![id(111), id(113), id(114)];
        let pattern = SketchPattern { sources, kind };
        edit_sketch(
            &mut pd,
            SketchChange::SetPattern {
                id: id(610),
                pattern,
            },
        );
        match apply {
            Some(true) => edit_sketch(
                &mut pd,
                SketchChange::SetConstruction {
                    id: id(112),
                    construction: true,
                },
            ),
            Some(false) => delete(&mut pd, 112),
            None => {}
        }
        row(table, "half of a part", edit, wanted, built(&pd));
    }
    let mut extended = model_with_selected_region(
        with(
            plate(1),
            rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0)),
        ),
        Point2D::new(4.5, 4.7),
    );
    let changes = extend_changes(&sketch(&extended), id(111), id(102)).expect("the plate stops it");
    apply(&mut extended, changes);
    // The corner moves along, so the side after it slants.
    row(
        table,
        "rectangle on a plate",
        "extend a side",
        22.0,
        built(&extended),
    );
}

#[test]
fn an_edited_region_builds_as_recorded() {
    let mut table = String::new();
    row(
        &mut table,
        "picked",
        "edit",
        0.0,
        ["new".into(), "saved".into()],
    );
    table = table.replace("nothing", "  meant");
    shapes(&mut table);
    rings_and_cells(&mut table);
    patterns(&mut table);
    if std::env::var("CADARA_RECORD").is_ok_and(|v| v == "1") {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/region_edits.txt"),
            &table,
        )
        .unwrap();
        panic!("recorded");
    }
    for (now, recorded) in table
        .lines()
        .zip(include_str!("data/region_edits.txt").lines())
    {
        assert_eq!(now, recorded);
    }
    assert_eq!(table, include_str!("data/region_edits.txt"));
}
