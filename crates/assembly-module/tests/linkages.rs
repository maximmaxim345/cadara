//! Parts dragged through the loops their joints close, with the build of every frame.

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::LinkageDrag;
use assembly_module::number::Number;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::{AssemblySession, DraftItem};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::transfer::{Reader, Writer};
use module::DataSection;
use nalgebra::Point3;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, face_at, source_cube, Fixed};

const GROUND: u128 = 900;
const CRANK: u128 = 901;
const COUPLER: u128 = 902;
const ROCKER: u128 = 903;
/// Fixed to the end of the rocker, where the coupler hangs on it.
const PIN: u128 = 904;
const FLAG: u128 = 905;

const CRANK_JOINT: u128 = 951;
const COUPLER_JOINT: u128 = 952;
const ROCKER_JOINT: u128 = 953;
const PIN_JOINT: u128 = 954;
const CLOSING: u128 = 955;
const FLAG_JOINT: u128 = 956;

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

#[derive(Clone)]
struct Fixture {
    assembly: Assembly,
    sources: Fixed,
    source: Arc<BuiltModel>,
}

impl Fixture {
    fn new(instances: &[(u128, f64, bool)]) -> Self {
        let source = source_cube();
        let data = data_id();
        Self {
            assembly: assembly_of(data, instances),
            sources: Fixed::of(&[(data, Arc::clone(&source))]),
            source,
        }
    }

    /// `first`'s bottom on `second`'s top, `along` its X and `up` from it.
    fn join(
        &mut self,
        joint: u128,
        kind: JointKind,
        parts: [u128; 2],
        offset: [f64; 2],
        angle: f64,
    ) {
        let snap = |part: u128, at| {
            let at = SnapGeometry::FaceCenter(face_at(&self.source, at));
            Some(Box::new(Snap::new(id(part), at, None)))
        };
        self.assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: id(joint),
            name: format!("Joint {joint}"),
            kind,
            first: snap(parts[0], BOTTOM),
            second: snap(parts[1], TOP),
            offset: [offset[0], 0.0, offset[1]],
            angle_deg: angle,
            ..Joint::default()
        }));
    }

    fn edit(&mut self, joint: u128, change: JointChange) {
        self.assembly.apply(AssemblyTransaction::EditJoint {
            id: id(joint),
            change,
        });
    }

    /// Stores the angle of `joint`.
    fn edit_to(&mut self, joint: &Joint) {
        self.assembly.apply(AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::SetAngle(joint.angle_deg),
        });
    }

    /// A bar hinged on the rocker at 20 degrees.
    fn hang_flag(&mut self) {
        let source = self.assembly.instances()[0].source;
        let flag = common::instance(FLAG, source, 25.0, false);
        self.assembly.apply(AssemblyTransaction::AddInstance(flag));
        let hinge = JointKind::Revolute;
        self.join(FLAG_JOINT, hinge, [FLAG, ROCKER], [30.0, 1.0], 20.0);
    }

    /// Closes the bars of [`open_four_bar`].
    fn close(mut self) -> Self {
        let hinge = JointKind::Revolute;
        self.join(CLOSING, hinge, [PIN, COUPLER], [90.0, -1.0], 0.0);
        self
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly.build(None, &self.sources)
    }

    /// The joints a drag changes as its session shows them, with the build of that frame.
    fn shown(&self, drag: &LinkageDrag) -> (Vec<Joint>, BuiltAssembly) {
        let joints: Vec<Joint> = drag
            .changed()
            .into_iter()
            .map(|value| {
                let mut joint = self.assembly.joint(value.joint).unwrap().clone();
                for change in joint.unbinding(joint.dragged(value.angle_deg, value.offset)) {
                    joint.apply_change(change);
                }
                joint
            })
            .collect();
        let session = AssemblySession {
            drag: joints.iter().cloned().map(DraftItem::Joint).collect(),
            ..AssemblySession::default()
        };
        (joints, self.assembly.build(Some(&session), &self.sources))
    }
}

