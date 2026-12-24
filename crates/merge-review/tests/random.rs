//! Random edits on two branches: every peer lists the same review whatever the order the entries
//! arrived in, a cancelled review writes nothing, and what is left open after a merge is the same
//! for everyone (`docs/specs/branches.md` sections 5 to 7).

#[path = "../../modules/tests/common/peers.rs"]
mod peers;

use merge_review::{review_left, review_merge, About, Builds, Review};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::fillet::FilletChange;
use modeling_module::operation::sketch::{Point2D, SketchChange, SketchConstraint};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use peers::{
    bracket_of, depth, line, new_part, plain_rectangle, point, sketch_edit, user, Peer, EXTRUDE,
    FILLET,
};
use project::{BranchId, LogEntry, ModuleRegistry};
use uuid::Uuid;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// An extent, some without the depth others have.
fn extent(rng: &mut Rng) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: EXTRUDE,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(match rng.below(4) {
            0 => ExtrudeExtent::ThroughAll,
            1 => ExtrudeExtent::Blind { depth: 6.0 },
            2 => ExtrudeExtent::Symmetric { depth: 8.0 },
            _ => ExtrudeExtent::Symmetric { depth: 12.0 },
        })),
    }
}

/// One random edit of the project on the branch `peer` has open.
fn edit(rng: &mut Rng, made: &mut u128, peer: &mut Peer, reg: &ModuleRegistry) {
    *made += 1;
    let names = ["w", "h", "width"];
    let args = match rng.below(18) {
        0 | 1 => depth(*rng.pick(&[6.0, 8.0, 12.0])),
        2 => ModelingTransaction::SetExpression {
            step_id: EXTRUDE,
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new(
                *rng.pick(&["w", "w * 2", "9"]),
                Units::default(),
            )),
            settled: None,
        },
        3 | 4 => ModelingTransaction::Edit {
            step_id: FILLET,
            change: ModelingChange::Fillet(FilletChange::SetRadius(*rng.pick(&[1.0, 2.0]))),
        },
        5 => ModelingTransaction::Delete(Delete {
            id: FILLET,
            name: "Fillet 2".into(),
        }),
        6 | 12 | 13 => ModelingTransaction::RenameParameter {
            from: (*rng.pick(&names)).into(),
            to: (*rng.pick(&names)).into(),
        },
        7 => ModelingTransaction::SetParameter(Parameter::new(
            *rng.pick(&names),
            *rng.pick(&["4", "5"]),
        )),
        8 => sketch_edit(SketchChange::MovePoint {
            id: point(2),
            pos: Point2D::new(40.0 + f64::from(u8::from(rng.below(2) == 0)), 25.0),
        }),
        14..=17 => extent(rng),
        9 => sketch_edit(SketchChange::DeletePoint { id: point(0) }),
        10 => sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(1000 + *made),
            constraint: SketchConstraint::Horizontal { line: line(0) },
        }),
        _ => {
            new_part(peer, reg, "/Pin");
            return;
        }
    };
    if peer.data(reg).steps().iter().all(|s| s.id != FILLET) && rng.below(2) == 0 {
        peer.project.undo_in(peer.part);
        return;
    }
    // An edit its writer's own view refuses is none.
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(peer.part)
        .unwrap();
    for args in data.persistent.settled(vec![args]) {
        data.apply_persistent(args, &mut cb);
    }
    let _ = peer.project.apply_changes_in(cb, peer.part, reg);
}

/// A new peer that got `all` in a random order, in one or several deliveries, open on Main.
fn received(rng: &mut Rng, base: &Peer, all: &[LogEntry], reg: &ModuleRegistry) -> Peer {
    let mut peer = Peer::open(base.project.fork_replica(user(9)), base.part);
    let mut entries = all.to_vec();
    for i in (1..entries.len()).rev() {
        entries.swap(i, rng.below(i + 1));
    }
    let size = *rng.pick(&[1, 5, entries.len()]);
    for some in entries.chunks(size) {
        assert_eq!(peer.project.receive(some, reg).refused, 0);
    }
    peer.project.open_branch(BranchId::main());
    peer
}

