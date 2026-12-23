//! Motion links between gears: the numbers their teeth give, `Interlock teeth`, what names teeth
//! that can't mesh, and teeth that changed since.

use assembly_module::assembly::{
    Assembly, AssemblyTransaction, Instance, InstanceChange, InstanceTarget,
};
use assembly_module::build::BuiltAssembly;
use assembly_module::gears::{GearPair, Misfit};
use assembly_module::interference::{compare, Overlap};
use assembly_module::joint::{Joint, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::motion_link::{LinkedMotion, MotionLink};
use assembly_module::session::{AssemblySession, DraftItem};
use assembly_module::tool::motion_link::LinkTeeth;
use assembly_module::tool::{ItemTool, Writes};
use modeling_module::operation::gear::{Gear, GearCenter};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::transfer::{Reader, Writer};
use module::tool::{Batches, Write};
use module::DataSection;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, at, cube, data_id, face_at, instance, Fixed};

const BASE: u128 = 900;
const ONE: u128 = 901;
const TWO: u128 = 902;
/// The joints of [`ONE`] and [`TWO`] on [`BASE`].
const FIRST: u128 = 1;
const SECOND: u128 = 2;

const GEAR: u128 = 300;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

fn gear(teeth: u32) -> Gear {
    Gear {
        teeth,
        ..Gear::default()
    }
}

/// A part with one step, `gear`.
fn part(gear: Gear) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, GEAR, ModelingOperation::Gear(gear));
    pd
}

fn origin(axis: WorldAxis) -> SnapGeometry {
    SnapGeometry::Origin { axis }
}

/// A cube on the ground and gears on it, with the Motion link dialog.
struct Bench {
    assembly: Assembly,
    sources: Fixed,
    /// The parts of [`ONE`] and [`TWO`].
    parts: [DataId; 2],
    session: AssemblySession,
    batches: Batches<()>,
}

/// How a gear is held on the base.
#[derive(Clone, Copy, Default)]
struct Held {
    /// The center of its axis on the base.
    at: [f64; 2],
    /// Whether it lies turned over.
    over: bool,
    /// Whether the joint has the base as its first part.
    base_first: bool,
    angle: f64,
    /// How far its center is from the base along the axis.
    up: f64,
}

impl Bench {
    fn new(gears: [PersistentData; 2], held: [Held; 2]) -> Self {
        let mut base = PersistentData::default();
        cube(&mut base, 0.0, 100);
        let ids = [data_id(), data_id(), data_id()];
        let [first, second] = gears.map(|gear| Arc::new(gear.build()));
        let mut bench = Self {
            assembly: Assembly::default(),
            sources: Fixed::of(&[
                (ids[0], Arc::new(base.build())),
                (ids[1], first),
                (ids[2], second),
            ]),
            parts: [ids[1], ids[2]],
            session: AssemblySession::default(),
            batches: Batches::default(),
        };
        for (part, data) in [BASE, ONE, TWO].into_iter().zip(ids) {
            bench.apply(AssemblyTransaction::AddInstance(instance(
                part,
                data,
                0.0,
                part == BASE,
            )));
        }
        for (joint, part, held) in [(FIRST, ONE, held[0]), (SECOND, TWO, held[1])] {
            bench.join(joint, [part, BASE], held);
        }
        bench
    }

    /// Both gears on the base as far apart as they need, the second `around` the first in degrees.
    fn apart(gears: [Gear; 2], around: f64, [first, second]: [Held; 2]) -> Self {
        let distance = gears[0].partner(gears[1].teeth).distance;
        let (sin, cos) = around.to_radians().sin_cos();
        let [x, y] = [distance * cos, distance * sin];
        // A joint turns about the origin of the base, its first part, so that gear sits there.
        let [first, second] = if second.base_first {
            [
                Held {
                    at: [-x, -y],
                    ..first
                },
                second,
            ]
        } else {
            [
                first,
                Held {
                    at: [x, y],
                    ..second
                },
            ]
        };
        Self::new(gears.map(part), [first, second])
    }

    fn apply(&mut self, change: AssemblyTransaction) {
        self.assembly.apply(change);
    }

    fn join(&mut self, joint: u128, [part, on]: [u128; 2], held: Held) {
        let snap = |part| Some(Box::new(Snap::new(id(part), origin(WorldAxis::Z), None)));
        let [x, y] = held.at;
        let (first, second) = if held.base_first {
            (snap(on), snap(part))
        } else {
            (snap(part), snap(on))
        };
        self.apply(AssemblyTransaction::AddJoint(Joint {
            id: id(joint),
            name: format!("Revolute {joint}"),
            kind: JointKind::Revolute,
            first,
            second,
            offset: [x, y, held.up],
            angle_deg: held.angle,
            flip: !held.over,
            together: true,
            ..Joint::default()
        }));
    }

