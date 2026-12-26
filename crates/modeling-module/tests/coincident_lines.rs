//! A region bounded by lines drawn on top of other lines. The two of a pair
//! differ in their last bits, so rounding decides whether they also cross
//! somewhere along the way, and a region picked under one rounding has to be
//! found again under another.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const DEPTH: f64 = 0.5;

/// How far the long lines climb per unit off the lines drawn on them, and where along the rib's 0.8 the two cross, as solved and projected positions leave them.
const NOISE: [(f64, f64); 7] = [
    (0.0, 0.0),
    (1e-14, 0.4),
    (1e-13, 0.4),
    (-1e-13, 0.4),
    (1e-13, 0.794),
    (-1e-13, 0.006),
    (3e-11, 0.2),
];

fn line(sketch: &mut Sketch, id: u128, from: (f64, f64), to: (f64, f64)) {
    for (point, (x, y)) in [(id + 1, from), (id + 2, to)] {
        let pos = Point2D::new(x, y);
        sketch
            .points
            .push((Uuid::from_u128(point), SketchPoint { pos, fixed: false }));
    }
    let entity = SketchEntity::Line {
        start: Uuid::from_u128(id + 1),
        end: Uuid::from_u128(id + 2),
    };
    sketch.entities.push((Uuid::from_u128(id), entity));
}

/// Which way the long lines and the drawn ones run and which have the smaller ids, which decides the one a pair is named by.
#[derive(Debug, Clone, Copy)]
struct Layout {
    long_reversed: bool,
    drawn_reversed: bool,
    drawn_first: bool,
}

fn layouts() -> impl Iterator<Item = Layout> {
    (0..8).map(|bits| Layout {
        long_reversed: bits & 1 != 0,
        drawn_reversed: bits & 2 != 0,
        drawn_first: bits & 4 != 0,
    })
}

/// Left and right end of a rib between the long walls, and of an outline drawn over all four walls.
const DRAWN: [(f64, f64); 2] = [(0.0, 0.8), (-39.0, 39.0)];

/// The inner outline of a box, its long edges off by `noise`, inside its outer one.
fn walls(layout: Layout, (slope, crossing): (f64, f64)) -> Sketch {
    let [left, right] = [-39.0, 39.0].map(|x| slope * (x - crossing));
    let mut sketch = Sketch::default();
    let base = if layout.drawn_first { 500 } else { 100 };
    let mut long = |id, a: (f64, f64), b: (f64, f64)| {
        let (a, b) = if layout.long_reversed { (b, a) } else { (a, b) };
        line(&mut sketch, base + id, a, b);
    };
    long(0, (-39.0, -28.0 + left), (39.0, -28.0 + right));
    long(10, (39.0, 28.0 + right), (-39.0, 28.0 + left));
    long(20, (39.0, -28.0 + right), (39.0, 28.0 + right));
    long(30, (-39.0, 28.0 + left), (-39.0, -28.0 + left));
    for (i, (a, b)) in [
        ((-41.0, -30.0), (41.0, -30.0)),
        ((41.0, -30.0), (41.0, 30.0)),
        ((41.0, 30.0), (-41.0, 30.0)),
        ((-41.0, 30.0), (-41.0, -30.0)),
    ]
    .into_iter()
    .enumerate()
    {
        line(&mut sketch, base + 40 + 10 * i as u128, a, b);
    }
    sketch
}

/// Draws a rectangle from one long wall to the other.
fn draw(sketch: &mut Sketch, layout: Layout, (left, right): (f64, f64)) {
    let corners = [(left, -28.0), (right, -28.0), (right, 28.0), (left, 28.0)];
    let base = if layout.drawn_first { 100 } else { 500 };
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let (a, b) = if layout.drawn_reversed {
            (b, a)
        } else {
            (a, b)
        };
        line(sketch, base + 10 * i as u128, a, b);
    }
}

fn pick(sketch: &Sketch) -> RegionRef {
    let probe = Point2D::new(0.4, 14.0);
    let profile = build_profile(Uuid::from_u128(SKETCH), sketch);
    let region = profile.region_containing(probe).expect("the rib is closed");
    RegionRef::new(region.key.clone(), probe)
}

/// `region` as picked now and as a project saved before `RegionRef::must_keep_half` holds it.
fn new_and_saved_before(region: &RegionRef) -> [RegionRef; 2] {
    [true, false].map(|must_keep_half| RegionRef {
        must_keep_half,
        ..region.clone()
    })
}

fn extrude(sketch: Sketch, region: RegionRef) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: DEPTH },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::Regions(vec![region]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    pd.build()
}

