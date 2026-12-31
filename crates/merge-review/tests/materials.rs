//! What a review does about the material library (`docs/specs/materials.md` section 3), in both
//! directions of a merge.

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use materials::Material;
use merge_review::{review_left, Session};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};
use modeling_module::ModelingModule;
use peers::EXTRUDE;
use project::{BranchId, ChangeBuilder, DataId, Project, ProjectView};
use uuid::Uuid;
use workshop::{field, only, Workshop};

const BODY: BodyId = BodyId {
    step: EXTRUDE,
    seed: None,
    index: 0,
};

const RED: Uuid = Uuid::from_u128(0x9ed);

fn built_in(name: &str) -> Uuid {
    materials::built_in_named(name).unwrap().id
}

impl Workshop {
    /// The branch a merge goes into, Main or Tall, and the other one.
    fn sides(&self, into_main: bool) -> [BranchId; 2] {
        let mut sides = [BranchId::main(), self.tall];
        if !into_main {
            sides.reverse();
        }
        sides
    }

    fn on(&mut self, branch: BranchId, edits: impl FnOnce(&mut Self)) {
        self.peer.project.open_branch(branch);
        edits(self);
    }

    /// Commits what `plan` makes of the view and the library in the scope of the library.
    fn commit_library(
        &mut self,
        plan: impl FnOnce(&Project, &ProjectView, DataId, &mut ChangeBuilder),
    ) {
        let view = self.view();
        let project = &mut self.peer.project;
        let library = materials::library_id(project);
        let mut cb = ChangeBuilder::from(&*view);
        plan(project, &view, library, &mut cb);
        project.apply_changes_in(cb, library, &self.reg).unwrap();
    }

    /// Adds the material Red of the project's own.
    fn add_red(&mut self) {
        self.commit_library(|_, view, library, cb| {
            let mut red = Material::new(RED, "Red");
            red.density = Some(1234.0);
            materials::plan_add(view, library, red, cb).unwrap();
        });
    }

    /// Gives the body `material`, as Accept of the Material dialog does.
    fn give(&mut self, material: Uuid) {
        self.commit_library(|project, view, library, cb| {
            materials::plan_use(view, library, material, cb).unwrap();
            materials::plan_keep(project, view, library, material, cb);
        });
        let material = Some(material);
        let set = SetBodyMaterial { id: BODY, material };
        self.part(ModelingTransaction::SetBodyMaterial(set));
    }

    /// The review of a merge of `from` into the open branch.
    fn review_of(&self, from: BranchId) -> Session {
        let proposal = self.peer.project.propose_merge(&self.reg, from).unwrap();
        Session::new(proposal, &self.reg).unwrap()
    }

    /// The material the body has with its density, as `project` shows both, `None` for one the
    /// library lacks.
    fn weighed(&self, project: &Project) -> Option<(String, f64)> {
        let view = project.create_view(&self.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.peer.part);
        let material = part.unwrap().persistent.stored_material(&BODY)??;
        let library = materials::library(&view, materials::library_id(project))?;
        let held = library.get(material)?;
        Some((held.name.clone(), held.density?))
    }

    /// The project loaded again, with the same branch open.
    fn reloaded(&self) -> Project {
        let saved = self.peer.project.to_bytes(&self.reg).unwrap();
        let mut project = Project::from_bytes(&saved, &self.reg).unwrap();
        project.open_branch(self.peer.project.current_branch());
        project
    }
}

/// The value of the only item of `review`, a field, that names `material`.
fn choice(
    review: &merge_review::Review,
    material: Uuid,
) -> (project::ReviewItem, serde_json::Value) {
    let item = only(review);
    let field = field(&item);
    let value = serde_json::json!(material);
    assert!(field.inputs.iter().any(|input| input.value == value));
    (field.item.clone(), value)
}

#[test]
fn undoing_a_merge_keeps_the_material_chosen_for_a_body() {
    for (into_main, late) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut shop = Workshop::new();
        let [into, from] = shop.sides(into_main);
        shop.on(from, |shop| {
            shop.add_red();
            shop.give(RED);
        });
        shop.on(into, |shop| shop.give(built_in("Steel")));
        let red = Some(("Red".to_string(), 1234.0));

        let mut session = shop.review_of(from);
        let entries = shop.peer.project.log().len();
        if late {
            session.accept(&mut shop.peer.project, &shop.reg).unwrap();
            let left = review_left(&shop.peer.project, &shop.reg).unwrap();
            let (item, value) = choice(&left, RED);
            let view = shop.view();
            let project = &mut shop.peer.project;
            merge_review::settle(project, &view, &shop.reg, &item, &value).unwrap();
        } else {
            let (item, value) = choice(session.review(), RED);
            session.choose(&shop.reg, &item, Some(value)).unwrap();
            assert_eq!(
                shop.peer.project.log().len(),
                entries,
                "a choice writes nothing"
            );
            session.accept(&mut shop.peer.project, &shop.reg).unwrap();
        }
        assert_eq!(shop.weighed(&shop.peer.project), red);

        shop.peer.project.undo();
        assert_eq!(shop.weighed(&shop.peer.project), red, "late: {late}");
        assert_eq!(shop.weighed(&shop.reloaded()), red, "late: {late}");
        shop.peer.project.redo();
        assert_eq!(shop.weighed(&shop.peer.project), red);
    }
}

#[test]
fn a_choice_of_a_material_the_branch_keeps_anyway_writes_the_choice_alone() {
    let mut shop = Workshop::new();
    shop.on(shop.tall, |shop| {
        shop.add_red();
        shop.give(RED);
    });
    let steel = built_in("Steel");
    shop.on(BranchId::main(), |shop| shop.give(steel));
    let mut session = shop.review_of(shop.tall);
    let (item, value) = choice(session.review(), steel);
    session.choose(&shop.reg, &item, Some(value)).unwrap();
    let entries = shop.peer.project.log().len();
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    assert_eq!(shop.peer.project.log().len(), entries + 2);
}
