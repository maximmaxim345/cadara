//! An open review: checking its models through the cache of the project, choices, changes of the
//! open branch meanwhile and how much the merge brings (`docs/specs/branches.md` section 6).

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use assemblies::{joint, origin, JOINT};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::joint::{Joint, JointChange, JointKind};
use merge_review::{About, Progress, Review, Session};
use model_cache::{Background, ModelCache};
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::ModelingTransaction;
use peers::depth;
use project::AcceptMergeError;
use std::sync::{Arc, Mutex};
use workshop::{built, field, fillet_radius, only, Workshop};

/// Holds the builds it is given until the test runs them.
#[derive(Default)]
struct Queue(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Background for Queue {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(build);
    }

    fn landed(&self) {}
}

impl Queue {
    /// Runs the builds waiting and tells how many there were.
    fn run(&self) -> usize {
        let builds = std::mem::take(&mut *self.0.lock().unwrap());
        let waited = builds.len();
        builds.into_iter().for_each(|build| build());
        waited
    }
}

fn queued() -> (Arc<Queue>, Arc<ModelCache>) {
    let queue = Arc::new(Queue::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    (queue, cache)
}

/// The bracket 3 mm deep on Main and its fillet of 3 mm on Tall, which fails in the result alone.
fn too_round() -> Workshop {
    let mut shop = Workshop::new();
    shop.part(depth(3.0));
    shop.on_tall(|shop| shop.part(fillet_radius(3.0)));
    shop
}

fn errors(review: &Review) -> usize {
    let errors = review.items().filter(|item| item.about == About::Error);
    errors.count()
}

#[test]
fn the_check_waits_for_no_build_asks_for_one_at_a_time_and_starts_with_what_shows() {
    let shop = too_round();
    let (queue, cache) = queued();
    let mut session = shop.session();
    let step = |session: &mut Session, first| session.check(&shop.reg, &cache, first);
    let progress = |checked| Some(Progress { checked, total: 2 });
    assert_eq!(session.checking(), progress(0), "the bracket and the table");

    assert!(!step(&mut session, Some(shop.table)));
    assert!(cache.building(shop.table) && !cache.building(shop.peer.part));
    assert!(!step(&mut session, Some(shop.table)));
    assert_eq!(queue.run(), 1, "it asked once");

    // The table tells nothing, so its branches are not built. The bracket built with it fails, so
    // its branches are.
    for state in ["before", "source"] {
        assert!(!step(&mut session, Some(shop.table)), "{state}");
        assert_eq!(session.checking(), progress(1), "{state}");
        assert_eq!(*session.review(), Review::default(), "{state}");
        assert_eq!(queue.run(), 1, "{state}");
    }
    assert!(step(&mut session, None));
    assert_eq!(session.checking(), None);
    let item = only(session.review());
    assert_eq!(item.name.as_deref(), Some("Fillet 2"));
    assert!(!step(&mut session, None), "it is done");
    assert_eq!(session.unbuilt().count(), 0);
}

#[test]
fn a_model_that_was_stopped_is_named_and_ends_the_check() {
    let shop = too_round();
    let (queue, cache) = queued();
    let mut session = shop.session();
    let part = shop.peer.part;
    assert!(!session.check(&shop.reg, &cache, Some(part)));
    cache.stop(part);
    let mut turns = 0;
    while !session.check(&shop.reg, &cache, Some(part)) {
        queue.run();
        turns += 1;
        assert!(turns < 10, "the check never ends");
    }
    assert_eq!(session.unbuilt().collect::<Vec<_>>(), [part]);
    assert_eq!(*session.review(), Review::default());
}

#[test]
fn an_error_is_not_called_new_when_the_branch_that_may_have_it_was_stopped() {
    for old_on_tall in [false, true] {
        let mut shop = Workshop::new();
        let fails = |shop: &mut Workshop| {
            shop.part(depth(3.0));
            shop.part(fillet_radius(3.0));
        };
        let other = |shop: &mut Workshop| {
            shop.part(ModelingTransaction::SetParameter(Parameter::new("w", "1")));
        };
        if old_on_tall {
            other(&mut shop);
            shop.on_tall(fails);
        } else {
            fails(&mut shop);
            shop.on_tall(other);
        }
        let (queue, cache) = queued();
        let mut session = shop.session();
        let part = shop.peer.part;
        // The result builds, then Main where it is Tall that has the error.
        for _ in 0..=u32::from(old_on_tall) {
            assert!(!session.check(&shop.reg, &cache, Some(part)));
            assert_eq!(queue.run(), 1);
        }
        assert!(!session.check(&shop.reg, &cache, Some(part)));
        cache.stop(part);
        let mut turns = 0;
        while !session.check(&shop.reg, &cache, Some(part)) {
            queue.run();
            turns += 1;
            assert!(turns < 10, "the check never ends");
        }
        assert_eq!(session.unbuilt().collect::<Vec<_>>(), [part]);
        assert_eq!(*session.review(), Review::default(), "{old_on_tall}");
    }
}

#[test]
fn a_choice_checks_only_what_it_changed_and_keeps_the_rows_until_then() {
    let mut shop = Workshop::new();
    shop.assemble(AssemblyTransaction::AddJoint(Joint {
        kind: JointKind::Slider,
        ..joint(origin(), origin())
    }));
    shop.bring_to_tall();
    let offset = |offset| AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetOffset([0.0, 0.0, offset]),
    };
    shop.part(depth(3.0));
    shop.part(ModelingTransaction::SetParameter(Parameter::new(
        "shelf", "1",
    )));
    shop.assemble(offset(10.0));
    shop.on_tall(|shop| {
        shop.part(depth(10.0));
        shop.part(fillet_radius(3.0));
        shop.assemble(offset(50.0));
    });
    let mut session = shop.session();
    let review = built(&mut session, &shop.reg);
    assert_eq!((review.left(), errors(&review)), (2, 0));
    let choice = |label: &str| {
        let mut items = review.items();
        let item = items.find(|item| field(item).label == label).unwrap();
        let field = field(item);
        (field.item.clone(), field.inputs[0].value.clone())
    };
    let (deep, shallow) = choice("Depth");
    let (moved, near) = choice("Offset");

    session.choose(&shop.reg, &deep, Some(shallow)).unwrap();
    let both = Progress {
        checked: 0,
        total: 2,
    };
    assert_eq!(session.checking(), Some(both), "the table places it");
    assert_eq!(errors(session.review()), 0);
    assert_eq!(errors(&built(&mut session, &shop.reg)), 1);

    session.choose(&shop.reg, &moved, Some(near)).unwrap();
    let table = Progress {
        checked: 0,
        total: 1,
    };
    assert_eq!(session.checking(), Some(table));
    assert_eq!(errors(session.review()), 1);
    assert_eq!(errors(&built(&mut session, &shop.reg)), 1);

    session.choose(&shop.reg, &deep, None).unwrap();
    assert_eq!(errors(session.review()), 1, "until the bracket is checked");
    assert_eq!(errors(&built(&mut session, &shop.reg)), 0);
}

