//! Which parts lie where their joints put them, held against builds: the stored place of such a
//! part changes nothing, that of any other moves it.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use assembly_module::number::{Expressions, Number};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternKind, PatternAxis,
};
use common::{assembly_of, data_id, source_cube, Fixed};
use modeling_module::expression::{Expression, Units};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::placement::MovedNumbers;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use uuid::Uuid;

const PARTS: u128 = 5;
const ROW: Uuid = Uuid::from_u128(20);

fn id(part: u128) -> Uuid {
    Uuid::from_u128(part)
}

fn joint(number: u128, first: Uuid, second: Uuid, together: bool) -> AssemblyTransaction {
    let snap = |instance| {
        let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(instance, origin, None)))
    };
    AssemblyTransaction::AddJoint(Joint {
        id: id(30 + number),
        kind: JointKind::Ball,
        first: snap(first),
        second: snap(second),
        axis: JointAxis::Z,
        together,
        ..Joint::default()
    })
}

/// Two copies of the first part along Y.
fn row() -> AssemblyTransaction {
    AssemblyTransaction::AddPattern(InstancePattern {
        id: ROW,
        name: "Pattern 1".into(),
        parts: vec![id(1)],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::Y),
            count: 3,
            spacing: 7.0,
        },
        skipped: Vec::new(),
        expressions: Expressions::default(),
    })
}

/// Where the build puts `part`.
fn lies(assembly: &Assembly, sources: &Fixed, part: Uuid) -> [f64; 3] {
    let built = assembly.build(None, sources);
    let at = built
        .model
        .occurrences
        .iter()
        .find(|o| o.id == part)
        .unwrap();
    let at = at.placement.translation.vector;
    [at.x, at.y, at.z]
}

/// A small xorshift, so a failure repeats.
struct Rng(u64);

impl Rng {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}

/// A loop of three balls through the grounded first part, and a fourth part hung on the second.
fn triangle() -> Assembly {
    let parts = [
        (1, 0.0, true),
        (2, 20.0, false),
        (3, 40.0, false),
        (4, 60.0, false),
    ];
    let mut assembly = assembly_of(data_id(), &parts);
    for (number, first, second) in [(0, 2, 1), (1, 3, 2), (2, 3, 1), (3, 4, 2)] {
        assembly.apply(joint(number, id(first), id(second), true));
    }
    assembly
}

#[test]
fn the_places_beside_a_formula_in_a_loop_tell_which_way_it_folds() {
    let hang = |assembly: &Assembly| [1, 2, 3, 4].map(|part| assembly.hangs_on_joints(id(part)));
    let read = |assembly: &mut Assembly, number: u128| {
        let formula = Expression::new("crank", Units::default());
        assembly.apply(AssemblyTransaction::EditJoint {
            id: id(30 + number),
            change: JointChange::SetExpression(Number::Angle, Some(formula)),
        });
    };
    let plain = triangle();
    assert_eq!(hang(&plain), [false, true, true, true]);
    let mut looped = plain.clone();
    read(&mut looped, 1);
    assert_eq!(hang(&looped), [false, false, false, true]);
    // No other joint holds the fourth part, so its joint alone tells where it lies.
    let mut beside = plain;
    read(&mut beside, 3);
    assert_eq!(hang(&beside), [false, true, true, true]);
}

#[test]
fn only_the_stored_place_of_a_part_on_no_joint_moves_it() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut seen = [0; 2];
    for round in 0..300 {
        let parts: Vec<(u128, f64, bool)> = (1..=PARTS)
            .map(|n| {
                (
                    n,
                    20.0 * f64::from(u32::try_from(n).unwrap()),
                    rng.below(4) == 0,
                )
            })
            .collect();
        let mut assembly = assembly_of(cube, &parts);
        let patterned = rng.below(2) == 0;
        if patterned {
            assembly.apply(row());
        }
        let mut ends: Vec<Uuid> = (1..=PARTS).map(id).collect();
        if patterned {
            ends.extend([1, 2].map(|n| copy_id(ROW, &CopyKey::Index(n), id(1))));
        }
        let together = rng.below(2) == 0;
        for number in 0..rng.below(5) {
            let mut end = || ends[usize::try_from(rng.below(ends.len() as u64)).unwrap()];
            let (first, second) = (end(), end());
            if first != second {
                assembly.apply(joint(number.into(), first, second, together));
            }
        }
        // A joint that fails holds nothing, which only a build knows.
        if !assembly.build(None, &sources).joint_errors.is_empty() {
            continue;
        }
        for part in (1..=PARTS).map(id) {
            let mut moved = assembly.clone();
            moved.apply(AssemblyTransaction::EditInstance {
                id: part,
                change: InstanceChange::MoveNumbers(MovedNumbers {
                    translation: [None, None, Some(3.0)],
                    rotation_deg: None,
                }),
            });
            if !moved.build(None, &sources).joint_errors.is_empty() {
                continue;
            }
            let hangs = assembly.hangs_on_joints(part);
            let [was, is] = [&assembly, &moved].map(|a| lies(a, &sources, part));
            let stays = (0..3).all(|i| (was[i] - is[i]).abs() < 1e-6);
            assert_eq!(hangs, stays, "round {round}, {part}: {assembly:#?}");
            seen[usize::from(hangs)] += 1;
        }
    }
    assert!(seen.iter().all(|seen| *seen > 100), "{seen:?}");
}
