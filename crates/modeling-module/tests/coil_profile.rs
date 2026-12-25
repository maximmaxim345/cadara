// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::coil::{Coil, CoilChange, CoilProfile, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{CoilError, ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, TopoName};
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 10;
const COIL: u128 = 30;
/// The construction line of the profile sketch along world Z.
const CENTERLINE: u128 = 9_000;

/// A shape drawn on XZ, x running across Z: polygons and circles.
#[derive(Clone)]
struct Drawing {
    polygons: Vec<Vec<(f64, f64)>>,
    circles: Vec<((f64, f64), f64)>,
}

impl Drawing {
    fn polygon(points: &[(f64, f64)]) -> Self {
        Self {
            polygons: vec![points.to_vec()],
            circles: vec![],
        }
    }

    /// The integral of the distance from Z over the drawing, polygons less circles inside them, of the part where `keep` holds for x.
    fn moment(&self, keep: impl Fn(f64) -> bool + Copy) -> f64 {
        let polygons: f64 = self
            .polygons
            .iter()
            .map(|polygon| polygon_moment(&clip(polygon, keep)))
            .sum();
        let circles: f64 = self
            .circles
            .iter()
            .filter(|((x, _), r)| keep(x - r) && keep(x + r))
            .map(|((x, _), r)| std::f64::consts::PI * r * r * x)
            .sum();
        polygons - circles
    }

    /// The volume of the coil of this drawing where `keep` holds for the distance from the axis.
    fn coil_volume(&self, revolutions: f64, keep: impl Fn(f64) -> bool + Copy) -> f64 {
        self.moment(keep) * TAU * revolutions
    }

    /// The regions holding `probes`, as picked in the dialog.
    fn picked(&self, probes: &[(f64, f64)]) -> RegionSelection {
        let profile = build_profile(Uuid::from_u128(SKETCH), &self.sketch());
        RegionSelection::Regions(
            probes
                .iter()
                .map(|&(x, y)| {
                    let region = profile
                        .region_containing(Point2D::new(x, y))
                        .expect("a region holds the probe");
                    RegionRef {
                        boundary: region.key.boundary.clone(),
                        key: region.key.clone(),
                        probe: region.probe,
                        pattern: None,
                        accepted: Vec::new(),
                    }
                })
                .collect(),
        )
    }

    fn sketch(&self) -> Sketch {
        let mut sketch = Sketch {
            plane: SketchPlane::World(Plane::XZ),
            ..Sketch::default()
        };
        let mut id = 100u128;
        let mut point = |sketch: &mut Sketch, (x, y): (f64, f64)| {
            id += 1;
            let point = Uuid::from_u128(id);
            sketch.points.push((
                point,
                SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: false,
                },
            ));
            point
        };
        for polygon in &self.polygons {
            let corners: Vec<Uuid> = polygon.iter().map(|&p| point(&mut sketch, p)).collect();
            for i in 0..corners.len() {
                let line = SketchEntity::Line {
                    start: corners[i],
                    end: corners[(i + 1) % corners.len()],
                };
                let entity = Uuid::from_u128(5_000 + sketch.entities.len() as u128);
                sketch.entities.push((entity, line));
            }
        }
        for &(center, radius) in &self.circles {
            let center = point(&mut sketch, center);
            let entity = Uuid::from_u128(5_000 + sketch.entities.len() as u128);
            sketch
                .entities
                .push((entity, SketchEntity::Circle { center, radius }));
        }
        let (start, end) = (
            point(&mut sketch, (0.0, -5.0)),
            point(&mut sketch, (0.0, 40.0)),
        );
        sketch.entities.push((
            Uuid::from_u128(CENTERLINE),
            SketchEntity::Line { start, end },
        ));
        sketch.construction.push(Uuid::from_u128(CENTERLINE));
        sketch
    }
}

/// The part of `polygon` where `keep` holds for x, `keep` splitting at x = 5 or keeping all.
fn clip(polygon: &[(f64, f64)], keep: impl Fn(f64) -> bool) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        if keep(a.0) {
            out.push(a);
        }
        if keep(a.0) != keep(b.0) {
            let t = (SHAFT - a.0) / (b.0 - a.0);
            out.push((SHAFT, t.mul_add(b.1 - a.1, a.1)));
        }
    }
    out
}