fn length(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Angles of the coupler and the rocker of [`four_bar`] that close it with the crank at `crank`.
fn closed_at(crank: f64) -> [f64; 2] {
    let a = [
        40.0 * crank.to_radians().cos(),
        40.0 * crank.to_radians().sin(),
    ];
    let reach = length(a, [100.0, 0.0]);
    let along = (reach * reach + 90.0 * 90.0 - 70.0 * 70.0) / (2.0 * reach);
    let off = (90.0 * 90.0 - along * along).sqrt();
    let u = [(100.0 - a[0]) / reach, -a[1] / reach];
    let b = [
        a[0] + u[0] * along - u[1] * off,
        a[1] + u[1] * along + u[0] * off,
    ];
    [
        (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees() - crank,
        b[1].atan2(b[0] - 100.0).to_degrees(),
    ]
}

/// Bars of 40, 90 and 70 mm on a ground of 100 mm, their joints at these angles.
fn four_bar(angles: [f64; 3]) -> Fixture {
    open_four_bar(angles).close()
}

/// [`four_bar`] before its last joint.
fn open_four_bar([crank, coupler, rocker]: [f64; 3]) -> Fixture {
    let mut f = Fixture::new(&[
        (GROUND, 0.0, true),
        (CRANK, 5.0, false),
        (COUPLER, 10.0, false),
        (ROCKER, 15.0, false),
        (PIN, 20.0, false),
    ]);
    let hinge = JointKind::Revolute;
    f.join(CRANK_JOINT, hinge, [CRANK, GROUND], [0.0, 0.0], crank);
    f.join(COUPLER_JOINT, hinge, [COUPLER, CRANK], [40.0, 0.0], coupler);
    f.join(ROCKER_JOINT, hinge, [ROCKER, GROUND], [100.0, 0.0], rocker);
    f.join(PIN_JOINT, JointKind::Rigid, [PIN, ROCKER], [70.0, 0.0], 0.0);
    f
}

/// A four bar the build has to close, which turns the crank past its 50 degrees, with a flag
/// joined before or after the last joint.
fn four_bar_closed_by_the_build(flag_first: bool) -> Fixture {
    let [coupler, rocker] = closed_at(60.0);
    let mut f = open_four_bar([50.0, coupler + 4.0, rocker + 3.0]);
    if flag_first {
        f.hang_flag();
        return f.close();
    }
    let mut f = f.close();
    f.hang_flag();
    f
}

/// Asserts that the bars of `built` stand where a four bar with its crank at `crank` has them.
fn assert_closed_at(built: &BuiltAssembly, crank: f64) {
    assert_built(built);
    let [coupler, rocker] = closed_at(crank);
    let expected = four_bar([crank, coupler, rocker]).build();
    for (part, at) in centers(&expected) {
        let off = apart(at, centers(built)[&part]);
        assert!(off < 1e-6, "{part} is off by {off} at {crank}");
    }
}

fn closed_four_bar() -> Fixture {
    let [coupler, rocker] = closed_at(60.0);
    four_bar([60.0, coupler, rocker])
}

fn center(built: &BuiltAssembly, part: u128) -> [f64; 3] {
    let occurrences = &built.model.occurrences;
    let at = occurrences.iter().find(|o| o.id == id(part)).unwrap();
    (at.placement * Point3::new(0.5, 0.5, 0.5)).into()
}

fn centers(built: &BuiltAssembly) -> BTreeMap<Uuid, [f64; 3]> {
    (built.model.occurrences.iter())
        .map(|o| (o.id, (o.placement * Point3::new(0.5, 0.5, 0.5)).into()))
        .collect()
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (Point3::from(a) - Point3::from(b)).norm()
}

/// 10 mm along X from the center of `part`, whose hinge is under its center.
fn arm(built: &BuiltAssembly, part: u128) -> [f64; 3] {
    let [x, y, z] = center(built, part);
    [x + 10.0, y, z]
}

/// The angle `drag` stores for `joint`, `None` when it keeps it.
fn value_of(drag: &LinkageDrag, joint: u128) -> Option<f64> {
    let changed = drag.changed();
    let value = changed.iter().find(|value| value.joint == id(joint));
    value.map(|value| value.angle_deg)
}

fn limits(min: f64, max: f64) -> JointChange {
    JointChange::SetLimits(JointLimits {
        angle: Limits {
            min: Some(min),
            max: Some(max),
        },
        ..JointLimits::default()
    })
}

fn assert_built(built: &BuiltAssembly) {
    assert!(built.instance_errors.is_empty());
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
}

/// Pulls toward `to`, seen from above.
fn pull(drag: &mut LinkageDrag, to: [f64; 2]) {
    drag.pull([to[0], to[1], 300.0], [0.0, 0.0, -1.0]);
}

/// Where the center of `part` is `degrees` farther round the crank's hinge.
fn around(at: [f64; 3], degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [at[0] - 0.5, at[1] - 0.5];
    [0.5 + x * cos - y * sin, 0.5 + x * sin + y * cos]
}

/// The joint that places a part its loops let move.
fn linkage(freedom: Freedom) -> Option<Uuid> {
    match freedom {
        Freedom::Linkage { joint, .. } => Some(joint),
        _ => None,
    }
}

/// Whether a drag turns a part of a loop about an axis that stays where it is.
fn turns_in_place(freedom: Freedom) -> bool {
    matches!(freedom, Freedom::Linkage { turns_about, .. } if turns_about.is_some())
}

#[test]
fn every_bar_of_a_four_bar_moves_and_the_ground_is_held() {
    let built = closed_four_bar().build();
    assert_built(&built);
    let freedom = |part| built.freedom(id(part));

    assert_eq!(freedom(GROUND), Freedom::Held);
    assert_eq!(linkage(freedom(CRANK)), Some(id(CRANK_JOINT)));
    assert_eq!(linkage(freedom(COUPLER)), Some(id(COUPLER_JOINT)));
    assert_eq!(linkage(freedom(ROCKER)), Some(id(ROCKER_JOINT)));
    assert_eq!(linkage(freedom(PIN)), Some(id(ROCKER_JOINT)));
    let in_place = [CRANK, COUPLER, ROCKER, PIN].map(|part| turns_in_place(freedom(part)));
    assert_eq!(in_place, [true, false, true, true]);

    let mut writer = Writer::new();
    let written = built.write(&mut writer);
    let bytes = writer.message(&written).unwrap();
    let (reader, written) = Reader::read(&bytes).unwrap();
    let written: assembly_module::build::WrittenAssembly = written;
    let read = written.read(&reader).unwrap();
    assert_eq!(linkage(read.freedom(id(PIN))), Some(id(ROCKER_JOINT)));
}

#[test]
fn a_turn_of_the_coupler_pin_in_360_moves_brings_the_four_bar_back() {
    let f = closed_four_bar();
    let start = f.build();
    // The coupler's hinge on the crank turns about the ground's.
    let grab = center(&start, COUPLER);
    let mut drag = LinkageDrag::new(&start, id(COUPLER), grab).unwrap();
    let mut before = centers(&start);
    for degree in 1..=360 {
        pull(&mut drag, around(grab, f64::from(degree)));
        let (_, built) = f.shown(&drag);
        assert_built(&built);
        let after = centers(&built);
        let step = before.iter().map(|(part, at)| apart(*at, after[part]));
        assert!(step.fold(0.0, f64::max) < 4.0, "a bar jumped at {degree}");
        before = after;
    }

    let (joints, end) = f.shown(&drag);
    for (part, at) in centers(&start) {
        assert!(apart(at, centers(&end)[&part]) < 1e-6);
    }
    let stored = |joint: u128| f.assembly.joint(id(joint)).unwrap().angle_deg;
    let shown = |joint: u128| {
        (joints.iter().find(|j| j.id == id(joint))).map_or_else(|| stored(joint), |j| j.angle_deg)
    };
    assert!((shown(CRANK_JOINT) - stored(CRANK_JOINT) - 360.0).abs() < 1e-6);
    assert!((shown(COUPLER_JOINT) - stored(COUPLER_JOINT) + 360.0).abs() < 1e-6);
    assert!((shown(ROCKER_JOINT) - stored(ROCKER_JOINT)).abs() < 1e-6);
}

#[test]
fn a_loop_the_build_closed_starts_to_move_where_it_shows() {
    for flag_first in [false, true] {
        let f = four_bar_closed_by_the_build(flag_first);
        let start = f.build();
        assert_built(&start);
        let grab = arm(&start, CRANK);
        let mut drag = LinkageDrag::new(&start, id(CRANK), grab).unwrap();

        pull(&mut drag, [grab[0], grab[1]]);
        assert_eq!(drag.changed(), []);
        pull(&mut drag, [grab[0], grab[1] + 0.01]);
        // Closing the loop turned the flag that came before the last joint on its hinge.
        assert_eq!(value_of(&drag, FLAG_JOINT).is_some(), flag_first);
        let (_, built) = f.shown(&drag);

        assert_built(&built);
        for (part, at) in centers(&start) {
            let moved = apart(at, centers(&built)[&part]);
            assert!(moved < 0.2, "{part} jumped by {moved}");
        }
    }
}

/// The rocker pulled past either end of its way, dropped there and dragged back.
#[test]
fn a_part_dropped_at_the_end_of_its_way_drags_back() {
    for past in [[-300.0, 0.0], [300.0, 60.0]] {
        let [coupler, rocker] = closed_at(110.0);
        let mut f = four_bar([110.0, coupler, rocker]);
        let built = f.build();
        let start = center(&built, PIN);
        let mut drag = LinkageDrag::new(&built, id(PIN), start).unwrap();
        for step in 1..=40 {
            let part = f64::from(step) / 40.0;
            pull(
                &mut drag,
                [0, 1].map(|axis| start[axis] + (past[axis] - start[axis]) * part),
            );
        }
        let (joints, _) = f.shown(&drag);
        for joint in &joints {
            f.edit_to(joint);
        }
        let built = f.build();
        assert_built(&built);
        let end = center(&built, PIN);
        assert!(apart(start, end) > 10.0);
        for part in [CRANK, COUPLER, ROCKER, PIN] {
            let held = built.freedom(id(part)) == Freedom::Held;
            assert!(!held, "{part} is held at {end:?}");
        }

        let mut drag = LinkageDrag::new(&built, id(PIN), end).unwrap();
        pull(&mut drag, [start[0], start[1]]);
        let (_, back) = f.shown(&drag);
        assert_built(&back);
        assert!(apart(center(&back, PIN), start) < 1e-6);
    }
}

#[test]
fn a_linkage_stops_at_a_limit_of_any_of_its_joints() {
    let [_, rocker] = closed_at(60.0);
    let most = (rocker + 5.0).round();
    for (joint, min, max) in [(ROCKER_JOINT, 0.0, most), (CLOSING, -90.0, 100.0)] {
        let mut f = closed_four_bar();
        let start = f.build();
        f.edit(joint, limits(min, max));
        let grab = center(&start, COUPLER);
        let mut drag = LinkageDrag::new(&f.build(), id(COUPLER), grab).unwrap();
        for degree in 1..=90 {
            pull(&mut drag, around(grab, f64::from(degree)));
        }

        // Read before storing it, which would clamp it.
        assert_eq!(value_of(&drag, joint), Some(max));
        let crank = value_of(&drag, CRANK_JOINT).unwrap();
        assert!((65.0..149.0).contains(&crank), "{crank}");
        assert_closed_at(&f.shown(&drag).1, crank);
    }
}

#[test]
fn a_loop_closed_beyond_a_limit_waits_for_the_drag_to_bring_it_back() {
    let mut f = four_bar_closed_by_the_build(false);
    f.edit(CRANK_JOINT, limits(0.0, 50.0));
    let start = f.build();
    assert_built(&start);
    let grab = arm(&start, CRANK);
    let mut drag = LinkageDrag::new(&start, id(CRANK), grab).unwrap();
    let shown = drag.own().angle_deg;
    assert!(shown > 51.0, "the build turned the crank to {shown}");

    for by in [0.2, 5.0, 0.0, 49.0 - shown + 1.5] {
        pull(&mut drag, around(grab, by));
        drag.snap([(Number::Angle, 50.0)]);
        assert_eq!(drag.changed(), []);
        assert_eq!(drag.own().angle_deg, shown);
        let beyond = drag.beyond().unwrap();
        assert_eq!(beyond.joint, id(CRANK_JOINT));
        assert!(beyond.number == Number::Angle && beyond.above);
        assert_eq!(beyond.limit, 50.0);
    }
    pull(&mut drag, around(grab, 45.0 - shown));
    let crank = value_of(&drag, CRANK_JOINT).unwrap();
    assert!((crank - 45.0).abs() < 1e-6);
    assert_eq!(drag.beyond(), None);
    assert_closed_at(&f.shown(&drag).1, crank);

    pull(&mut drag, around(grab, 5.0));
    assert!((drag.own().angle_deg - 50.0).abs() < 1e-9);
    assert_closed_at(&f.shown(&drag).1, 50.0);
}

#[test]
fn a_door_turns_on_hinges_as_far_out_of_line_as_the_build_accepts() {
    for off in [0.0, 1e-7, 9e-7] {
        let parts = [
            (GROUND, 0.0, true),
            (CRANK, 5.0, false),
            (PIN, 10.0, false),
            (FLAG, 15.0, false),
        ];
        let mut f = Fixture::new(&parts);
        let hinge = JointKind::Revolute;
        f.join(CRANK_JOINT, hinge, [CRANK, GROUND], [0.0, 0.0], 0.0);
        // The upper halves of both hinges, 80 mm above the lower ones.
        f.join(PIN_JOINT, JointKind::Rigid, [PIN, CRANK], [0.0, 80.0], 0.0);
        f.join(
            FLAG_JOINT,
            JointKind::Rigid,
            [FLAG, GROUND],
            [off, 80.0],
            0.0,
        );
        f.join(CLOSING, hinge, [PIN, FLAG], [0.0, 0.0], 0.0);
        let built = f.build();
        assert_built(&built);
        assert_eq!(
            linkage(built.freedom(id(CRANK))),
            Some(id(CRANK_JOINT)),
            "{off}"
        );

        let grab = arm(&built, CRANK);
        let mut drag = LinkageDrag::new(&built, id(CRANK), grab).unwrap();
        for by in [30.0, 90.0, 200.0] {
            pull(&mut drag, around(grab, by));
            let angle = value_of(&drag, CRANK_JOINT).unwrap();
            assert!(
                (angle.rem_euclid(360.0) - by).abs() < 1e-4,
                "{angle} at {off}"
            );
            assert_built(&f.shown(&drag).1);
        }
    }
}

#[test]
fn a_joint_with_an_expression_stands_still_unless_its_own_part_is_dragged() {
    let mut f = closed_four_bar();
    f.assembly
        .apply(AssemblyTransaction::SetParameter(Parameter::new(
            "open", "60 deg",
        )));
    f.edit(
        CRANK_JOINT,
        JointChange::SetExpression(
            Number::Angle,
            Some(Expression::new("open", Units::default())),
        ),
    );
    let built = f.build();
    assert_built(&built);

    assert_eq!(built.freedom(id(ROCKER)), Freedom::Held);
    assert_eq!(built.freedom(id(COUPLER)), Freedom::Held);
    assert_eq!(linkage(built.freedom(id(CRANK))), Some(id(CRANK_JOINT)));

    let grab = center(&built, CRANK);
    let grab = [grab[0] + 10.0, grab[1], grab[2]];
    let mut drag = LinkageDrag::new(&built, id(CRANK), grab).unwrap();
    pull(&mut drag, around(grab, 10.0));
    let (joints, built) = f.shown(&drag);
    assert_built(&built);
    let crank = joints.iter().find(|j| j.id == id(CRANK_JOINT)).unwrap();
    assert!((crank.angle_deg - 70.0).abs() < 1e-6);
    assert!(crank.expressions.is_empty());
}

#[test]
fn an_expression_of_the_closing_joint_holds_nothing_and_stays() {
    let mut f = closed_four_bar();
    f.assembly
        .apply(AssemblyTransaction::SetParameter(Parameter::new(
            "shut", "0 deg",
        )));
    f.edit(
        CLOSING,
        JointChange::SetExpression(
            Number::Angle,
            Some(Expression::new("shut", Units::default())),
        ),
    );
    let built = f.build();
    assert_built(&built);
    assert_eq!(linkage(built.freedom(id(ROCKER))), Some(id(ROCKER_JOINT)));

    let grab = arm(&built, CRANK);
    let mut drag = LinkageDrag::new(&built, id(CRANK), grab).unwrap();
    pull(&mut drag, around(grab, 10.0));

    assert_eq!(value_of(&drag, CLOSING), None);
    let crank = value_of(&drag, CRANK_JOINT).unwrap();
    assert_closed_at(&f.shown(&drag).1, crank);
}

#[test]
fn a_dragged_bar_snaps_its_own_joint_and_the_others_follow() {
    let f = closed_four_bar();
    let start = f.build();
    let grab = center(&start, CRANK);
    let grab = [grab[0] + 10.0, grab[1], grab[2]];
    let mut drag = LinkageDrag::new(&start, id(CRANK), grab).unwrap();
    assert!((drag.radius() - 10.0).abs() < 1e-9);
    for degree in 1..=28 {
        pull(&mut drag, around(grab, f64::from(degree)));
    }
    // Radians and back would store 119.99999999999999 for some of them.
    for degree in (60..=120).rev().step_by(5).chain([90]) {
        drag.snap([(Number::Angle, f64::from(degree))]);
        assert_eq!(drag.own().angle_deg, f64::from(degree));
    }
    let (_, built) = f.shown(&drag);
    assert_built(&built);
    let [coupler, rocker] = closed_at(90.0);
    let expected = four_bar([90.0, coupler, rocker]).build();
    for (part, at) in centers(&expected) {
        assert!(apart(at, centers(&built)[&part]) < 1e-6);
    }

    // The rocker's end keeps it from an angle it can't reach.
    let mut drag = LinkageDrag::new(&start, id(ROCKER), center(&start, PIN)).unwrap();
    let before = drag.own();
    drag.snap([(Number::Angle, before.angle_deg + 120.0)]);
    assert_eq!(drag.own(), before);
}

#[test]
fn a_part_hanging_on_a_loop_turns_on_its_own_joint() {
    let mut f = closed_four_bar();
    f.hang_flag();
    let built = f.build();
    assert_built(&built);

    let Freedom::Joint { joint, .. } = built.freedom(id(FLAG)) else {
        panic!("the flag turns on its hinge alone");
    };
    assert_eq!(joint, id(FLAG_JOINT));
    assert_eq!(linkage(built.freedom(id(ROCKER))), Some(id(ROCKER_JOINT)));
}

#[test]
fn a_part_the_loop_turned_on_its_own_joint_drags_from_where_it_stands() {
    let mut f = four_bar_closed_by_the_build(true);
    let start = f.build();
    assert_built(&start);
    assert_eq!(linkage(start.freedom(id(FLAG))), Some(id(FLAG_JOINT)));

    let grab = arm(&start, FLAG);
    let mut drag = LinkageDrag::new(&start, id(FLAG), grab).unwrap();
    let stood = drag.own().angle_deg;
    assert!((stood - 20.0).abs() > 0.01, "the loop turned the flag");
    let at = center(&start, FLAG);
    let [x, y] = around([10.5, 0.5, 0.0], 25.0);
    pull(&mut drag, [at[0] + x - 0.5, at[1] + y - 0.5]);
    assert!((drag.own().angle_deg - stood - 25.0).abs() < 1e-6);

    let (joints, built) = f.shown(&drag);
    assert_built(&built);
    for (part, at) in centers(&start) {
        assert!(apart(at, centers(&built)[&part]) < 1e-6, "{part} moved");
    }
    for joint in joints {
        f.edit_to(&joint);
    }
    let Freedom::Joint { joint, .. } = f.build().freedom(id(FLAG)) else {
        panic!("the stored flag turns on its hinge alone");
    };
    assert_eq!(joint, id(FLAG_JOINT));
}

#[test]
fn a_part_locked_by_a_second_joint_leaves_the_other_parts_free_whichever_came_first() {
    for hinge_first in [true, false] {
        let parts = [(GROUND, 0.0, true), (CRANK, 5.0, false), (FLAG, 9.0, false)];
        let mut f = Fixture::new(&parts);
        let mut lock = [
            (CRANK_JOINT, JointKind::Revolute),
            (CLOSING, JointKind::Rigid),
        ];
        if !hinge_first {
            lock.reverse();
        }
        for (joint, kind) in lock {
            f.join(joint, kind, [CRANK, GROUND], [0.0, 0.0], 0.0);
        }
        f.join(
            FLAG_JOINT,
            JointKind::Revolute,
            [FLAG, GROUND],
            [30.0, 1.0],
            20.0,
        );
        let built = f.build();
        assert_built(&built);
        assert_eq!(built.freedom(id(CRANK)), Freedom::Held);
        let Freedom::Joint { joint, .. } = built.freedom(id(FLAG)) else {
            panic!("the flag turns on its hinge");
        };
        assert_eq!(joint, id(FLAG_JOINT));
    }
}

#[test]
fn a_loop_without_motion_is_held_or_moves_as_a_loose_group() {
    for grounded in [true, false] {
        let mut f = closed_four_bar();
        if !grounded {
            f.assembly.apply(AssemblyTransaction::EditInstance {
                id: id(GROUND),
                change: assembly_module::assembly::InstanceChange::SetGrounded(false),
            });
        }
        f.join(
            FLAG_JOINT,
            JointKind::Rigid,
            [CRANK, GROUND],
            [0.0, 0.0],
            60.0,
        );
        let built = f.build();
        assert_built(&built);
        let expected = if grounded {
            Freedom::Held
        } else {
            Freedom::Free { root: id(GROUND) }
        };
        for part in [CRANK, COUPLER, ROCKER, PIN] {
            assert_eq!(built.freedom(id(part)), expected);
        }
    }
}

#[test]
fn a_loose_four_bar_moves_its_bars_about_the_part_it_hangs_on() {
    let mut f = closed_four_bar();
    f.assembly.apply(AssemblyTransaction::EditInstance {
        id: id(GROUND),
        change: assembly_module::assembly::InstanceChange::SetGrounded(false),
    });
    let built = f.build();
    assert_built(&built);
    assert_eq!(
        built.freedom(id(GROUND)),
        Freedom::Free { root: id(GROUND) }
    );
    let grab = center(&built, COUPLER);
    let mut drag = LinkageDrag::new(&built, id(COUPLER), grab).unwrap();
    assert_eq!(drag.root(), None);
    pull(&mut drag, around(grab, 5.0));
    let (root, at) = drag.root().unwrap();

    assert_eq!(root, id(GROUND));
    assert_eq!(at, built.model.occurrences[0].placement);
    let (_, moved) = f.shown(&drag);
    assert_built(&moved);
    assert_eq!(center(&moved, GROUND), center(&built, GROUND));
    assert!(apart(center(&moved, COUPLER), center(&built, COUPLER)) > 1.0);
}

/// Copies `part` as `kind` says.
fn copied(f: &mut Fixture, part: u128, kind: InstancePatternKind) {
    let pattern = InstancePattern {
        id: id(970),
        name: "Pattern 1".into(),
        parts: vec![id(part)],
        kind,
        skipped: Vec::new(),
        expressions: Default::default(),
    };
    (f.assembly).apply(AssemblyTransaction::AddPattern(pattern));
}

#[test]
fn a_copy_of_a_bar_pulls_the_whole_four_bar_with_it() {
    let mut f = closed_four_bar();
    let half_turn = InstancePatternKind::Circular {
        axis: PatternAxis::world(WorldAxis::Z),
        count: 2,
        angle_deg: 360.0,
    };
    copied(&mut f, COUPLER, half_turn);
    let start = f.build();
    assert_built(&start);
    let copy = start.copies[0].id;
    assert_eq!(linkage(start.freedom(copy)), Some(id(COUPLER_JOINT)));

    let (part, to_part) = start.pulled(copy);
    assert_eq!(part, id(COUPLER));
    let grab = centers(&start)[&copy];
    let on_part: [f64; 3] = (to_part * Point3::from(grab)).into();
    assert!(apart(on_part, center(&start, COUPLER)) < 1e-9);
    let mut drag = LinkageDrag::new(&start, part, on_part).unwrap();
    // The hand turns the copy's hinge 20 degrees about where it lies, the world's Z.
    let (sin, cos) = 20f64.to_radians().sin_cos();
    let around_hinge = |[x, y, _]: [f64; 3]| {
        let [x, y] = [x + 0.5, y + 0.5];
        [x * cos - y * sin - 0.5, x * sin + y * cos - 0.5]
    };
    let hand = around_hinge(grab);
    let eye = to_part * Point3::new(hand[0], hand[1], 300.0);
    let down = to_part * nalgebra::Vector3::new(0.0, 0.0, -1.0);
    drag.pull(eye.into(), down.into());

    let (_, built) = f.shown(&drag);
    assert_closed_at(&built, 80.0);
    let [x, y, _] = centers(&built)[&copy];
    assert!((x - hand[0]).hypot(y - hand[1]) < 1e-6);
}

#[test]
fn a_loop_held_by_a_copy_of_its_own_bar_does_not_drag() {
    let mut f = Fixture::new(&[
        (GROUND, 0.0, true),
        (CRANK, 5.0, false),
        (FLAG, 10.0, false),
    ]);
    let hinge = JointKind::Revolute;
    f.join(CRANK_JOINT, hinge, [CRANK, GROUND], [0.0, 0.0], 0.0);
    f.join(FLAG_JOINT, hinge, [FLAG, CRANK], [0.0, 0.0], 0.0);
    let row = InstancePatternKind::Linear {
        direction: PatternAxis::world(WorldAxis::X),
        count: 2,
        spacing: 30.0,
    };
    copied(&mut f, CRANK, row);
    let copy = f.build().copies[0].id;
    // The copy turns with the crank and would take the closing joint off the flag.
    f.join(CLOSING, hinge, [FLAG, copy.as_u128()], [-30.0, 0.0], 0.0);
    let built = f.build();
    assert_built(&built);
    assert_eq!(built.freedom(id(CRANK)), Freedom::Held);
    assert_eq!(built.freedom(id(FLAG)), Freedom::Held);
    assert_eq!(built.freedom(copy), Freedom::Held);
}