    fn edit(&mut self, joint: u128, change: JointChange) {
        let id = id(joint);
        self.apply(AssemblyTransaction::EditJoint { id, change });
    }

    fn build(&self) -> BuiltAssembly {
        let built = self.assembly.build(Some(&self.session), &self.sources);
        assert_eq!(built.joint_errors, []);
        assert_eq!(built.link_errors, []);
        built
    }

    const fn tool(&self) -> ItemTool<'_> {
        ItemTool::new(&self.assembly, &self.session)
    }

    fn write(&mut self, writes: Writes) {
        for write in writes {
            match write {
                Write::Persistent(tx) => self.assembly.apply(tx),
                Write::Session(change) => self.session.apply(change),
            }
        }
    }

    fn change(&mut self, edits: Vec<AssemblyTransaction>) {
        let built = self.build();
        let writes = ItemTool::new(&self.assembly, &self.session).edit(
            &mut self.batches,
            None,
            edits,
            Some(&built),
        );
        self.write(writes);
    }

    /// Opens the dialog on a new link of the joints `from`.
    fn open(&mut self, from: &[u128]) {
        let from: Vec<Uuid> = from.iter().copied().map(id).collect();
        let link = (self.tool().new_link(&from, Some(&self.build()))).expect("two joints turn");
        self.write(ItemTool::open(DraftItem::MotionLink(link), true, false));
    }

    fn pick(&mut self, side: usize, joint: u128) {
        let edits = self
            .tool()
            .pick_linked(side, id(joint), Some(&self.build()))
            .expect("the joint turns");
        self.change(edits);
    }

    fn interlock(&mut self) {
        self.change(self.tool().interlocked(Some(&self.build())));
    }

    fn accept(&mut self) {
        self.write(self.tool().accept(Some(&self.build())));
    }

    /// The motion in the dialog, else of the last link.
    fn motion(&self) -> &LinkedMotion {
        let committed = || self.assembly.motion_links().last().map(|link| &link.motion);
        let drafted = self.tool().motion_link().map(|link| &link.motion);
        drafted.or_else(committed).expect("a link is there")
    }

    fn numbers(&self) -> [f64; 2] {
        self.motion()
            .both()
            .expect("both joints are picked")
            .map(|side| side.per)
    }

    fn pair(&self) -> Option<GearPair> {
        self.build().gear_pair(self.motion())
    }

    /// The volume both gears share.
    fn overlap(&self) -> f64 {
        let built = self.build();
        let part = |part| (built.model.occurrences.iter()).find(|o| o.id == id(part));
        match compare(part(ONE).unwrap(), part(TWO).unwrap()) {
            Overlap::Clear | Overlap::Contact => 0.0,
            Overlap::Interference { volume, .. } => volume,
            Overlap::Failed => panic!("the kernel compares two gears"),
        }
    }

    /// Where the joints of both gears stand, in degrees.
    fn angles(&self) -> [f64; 2] {
        let built = self.build();
        [FIRST, SECOND].map(|joint| built.stands(id(joint)).unwrap().angle_deg)
    }
}

/// Links and interlocks two gears that lie as `over` says, held by either part of their joints,
/// the second at an odd place around the first, and turns them on.
#[track_caller]
fn assert_runs(over: [bool; 2]) {
    for base_first in [[false, false], [true, false], [false, true]] {
        let held = [0, 1].map(|side| Held {
            over: over[side],
            base_first: base_first[side],
            angle: [3.0, 11.0][side],
            // Turned over it grows down, so it starts where the other ends.
            up: if over[side] { 10.0 } else { 0.0 },
            ..Held::default()
        });
        let first = Gear {
            turn: 0.1,
            ..gear(12)
        };
        let mut bench = Bench::apart([first, gear(17)], 37.0, held);
        bench.open(&[FIRST, SECOND]);
        assert_eq!(bench.numbers(), [17.0, 12.0]);
        assert_eq!(bench.motion().teeth, Some([12, 17]));
        bench.interlock();
        bench.accept();
        // Teeth rolled the wrong way or at another ratio run into each other.
        bench.edit(FIRST, JointChange::SetAngle(100.0));
        assert_eq!(bench.pair().unwrap().interlocked(), Some(true));
        assert_eq!(bench.pair().unwrap().misfit(), None);
        let volume = bench.overlap();
        assert!(volume < 1e-6, "{base_first:?}: {volume}");
    }
}