/// The integral of x over the polygon.
fn polygon_moment(polygon: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    for i in 0..polygon.len() {
        let ((x0, y0), (x1, y1)) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        sum += (x0 + x1) * x0.mul_add(y1, -(x1 * y0));
    }
    (sum / 6.0).abs()
}

/// The shaft's radius, where a thread profile is drawn.
const SHAFT: f64 = 5.0;

/// A thread groove's profile with 60 degree flanks, its root at `z`, reaching past the shaft by 0.2 mm.
fn thread(z: f64) -> Vec<(f64, f64)> {
    let (root, tip) = (4.3, SHAFT + 0.2);
    let half = 0.15 + (tip - root) * (30f64).to_radians().tan();
    vec![
        (root, z - 0.15),
        (tip, z - half),
        (tip, z + half),
        (root, z + 0.15),
    ]
}

fn centerline() -> Axis {
    Axis::picked(AxisRef::SketchLine {
        sketch: Uuid::from_u128(SKETCH),
        entity: Uuid::from_u128(CENTERLINE),
    })
}

fn coil(pitch: f64, revolutions: f64, mode: ExtrudeMode) -> Coil {
    Coil {
        axis: Some(centerline()),
        revolutions,
        size: CoilSize::Pitch { pitch },
        section: CoilSection::Sketch,
        mode,
        profile: Some(CoilProfile {
            sketch_id: Uuid::from_u128(SKETCH),
            regions: RegionSelection::All,
        }),
        ..Coil::default()
    }
}

/// A shaft of `SHAFT` radius along Z from 0 to `length`.
fn shaft(length: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let circle = |radius: f64, id: u128| Sketch {
        points: vec![(
            Uuid::from_u128(id + 1),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(id + 2),
            SketchEntity::Circle {
                center: Uuid::from_u128(id + 1),
                radius,
            },
        )],
        ..rect_sketch(SketchPlane::World(Plane::XY), id, (0.0, 0.0), (1.0, 1.0))
    };
    let extrude = |pd: &mut PersistentData, id: u128, depth: f64, mode| {
        add(
            pd,
            id + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(id),
                extent: ExtrudeExtent::Blind { depth },
                picked_mode: Some(mode),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
    };
    add(&mut pd, 1, ModelingOperation::Sketch(circle(SHAFT, 1_000)));
    extrude(&mut pd, 1, length, ExtrudeMode::Add);
    pd
}

fn with_coil(mut pd: PersistentData, drawing: &Drawing, coil: Coil) -> PersistentData {
    add(&mut pd, SKETCH, ModelingOperation::Sketch(drawing.sketch()));
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    pd
}

fn edit(pd: &mut PersistentData, change: CoilChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(COIL),
        change: ModelingChange::Coil(change),
    });
}

fn errors(built: &BuiltModel) -> Vec<WalkError> {
    built
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(COIL))
        .map(|e| e.error.clone())
        .collect()
}

fn volume(shape: &Shape) -> f64 {
    shape.measures().expect("the body can be measured").volume
}