#[test]
fn a_change_of_the_open_branch_is_taken_in_before_the_merge() {
    let mut shop = too_round();
    let mut session = shop.session();
    assert_eq!(errors(&built(&mut session, &shop.reg)), 1);
    assert!(session.is_current(&shop.peer.project, &shop.reg));

    shop.part(depth(20.0));
    assert!(!session.is_current(&shop.peer.project, &shop.reg));
    let refused = session.accept(&mut shop.peer.project, &shop.reg);
    assert_eq!(refused, Err(AcceptMergeError::Moved));
    let gone = session.refresh(&shop.peer.project, &shop.reg).unwrap();
    assert_eq!(gone, []);
    assert_eq!(errors(&built(&mut session, &shop.reg)), 0);
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
}

#[test]
fn it_tells_how_much_the_merge_brings_to_which_documents() {
    let mut shop = Workshop::new();
    shop.on_tall(|shop| {
        shop.part(depth(12.0));
        shop.part(fillet_radius(2.0));
        shop.assemble(AssemblyTransaction::AddJoint(joint(origin(), origin())));
    });
    let session = shop.session();
    assert_eq!(
        session.brings(),
        "Tall brings 3 changes to Bracket and Table."
    );
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    assert!(shop.propose().brings_nothing(&shop.reg));

    let part = shop.peer.part;
    shop.on_tall(|shop| {
        shop.peer.project.undo_in(part);
    });
    assert_eq!(shop.session().brings(), "Tall brings 1 change to Bracket.");
}
