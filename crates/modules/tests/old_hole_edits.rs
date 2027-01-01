//! A hole saved without a `drill` that one person changes while another opens it
//! (`docs/specs/hole.md`).

#[path = "common/peers.rs"]
mod peers;

use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleChange, HoleKind};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Delete, ModelingTransaction, PersistentData};
use module::DataSection;
use peers::{
    assert_alike, both_orders, bracket_of, commit_all, create, plain_rectangle, sync, Peer,
};
use project::ModuleRegistry;
use std::f64::consts::PI;
use uuid::Uuid;

const HOLE: Uuid = Uuid::from_u128(0x701);

/// Alex's 10 mm high bracket with an old hole of 4 mm through all from a plane at half its height.
fn with_old_hole(reg: &ModuleRegistry) -> Peer {
    let mut alex = bracket_of(reg, plain_rectangle());
    let hole = Hole {
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: 5.0,
        },
        centers: vec![Point2D::new(20.0, 12.0)],
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(4.0)
    };
    alex.commit(reg, create(HOLE, "Hole 3", ModelingOperation::Hole(hole)));
    alex
}

fn hole_in(data: &PersistentData) -> &Hole {
    let step = data.steps().iter().find(|step| step.id == HOLE);
    let Some(ModelingOperation::Hole(hole)) = step.map(|step| &step.operation) else {
        panic!("a hole");
    };
    hole
}

fn edit(change: HoleChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: HOLE,
        change: ModelingChange::Hole(change),
    }
}

/// What accepting the dialog writes once `change` changed the hole it opened on.
fn accepted(
    peer: &Peer,
    reg: &ModuleRegistry,
    change: impl Fn(&mut Hole),
) -> Vec<ModelingTransaction> {
    let data = peer.data(reg);
    let step = data.steps().iter().find(|step| step.id == HOLE).unwrap();
    let opened = hole_in(&data).drilled(&data.build().datum_frames);
    let mut changed = opened.clone();
    change(&mut changed);
    let edits = opened.changes_to(&changed).into_iter().map(edit);
    step.opening_edits(&ModelingOperation::Hole(opened))
        .into_iter()
        .chain(edits)
        .collect()
}

/// How much the hole cuts from the bracket.
fn cut(peer: &Peer, reg: &ModuleRegistry) -> f64 {
    let data = peer.data(reg);
    let whole = data.build();
    assert!(whole.errors.is_empty(), "{:?}", whole.errors);
    assert!(whole.warnings.is_empty(), "{:?}", whole.warnings);
    let mut without = data;
    without.apply(ModelingTransaction::Delete(Delete {
        id: HOLE,
        name: "Hole 3".into(),
    }));
    without.build().shape.volume() - whole.shape.volume()
}

fn assert_cuts(peer: &Peer, reg: &ModuleRegistry, diameter: f64, depth: f64) {
    let expected = PI * diameter * diameter / 4.0 * depth;
    let cut = cut(peer, reg);
    assert!((cut - expected).abs() < 1e-3, "{cut} != {expected}");
}

#[test]
fn a_diameter_changed_while_another_accepts_the_old_hole_keeps_both() {
    let reg = modules::registry();
    let base = with_old_hole(&reg);
    assert_cuts(&base, &reg, 4.0, 10.0);
    // Alex writes the diameter alone, as an older build and an assistant do, and through the dialog.
    for dialog in [false, true] {
        both_orders(&base, &reg, |mut alex, mut robin| {
            let wider = |hole: &mut Hole| hole.set_diameter(6.0);
            let writes = if dialog {
                accepted(&alex, &reg, wider)
            } else {
                vec![edit(HoleChange::SetKind(HoleKind::Simple {
                    diameter: 6.0,
                }))]
            };
            commit_all(&mut alex, &reg, writes);
            let writes = accepted(&robin, &reg, |_| {});
            assert_eq!(writes.len(), 1, "only the drill: {writes:?}");
            commit_all(&mut robin, &reg, writes);
            assert_cuts(&robin, &reg, 4.0, 10.0);

            sync(&mut [&mut alex, &mut robin], &reg);
            assert_alike(&alex, &robin, &reg);
            assert!(alex.items(&reg).is_empty(), "{:?}", alex.items(&reg));
            assert!(alex.lost(&reg).is_empty(), "{:?}", alex.lost(&reg));
            assert!(hole_in(&alex.data(&reg)).drills_both_ways());
            assert_cuts(&alex, &reg, 6.0, 10.0);

            // Robin's Undo leaves what Alex changed.
            robin.project.undo_in(robin.part);
            assert_cuts(&robin, &reg, 6.0, 10.0);
            sync(&mut [&mut alex, &mut robin], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_cuts(&alex, &reg, 6.0, 10.0);
            alex.project.undo_in(alex.part);
            assert_cuts(&alex, &reg, 4.0, 10.0);
        });
    }
}

#[test]
fn a_flip_while_another_accepts_the_old_hole_shows_both_the_same() {
    let reg = modules::registry();
    let base = with_old_hole(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let writes = accepted(&alex, &reg, |hole| {
            let drill = hole.drill.as_mut().unwrap();
            drill.flipped = !drill.flipped;
            drill.both_ways = false;
        });
        commit_all(&mut alex, &reg, writes);
        assert_cuts(&alex, &reg, 4.0, 5.0);
        let writes = accepted(&robin, &reg, |_| {});
        commit_all(&mut robin, &reg, writes);
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_alike(&alex, &robin, &reg);
        assert_eq!(alex.items(&reg).len(), 1, "the review asks which way");
        let cut_through = if hole_in(&alex.data(&reg)).drills_both_ways() {
            10.0
        } else {
            5.0
        };
        assert_cuts(&alex, &reg, 4.0, cut_through);
    });
}