/// Asserts the coil changed the volume of `before` by `expected` within a tenth of a percent of `scale`.
fn assert_changed(before: &PersistentData, built: &BuiltModel, expected: f64, scale: f64) {
    assert!(errors(built).is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    let changed = volume(&built.shape) - volume(&before.build().shape);
    assert!(
        (changed - expected).abs() <= scale * 1e-3,
        "changed {changed}, expected {expected}"
    );
}

#[test]
fn a_thread_profile_at_the_shaft_cuts_its_groove() {
    let drawing = Drawing::polygon(&thread(2.0));
    let pd = with_coil(
        shaft(30.0),
        &drawing,
        coil(1.5, 10.0, ExtrudeMode::Subtract),
    );
    let removed = drawing.coil_volume(10.0, |x| x <= SHAFT);
    let tool = drawing.coil_volume(10.0, |_| true);
    assert_changed(&shaft(30.0), &pd.build(), -removed, tool);
}

#[test]
fn a_profile_on_a_shaft_adds_only_what_sticks_out() {
    let drawing = Drawing::polygon(&thread(2.0));
    let pd = with_coil(shaft(30.0), &drawing, coil(1.5, 4.0, ExtrudeMode::Add));
    let added = drawing.coil_volume(4.0, |x| x >= SHAFT);
    let tool = drawing.coil_volume(4.0, |_| true);
    let built = pd.build();
    assert_changed(&shaft(30.0), &built, added, tool);
    assert_eq!(built.shape.solids().len(), 1);
}

#[test]
fn a_rectangle_with_a_hole_coils_into_a_hollow_spring_of_its_own() {
    let drawing = Drawing {
        polygons: vec![vec![(8.0, 0.0), (10.0, 0.0), (10.0, 2.0), (8.0, 2.0)]],
        circles: vec![((9.0, 1.0), 0.5)],
    };
    let ring = Coil {
        profile: Some(CoilProfile {
            sketch_id: Uuid::from_u128(SKETCH),
            regions: drawing.picked(&[(8.2, 0.2)]),
        }),
        ..coil(3.0, 5.0, ExtrudeMode::NewBody)
    };
    let built = with_coil(PersistentData::default(), &drawing, ring).build();
    let expected = drawing.coil_volume(5.0, |_| true);
    assert_changed(&PersistentData::default(), &built, expected, expected);
    let (min, max) = built.shape.bounding_box().expect("the spring has a box");
    assert!(
        (min[2] - 0.0).abs() < 1e-3 && (max[2] - 17.0).abs() < 1e-3,
        "{min:?} {max:?}"
    );
}

#[test]
fn two_regions_half_a_pitch_apart_cut_a_two_start_thread() {
    let drawing = Drawing {
        polygons: vec![thread(2.0), thread(3.5)],
        circles: vec![],
    };
    let pd = with_coil(shaft(30.0), &drawing, coil(3.0, 6.0, ExtrudeMode::Subtract));
    let removed = drawing.coil_volume(6.0, |x| x <= SHAFT);
    let tool = drawing.coil_volume(6.0, |_| true);
    let built = pd.build();
    assert_changed(&shaft(30.0), &built, -removed, tool);
    assert_eq!(built.shape.solids().len(), 1);
}

#[test]
fn the_coil_starts_at_the_profile_and_rises_as_flip_points_the_axis() {
    let drawing = Drawing::polygon(&[(8.0, 10.0), (9.0, 10.0), (9.0, 11.0), (8.0, 11.0)]);
    let rise = |flip: bool| {
        let coil = Coil {
            axis: Some(Axis {
                flip,
                ..centerline()
            }),
            ..coil(2.0, 3.0, ExtrudeMode::NewBody)
        };
        let built = with_coil(PersistentData::default(), &drawing, coil).build();
        assert!(errors(&built).is_empty(), "{:?}", built.errors);
        let (min, max) = built.shape.bounding_box().expect("the coil has a box");
        (min[2], max[2])
    };
    let (low, high) = rise(false);
    assert!(
        (low - 10.0).abs() < 1e-3 && (high - 17.0).abs() < 1e-3,
        "{low} {high}"
    );
    let (low, high) = rise(true);
    assert!(
        (low - 4.0).abs() < 1e-3 && (high - 11.0).abs() < 1e-3,
        "{low} {high}"
    );
}

#[test]
fn every_profile_coil_face_is_named_by_its_fragment_and_turn() {
    let drawing = Drawing::polygon(&[(8.0, 0.0), (9.0, 0.0), (9.0, 1.0), (8.0, 1.0)]);
    let pd = with_coil(
        PersistentData::default(),
        &drawing,
        coil(2.0, 2.5, ExtrudeMode::NewBody),
    );
    let built = pd.build();
    let mut sides = 0;
    let mut caps = 0;
    for face in built.shape.faces() {
        let name = built
            .names
            .name_of(&Shape::from_face(&face))
            .expect("every coil face has a name");
        match &name.tag {
            NameTag::CoilProfileSide { turn, .. } => {
                assert!(*turn < 3);
                sides += 1;
            }
            NameTag::ExtrudeCap { .. } => caps += 1,
            tag => panic!("unexpected {tag:?}"),
        }
    }
    // Four sides, each swept over three started turns, and two caps.
    assert_eq!((sides, caps), (12, 2));
}

#[test]
fn a_face_picked_on_a_profile_coil_keeps_its_name_when_the_pitch_changes() {
    let drawing = Drawing::polygon(&[(8.0, 0.0), (9.0, 0.0), (9.0, 1.0), (8.0, 1.0)]);
    let mut pd = with_coil(
        PersistentData::default(),
        &drawing,
        coil(2.0, 3.0, ExtrudeMode::NewBody),
    );
    let built = pd.build();
    let outer =
        built
            .shape
            .faces()
            .map(|face| Shape::from_face(&face))
            .find(|face| {
                built.names.name_of(face).is_some_and(|name| {
                    matches!(name.tag, NameTag::CoilProfileSide { turn: 1, .. })
                }) && face
                    .bounding_box()
                    .is_some_and(|(min, max)| min[0] < -8.9 && max[0] > 8.9)
            })
            .expect("the second turn has an outer face");
    let reference = built.names.reference(&outer, &built.shape).unwrap();
    edit(&mut pd, CoilChange::SetSize(CoilSize::Pitch { pitch: 3.0 }));
    let built = pd.build();
    let face = built
        .names
        .resolve_single(&reference)
        .expect("the face is found again");
    let (min, max) = face.bounding_box().unwrap();
    assert!(
        min[0] < -8.9 && max[0] > 8.9 && max[2] > 4.0,
        "{min:?} {max:?}"
    );
}

fn refusal(drawing: &Drawing, coil: Coil) -> Vec<WalkError> {
    errors(&with_coil(PersistentData::default(), drawing, coil).build())
}

#[test]
fn a_profile_across_or_on_the_axis_is_refused() {
    let spring = || coil(3.0, 2.0, ExtrudeMode::NewBody);
    let across = Drawing::polygon(&[(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)]);
    assert_eq!(
        refusal(&across, spring()),
        [WalkError::Profile(ProfileError::CrossesAxis)]
    );
    let both_sides = Drawing {
        polygons: vec![
            vec![(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)],
            vec![(-3.0, 0.0), (-2.0, 0.0), (-2.0, 1.0), (-3.0, 1.0)],
        ],
        circles: vec![],
    };
    assert_eq!(
        refusal(&both_sides, spring()),
        [WalkError::Profile(ProfileError::CrossesAxis)]
    );
    let touching = Drawing::polygon(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    assert_eq!(
        refusal(&touching, spring()),
        [WalkError::Coil(CoilError::ProfileReachesAxis)]
    );
}

#[test]
fn an_axis_off_the_profile_plane_is_refused() {
    let drawing = Drawing::polygon(&[(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)]);
    let coil = Coil {
        axis: Some(Axis::world(WorldAxis::Y)),
        ..coil(3.0, 2.0, ExtrudeMode::NewBody)
    };
    assert_eq!(
        refusal(&drawing, coil),
        [WalkError::Coil(CoilError::AxisOutOfPlane)]
    );
}

#[test]
fn turns_overlapping_fail_naming_the_numbers_the_user_gave() {
    let drawing = Drawing {
        polygons: vec![
            vec![(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)],
            vec![(2.0, 1.5), (3.0, 1.5), (3.0, 2.0), (2.0, 2.0)],
        ],
        circles: vec![],
    };
    assert_eq!(
        refusal(&drawing, coil(2.0, 2.0, ExtrudeMode::NewBody)),
        [WalkError::Coil(CoilError::ProfileTurnsOverlap)]
    );
    let by_height = Coil {
        size: CoilSize::Height { height: 3.0 },
        ..coil(2.0, 2.0, ExtrudeMode::NewBody)
    };
    assert_eq!(
        refusal(&drawing, by_height),
        [WalkError::Coil(CoilError::ProfileTurnsOverlapByHeight)]
    );
}

#[test]
fn a_sketch_coil_without_a_profile_builds_nothing_quietly() {
    let drawing = Drawing::polygon(&[(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)]);
    let coil = Coil {
        profile: None,
        ..coil(3.0, 2.0, ExtrudeMode::NewBody)
    };
    let built = with_coil(PersistentData::default(), &drawing, coil).build();
    assert!(built.errors.is_empty());
    assert!(built.shape.solids().is_empty());
}

#[test]
fn a_deleted_profile_sketch_names_the_coil() {
    let drawing = Drawing::polygon(&[(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)]);
    let mut pd = with_coil(
        PersistentData::default(),
        &drawing,
        coil(3.0, 2.0, ExtrudeMode::NewBody),
    );
    edit(
        &mut pd,
        CoilChange::SetAxis(Some(Axis::world(WorldAxis::Z))),
    );
    edit(
        &mut pd,
        CoilChange::SetProfile(Some(CoilProfile {
            sketch_id: Uuid::from_u128(77),
            regions: RegionSelection::All,
        })),
    );
    let built = pd.build();
    assert_eq!(
        errors(&built),
        [WalkError::Profile(ProfileError::MissingSketch(
            ProfileFeature::Coil
        ))]
    );
    assert_eq!(
        errors(&built)[0].to_string(),
        "The sketch of this coil was deleted. Pick other regions."
    );
}

#[test]
fn a_circle_coil_keeps_its_profile_and_ignores_it() {
    let drawing = Drawing::polygon(&[(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)]);
    let circle = Coil {
        section: CoilSection::Circle,
        axis: Some(Axis::world(WorldAxis::Z)),
        ..coil(5.0, 2.0, ExtrudeMode::NewBody)
    };
    let built = with_coil(PersistentData::default(), &drawing, circle.clone()).build();
    let plain = Coil {
        profile: None,
        ..circle
    };
    let plain = with_coil(PersistentData::default(), &drawing, plain).build();
    assert!(built.errors.is_empty());
    assert!((volume(&built.shape) - volume(&plain.shape)).abs() < 1e-9);
}

#[test]
fn a_region_found_again_after_a_crossing_line_can_be_accepted() {
    let drawing = Drawing::polygon(&[(2.0, 0.0), (3.0, 0.0), (3.0, 1.0), (2.0, 1.0)]);
    let picked = Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        profile: Some(CoilProfile {
            sketch_id: Uuid::from_u128(SKETCH),
            regions: drawing.picked(&[(2.2, 0.5)]),
        }),
        ..coil(2.0, 3.0, ExtrudeMode::NewBody)
    };
    let mut pd = with_coil(PersistentData::default(), &drawing, picked);
    let expected = drawing.coil_volume(3.0, |_| true);
    for (id, (x, y)) in [(700, (2.5, -1.0)), (701, (2.5, 2.0))] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(SketchChange::AddPoint {
                id: Uuid::from_u128(id),
                point: SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: false,
                },
            }),
        });
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: Uuid::from_u128(702),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(700),
                end: Uuid::from_u128(701),
            },
        }),
    });
    let built = pd.build();
    let warning = built
        .warnings
        .iter()
        .find(|w| w.message.contains("region changed"))
        .expect("the split region warns");
    let accept = warning.accept.clone();
    assert!(!accept.is_empty(), "it offers to keep the found region");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let built = pd.build();
    assert!(
        !built
            .warnings
            .iter()
            .any(|w| w.message.contains("region changed")),
        "{:?}",
        built.warnings
    );
    assert_changed(&PersistentData::default(), &built, expected, expected);
}

