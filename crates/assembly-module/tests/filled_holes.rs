// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

//! Patterns filling the holes of a part: which holes get a copy, where it sits, and what happens
//! when the part, the joint or the holes change.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointChange, JointKind, Snap};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
    PatternError, PlacedCopy,
};
use assembly_module::session::{AssemblySession, DraftItem};
use assembly_module::tool::pattern::HoleJoint;
use assembly_module::tool::ItemTool;
use common::{add, drill_at, edge_at, instance, plate, source_bolt, source_tube, Fixed};
use modeling_module::holes::{HoleError, HoleKey};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip, SketchPoints};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchPlane, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::{
    CurveFragmentKey, FragmentStart, NameTag, SubshapeKind, TopoName,
};
use module::tool::Write;
use module::DataSection;
use nalgebra::{Isometry3, Point3, Vector3};
use occara::shape::Shape;
use std::collections::BTreeSet;
use std::f64::consts::TAU;
use std::sync::Arc;
use uuid::Uuid;

const BOLT: u128 = 1;
const PLATE: u128 = 2;
const WASHER: u128 = 3;
const SECOND: u128 = 4;
const PATTERN: Uuid = Uuid::from_u128(20);
const JOINT: Uuid = Uuid::from_u128(30);
const OTHER: Uuid = Uuid::from_u128(31);
/// The step drilling the holes.
const HOLES: u128 = 3;
const TOP: f64 = 5.0;
const SMALL: HoleKind = HoleKind::Simple { diameter: 2.0 };

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// Place `index` of 24 on a circle of 20 mm.
fn spot(index: u32) -> (f64, f64) {
    let angle = TAU * f64::from(index) / 24.0;
    (20.0 * angle.cos(), 20.0 * angle.sin())
}

fn built(part: &PersistentData) -> Arc<BuiltModel> {
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

/// The plate with one Hole step at the first `count` places.
fn drilled(count: u32) -> Arc<BuiltModel> {
    let mut part = plate();
    let centers: Vec<_> = (0..count).map(spot).collect();
    drill_at(&mut part, HOLES, &centers, SMALL, ExtrudeExtent::ThroughAll);
    built(&part)
}

const POINTS: u128 = 500;

/// The plate with a Hole step drilling the sketch points of `picked`, in that order, `gone` of
/// them deleted from the sketch.
fn pointed(picked: &[u32], gone: &[u32]) -> PersistentData {
    pointed_as(SMALL, picked, gone)
}

fn pointed_as(kind: HoleKind, picked: &[u32], gone: &[u32]) -> PersistentData {
    let points = (0..24).filter(|i| !gone.contains(i)).map(|i| {
        let (x, y) = spot(i);
        let pos = Point2D::new(x, y);
        (
            id(POINTS + u128::from(i)),
            SketchPoint { pos, fixed: false },
        )
    });
    let mut part = plate();
    add(
        &mut part,
        POINTS,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: points.collect(),
            ..Sketch::default()
        }),
    );
    add(
        &mut part,
        HOLES,
        ModelingOperation::Hole(Hole {
            kind,
            extent: ExtrudeExtent::ThroughAll,
            points: Some(SketchPoints {
                sketch: id(POINTS),
                points: picked.iter().map(|i| id(POINTS + u128::from(*i))).collect(),
            }),
            drill: Some(Drill {
                tip: HoleTip::Flat,
                flipped: true,
                oriented: true,
                both_ways: false,
            }),
            ..Hole::default()
        }),
    );
    part
}

/// The plate with one hole that a Pattern step copies to `count` places.
fn patterned(count: u32) -> Arc<BuiltModel> {
    let mut part = plate();
    let through = ExtrudeExtent::ThroughAll;
    drill_at(&mut part, HOLES, &[spot(0)], SMALL, through);
    add(
        &mut part,
        4,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![id(HOLES)]),
            axis: Axis::world(WorldAxis::Z),
            count,
            angle: TAU,
        }),
    );
    built(&part)
}

/// The circle where the shank of the bolt meets its head.
fn under_head(instance: u128) -> Option<Box<Snap>> {
    let at = SnapGeometry::CircleCenter(edge_at(&source_bolt(), [0.5, 0.5, 0.0]));
    Some(Box::new(Snap::new(id(instance), at, None)))
}

/// The circle at height `z` around the hole of `plate` at `at`.
fn rim(plate: &BuiltModel, at: (f64, f64), z: f64) -> Option<Box<Snap>> {
    let at = SnapGeometry::CircleCenter(edge_at(plate, [at.0, at.1, z]));
    Some(Box::new(Snap::new(id(PLATE), at, None)))
}

fn bolted(joint: Uuid, bolt: u128, plate: &BuiltModel, at: (f64, f64)) -> AssemblyTransaction {
    AssemblyTransaction::AddJoint(Joint {
        id: joint,
        name: "Rigid 1".into(),
        kind: JointKind::Rigid,
        first: under_head(bolt),
        second: rim(plate, at, TOP),
        ..Joint::default()
    })
}

fn filling(parts: &[u128]) -> InstancePattern {
    InstancePattern {
        id: PATTERN,
        name: "Pattern 1".into(),
        parts: parts.iter().map(|part| id(*part)).collect(),
        kind: InstancePatternKind::Holes { joint: Some(JOINT) },
        skipped: Vec::new(),
        expressions: Default::default(),
    }
}