/// Runs `check` with the build of a region drawn over the walls under one rounding and picked under another, or before the walls were there, and the volume it should have. `edit` changes the sketch after the pick.
fn for_every_rounding(
    edit: impl Fn(&mut Sketch),
    check: impl Fn(&RegionRef, &BuiltModel, f64, &str),
) {
    for (layout, drawn) in layouts().flat_map(|l| DRAWN.map(|drawn| (l, drawn))) {
        let sketches = NOISE.map(|noise| {
            let mut sketch = walls(layout, noise);
            draw(&mut sketch, layout, drawn);
            sketch
        });
        let mut alone = Sketch::default();
        draw(&mut alone, layout, drawn);
        let picks: Vec<RegionRef> = std::iter::once(&alone).chain(&sketches).map(pick).collect();
        for (now, sketch) in sketches.iter().enumerate() {
            let mut sketch = sketch.clone();
            edit(&mut sketch);
            for (then, region) in picks.iter().enumerate() {
                for region in new_and_saved_before(region) {
                    let new = region.must_keep_half;
                    let built = extrude(sketch.clone(), region.clone());
                    let volume = (drawn.1 - drawn.0) * 56.0 * DEPTH;
                    let case =
                        format!("{layout:?}, {drawn:?}, pick {then} in noise {now}, new: {new}");
                    check(&region, &built, volume, &case);
                }
            }
        }
    }
}

#[test]
fn a_region_drawn_over_lines_builds_alike_without_a_warning_under_every_rounding() {
    let as_picked = |_: &mut Sketch| {};
    for_every_rounding(as_picked, |_, built, volume, case| {
        assert_eq!(built.errors, [], "{case}");
        assert_eq!(built.warnings.len(), 0, "{case}: {:?}", built.warnings);
        let found = built.shape.volume();
        assert!((found - volume).abs() < 1e-6, "{case}: {found}");
    });
}

#[test]
fn a_region_picked_under_one_rounding_and_cut_in_two_under_another_never_changes_in_silence() {
    let cut = |sketch: &mut Sketch| line(sketch, 900, (-1.0, 5.0), (90.0, 5.0));
    for_every_rounding(cut, |region, built, volume, case| {
        assert_eq!(built.errors, [], "{case}");
        let found = built.shape.volume();
        // A saved pick may still build the floor around the rib.
        assert!(
            !region.must_keep_half || found < volume + 1e-6,
            "{case}: {found}"
        );
        let whole = (found - volume).abs() < 1e-6;
        assert!(whole || built.warnings.len() == 1, "{case}: {found}");
    });
}

#[test]
fn a_region_drawn_over_lines_and_then_cut_in_two_warns() {
    for (layout, noise) in layouts().flat_map(|l| NOISE.map(|noise| (l, noise))) {
        let mut sketch = walls(layout, noise);
        draw(&mut sketch, layout, DRAWN[0]);
        let picked = pick(&sketch);
        line(&mut sketch, 900, (-1.0, 5.0), (2.0, 5.0));
        for region in new_and_saved_before(&picked) {
            let built = extrude(sketch.clone(), region);
            assert_eq!(built.errors, [], "{layout:?}, {noise:?}");
            assert_eq!(built.warnings.len(), 1, "{layout:?}, {noise:?}");
        }
    }
}

/// A rib with a step in its right side, drawn between the long walls. While `open` its sides end short of them.
fn draw_stepped(sketch: &mut Sketch, layout: Layout, open: bool) {
    let y = if open { 20.0 } else { 28.0 };
    let base = if layout.drawn_first { 100 } else { 500 };
    let lines = [
        ((0.0, -28.0), (0.8, -28.0)),
        ((0.8, -y), (0.8, 0.0)),
        ((0.8, 0.0), (1.2, 0.0)),
        ((1.2, 0.0), (1.2, y)),
        ((1.2, 28.0), (0.0, 28.0)),
        ((0.0, y), (0.0, -y)),
    ];
    for (i, (a, b)) in lines.into_iter().enumerate() {
        let (a, b) = if layout.drawn_reversed {
            (b, a)
        } else {
            (a, b)
        };
        line(sketch, base + 10 * i as u128, a, b);
    }
}

#[test]
fn a_rib_whose_sides_moved_off_the_walls_never_raises_the_floor_around_it() {
    for (layout, noise) in layouts().flat_map(|l| NOISE.map(|noise| (l, noise))) {
        let [closed, open] = [false, true].map(|open| {
            let mut sketch = walls(layout, noise);
            draw_stepped(&mut sketch, layout, open);
            sketch
        });
        let [new, saved] = new_and_saved_before(&pick(&closed));
        assert!(new.boundary.len() >= 6, "{layout:?}, {noise:?}");
        let built = extrude(open.clone(), new);
        assert_eq!(built.errors.len(), 1, "{layout:?}, {noise:?}");
        assert_eq!(built.shape.solids().len(), 0, "{layout:?}, {noise:?}");
        let built = extrude(open, saved);
        assert_eq!(built.errors, [], "{layout:?}, {noise:?}");
        assert_eq!(built.warnings.len(), 1, "{layout:?}, {noise:?}");
    }
}