#[test]
fn a_fillet_and_a_pocket_on_a_profile_coil_survive_a_pitch_change_and_a_new_profile_edge() {
    const FILLET: u128 = 40;
    const POCKET_SKETCH: u128 = 50;
    const POCKET: u128 = 60;
    let drawing = Drawing::polygon(&[(8.0, 0.0), (10.0, 0.0), (10.0, 2.0), (8.0, 2.0)]);
    let spring = Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        profile: Some(CoilProfile {
            sketch_id: Uuid::from_u128(SKETCH),
            regions: drawing.picked(&[(9.0, 1.0)]),
        }),
        ..coil(4.0, 3.0, ExtrudeMode::NewBody)
    };
    let mut pd = with_coil(PersistentData::default(), &drawing, spring);
    let built = pd.build();
    // The drawing's lines are entities 5000 (bottom), 5001 (outer), 5002 (top) and 5003 (inner).
    let side = |entity: u128| {
        move |name: &TopoName| {
            matches!(&name.tag, NameTag::CoilProfileSide { boundary, turn: 1 }
                if boundary.entity == Uuid::from_u128(entity))
        }
    };
    let edge = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            built.names.name_of(edge).is_some_and(|name| {
                name.parents.iter().any(side(5000)) && name.parents.iter().any(side(5001))
            })
        })
        .expect("the bottom and the outer side meet at an edge on turn 1");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(
            0.3,
            FilletTarget::Edges(vec![built.names.reference(&edge, &built.shape).unwrap()]),
        )),
    );
    let start = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            built.names.name_of(face).is_some_and(|name| {
                matches!(
                    name.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::Start,
                        ..
                    }
                )
            })
        })
        .expect("the coil has a start cap");
    let center = start.as_face().and_then(|face| face.centroid()).unwrap();
    let plane = SketchPlane::Face {
        reference: Box::new(built.names.reference(&start, &built.shape).unwrap()),
        frame_hint: PlaneFrame::new([center.x(), center.y(), center.z()], [0.0, 0.0, 1.0]),
    };
    add(
        &mut pd,
        POCKET_SKETCH,
        ModelingOperation::Sketch(rect_sketch(plane, 800, (-0.3, -0.3), (0.3, 0.3))),
    );
    add(
        &mut pd,
        POCKET,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(POCKET_SKETCH),
            extent: ExtrudeExtent::Blind { depth: -0.5 },
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    // The fillet and the pocket each take volume off the spring.
    let kept = |pd: &PersistentData| {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        for step in [FILLET, POCKET] {
            let mut without = pd.clone();
            without.apply(ModelingTransaction::Suppress {
                step_id: Uuid::from_u128(step),
                suppressed: true,
            });
            assert!(volume(&built.shape) < volume(&without.build().shape) - 1e-4);
        }
    };
    kept(&pd);
    edit(&mut pd, CoilChange::SetSize(CoilSize::Pitch { pitch: 5.0 }));
    kept(&pd);
    // Cut the corner between the outer side and the top with a new line.
    let sketch_edit = |pd: &mut PersistentData, change| {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    };
    sketch_edit(
        &mut pd,
        SketchChange::MovePoint {
            id: Uuid::from_u128(103),
            pos: Point2D::new(10.0, 1.6),
        },
    );
    sketch_edit(
        &mut pd,
        SketchChange::AddPoint {
            id: Uuid::from_u128(710),
            point: SketchPoint {
                pos: Point2D::new(9.6, 2.0),
                fixed: false,
            },
        },
    );
    sketch_edit(
        &mut pd,
        SketchChange::SetEntity {
            id: Uuid::from_u128(5_002),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(710),
                end: Uuid::from_u128(104),
            },
        },
    );
    sketch_edit(
        &mut pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(711),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(103),
                end: Uuid::from_u128(710),
            },
        },
    );
    let built = pd.build();
    let [changed] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings);
    };
    assert!(changed.message.contains("region changed"));
    let accept = changed.accept.clone();
    assert!(!accept.is_empty(), "it offers to keep the found region");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    kept(&pd);
}