/// A grounded plate with a bolt joined to one of its holes and a pattern filling the others.
struct Bolted {
    assembly: Assembly,
    sources: Fixed,
    plate: project::DataId,
}

impl Bolted {
    fn new(plate: &Arc<BuiltModel>, at: (f64, f64)) -> Self {
        let (bolts, plates) = (common::data_id(), common::data_id());
        let mut assembly = Assembly::default();
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            PLATE, plates, 0.0, true,
        )));
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            BOLT, bolts, 50.0, false,
        )));
        assembly.apply(bolted(JOINT, BOLT, plate, at));
        assembly.apply(AssemblyTransaction::AddPattern(filling(&[BOLT])));
        Self {
            assembly,
            sources: Fixed::of(&[(bolts, source_bolt()), (plates, Arc::clone(plate))]),
            plate: plates,
        }
    }

    /// Builds the plate anew as `plate`.
    fn rebuild(&mut self, plate: Arc<BuiltModel>) {
        self.sources.0.insert(self.plate, Ok(plate));
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly.build(None, &self.sources)
    }

    fn edit(&mut self, change: InstancePatternChange) {
        self.assembly.apply(AssemblyTransaction::EditPattern {
            id: PATTERN,
            change,
        });
    }

    fn edit_joint(&mut self, change: JointChange) {
        self.assembly
            .apply(AssemblyTransaction::EditJoint { id: JOINT, change });
    }

    fn hole_joints(&self, part: u128) -> Vec<HoleJoint> {
        ItemTool::new(&self.assembly, &AssemblySession::default())
            .hole_joints(&[id(part)], &self.build())
    }
}

impl Bolted {
    /// The same with the dialog of the committed `pattern` open.
    fn hole_joints_editing(&self, pattern: Uuid, part: u128) -> Vec<HoleJoint> {
        let mut session = AssemblySession::default();
        let closed = ItemTool::new(&self.assembly, &session);
        let pattern = closed.pattern_to_edit(pattern).expect("the pattern");
        for write in ItemTool::open(DraftItem::Pattern(pattern), false, false) {
            if let Write::Session(change) = write {
                session.apply(change);
            }
        }
        let built = self.assembly.build(Some(&session), &self.sources);
        ItemTool::new(&self.assembly, &session).hole_joints(&[id(part)], &built)
    }

    /// Joins a washer to `copy`, origin on origin.
    fn put_washer_on(&mut self, copy: Uuid) {
        let washers = common::data_id();
        self.sources.0.insert(washers, Ok(source_tube()));
        let washer = instance(WASHER, washers, 60.0, false);
        let origin = |part| {
            let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(part, origin, None)))
        };
        self.assembly
            .apply(AssemblyTransaction::AddInstance(washer));
        self.assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: OTHER,
            first: origin(id(WASHER)),
            second: origin(copy),
            ..Joint::default()
        }));
    }
}

fn assert_washer_on(built: &BuiltAssembly, copy: Uuid) {
    let [washer, copy] = [id(WASHER), copy].map(|part| placement(built, part).translation);
    assert!((washer.vector - copy.vector).norm() < 1e-9, "{washer}");
}

fn placement(built: &BuiltAssembly, id: Uuid) -> Isometry3<f64> {
    let placed = built.model.occurrences.iter().find(|o| o.id == id);
    placed.expect("the part is placed").placement
}

/// Asserts that `built` has a bolt upright in each of `holes` at height `z` and in no other, that
/// of the joint among them.
fn assert_bolts_in(built: &BuiltAssembly, holes: &[(f64, f64)], z: f64) {
    assert_eq!(built.pattern_errors, []);
    assert_eq!(built.joint_errors, []);
    assert_eq!(built.copies.len() + 1, holes.len());
    let bolts = built.copies.iter().map(|c| c.id).chain([id(BOLT)]);
    let placed: Vec<Isometry3<f64>> = bolts.map(|bolt| placement(built, bolt)).collect();
    for (x, y) in holes {
        let hole = Point3::new(*x, *y, z);
        let inside = placed.iter().filter(|bolt| {
            let upright = (*bolt * Vector3::z()).cross(&Vector3::z()).norm() < 1e-6;
            (*bolt * Point3::new(0.5, 0.5, 0.0) - hole).norm() < 1e-6 && upright
        });
        assert_eq!(inside.count(), 1, "one bolt at {hole}");
    }
}

fn spots(range: std::ops::Range<u32>) -> Vec<(f64, f64)> {
    range.map(spot).collect()
}

/// The places of `count` holes a Pattern step makes.
fn around(count: u32) -> Vec<(f64, f64)> {
    (0..count).map(|i| spot(i * 24 / count)).collect()
}

fn ids(built: &BuiltAssembly) -> BTreeSet<Uuid> {
    built.copies.iter().map(|c| c.id).collect()
}

#[test]
fn every_other_hole_of_the_step_gets_a_bolt() {
    let all = spots(0..8);
    assert_bolts_in(&Bolted::new(&drilled(8), spot(0)).build(), &all, TOP);
    assert_bolts_in(&Bolted::new(&drilled(8), spot(5)).build(), &all, TOP);
    let ring = around(8);
    assert_bolts_in(&Bolted::new(&patterned(8), ring[0]).build(), &ring, TOP);
    assert_bolts_in(&Bolted::new(&patterned(8), ring[3]).build(), &ring, TOP);
}

