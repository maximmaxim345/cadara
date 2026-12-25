//! The one region a new Extrude, Revolve or Sweep picks by itself, in a sketch whose projected
//! edges cut it, when the step opens and after the model below it changed.

mod common;
use common::{add, rect_sketch};
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint, X_AXIS,
};
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::profile::RegionRef;
use modeling_module::session_data::{SessionChange, SessionData};
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use std::f64::consts::PI;
use uuid::Uuid;

/// The block's sketch, a 40 x 25 mm rectangle from the origin with corners from 1000 and lines
/// from 1010, bottom, right, top and left, and the rim of a hole.
const BASE: u128 = 1;
const BLOCK: u128 = 2;
/// The sketch the new step reads.
const SKETCH: u128 = 3;
const STEP: u128 = 4;
const HOLE: u128 = 1021;
const HOLE_CENTER: u128 = 1020;
const BOTTOM: u128 = 1010;
const RIGHT: u128 = 1011;
const TOP: u128 = 1012;
const LEFT: u128 = 1013;
const CIRCLE: u128 = 3101;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn push_point(sketch: &mut Sketch, n: u128, (x, y): (f64, f64)) {
    sketch.points.push((
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    ));
}

/// Draws circle `n` around the new point `n - 1`.
fn push_circle(sketch: &mut Sketch, n: u128, center: (f64, f64), radius: f64) {
    push_point(sketch, n - 1, center);
    sketch.entities.push((
        id(n),
        SketchEntity::Circle {
            center: id(n - 1),
            radius,
        },
    ));
}

/// Draws lines `n + 10` onwards through the new points `n` onwards.
fn push_lines(sketch: &mut Sketch, n: u128, corners: &[(f64, f64)]) {
    for (i, corner) in (0..).zip(corners) {
        push_point(sketch, n + i, *corner);
        if i > 0 {
            sketch.entities.push((
                id(n + 10 + i),
                SketchEntity::Line {
                    start: id(n + i - 1),
                    end: id(n + i),
                },
            ));
        }
    }
}

/// A 10 mm high block of the base sketch, with a hole of radius 2 mm around `hole`, below a
/// sketch on its bottom plane that projects the bottom edges of the base curves `projected` and
/// draws `drawn`.
fn block(hole: Option<(f64, f64)>, projected: &[u128], drawn: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    let mut base = rect_sketch(xy, BASE * 1000, (0.0, 0.0), (40.0, 25.0));
    if let Some(center) = hole {
        push_circle(&mut base, HOLE, center, 2.0);
    }
    add(&mut pd, BASE, ModelingOperation::Sketch(base.clone()));
    let regions = modeling_module::profile::shown_profile(id(BASE), &base, &NoProject)
        .expect("the base sketch builds")
        .filled_regions()
        .iter()
        .map(|region| RegionRef::new(region.key.clone(), region.probe))
        .collect();
    add(
        &mut pd,
        BLOCK,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(BASE),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(regions),
            ..Extrude::default()
        }),
    );
    let names = pd.build().names;
    let mut sketch = drawn;
    for curve in projected {
        let name = TopoName {
            step: id(BLOCK),
            kind: SubshapeKind::Edge,
            tag: NameTag::ExtrudeCapEdge {
                boundary: CurveFragmentKey {
                    entity: id(*curve),
                    start: FragmentStart::Own,
                },
                side: CapSide::Start,
            },
            parents: vec![],
        };
        let reference = std::sync::Arc::new(TopoRef {
            fingerprint: names.resolve(&name)[0].fingerprint,
            name,
            selector: RefSelector::Single,
            adjacency: vec![],
        });
        sketch
            .entities
            .push((id(curve + 1000), SketchEntity::Projected { reference }));
    }
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    pd
}

fn circle(center: (f64, f64), radius: f64) -> Sketch {
    let mut sketch = Sketch::default();
    push_circle(&mut sketch, CIRCLE, center, radius);
    sketch
}

/// Adds `operation` as a new step with the region it picks by itself, returning its picks.
fn open(pd: &mut PersistentData, mut operation: ModelingOperation) -> Vec<RegionRef> {
    let sketches = pd.build().sketches;
    StepTool::new(pd, &SessionData::default()).seed_only_region(
        &mut operation,
        &NoProject,
        |step, _| {
            let walked = sketches.iter().find(|(walked, _)| *walked == step);
            walked.expect("the sketch builds").1.clone()
        },
    );
    let regions = match &operation {
        ModelingOperation::Extrude(e) => &e.regions,
        ModelingOperation::Revolve(r) => &r.regions,
        ModelingOperation::Sweep(s) => &s.regions,
        other => panic!("{other:?} picks no region"),
    };
    let RegionSelection::Regions(regions) = regions.clone() else {
        panic!("a new step picks its regions one by one");
    };
    add(pd, STEP, operation);
    regions
}