/// How far a sweep case's change of volume may lie from the drawing's share inside the shaft, as a share of the coil's volume.
const TOLERANCE: f64 = 1e-3;

#[derive(Debug, Clone, Copy)]
enum Profile {
    /// A thread groove reaching `SHAFT + 0.2`, moved out by the given tenths of a millimetre.
    Thread(i32),
    /// Two thread grooves half a pitch apart.
    TwoStart,
    /// A square of 1 mm whose side nearest the axis lies at the given tenths of a millimetre.
    Square(i32),
    /// A triangle pointing at the axis, its tip at 4 mm.
    Triangle,
    /// A rectangle with a round hole inside the shaft.
    Holed,
}

impl Profile {
    fn drawing(self, pitch: f64) -> (Drawing, Option<(f64, f64)>) {
        let tenths = |n: i32| f64::from(n) / 10.0;
        match self {
            Self::Thread(out) => {
                let points = thread(2.0)
                    .iter()
                    .map(|&(x, z)| (x + tenths(out), z))
                    .collect();
                (
                    Drawing {
                        polygons: vec![points],
                        circles: vec![],
                    },
                    None,
                )
            }
            Self::TwoStart => (
                Drawing {
                    polygons: vec![thread(2.0), thread(2.0 + pitch / 2.0)],
                    circles: vec![],
                },
                None,
            ),
            Self::Square(near) => {
                let x = tenths(near);
                (
                    Drawing::polygon(&[(x, 1.5), (x + 1.0, 1.5), (x + 1.0, 2.5), (x, 2.5)]),
                    None,
                )
            }
            Self::Triangle => (
                Drawing::polygon(&[(4.0, 2.0), (5.5, 1.5), (5.5, 2.5)]),
                None,
            ),
            Self::Holed => (
                Drawing {
                    polygons: vec![vec![(2.5, 1.0), (4.5, 1.0), (4.5, 2.8), (2.5, 2.8)]],
                    circles: vec![((3.5, 1.9), 0.5)],
                },
                Some((2.6, 1.1)),
            ),
        }
    }
}

