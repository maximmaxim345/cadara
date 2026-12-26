//! What an assembly shows of a draft somebody else in a live session has open.

mod common;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance};
use assembly_module::explosion::Explosion;
use assembly_module::joint::{Joint, Snap};
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft, SessionChange,
};
use assembly_module::shared_data::OthersDraft;
use common::{assembly_of, at, data_id, face_at, instance, source_cube, Fixed};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use project::DataId;
use uuid::Uuid;

const A: u128 = 1;
const B: u128 = 2;
const C: u128 = 3;
const NEW: u128 = 4;
const OTHER: Uuid = Uuid::from_u128(20);

/// Unit cubes at x 0, 5 and 10, the first one grounded.
fn cubes() -> (Assembly, DataId, Fixed) {
    let data = data_id();
    let assembly = assembly_of(data, &[(A, 0.0, true), (B, 5.0, false), (C, 10.0, false)]);
    (assembly, data, Fixed::of(&[(data, source_cube())]))
}

fn open(item: DraftItem, is_new: bool) -> AssemblyDraft {
    AssemblyDraft {
        draft: ItemDraft {
            item,
            origin: if is_new {
                DraftOrigin::New(())
            } else {
                DraftOrigin::Edit { edits: vec![] }
            },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    }
}

/// The draft as it arrives.
fn others(changes: Vec<SessionChange>) -> Option<OthersDraft> {
    let mut session = AssemblySession::default();
    for change in changes {
        session.apply(change);
    }
    let sent = serde_json::to_string(&OthersDraft::of(&session)?).unwrap();
    Some(serde_json::from_str(&sent).unwrap())
}

fn drafted(item: DraftItem, is_new: bool) -> OthersDraft {
    others(vec![SessionChange::OpenDraft(open(item, is_new))]).unwrap()
}

/// Which parts the draft shows, each with its x.
fn shown(assembly: &Assembly, draft: &OthersDraft, sources: &Fixed) -> Vec<(Uuid, f64)> {
    assert!(draft.fits(assembly));
    let built = assembly.build_others(draft, sources);
    let shown = built.model.occurrences.iter().filter(|o| o.shown);
    shown
        .map(|o| (o.id, o.placement.translation.x.round()))
        .collect()
}

fn moved(assembly: &Assembly, part: u128, x: f64) -> Instance {
    let instance = assembly.instance(Uuid::from_u128(part)).unwrap();
    Instance {
        placement: at(x),
        ..instance.clone()
    }
}

#[test]
fn a_moved_or_added_part_shows_alone() {
    let (assembly, data, sources) = cubes();
    let stays = DraftItem::Instance(moved(&assembly, B, 5.0));
    assert_eq!(shown(&assembly, &drafted(stays, false), &sources), []);
    let moves = DraftItem::Instance(moved(&assembly, B, 7.0));
    assert_eq!(
        shown(&assembly, &drafted(moves, false), &sources),
        [(Uuid::from_u128(B), 7.0)]
    );
    let added = DraftItem::Instance(instance(NEW, data, 20.0, false));
    assert_eq!(
        shown(&assembly, &drafted(added, true), &sources),
        [(Uuid::from_u128(NEW), 20.0)]
    );
}

#[test]
fn a_part_dragged_without_a_dialog_shows_at_its_place() {
    let (assembly, _, sources) = cubes();
    let dragged = DraftItem::Instance(moved(&assembly, C, 12.0));
    let draft = others(vec![SessionChange::Drag(vec![dragged.clone()])]).unwrap();
    assert_eq!(draft.item(), Some((&dragged, false)));
    assert_eq!(
        shown(&assembly, &draft, &sources),
        [(Uuid::from_u128(C), 12.0)]
    );
}

#[test]
fn a_joint_shows_the_parts_it_moves() {
    let (assembly, _, sources) = cubes();
    let cube = source_cube();
    let snap = |part, face| {
        let face = SnapGeometry::FaceCenter(face_at(&cube, face));
        Some(Box::new(Snap::new(Uuid::from_u128(part), face, None)))
    };
    let joint = Joint {
        id: OTHER,
        name: "Joint 1".into(),
        first: snap(B, [0.5, 0.5, 0.0]),
        second: snap(A, [0.5, 0.5, 1.0]),
        ..Joint::default()
    };
    let shown = shown(&assembly, &drafted(DraftItem::Joint(joint), true), &sources);
    assert_eq!(shown, [(Uuid::from_u128(B), 0.0)]);
}

#[test]
fn a_pattern_shows_its_copies() {
    let (assembly, _, sources) = cubes();
    let pattern = InstancePattern {
        id: OTHER,
        name: "Pattern 1".into(),
        parts: vec![Uuid::from_u128(C)],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count: 3,
            spacing: 4.0,
        },
        skipped: vec![],
        expressions: Default::default(),
    };
    let draft = drafted(DraftItem::Pattern(pattern), true);
    let places = shown(&assembly, &draft, &sources);
    let places: Vec<_> = places.into_iter().map(|(_, x)| x).collect();
    assert_eq!(places, [14.0, 18.0]);
}

#[test]
fn a_draft_shows_only_where_it_fits() {
    let (mut assembly, data, _) = cubes();
    let added = instance(NEW, data, 20.0, false);
    let draft = drafted(DraftItem::Instance(added.clone()), true);
    assert!(draft.fits(&assembly));
    // Accepted, its part is there.
    assembly.apply(AssemblyTransaction::AddInstance(added.clone()));
    assert!(!draft.fits(&assembly));
    let edit = drafted(DraftItem::Instance(added.clone()), false);
    assert!(edit.fits(&assembly));
    assembly.apply(AssemblyTransaction::RemoveInstance(added.id));
    assert!(!edit.fits(&assembly));
    let gone = SessionChange::Drag(vec![DraftItem::Instance(added)]);
    assert!(!others(vec![gone]).unwrap().fits(&assembly));
}

#[test]
fn what_moves_no_part_is_not_sent() {
    let (assembly, _, _) = cubes();
    assert_eq!(others(vec![]), None);
    let moves = open(DraftItem::Instance(moved(&assembly, B, 7.0)), false);
    let unseen = SessionChange::SetDraftPreview(false);
    assert_eq!(others(vec![SessionChange::OpenDraft(moves), unseen]), None);
    let explosion = Explosion {
        id: OTHER,
        name: "Exploded view 1".into(),
        steps: vec![],
        trails: false,
    };
    let explosion = open(DraftItem::Explosion(explosion), true);
    assert_eq!(others(vec![SessionChange::OpenDraft(explosion)]), None);
}