#[test]
fn more_and_fewer_holes_bring_and_take_bolts_that_keep_their_ids() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    let eight = ids(&bolted.build());
    bolted.rebuild(drilled(12));
    let built = bolted.build();
    assert_bolts_in(&built, &spots(0..12), TOP);
    assert!(ids(&built).is_superset(&eight));
    bolted.rebuild(drilled(6));
    let built = bolted.build();
    assert_bolts_in(&built, &spots(0..6), TOP);
    assert!(ids(&built).is_subset(&eight));

    let mut bolted = Bolted::new(&patterned(8), spot(0));
    let eight = ids(&bolted.build());
    bolted.rebuild(patterned(12));
    let built = bolted.build();
    assert_bolts_in(&built, &around(12), TOP);
    assert!(ids(&built).is_superset(&eight));
}

/// The bolt, its copies and the washer on one of them hang on the joint the pattern follows.
#[test]
fn a_washer_on_a_bolt_stays_when_the_joint_the_pattern_follows_goes() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    let copy = bolted.build().copies[2].id;
    bolted.put_washer_on(copy);
    let before = bolted.build();
    assert_washer_on(&before, copy);
    let removed = [AssemblyTransaction::RemoveJoint(JOINT)];
    let kept = bolted.assembly.kept_without(&removed, &before);
    assert_eq!(kept.len(), 2, "the bolt and the washer: {kept:?}");
    for edit in removed.into_iter().chain(kept) {
        bolted.assembly.apply(edit);
    }
    let after = bolted.build();
    assert_eq!(after.copies.len(), 0);
    for part in [id(BOLT), id(WASHER)] {
        let gap = placement(&before, part).inverse() * placement(&after, part);
        assert!(gap.translation.vector.norm() < 1e-9 && gap.rotation.angle() < 1e-9);
    }
}

#[test]
fn a_part_with_one_hole_left_gets_no_copies_and_no_error() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    bolted.rebuild(drilled(1));
    assert_bolts_in(&bolted.build(), &spots(0..1), TOP);
}

#[test]
fn the_pattern_fails_with_the_hole_of_its_joint() {
    let mut bolted = Bolted::new(&drilled(8), spot(7));
    bolted.rebuild(drilled(4));
    let built = bolted.build();
    assert!(built.copies.is_empty());
    assert_eq!(built.joint_errors.len(), 1);
    assert!(
        matches!(
            built.pattern_errors[..],
            [(PATTERN, PatternError::Hole(HoleError::Snap(_)))]
        ),
        "{:?}",
        built.pattern_errors
    );
    assert_eq!(
        built.pattern_errors[0].1.to_string(),
        "The hole this pattern starts from is gone. Edit its joint and pick another hole."
    );
    bolted.rebuild(drilled(8));
    assert_bolts_in(&bolted.build(), &spots(0..8), TOP);
}

#[test]
fn moving_the_joint_to_another_hole_fills_the_one_it_left() {
    let plate = drilled(8);
    let mut bolted = Bolted::new(&plate, spot(0));
    bolted.edit_joint(JointChange::SetSecond(rim(&plate, spot(4), TOP)));
    let built = bolted.build();
    assert_bolts_in(&built, &spots(0..8), TOP);
    let moved = placement(&built, id(BOLT)) * Point3::new(0.5, 0.5, 0.0);
    assert!((moved.x - spot(4).0).abs() < 1e-6, "the first bolt moved");
}

#[test]
fn a_joint_on_no_hole_and_a_deleted_one_place_no_copies() {
    let plate = drilled(8);
    let mut bolted = Bolted::new(&plate, spot(0));
    let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
    let beside = Some(Box::new(Snap::new(id(PLATE), origin, None)));
    bolted.edit_joint(JointChange::SetSecond(beside));
    let errors = |bolted: &Bolted| {
        let built = bolted.build();
        assert!(built.copies.is_empty());
        built.pattern_errors
    };
    let not_in_hole = PatternError::Hole(HoleError::NotInHole);
    assert_eq!(errors(&bolted), [(PATTERN, not_in_hole)]);
    bolted
        .assembly
        .apply(AssemblyTransaction::RemoveJoint(JOINT));
    assert_eq!(errors(&bolted), [(PATTERN, PatternError::JointGone)]);
    bolted.edit(InstancePatternChange::SetJoint(None));
    assert_eq!(errors(&bolted), [(PATTERN, PatternError::NoJoint)]);
}

#[test]
fn copies_take_the_offset_turn_and_flip_of_the_joint() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    bolted.edit_joint(JointChange::SetOffset([0.0, 0.0, 3.0]));
    bolted.edit_joint(JointChange::SetAngle(35.0));
    let assert_same = |bolted: &Bolted| {
        let built = bolted.build();
        let first = placement(&built, id(BOLT));
        assert_eq!(built.copies.len(), 7);
        for copy in &built.copies {
            let turned = placement(&built, copy.id)
                .rotation
                .angle_to(&first.rotation);
            assert!(turned < 1e-9, "{turned}");
        }
        built
    };
    assert_bolts_in(&assert_same(&bolted), &spots(0..8), TOP + 3.0);
    bolted.edit_joint(JointChange::SetFlip(true));
    assert_same(&bolted);
}