/// Builds the coil of `profile` on a shaft and tells whether it failed with the boolean message,
/// changed the volume as the drawing's share inside the shaft says, or did something else.
fn check_profile(
    profile: Profile,
    pitch: f64,
    revolutions: f64,
    mode: ExtrudeMode,
) -> Result<bool, String> {
    let (drawing, probe) = profile.drawing(pitch);
    let regions = probe.map_or(RegionSelection::All, |probe| drawing.picked(&[probe]));
    let coil = Coil {
        profile: Some(CoilProfile {
            sketch_id: Uuid::from_u128(SKETCH),
            regions,
        }),
        ..coil(pitch, revolutions, mode)
    };
    let body = shaft(60.0);
    let built = with_coil(body.clone(), &drawing, coil).build();
    let errors = errors(&built);
    if errors
        == [WalkError::Profile(ProfileError::Boolean(
            ProfileFeature::Coil,
        ))]
    {
        return Ok(false);
    }
    if !errors.is_empty() {
        return Err(format!("{errors:?}"));
    }
    if !built.shape.is_valid() {
        return Err("invalid".into());
    }
    // Every profile reaches the shaft, so what Add makes joins it.
    if mode == ExtrudeMode::Add && built.shape.solids().len() != 1 {
        return Err(format!("{} solids", built.shape.solids().len()));
    }
    if built.shape.has_two_sided_face(2.5e-5) {
        return Err("a face with the same side on both sides".into());
    }
    let changed = volume(&built.shape) - volume(&body.build().shape);
    let expected = match mode {
        ExtrudeMode::Subtract => -drawing.coil_volume(revolutions, |x| x <= SHAFT),
        _ => drawing.coil_volume(revolutions, |x| x >= SHAFT),
    };
    let tool = drawing.coil_volume(revolutions, |_| true);
    if (changed - expected).abs() > tool * TOLERANCE {
        return Err(format!(
            "changed {changed}, expected {expected} of {tool}, warnings {:?}",
            built.warnings
        ));
    }
    Ok(true)
}