#[test]
fn a_review_never_depends_on_the_order_its_entries_arrived_in_and_writes_nothing() {
    let reg = modules::registry();
    let kinds = modules::kinds();
    let mut seen = std::collections::BTreeSet::new();
    // How often a choice opened or closed another item.
    let mut changed = 0;
    for seed in 0..120 {
        let mut rng = Rng(seed);
        let mut made = 0;
        let mut alex = bracket_of(&reg, plain_rectangle());
        let tall = BranchId::new();
        alex.project.create_branch(tall, "Tall", &reg).unwrap();
        alex.project.open_branch(BranchId::main());
        let base = alex.snapshot();
        let mut robin = alex.fork(2);
        robin.project.open_branch(tall);
        if seed % 2 == 0 {
            // A choice of the extent opens or closes the item of the depth.
            for peer in [&mut alex, &mut robin] {
                peer.commit(&reg, depth(*rng.pick(&[6.0, 8.0, 12.0])));
                peer.commit(&reg, extent(&mut rng));
            }
        }
        for _ in 0..rng.below(8) + 2 {
            let peer = *rng.pick(&[0, 1]);
            let peer = [&mut alex, &mut robin].into_iter().nth(peer).unwrap();
            edit(&mut rng, &mut made, peer, &reg);
        }
        let mut all = alex.project.log().to_vec();
        all.extend(robin.project.log().iter().cloned());

        let mut peers: Vec<Peer> = (0..3)
            .map(|_| received(&mut rng, &base, &all, &reg))
            .collect();
        let builds = (seed % 6 == 0).then(|| Builds::new(&kinds));
        let reviews: Vec<Review> = peers
            .iter()
            .map(|peer| {
                let log = peer.project.log().len();
                let proposal = peer.project.propose_merge(&reg, tall).unwrap();
                let review = review_merge(&proposal, &reg, builds.as_ref()).unwrap();
                drop(proposal);
                assert_eq!(
                    peer.project.log().len(),
                    log,
                    "seed {seed}: it wrote nothing"
                );
                review
            })
            .collect();
        assert_eq!(reviews[0], reviews[1], "seed {seed}");
        assert_eq!(reviews[0], reviews[2], "seed {seed}");
        seen.extend(reviews[0].items().map(|item| kind(&item.about)));

        let first = &mut peers[0];
        let mut proposal = first.project.propose_merge(&reg, tall).unwrap();
        for _ in 0..rng.below(6) {
            if proposal.items().is_empty() {
                break;
            }
            let item = rng.pick(proposal.items()).clone();
            let (_, value) = rng.pick(&item.alternatives).clone();
            let value = (rng.below(5) > 0).then_some(value);
            let before = proposal.items().len();
            proposal.choose(&reg, &item, value).unwrap();
            changed += usize::from(proposal.items().len() != before);
        }
        let shown = proposal.result().create_view(&reg).unwrap();
        let shown = shown
            .open_data_by_id::<modeling_module::ModelingModule>(first.part)
            .unwrap()
            .persistent
            .clone();
        let open = proposal.left().count();
        proposal.accept(&mut first.project, &reg).unwrap();
        assert_eq!(first.data(&reg), shown, "seed {seed}: as the review showed");
        let left = review_left(&first.project, &reg).unwrap();
        assert_eq!(left.left(), open, "seed {seed}");
        let written = first.snapshot();
        for peer in &mut peers[1..] {
            peer.receive(&written, &reg);
            let theirs = review_left(&peer.project, &reg).unwrap();
            assert_eq!(theirs, left, "seed {seed}");
        }
    }
    assert!(changed > 0, "no choice changed the list");
    for kind in ["field", "deleted", "anchor", "renamed", "numbered"] {
        assert!(seen.contains(kind), "no review had {kind}: {seen:?}");
    }
}

const fn kind(about: &About) -> &'static str {
    match about {
        About::Field(_) => "field",
        About::Deleted => "deleted",
        About::Undone => "undone",
        About::LostAnchor => "anchor",
        About::RepairedPick => "repaired",
        About::Error => "error",
        About::Renamed => "renamed",
        About::Numbered => "numbered",
        About::Folder => "folder",
        About::Loop => "loop",
        About::Unsolved => "unsolved",
    }
}