#[test]
fn gears_that_lie_alike_run_together() {
    assert_runs([false, false]);
}

#[test]
fn gears_that_both_lie_turned_over_run_together() {
    assert_runs([true, true]);
}

#[test]
fn a_second_gear_turned_over_runs_with_the_first() {
    assert_runs([false, true]);
}

#[test]
fn a_first_gear_turned_over_runs_with_the_second() {
    assert_runs([true, false]);
}

#[test]
fn interlocking_turns_the_second_gear_the_short_way_and_is_one_undo_step() {
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    assert!(bench.overlap() > 1.0, "teeth stand on teeth");
    bench.open(&[FIRST, SECOND]);
    assert_eq!(bench.angles(), [0.0, 0.0], "linking moves nothing");
    assert_eq!(bench.pair().unwrap().interlocked(), Some(false));
    bench.interlock();
    let [first, second] = bench.angles();
    assert!(first.abs() < 1e-9);
    assert!(
        (second.abs() - 4.5).abs() < 1e-9,
        "half a tooth is 4.5°, not {second}°"
    );
    assert_eq!(bench.pair().unwrap().interlocked(), Some(true));

    let writes = ItemTool::undo(&mut bench.batches, false);
    bench.write(writes);
    assert_eq!(bench.angles(), [0.0, 0.0]);
    let writes = ItemTool::undo(&mut bench.batches, true);
    bench.write(writes);
    bench.accept();
    assert_eq!(bench.angles(), [first, second]);
    let stored = bench.assembly.joint(id(SECOND)).unwrap().angle_deg;
    assert!((stored - second).abs() < 1e-9, "Accept stores the turn");
}

#[test]
fn a_limit_of_the_second_joint_turns_it_the_other_way() {
    let mut bench = Bench::apart([gear(20), gear(40)], 1.0, [Held::default(); 2]);
    let turns = |bench: &mut Bench| {
        bench.open(&[FIRST, SECOND]);
        bench.interlock();
        let [_, second] = bench.angles();
        bench.write(bench.tool().cancel());
        second
    };
    let short = turns(&mut bench);
    let angle = if short > 0.0 {
        Limits {
            min: None,
            max: Some(0.0),
        }
    } else {
        Limits {
            min: Some(0.0),
            max: None,
        }
    };
    let limits = JointLimits {
        angle,
        offset: Limits::default(),
    };
    bench.edit(SECOND, JointChange::SetLimits(limits));
    let long = turns(&mut bench);
    assert!((short - long).abs() - 9.0 < 1e-9, "{short}° or {long}°");
    assert!(short * long < 0.0, "{short}° or {long}°");
}

#[test]
fn a_typed_number_stays_and_the_teeth_can_be_used_later() {
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    bench.open(&[FIRST]);
    bench.change(bench.tool().with_per(0, 90.0, None));
    bench.pick(1, SECOND);
    assert_eq!(bench.numbers(), [90.0, 360.0]);
    assert!(!bench.motion().reversed);
    let teeth = |bench: &Bench| LinkTeeth::of(bench.motion(), &bench.build());
    assert_eq!(teeth(&bench), Some(LinkTeeth::Unused([20, 40])));

    bench.change(bench.tool().with_teeth_used(Some(&bench.build())));
    assert_eq!(bench.numbers(), [40.0, 20.0]);
    assert!(bench.motion().reversed);
    assert_eq!(teeth(&bench), Some(LinkTeeth::Used([20, 40])));

    bench.change(bench.tool().with_per(1, 21.0, None));
    assert_eq!(bench.numbers(), [40.0, 21.0]);
    assert_eq!(teeth(&bench), Some(LinkTeeth::Unused([20, 40])));
}

#[test]
fn another_joint_drops_the_numbers_of_the_teeth_before() {
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    // A cube on the base turns without teeth.
    let base = bench.assembly.instance(id(BASE)).unwrap().source;
    bench.apply(AssemblyTransaction::AddInstance(instance(
        903, base, 0.0, false,
    )));
    bench.join(3, [903, BASE], Held::default());
    bench.open(&[FIRST, SECOND]);
    assert_eq!(bench.numbers(), [40.0, 20.0]);
    bench.pick(1, 3);
    assert_eq!(bench.numbers(), [360.0, 360.0]);
    assert_eq!(bench.motion().teeth, None);
    assert!(!bench.motion().reversed);
    bench.pick(1, SECOND);
    assert_eq!(bench.numbers(), [40.0, 20.0]);
    bench.change(bench.tool().clear_linked(0));
    assert_eq!(bench.motion().sides[1].unwrap().per, 360.0);
    bench.pick(0, FIRST);
    assert_eq!(bench.numbers(), [40.0, 20.0]);
}