/// Checks every case, printing how many built right and failed cleanly, failing on every wrong one.
fn sweep_profiles(cases: &[(Profile, f64, f64, ExtrudeMode)]) {
    let (mut right, mut failed, mut wrong) = (0, Vec::new(), Vec::new());
    for &(profile, pitch, revolutions, mode) in cases {
        match check_profile(profile, pitch, revolutions, mode) {
            Ok(true) => right += 1,
            Ok(false) => failed.push(format!(
                "{profile:?} pitch {pitch} {revolutions} turns {mode:?}"
            )),
            Err(what) => wrong.push(format!(
                "{profile:?} pitch {pitch} {revolutions} turns {mode:?}: {what}"
            )),
        }
    }
    println!(
        "{} cases: {right} right, {} failed cleanly",
        cases.len(),
        failed.len()
    );
    for case in &failed {
        println!("  failed: {case}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn profile_coils_on_a_shaft_are_right_or_fail_cleanly() {
    let mut cases = Vec::new();
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        cases.push((Profile::Triangle, 2.0, 2.5, mode));
    }
    // A side drawn on the shaft's surface, as snapping to its edge draws it.
    cases.push((Profile::Square(40), 2.0, 2.5, ExtrudeMode::Subtract));
    cases.push((Profile::Square(50), 2.0, 2.5, ExtrudeMode::Add));
    sweep_profiles(&cases);
}

#[test]
#[ignore = "too slow for a debug build, run in release with --run-ignored only --ignore-default-filter"]
fn profile_coils_of_every_kind_are_right_or_fail_cleanly() {
    let profiles = [
        Profile::Thread(0),
        Profile::Thread(-3),
        Profile::Thread(5),
        Profile::TwoStart,
        Profile::Square(35),
        Profile::Square(40),
        Profile::Square(45),
        Profile::Square(50),
        Profile::Triangle,
        Profile::Holed,
    ];
    let mut cases = Vec::new();
    for profile in profiles {
        // Two grooves of 1.34 mm need a pitch above 2.68 mm.
        let pitches: &[f64] = match profile {
            Profile::TwoStart => &[3.0],
            _ => &[2.0, 3.0],
        };
        for &pitch in pitches {
            for revolutions in [2.5, 6.0, 15.0] {
                for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
                    cases.push((profile, pitch, revolutions, mode));
                }
            }
        }
    }
    sweep_profiles(&cases);
}