/// A new body 5 mm high.
fn extrude() -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(SKETCH),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        owns_faces: false,
        regions: RegionSelection::Regions(vec![]),
        ..Extrude::default()
    })
}

/// Asserts that the new step builds a body of `volume` without an error or a warning.
#[track_caller]
fn assert_step_builds(pd: &PersistentData, volume: f64) {
    let built = pd.build();
    assert_eq!(built.errors, []);
    let bodies: f64 = built
        .bodies
        .iter()
        .filter(|b| b.id.step == id(STEP))
        .map(|b| b.shape.volume())
        .sum();
    assert!(
        (bodies - volume).abs() < 1e-3 * volume,
        "the step builds {bodies} mm3, not {volume} mm3"
    );
    assert_eq!(built.warnings, []);
}

/// Moves point `point` of the block's sketch.
fn move_base(pd: &mut PersistentData, point: u128, (x, y): (f64, f64)) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(BASE),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: id(point),
            pos: Point2D::new(x, y),
        }),
    });
}

#[test]
fn a_new_step_picks_the_only_region_whole_when_a_projected_edge_cuts_it() {
    let mut pd = block(None, &[BOTTOM], circle((20.0, 0.0), 5.0));
    let picks = open(&mut pd, extrude());

    let [pick] = &picks[..] else {
        panic!("the circle is one pick, not {picks:?}");
    };
    assert_eq!(pick.boundary.len(), 1, "the drawn circle, not a half of it");
    assert_eq!(pick.boundary[0].entity, id(CIRCLE));
    assert_eq!(pick.accepted.len(), 2, "it covers both halves");
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn a_new_step_picks_an_uncut_only_region_like_a_click() {
    let mut pd = block(None, &[BOTTOM], circle((20.0, 12.0), 5.0));
    let picks = open(&mut pd, extrude());

    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].accepted, []);
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn a_projected_edge_cuts_the_only_region_of_a_pattern_of_one() {
    let mut drawn = circle((20.0, 0.0), 5.0);
    drawn.apply_change(SketchChange::SetPattern {
        id: id(3300),
        pattern: SketchPattern::new(
            vec![id(CIRCLE)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count: 1,
                    spacing: 15.0,
                },
                second: None,
            },
        ),
    });
    let mut pd = block(None, &[BOTTOM], drawn);
    let picks = open(&mut pd, extrude());

    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].accepted.len(), 2, "it covers both halves");
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn a_new_step_picks_no_region_only_projected_edges_close() {
    let face = [BOTTOM, RIGHT, TOP, LEFT];
    let mut pd = block(None, &face, Sketch::default());
    assert_eq!(open(&mut pd, extrude()), []);

    let mut pd = block(None, &face, circle((20.0, 12.0), 5.0));
    let picks = open(&mut pd, extrude());
    assert_eq!(picks.len(), 1, "the circle alone, not the face around it");
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn a_rectangle_across_a_projected_face_stays_alone_when_the_face_grows_around_it() {
    let rectangle = rect_sketch(
        SketchPlane::World(Plane::XY),
        3000,
        (-5.0, 10.0),
        (5.0, 15.0),
    );
    let mut pd = block(None, &[BOTTOM, RIGHT, TOP, LEFT], rectangle);
    open(&mut pd, extrude());
    assert_step_builds(&pd, 10.0 * 5.0 * 5.0);

    move_base(&mut pd, 1000, (-10.0, 0.0));
    move_base(&mut pd, 1003, (-10.0, 25.0));
    assert_step_builds(&pd, 10.0 * 5.0 * 5.0);
}

#[test]
fn a_circle_around_a_projected_hole_builds_no_plug_when_the_hole_moves_away() {
    let mut pd = block(Some((12.0, 12.0)), &[HOLE], circle((12.0, 12.0), 5.0));
    open(&mut pd, extrude());
    assert_step_builds(&pd, 25.0 * PI * 5.0);

    move_base(&mut pd, HOLE_CENTER, (30.0, 12.0));
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn the_only_region_stays_whole_while_a_projected_edge_leaves_it_and_comes_back() {
    let mut pd = block(None, &[BOTTOM], circle((20.0, 0.0), 5.0));
    open(&mut pd, extrude());

    for y in [-10.0, -3.0, 0.0] {
        move_base(&mut pd, 1000, (0.0, y));
        move_base(&mut pd, 1001, (40.0, y));
        assert_step_builds(&pd, 25.0 * PI * 5.0);
    }
}

#[test]
fn lines_that_only_a_projected_edge_closes_are_no_part_of_the_only_region() {
    // A U that ends on the edge, beside the circle.
    let mut drawn = circle((10.0, -8.0), 3.0);
    let beside = [(20.0, 0.0), (20.0, -5.0), (30.0, -5.0), (30.0, 0.0)];
    push_lines(&mut drawn, 3200, &beside);
    let mut pd = block(None, &[BOTTOM], drawn);
    assert_eq!(open(&mut pd, extrude()).len(), 1);
    assert_step_builds(&pd, 9.0 * PI * 5.0);

    // The same inside a circle the edge cuts, where it is no hole.
    let mut drawn = circle((20.0, 0.0), 5.0);
    let inside = [(18.0, 0.0), (18.0, -2.0), (22.0, -2.0), (22.0, 0.0)];
    push_lines(&mut drawn, 3200, &inside);
    let mut pd = block(None, &[BOTTOM], drawn);
    assert_eq!(open(&mut pd, extrude()).len(), 1);
    assert_step_builds(&pd, 25.0 * PI * 5.0);
}

#[test]
fn a_new_revolve_and_a_new_sweep_pick_the_cut_region_whole() {
    let mut pd = block(None, &[BOTTOM], circle((20.0, 0.0), 2.0));
    let picks = open(
        &mut pd,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(SKETCH),
            axis: Some(Axis {
                reference: AxisRef::World(WorldAxis::Y),
                flip: false,
                oriented: false,
            }),
            mode: ExtrudeMode::NewBody,
            regions: RegionSelection::Regions(vec![]),
            ..Revolve::default()
        }),
    );
    assert_eq!(picks.len(), 1);
    assert_step_builds(&pd, 4.0 * PI * 2.0 * PI * 20.0);

    let mut pd = block(None, &[BOTTOM], circle((20.0, 0.0), 2.0));
    let mut path = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        ..Sketch::default()
    };
    push_lines(&mut path, 5000, &[(20.0, 0.0), (20.0, 30.0)]);
    add(&mut pd, 5, ModelingOperation::Sketch(path));
    let picks = open(
        &mut pd,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: id(SKETCH),
            regions: RegionSelection::Regions(vec![]),
            path_sketch: id(5),
            path: vec![id(5011)],
            mode: ExtrudeMode::NewBody,
            start_on_profile: true,
            ..Sweep::default()
        }),
    );
    assert_eq!(picks.len(), 1);
    assert_step_builds(&pd, 4.0 * PI * 30.0);
}