#[test]
fn changed_teeth_are_named_until_the_link_takes_them() {
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    bench.open(&[FIRST, SECOND]);
    bench.change(bench.tool().link_reversed(Some(&bench.build())));
    bench.accept();
    let link = bench.assembly.motion_links()[0].id;
    assert_eq!(bench.tool().new_teeth(link, &bench.build()), None);

    let new = Arc::new(part(gear(60)).build());
    bench.sources.0.insert(bench.parts[1], Ok(new));
    let changed = LinkTeeth::Changed {
        was: [20, 40],
        now: [20, 60],
    };
    let teeth = |bench: &Bench| LinkTeeth::of(bench.motion(), &bench.build());
    assert_eq!(teeth(&bench), Some(changed));
    let before = bench.angles();
    let change = (bench.tool())
        .new_teeth(link, &bench.build())
        .expect("the teeth changed");
    bench.apply(change);
    assert_eq!(bench.numbers(), [60.0, 20.0]);
    assert!(!bench.motion().reversed, "the direction set by hand stays");
    assert_eq!(teeth(&bench), Some(LinkTeeth::Used([20, 60])));
    assert_eq!(bench.angles(), before);
}

#[test]
fn a_misfit_is_named_with_its_numbers() {
    let misfit = |gears: [Gear; 2], held: [Held; 2]| {
        let mut bench = Bench::new(gears.map(part), held);
        bench.open(&[FIRST, SECOND]);
        bench.pair().expect("both joints turn a gear").misfit()
    };
    let beside = |x: f64| {
        let second = Held {
            at: [x, 0.0],
            ..Held::default()
        };
        [Held::default(), second]
    };
    assert_eq!(misfit([gear(20), gear(40)], beside(60.0)), None);
    assert_eq!(misfit([gear(20), gear(40)], beside(60.005)), None);
    let Some(Misfit::Distance { is, needed }) = misfit([gear(20), gear(40)], beside(62.5)) else {
        panic!("2.5 mm are too far");
    };
    assert!((is - 62.5).abs() < 1e-9 && (needed - 60.0).abs() < 1e-9);
    let fine = Gear {
        module: 1.5,
        ..gear(40)
    };
    assert_eq!(
        misfit([gear(20), fine], beside(60.0)),
        Some(Misfit::Modules([2.0, 1.5]))
    );
    // Turned over, the second one grows down from where the first starts.
    let [first, second] = beside(60.0);
    let over = Held {
        over: true,
        ..second
    };
    let Some(Misfit::Apart(gap)) = misfit([gear(20), gear(40)], [first, over]) else {
        panic!("the gears only share a plane");
    };
    assert!(gap.abs() < 1e-9);
}

#[test]
fn tilted_axes_never_mesh() {
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    let second = Snap::new(id(BASE), origin(WorldAxis::X), None);
    bench.edit(SECOND, JointChange::SetSecond(Some(Box::new(second))));
    bench.open(&[FIRST, SECOND]);
    let pair = bench.pair().expect("both joints turn a gear");
    assert_eq!(bench.numbers(), [40.0, 20.0]);
    let Some(Misfit::Tilted(angle)) = pair.misfit() else {
        panic!("the axes cross");
    };
    assert!((angle - 90.0).abs() < 1e-9);
    assert!(pair.interlocking().is_empty());
    assert_eq!(pair.interlocked(), None);
}

#[test]
fn only_one_gear_on_the_axis_of_the_joint_counts() {
    let on = |x: f64| {
        let mut both = part(gear(20));
        let moved = MoveBody {
            body: both.build().bodies.first().map(|body| body.id.clone()),
            pivot: [0.0; 3],
            placement: at(x),
        };
        add(&mut both, 301, ModelingOperation::Move(moved));
        both
    };
    let teeth = |first: PersistentData| {
        let mut bench = Bench::new([first, part(gear(40))], [Held::default(); 2]);
        bench.open(&[FIRST, SECOND]);
        bench.motion().teeth
    };
    assert_eq!(teeth(on(0.0)), Some([20, 40]));
    assert_eq!(teeth(on(0.001)), None, "the gear moved off the axis");

    let mut beside = on(100.0);
    add(&mut beside, 302, ModelingOperation::Gear(gear(12)));
    assert_eq!(
        teeth(beside),
        Some([12, 40]),
        "the moved gear lies elsewhere"
    );

    let mut twice = on(0.0);
    let upper = Gear {
        new_body: true,
        ..gear(12)
    };
    add(&mut twice, 302, ModelingOperation::Gear(upper));
    assert_eq!(teeth(twice), None, "two gears turn about the axis");
}