#[test]
fn bolts_follow_a_plate_that_moves_and_turns() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    bolted.assembly.apply(AssemblyTransaction::EditInstance {
        id: id(PLATE),
        change: InstanceChange::SetPlacement(Placement {
            translation: [7.0, -3.0, 2.0],
            rotation_deg: [90.0, 0.0, 0.0],
        }),
    });
    let built = bolted.build();
    assert_eq!(built.copies.len(), 7);
    let plate = placement(&built, id(PLATE));
    assert!((plate * Vector3::z()).z.abs() < 1e-9, "the plate stands");
    for (x, y) in spots(1..8) {
        let hole = plate * Point3::new(x, y, TOP);
        let inside = built.copies.iter().filter(|copy| {
            (placement(&built, copy.id) * Point3::new(0.5, 0.5, 0.0) - hole).norm() < 1e-6
        });
        assert_eq!(inside.count(), 1);
    }
}

#[test]
fn holes_of_another_size_or_step_stay_empty() {
    let mut part = plate();
    let through = ExtrudeExtent::ThroughAll;
    drill_at(&mut part, HOLES, &spots(0..4), SMALL, through.clone());
    drill_at(&mut part, 4, &spots(6..9), SMALL, through.clone());
    let wide = HoleKind::Simple { diameter: 3.0 };
    drill_at(&mut part, 5, &spots(12..15), wide, through);
    let bolted = Bolted::new(&built(&part), spot(0));
    assert_bolts_in(&bolted.build(), &spots(0..4), TOP);
}

#[test]
fn a_bolt_and_what_sits_on_it_go_together() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    let tubes = common::data_id();
    bolted.sources.0.insert(tubes, Ok(source_tube()));
    let washer = instance(WASHER, tubes, 19.5, true);
    bolted
        .assembly
        .apply(AssemblyTransaction::AddInstance(washer));
    let parts = vec![id(BOLT), id(WASHER)];
    bolted.edit(InstancePatternChange::SetParts(parts));
    let built = bolted.build();
    assert_eq!(built.copies.len(), 14);
    let between = |bolt, washer| placement(&built, bolt).inverse() * placement(&built, washer);
    let first = between(id(BOLT), id(WASHER));
    for pair in built.copies.chunks(2) {
        assert_eq!(pair[0].key, pair[1].key);
        assert_eq!((pair[0].of, pair[1].of), (id(BOLT), id(WASHER)));
        let apart = between(pair[0].id, pair[1].id).translation.vector - first.translation.vector;
        assert!(apart.norm() < 1e-6, "{apart}");
    }
}

fn wall(center: u32) -> TopoName {
    TopoName {
        step: id(HOLES),
        kind: SubshapeKind::Face,
        tag: NameTag::HoleWall { center, section: 0 },
        parents: Vec::new(),
    }
}

/// The hole `center` of the Hole step, as it is saved.
fn hole(center: u32) -> CopyKey {
    CopyKey::Hole(HoleKey {
        wall: wall(center),
        point: None,
    })
}

#[test]
fn a_hole_left_out_stays_empty() {
    let mut bolted = Bolted::new(&drilled(8), spot(0));
    let before = ids(&bolted.build());
    let left_out = copy_id(PATTERN, &hole(3), id(BOLT));
    assert!(before.contains(&left_out));
    bolted.edit(InstancePatternChange::SetSkipped(hole(3), true));
    let after = ids(&bolted.build());
    assert_eq!(after.len(), 6);
    assert!(!after.contains(&left_out) && after.is_subset(&before));
    bolted.edit(InstancePatternChange::SetSkipped(hole(3), false));
    assert_eq!(ids(&bolted.build()), before);
}

/// The copy at `at`.
fn copy_at(built: &BuiltAssembly, at: (f64, f64)) -> PlacedCopy {
    let hole = Point3::new(at.0, at.1, TOP);
    let mut copies = built.copies.iter().filter(|copy| {
        (placement(built, copy.id) * Point3::new(0.5, 0.5, 0.0) - hole).norm() < 1e-6
    });
    copies.next().expect("a copy lies there").clone()
}

/// The copies of `built` by the place of 24 they lie at.
fn by_place(built: &BuiltAssembly, places: &[u32]) -> Vec<(u32, Uuid)> {
    let id = |i: &u32| (*i, copy_at(built, spot(*i)).id);
    places.iter().map(id).collect()
}

#[test]
fn holes_on_sketch_points_keep_their_copies_when_another_goes() {
    let alone: fn(BuiltModel) -> Arc<BuiltModel> = Arc::new;
    for placed in [alone, in_an_assembly] {
        assert_copies_stay(|picked, gone| placed(pointed(picked, gone).build()));
    }
}

/// `part` placed in an assembly, which another one places.
fn in_an_assembly(part: BuiltModel) -> Arc<BuiltModel> {
    let data = common::data_id();
    let assembly = common::assembly_of(data, &[(77, 0.0, true)]);
    let sources = Fixed::of(&[(data, Arc::new(part))]);
    assembly.build(None, &sources).model
}