#[test]
fn a_pick_changed_before_the_sketch_built_stays_as_the_user_left_it() {
    let pd = block(None, &[BOTTOM], circle((20.0, 0.0), 5.0));
    let seed = |walked: Option<Sketch>| {
        let mut operation = extrude();
        StepTool::new(&pd, &SessionData::default())
            .seed_only_region(&mut operation, &NoProject, |_, stored| {
                walked.unwrap_or_else(|| stored.clone())
            })
            .expect("the sketch has projections")
    };
    let sketches = pd.build().sketches;
    let (_, walked) = sketches
        .iter()
        .find(|(step, _)| *step == id(SKETCH))
        .unwrap();
    let drawn = seed(None);
    let whole = seed(Some(walked.clone()));
    assert_ne!(drawn, whole);
    let clicked = RegionRef {
        boundary: whole.accepted[0].boundary.clone(),
        key: whole.accepted[0].clone(),
        ..drawn.clone()
    };

    for (picks, settled) in [
        (vec![clicked.clone()], vec![clicked.clone()]),
        (
            vec![drawn.clone(), clicked.clone()],
            vec![whole.clone(), clicked],
        ),
    ] {
        let mut operation = extrude();
        *operation.regions_mut().unwrap() = RegionSelection::Regions(picks);
        let draft = StepTool::new_draft(id(STEP), "Extrude".into(), operation, None, None);
        let mut session = SessionData {
            draft: Some(draft),
            ..SessionData::default()
        };
        session.apply(SessionChange::SettleRegion {
            from: drawn.clone(),
            to: whole.clone(),
        });
        let mut operation = session.draft.unwrap().item.operation;
        assert_eq!(
            *operation.regions_mut().unwrap(),
            RegionSelection::Regions(settled)
        );
    }
}