#[test]
fn a_moved_gear_turns_from_where_it_was_moved() {
    let mut first = part(gear(12));
    let moved = MoveBody {
        body: first.build().bodies.first().map(|body| body.id.clone()),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0, 0.0, 2.0],
            rotation_deg: [0.0, 0.0, 13.0],
        },
    };
    add(&mut first, 301, ModelingOperation::Move(moved));
    let second = Held {
        at: [29.0, 0.0],
        ..Held::default()
    };
    let mut bench = Bench::new([first, part(gear(17))], [Held::default(), second]);
    bench.open(&[FIRST, SECOND]);
    bench.interlock();
    assert!(bench.overlap() < 1e-6);
}

#[test]
fn a_grounded_gear_and_its_ends_count_but_not_gears_on_other_parts() {
    // The base hangs on the gear on the ground, by the middle of its flat end.
    let mut bench = Bench::apart([gear(20), gear(40)], 0.0, [Held::default(); 2]);
    for (part, grounded) in [(BASE, false), (ONE, true)] {
        bench.apply(AssemblyTransaction::EditInstance {
            id: id(part),
            change: InstanceChange::SetGrounded(grounded),
        });
    }
    let built = bench.build();
    let model = &built.model.occurrences[1].source;
    let first = Snap::new(
        id(ONE),
        SnapGeometry::FaceCenter(face_at(model, [0.0; 3])),
        None,
    );
    bench.edit(FIRST, JointChange::SetFirst(Some(Box::new(first))));
    bench.edit(FIRST, JointChange::SetFlip(false));
    bench.open(&[FIRST, SECOND]);
    assert_eq!(bench.motion().teeth, Some([20, 40]));
    bench.interlock();
    assert!(bench.overlap() < 1e-6);
    bench.write(bench.tool().cancel());

    // A gear on the first one doesn't roll on it as on the base.
    let second = Snap::new(id(ONE), origin(WorldAxis::Z), None);
    bench.edit(SECOND, JointChange::SetSecond(Some(Box::new(second))));
    bench.open(&[FIRST, SECOND]);
    assert_eq!(bench.motion().teeth, None);
}

#[test]
fn one_body_of_a_part_brings_only_its_own_gear() {
    let mut both = part(gear(20));
    let upper = Gear {
        new_body: true,
        center: GearCenter::Origin,
        ..gear(12)
    };
    add(&mut both, 302, ModelingOperation::Gear(upper));
    let model = both.build();
    let small = (model.bodies.iter())
        .find(|body| body.has_gear(id(302)))
        .expect("the second gear is a body")
        .id
        .clone();
    let mut bench = Bench::new([both, part(gear(40))], [Held::default(); 2]);
    let placed = Instance {
        target: InstanceTarget::Body(small),
        ..instance(903, bench.parts[0], 0.0, false)
    };
    bench.apply(AssemblyTransaction::AddInstance(placed));
    bench.join(3, [903, BASE], Held::default());
    bench.open(&[3, SECOND]);
    assert_eq!(bench.motion().teeth, Some([12, 40]));
}

#[test]
fn a_model_read_from_a_message_has_its_gears() {
    let model = Arc::new(part(gear(20)).build());
    assert_eq!(model.gears.len(), 1);
    let mut writer = Writer::new();
    let index = writer.model(&model);
    let bytes = writer.finish(&index).expect("the kernel writes a gear");
    let (reader, index) = Reader::read(&bytes).expect("the message reads");
    assert_eq!(reader.model(index).unwrap().gears, model.gears);
}

#[test]
fn a_link_saved_without_teeth_reads_and_one_without_them_is_saved_as_before() {
    let mut link = MotionLink::default();
    let text = serde_json::to_string(&link).unwrap();
    assert!(!text.contains("teeth"), "{text}");
    assert_eq!(serde_json::from_str::<MotionLink>(&text).unwrap(), link);
    link.motion.teeth = Some([20, 40]);
    let text = serde_json::to_string(&link).unwrap();
    assert_eq!(serde_json::from_str::<MotionLink>(&text).unwrap(), link);
}