fn assert_copies_stay(model: impl Fn(&[u32], &[u32]) -> Arc<BuiltModel>) {
    let all: Vec<u32> = (0..8).collect();
    let mut bolted = Bolted::new(&model(&all, &[]), spot(0));
    let left_out = copy_at(&bolted.build(), spot(4));
    bolted.edit(InstancePatternChange::SetSkipped(left_out.key, true));
    let before = by_place(&bolted.build(), &[1, 3, 5, 6, 7]);
    let on_copy = copy_at(&bolted.build(), spot(5)).id;
    bolted.put_washer_on(on_copy);
    for (part, rest) in [
        // The third point deleted from the sketch, then from the step.
        (model(&all, &[2]), vec![1, 3, 5, 6, 7]),
        (model(&[0, 1, 3, 4, 5, 6, 7], &[]), vec![1, 3, 5, 6, 7]),
        // Clicked off and on again.
        (
            model(&[0, 1, 3, 4, 5, 6, 7, 2], &[]),
            vec![1, 2, 3, 5, 6, 7],
        ),
    ] {
        bolted.rebuild(part);
        let built = bolted.build();
        assert_eq!(built.copies.len(), rest.len());
        assert_eq!(by_place(&built, &[1, 3, 5, 6, 7]), before);
        assert_eq!(built.joint_errors, []);
        assert_washer_on(&built, on_copy);
    }
}

/// A Pattern step copies the holes of two sketch points and the first one goes.
#[test]
fn copied_holes_on_sketch_points_keep_their_copies_too() {
    let model = |gone: &[u32]| {
        let mut part = pointed(&[1, 2, 3], gone);
        let axis = Axis::world(WorldAxis::Z);
        let source = PatternSource::Features(vec![id(HOLES)]);
        let copied = Pattern::Circular {
            source,
            axis,
            count: 3,
            angle: TAU,
        };
        add(&mut part, 4, ModelingOperation::Pattern(copied));
        Arc::new(part.build())
    };
    let mut bolted = Bolted::new(&model(&[]), spot(1));
    let rest = [3, 9, 11, 17, 19];
    let before = by_place(&bolted.build(), &rest);
    bolted.rebuild(model(&[2]));
    let built = bolted.build();
    assert_eq!(built.copies.len(), rest.len());
    assert_eq!(by_place(&built, &rest), before);
}

const COUNTERBORE: HoleKind = HoleKind::Counterbore {
    diameter: 2.0,
    bore_diameter: 4.0,
    bore_depth: 1.0,
};

/// The circle of `radius` at height `z` around the hole of `plate` at `at`.
fn ring(plate: &BuiltModel, at: (f64, f64), z: f64, radius: f64) -> Option<Box<Snap>> {
    let center = Point3::new(at.0, at.1, z);
    let ring = plate.shape.edges().find(|edge| {
        let lies = edge.circle_axis().is_some_and(|axis| {
            let at = axis.location();
            (Point3::new(at.x(), at.y(), at.z()) - center).norm() < 1e-6
        });
        lies && edge
            .circle_radius()
            .is_some_and(|r| (r - radius).abs() < 1e-6)
    });
    let ring = Shape::from_edge(&ring.expect("the hole has that circle"));
    let at = SnapGeometry::CircleCenter(common::reference(plate, &ring));
    Some(Box::new(Snap::new(id(PLATE), at, None)))
}

/// A screw head goes from the top of a counterbore down onto its shoulder.
#[test]
fn a_joint_moved_within_its_hole_keeps_the_copies() {
    let all: Vec<u32> = (0..8).collect();
    let numbered = {
        let mut part = plate();
        let through = ExtrudeExtent::ThroughAll;
        drill_at(&mut part, HOLES, &spots(0..8), COUNTERBORE, through);
        built(&part)
    };
    for plate in [built(&pointed_as(COUNTERBORE, &all, &[])), numbered] {
        let top = ring(&plate, spot(0), 0.0, 2.0);
        let shoulder = ring(&plate, spot(0), 1.0, 1.0);
        let mut bolted = Bolted::new(&plate, spot(0));
        bolted.edit_joint(JointChange::SetSecond(top));
        let copies = |bolted: &Bolted| {
            let built = bolted.build();
            assert_eq!(built.pattern_errors, []);
            let ids: Vec<Uuid> = built.copies.iter().map(|c| c.id).collect();
            (ids, built.copies)
        };
        let (_, full) = copies(&bolted);
        assert_eq!(full.len(), 7);
        let left_out = full[3].key.clone();
        bolted.edit(InstancePatternChange::SetSkipped(left_out, true));
        let (before, _) = copies(&bolted);
        assert_eq!(before.len(), 6);
        bolted.put_washer_on(before[4]);
        bolted.edit_joint(JointChange::SetSecond(shoulder));
        assert_eq!(copies(&bolted).0, before);
        let session = AssemblySession {
            hidden: [before[2]].into(),
            ..AssemblySession::default()
        };
        let built = bolted.assembly.build(Some(&session), &bolted.sources);
        assert_eq!(built.joint_errors, []);
        assert_washer_on(&built, before[4]);
        let hidden = built.model.occurrences.iter().filter(|o| !o.shown);
        assert_eq!(hidden.map(|o| o.id).collect::<Vec<_>>(), [before[2]]);
        // Named like a simple hole, whose ids are pinned below.
        let name = match &full[0].key {
            CopyKey::Hole(HoleKey { wall, .. }) => wall,
            CopyKey::Index(_) => panic!("the copy lies in a hole"),
        };
        assert!([wall(0), wall(1)].contains(name), "{name:?}");
    }
}

