//! A project of a part and an assembly with two branches, for the tests of a review.

#![allow(dead_code, reason = "each test file uses its own part of it")]

use crate::assemblies::{assemble, instance, new_assembly, LEG, TOP};
use crate::peers::{bracket_of, plain_rectangle, Peer, FILLET};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::{delete_inline_part, new_inline_part};
use merge_review::{About, Field, Item, Review, Session};
use model_cache::ModelCache;
use modeling_module::operation::fillet::FilletChange;
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::Placement;
use project::{
    AcceptMergeError, BranchId, ChangeBuilder, DataId, MergeProposal, Merged, ModuleRegistry,
    ProjectView,
};
use std::sync::Arc;
use uuid::Uuid;

/// `/Bracket` and `/Table`, an assembly placing it as Leg and as Top, with the branch Tall from
/// there, open on Main.
pub struct Workshop {
    pub reg: ModuleRegistry,
    pub peer: Peer,
    pub table: DataId,
    pub tall: BranchId,
}

impl Workshop {
    pub fn new() -> Self {
        let reg = modules::registry();
        let mut peer = bracket_of(&reg, plain_rectangle());
        let table = new_assembly(&mut peer, &reg, "/Table");
        let part = peer.part;
        let mut shop = Self {
            reg,
            peer,
            table,
            tall: BranchId::new(),
        };
        for (id, name, x) in [(LEG, "Leg", 0.0), (TOP, "Top", 100.0)] {
            shop.assemble(AssemblyTransaction::AddInstance(instance(
                id, part, name, x,
            )));
        }
        let project = &mut shop.peer.project;
        project.create_branch(shop.tall, "Tall", &shop.reg).unwrap();
        project.open_branch(BranchId::main());
        shop
    }

    pub fn part(&mut self, args: ModelingTransaction) {
        self.peer.commit(&self.reg, args);
    }

    pub fn assemble(&mut self, args: AssemblyTransaction) {
        assemble(&mut self.peer, &self.reg, self.table, [args]);
    }

    pub fn on_tall(&mut self, edits: impl FnOnce(&mut Self)) {
        self.peer.project.open_branch(self.tall);
        edits(self);
        self.peer.project.open_branch(BranchId::main());
    }

    /// Merges Main into Tall, so both start from the same again.
    pub fn bring_to_tall(&mut self) {
        self.on_tall(|shop| {
            let project = &mut shop.peer.project;
            project.merge_branch(BranchId::main(), shop.tall);
        });
    }

    pub fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.peer.project.create_view(&self.reg).unwrap())
    }

    pub fn propose(&self) -> MergeProposal {
        let project = &self.peer.project;
        project.propose_merge(&self.reg, self.tall).unwrap()
    }

    pub fn session(&self) -> Session {
        Session::new(self.propose(), &self.reg).unwrap()
    }

    /// Merges as `session` shows it, in the tab of the part.
    pub fn accept(&mut self, session: &Session) -> Result<Merged, AcceptMergeError> {
        session.accept(&mut self.peer.project, &self.reg, self.peer.part)
    }

    pub fn review(&self) -> Review {
        let log = self.peer.project.log().len();
        let review = built(&mut self.session(), &self.reg);
        assert_eq!(
            self.peer.project.log().len(),
            log,
            "a review writes nothing"
        );
        review
    }

    /// The one item of the review.
    pub fn only(&self) -> Item {
        only(&self.review())
    }
}

/// The review of `session` with its models checked.
pub fn built(session: &mut Session, reg: &ModuleRegistry) -> Review {
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    while session.checking().is_some() {
        session.check(reg, &cache, None);
    }
    session.review().clone()
}

pub fn only(review: &Review) -> Item {
    let items: Vec<&Item> = review.items().collect();
    let [item] = items[..] else {
        panic!("one item, not {items:#?}");
    };
    item.clone()
}

pub fn field(item: &Item) -> &Field {
    let About::Field(field) = &item.about else {
        panic!("a field, not {item:?}");
    };
    field
}

pub fn fillet_radius(radius: f64) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: FILLET,
        change: ModelingChange::Fillet(FilletChange::SetRadius(radius)),
    }
}

/// What an assembly places.
#[derive(Clone, Copy, Debug)]
pub enum Placed {
    Part,
    InlinePart,
    Assembly,
}

const FRAME: Uuid = Uuid::from_u128(0x507);

/// The table with one more placement, of `what`, on both branches, and what that places.
pub fn placing(what: Placed) -> (Workshop, DataId) {
    let mut shop = Workshop::new();
    let part = shop.peer.part;
    let source = match what {
        Placed::Part => part,
        Placed::InlinePart => {
            let view = shop.view();
            let mut cb = ChangeBuilder::from(&*view);
            let made = new_inline_part(&view, &mut cb, shop.table, Placement::default()).unwrap();
            shop.peer.project.apply_changes(cb, &shop.reg).unwrap();
            made
        }
        Placed::Assembly => {
            let frame = new_assembly(&mut shop.peer, &shop.reg, "/Frame");
            let leg = AssemblyTransaction::AddInstance(instance(LEG, part, "Leg", 0.0));
            assemble(&mut shop.peer, &shop.reg, frame, [leg]);
            let first = instance(FRAME, frame, "Shelf", 50.0);
            shop.assemble(AssemblyTransaction::AddInstance(first));
            frame
        }
    };
    shop.bring_to_tall();
    (shop, source)
}

pub fn delete_source(shop: &mut Workshop, what: Placed, source: DataId) {
    let view = shop.view();
    let mut cb = ChangeBuilder::from(&*view);
    if matches!(what, Placed::InlinePart) {
        delete_inline_part(&view, &mut cb, shop.table, source, None).unwrap();
    } else {
        let document = view.owner_of(source).unwrap();
        view.open_document(document).unwrap().delete(&mut cb);
    }
    shop.peer.project.apply_changes(cb, &shop.reg).unwrap();
}