/// One bolt sits on the shoulder of a counterbore, the other at the top of the next.
#[test]
fn a_part_at_another_circle_of_a_hole_like_it_does_not_go_along() {
    let plate = built(&pointed_as(COUNTERBORE, &(0..8).collect::<Vec<_>>(), &[]));
    let circles = [(1.0, 1.0), (0.0, 2.0)];
    for [first, second] in [circles, [circles[1], circles[0]]] {
        let mut bolted = Bolted::new(&plate, spot(0));
        bolted.edit_joint(JointChange::SetSecond(ring(
            &plate,
            spot(0),
            first.0,
            first.1,
        )));
        let source = bolted.assembly.instances()[1].source;
        let bolt = instance(SECOND, source, 60.0, false);
        bolted
            .assembly
            .apply(AssemblyTransaction::AddInstance(bolt));
        bolted.assembly.apply(second_bolt(&plate, spot(1)));
        bolted.assembly.apply(AssemblyTransaction::EditJoint {
            id: OTHER,
            change: JointChange::SetSecond(ring(&plate, spot(1), second.0, second.1)),
        });
        bolted.edit(InstancePatternChange::SetParts(vec![id(BOLT), id(SECOND)]));
        let copies = bolted.build().copies;
        assert_eq!(copies.len(), 6);
        assert!(copies.iter().all(|copy| copy.of == id(BOLT)));
    }
}

/// The holes of a gasket extruded from the top of the plate are named after both faces.
#[test]
fn holes_extruded_from_a_drilled_face_keep_their_copies() {
    let gasket = |gone: &[u32]| {
        let mut part = pointed(&(0..8).collect::<Vec<_>>(), gone);
        let plate = built(&part);
        let top = plate.shape.faces().map(|face| Shape::from_face(&face));
        let top = top.into_iter().find(|face| {
            let face = face.as_face().expect("it is a face");
            let at = face.outer_centroid();
            face.surface().as_plane().is_some() && at.is_some_and(|at| (at.z() - TOP).abs() < 1e-6)
        });
        let top = common::reference(&plate, &top.expect("the plate has a top"));
        add(
            &mut part,
            6,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::nil(),
                extent: ExtrudeExtent::Blind { depth: 2.0 },
                picked_mode: Some(ExtrudeMode::NewBody),
                owns_faces: false,
                regions: RegionSelection::Regions(Vec::new()),
                faces: vec![top],
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
        built(&part)
    };
    let above = TOP + 2.0;
    let whole = gasket(&[]);
    let mut bolted = Bolted::new(&whole, spot(0));
    bolted.edit_joint(JointChange::SetSecond(rim(&whole, spot(0), above)));
    let copies = |bolted: &Bolted| -> Vec<(u32, Uuid)> {
        let built = bolted.build();
        assert_eq!(
            (&built.pattern_errors, &built.joint_errors),
            (&vec![], &vec![])
        );
        let place = |copy: &PlacedCopy| {
            let at = placement(&built, copy.id) * Point3::new(0.5, 0.5, 0.0);
            (0..8).find(|i| {
                let (x, y) = spot(*i);
                (at - Point3::new(x, y, above)).norm() < 1e-6
            })
        };
        let placed = built.copies.iter().map(|copy| {
            let place = place(copy).expect("the copy lies in a hole of the gasket");
            (place, copy.id)
        });
        let mut placed: Vec<_> = placed.collect();
        placed.sort_unstable();
        placed
    };
    let mut before = copies(&bolted);
    assert_eq!(before.len(), 7);
    before.retain(|(place, _)| *place != 2);
    bolted.rebuild(gasket(&[2]));
    assert_eq!(copies(&bolted), before);
}

/// The plate as the upper flange of a bracket, whose holes go through both.
#[test]
fn a_hole_through_two_flanges_gets_one_bolt() {
    let mut part = PersistentData::default();
    common::block(&mut part, common::square(30.0), 45.0, 1);
    let holes = spots(0..4);
    drill_at(&mut part, HOLES, &holes, SMALL, ExtrudeExtent::ThroughAll);
    common::slot(&mut part, 5, [5.0, 40.0]);
    let plate = built(&part);
    let mut bolted = Bolted::new(&plate, spot(0));
    for z in [45.0, 5.0] {
        bolted.edit_joint(JointChange::SetSecond(rim(&plate, spot(0), z)));
        let built = bolted.build();
        assert_bolts_in(&built, &holes, z);
        assert_eq!(ids(&built).len(), 3);
    }
}

/// Hidden copies and joints on copies are saved by these ids, so they never change.
#[test]
fn ids_of_copies_in_holes_stay_the_same() {
    let key = |wall, point| CopyKey::Hole(HoleKey { wall, point });
    let copied = TopoName {
        step: id(4),
        kind: SubshapeKind::Face,
        tag: NameTag::PatternInstance { index: 2 },
        parents: vec![wall(0)],
    };
    let cut = TopoName {
        tag: NameTag::ExtrudeSide {
            boundary: CurveFragmentKey {
                entity: id(9),
                start: FragmentStart::Own,
            },
        },
        ..wall(0)
    };
    let extruded = TopoName {
        step: id(6),
        tag: NameTag::FaceExtrudeSide { index: 0 },
        parents: vec![cut.clone(), wall(0)],
        ..wall(0)
    };
    let pinned = [
        hole(1),
        hole(7),
        key(wall(0), Some(id(POINTS))),
        key(copied.clone(), None),
        key(copied, Some(id(POINTS))),
        key(cut, None),
        key(extruded, Some(id(POINTS))),
    ];
    let pinned = pinned.map(|key| copy_id(PATTERN, &key, id(BOLT)).to_string());
    assert_eq!(
        pinned,
        [
            "964d4a7b-1eff-5193-82d6-b5bbb0d71018",
            "7ccde8c1-ac47-52bb-ba22-5aa77e766a91",
            "c5e8c156-3abb-5c1a-8f21-c20669540c71",
            "e56947ca-5ed5-5012-a6a9-46a87c13a450",
            "0ac4508d-e20c-5218-b04f-88613354e8a8",
            "f950dcdf-5d22-5e64-ae5e-c783b9ccd31e",
            "de20b3ef-ca65-58ac-a101-5cb85c8ae1c6",
        ]
    );
}

#[test]
fn a_new_pattern_of_a_joined_bolt_fills_the_free_holes() {
    let plate = drilled(8);
    let mut bolted = Bolted::new(&plate, spot(0));
    bolted
        .assembly
        .apply(AssemblyTransaction::RemovePattern(PATTERN));
    let source = bolted.assembly.instances()[1].source;
    let second = instance(SECOND, source, 60.0, false);
    bolted
        .assembly
        .apply(AssemblyTransaction::AddInstance(second));
    bolted.assembly.apply(second_bolt(&plate, spot(2)));
    let [by] = &bolted.hole_joints(BOLT)[..] else {
        panic!("the bolt has one joint");
    };
    assert_eq!((by.joint, by.holder), (JOINT, id(PLATE)));
    assert_eq!((by.others.len(), by.free()), (7, 6));
    assert_eq!(by.taken, [hole(2)]);

    let built = bolted.build();
    let session = AssemblySession::default();
    let tool = ItemTool::new(&bolted.assembly, &session);
    let pattern = tool.new_pattern(&[id(BOLT)], &built).expect("a pattern");
    let filling = tool.fill_pattern(&[id(BOLT)], &built).expect("a pattern");
    assert_eq!(
        pattern.kind,
        InstancePatternKind::Holes { joint: Some(JOINT) }
    );
    assert_eq!(
        (&filling.kind, &filling.skipped),
        (&pattern.kind, &pattern.skipped)
    );
    bolted
        .assembly
        .apply(AssemblyTransaction::AddPattern(filling));
    assert_eq!(bolted.build().copies.len(), 6);
}

#[test]
fn holes_with_copies_of_another_bolt_count_as_filled() {
    let plate = drilled(8);
    let mut bolted = Bolted::new(&plate, spot(0));
    bolted.edit(InstancePatternChange::SetSkipped(hole(3), true));
    let source = bolted.assembly.instances()[1].source;
    let second = instance(SECOND, source, 60.0, false);
    bolted
        .assembly
        .apply(AssemblyTransaction::AddInstance(second));
    // The second bolt goes into the hole the pattern leaves out, as one taken out of it does.
    bolted.edit(InstancePatternChange::SetSkipped(hole(2), true));
    bolted.assembly.apply(second_bolt(&plate, spot(2)));
    let [by] = &bolted.hole_joints(SECOND)[..] else {
        panic!("the bolt has one joint");
    };
    assert_eq!((by.others.len(), by.free()), (7, 1));
    assert!(!by.taken.contains(&hole(3)));
    // Editing the pattern counts all holes but this one as its own.
    let [by] = &bolted.hole_joints_editing(PATTERN, BOLT)[..] else {
        panic!("the bolt has one joint");
    };
    assert_eq!(by.taken, [hole(2)]);
}

#[test]
fn a_second_pattern_of_a_bolt_finds_the_holes_of_the_first_filled() {
    let plate = drilled(4);
    let mut bolted = Bolted::new(&plate, spot(0));
    let [by] = &bolted.hole_joints(BOLT)[..] else {
        panic!("the bolt has one joint");
    };
    assert_eq!((by.taken.len(), by.free()), (3, 0));
    let built = bolted.build();
    let session = AssemblySession::default();
    let tool = ItemTool::new(&bolted.assembly, &session);
    assert!(tool.fill_pattern(&[id(BOLT)], &built).is_none());
    let second = tool.new_pattern(&[id(BOLT)], &built).expect("a pattern");
    assert!(matches!(second.kind, InstancePatternKind::Linear { .. }));

    // A hole the first leaves out is free for the second.
    bolted.edit(InstancePatternChange::SetSkipped(hole(2), true));
    let built = bolted.build();
    let tool = ItemTool::new(&bolted.assembly, &session);
    let second = tool.new_pattern(&[id(BOLT)], &built).expect("a pattern");
    assert_eq!(
        second.kind,
        InstancePatternKind::Holes { joint: Some(JOINT) }
    );
    assert_eq!(second.skipped, [hole(1), hole(3)]);

    // Once the second fills it, the first does not offer to restore it.
    let left_out = |bolted: &Bolted| {
        let pattern = bolted.assembly.pattern(PATTERN).expect("the first");
        ItemTool::new(&bolted.assembly, &session).left_out(pattern, &bolted.build())
    };
    assert_eq!(left_out(&bolted), [hole(2)]);
    let second = AssemblyTransaction::AddPattern(second);
    bolted.assembly.apply(second);
    assert!(left_out(&bolted).is_empty());
}

/// A pattern of the pattern puts its copies where that one puts them, so they fill none of its
/// holes.
#[test]
fn copies_of_the_edited_pattern_do_not_fill_its_holes() {
    let plate = drilled(4);
    let mut bolted = Bolted::new(&plate, spot(0));
    let copied = InstancePattern {
        id: OTHER,
        parts: vec![PATTERN],
        kind: InstancePatternKind::Circular {
            axis: PatternAxis::world(WorldAxis::Z),
            count: 24,
            angle_deg: 360.0,
        },
        ..filling(&[])
    };
    bolted
        .assembly
        .apply(AssemblyTransaction::AddPattern(copied));
    assert!(bolted.build().copies.len() > 3 * 20);
    let [by] = &bolted.hole_joints_editing(PATTERN, BOLT)[..] else {
        panic!("the bolt has one joint");
    };
    assert_eq!((by.taken.len(), by.free()), (0, 3));
}

fn second_bolt(plate: &BuiltModel, at: (f64, f64)) -> AssemblyTransaction {
    bolted(OTHER, SECOND, plate, at)
}

#[test]
fn a_part_on_no_hole_or_on_a_lone_one_gets_a_row() {
    let mut bolted = Bolted::new(&drilled(1), spot(0));
    bolted
        .assembly
        .apply(AssemblyTransaction::RemovePattern(PATTERN));
    let built = bolted.build();
    let session = AssemblySession::default();
    let tool = ItemTool::new(&bolted.assembly, &session);
    for part in [BOLT, PLATE] {
        assert!(tool.fill_pattern(&[id(part)], &built).is_none());
        let pattern = tool.new_pattern(&[id(part)], &built).expect("a pattern");
        assert!(matches!(pattern.kind, InstancePatternKind::Linear { .. }));
    }
}

/// Two bolts of one plate copied together: each stays in its hole, and only the first goes into
/// the others.
#[test]
fn a_part_in_another_of_the_holes_does_not_go_along() {
    let plate = drilled(8);
    let mut bolted = Bolted::new(&plate, spot(0));
    let source = bolted.assembly.instances()[1].source;
    let second = instance(SECOND, source, 60.0, false);
    let add = AssemblyTransaction::AddInstance(second);
    bolted.assembly.apply(add);
    bolted.assembly.apply(second_bolt(&plate, spot(1)));
    bolted.edit(InstancePatternChange::SetParts(vec![id(BOLT), id(SECOND)]));
    let assert_filled = |built: &BuiltAssembly| {
        assert_eq!(
            (&built.pattern_errors, &built.joint_errors),
            (&vec![], &vec![])
        );
        assert_eq!(built.copies.len(), 6);
        assert!(built.copies.iter().all(|copy| copy.of == id(BOLT)));
        for place in 2..8 {
            copy_at(built, spot(place));
        }
    };
    assert_filled(&bolted.build());

    bolted
        .assembly
        .apply(AssemblyTransaction::RemovePattern(PATTERN));
    let built = bolted.build();
    let session = AssemblySession::default();
    let tool = ItemTool::new(&bolted.assembly, &session);
    let both = [id(BOLT), id(SECOND)];
    let [by, _] = &tool.hole_joints(&both, &built)[..] else {
        panic!("each bolt has a joint");
    };
    assert_eq!(
        (by.free(), &by.taken, &by.held),
        (6, &vec![hole(1)], &vec![hole(1)])
    );
    let pattern = tool.new_pattern(&both, &built).expect("a pattern");
    assert_eq!(pattern.parts, both);
    bolted
        .assembly
        .apply(AssemblyTransaction::AddPattern(pattern));
    assert_filled(&bolted.build());
}

/// A pattern holds 500 copies, so a sheet with more holes is not offered to be filled.
#[test]
fn more_holes_than_a_pattern_holds_are_not_offered() {
    let mut sheet = plate();
    let centers: Vec<(f64, f64)> = (0..502)
        .map(|i| {
            (
                f64::from(i % 25) * 2.3 - 28.0,
                f64::from(i / 25) * 2.3 - 25.0,
            )
        })
        .collect();
    drill_at(
        &mut sheet,
        HOLES,
        &centers,
        SMALL,
        ExtrudeExtent::ThroughAll,
    );
    let bolted = Bolted::new(&built(&sheet), centers[0]);
    let assembly = bolted.build();
    let too_many = PatternError::TooManyHoles {
        holes: 502,
        copies: 501,
    };
    assert_eq!(assembly.pattern_errors, [(PATTERN, too_many)]);
    assert_eq!(
        too_many.to_string(),
        "There are 502 holes like this one. Filling them takes 501 copies, and a pattern holds at most 500."
    );
    let session = AssemblySession::default();
    let tool = ItemTool::new(&bolted.assembly, &session);
    assert!(tool.fill_pattern(&[id(BOLT)], &assembly).is_none());
    assert_eq!(bolted.hole_joints(BOLT)[0].free(), 0);
}
