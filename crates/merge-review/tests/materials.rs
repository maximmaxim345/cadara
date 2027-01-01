//! What a review does about the material library (`docs/specs/materials.md` section 3), in both
//! directions of a merge.

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use materials::{Material, MaterialChange};
use merge_review::{review_left, About, Session};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};
use modeling_module::ModelingModule;
use peers::EXTRUDE;
use project::{
    Access, BranchId, ChangeBuilder, ChooseError, DataId, MergeBranchError, Project, ProjectView,
    WriteRefusal,
};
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

    /// Commits `plan` in the scope of the part, as the Material dialog does with edits and deletes.
    fn commit_in_part(&mut self, plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder)) {
        let view = self.view();
        let project = &mut self.peer.project;
        let mut cb = ChangeBuilder::from(&*view);
        plan(&view, materials::library_id(project), &mut cb);
        project
            .apply_changes_in(cb, self.peer.part, &self.reg)
            .unwrap();
    }

    fn use_material(&mut self, material: Uuid) {
        self.commit_library(|_, view, library, cb| {
            materials::plan_use(view, library, material, cb).unwrap();
        });
    }

    fn set_density(&mut self, material: Uuid, density: f64) {
        self.commit_in_part(|view, library, cb| {
            let change = MaterialChange::SetDensity(Some(density));
            materials::plan_edit(view, library, material, change, cb).unwrap();
        });
    }

    fn delete(&mut self, material: Uuid) {
        self.commit_in_part(|view, library, cb| {
            materials::plan_delete(view, library, material, cb).unwrap();
            modeling_module::fields::plan_clear_material(view, material, cb);
        });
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
            shop.accept(&session).unwrap();
            let left = review_left(&shop.peer.project, &shop.reg).unwrap();
            let (item, value) = choice(&left, RED);
            let view = shop.view();
            let project = &mut shop.peer.project;
            merge_review::settle(project, &view, &shop.reg, &item, &value, shop.peer.part).unwrap();
        } else {
            let (item, value) = choice(session.review(), RED);
            session.choose(&shop.reg, &item, Some(value)).unwrap();
            assert_eq!(
                shop.peer.project.log().len(),
                entries,
                "a choice writes nothing"
            );
            shop.accept(&session).unwrap();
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
    shop.accept(&session).unwrap();
    assert_eq!(shop.peer.project.log().len(), entries + 2);
}

/// The one thing the review of a merge lists, in both directions and with the work of `main` and
/// that of `tall` in either order, after `start` on both. Undoing the merge gives the same review
/// again, also once the project is loaded again.
fn told(
    start: impl Fn(&mut Workshop),
    main: impl Fn(&mut Workshop),
    tall: impl Fn(&mut Workshop),
) -> [String; 2] {
    let of = |main_first: bool| {
        let texts = [true, false].map(|into_main| {
            let mut shop = Workshop::new();
            start(&mut shop);
            shop.bring_to_tall();
            let [into, from] = shop.sides(into_main);
            let on_tall = shop.tall;
            if !main_first {
                shop.on(on_tall, &tall);
            }
            shop.on(BranchId::main(), &main);
            if main_first {
                shop.on(on_tall, &tall);
            }
            shop.peer.project.open_branch(into);
            let session = shop.review_of(from);
            let item = only(session.review());
            assert_eq!(item.about, About::MaterialDeleted);
            assert_eq!(item.name.as_deref(), Some("PLA"));
            assert!(!item.needs_choice());

            shop.accept(&session).unwrap();
            shop.peer.project.undo();
            assert_eq!(shop.review_of(from).review(), session.review());
            let proposal = shop.reloaded().propose_merge(&shop.reg, from).unwrap();
            let again = Session::new(proposal, &shop.reg).unwrap();
            assert_eq!(again.review(), session.review());
            item.text
        });
        assert_eq!(texts[0], texts[1], "both directions tell the same");
        texts[0].clone()
    };
    [of(true), of(false)]
}

#[test]
fn a_material_deleted_on_one_branch_and_changed_on_the_other_shows_once() {
    let pla = built_in("PLA");
    let text = "PLA was deleted on Main and changed on Tall. It stays deleted.";
    let changed = told(
        |shop| shop.give(pla),
        |shop| shop.delete(pla),
        |shop| {
            shop.set_density(pla, 1300.0);
            shop.set_density(pla, 1310.0);
        },
    );
    assert_eq!(changed, [text, text]);
}

#[test]
fn a_material_deleted_on_one_branch_and_given_to_a_body_on_the_other_shows_once() {
    let pla = built_in("PLA");
    let text = "PLA was deleted on Main and given to a body on Tall. \
                The body keeps it as PLA (deleted).";
    let given = told(
        // Tall has it of its own, so giving it there adds it no second time.
        |shop| {
            shop.on_tall(|shop| shop.use_material(pla));
            let (tall, main) = (shop.tall, BranchId::main());
            shop.peer.project.merge_branch(tall, main);
        },
        |shop| shop.delete(pla),
        |shop| {
            shop.set_density(pla, 1300.0);
            shop.give(pla);
        },
    );
    assert_eq!(given, [text, text]);
}

#[test]
fn a_material_deleted_on_one_branch_and_added_on_the_other_tells_what_the_later_one_left() {
    let pla = built_in("PLA");
    let added = told(
        |_| {},
        |shop| {
            shop.use_material(pla);
            shop.delete(pla);
        },
        |shop| shop.use_material(pla),
    );
    assert_eq!(
        added,
        [
            "PLA was deleted on Main and added on Tall. The result has it.",
            "PLA was deleted on Main and added on Tall. It stays deleted.",
        ]
    );
}

#[test]
fn a_material_deleted_with_everything_done_to_it_in_sight_is_no_item() {
    let pla = built_in("PLA");
    let mut shop = Workshop::new();
    shop.give(pla);
    shop.bring_to_tall();
    shop.on(shop.tall, |shop| {
        shop.set_density(pla, 1300.0);
        shop.add_red();
    });
    shop.on(BranchId::main(), |shop| {
        let project = &mut shop.peer.project;
        project.merge_branch(shop.tall, BranchId::main());
        shop.delete(pla);
    });
    for into_main in [true, false] {
        let [into, from] = shop.sides(into_main);
        shop.peer.project.open_branch(into);
        assert_eq!(shop.review_of(from).review().groups, []);
    }

    // Both deleted it, one after a change.
    let mut shop = Workshop::new();
    shop.give(pla);
    shop.bring_to_tall();
    shop.on(shop.tall, |shop| {
        shop.set_density(pla, 1300.0);
        shop.delete(pla);
    });
    shop.on(BranchId::main(), |shop| shop.delete(pla));
    assert_eq!(shop.review_of(shop.tall).review().groups, []);
}

/// A change of one field of PLA on Main, and one of the same field on Tall.
fn both_edited(main: MaterialChange, tall: MaterialChange) -> Workshop {
    let pla = built_in("PLA");
    let mut shop = Workshop::new();
    shop.give(pla);
    shop.bring_to_tall();
    for (branch, change) in [(shop.tall, tall), (BranchId::main(), main)] {
        shop.on(branch, |shop| {
            shop.commit_in_part(|view, library, cb| {
                materials::plan_edit(view, library, pla, change, cb).unwrap();
            });
        });
    }
    shop
}

#[test]
fn a_field_of_a_material_shows_under_materials_with_its_values() {
    let fields = [
        (
            "Name",
            [
                MaterialChange::SetName("Blue PLA".into()),
                MaterialChange::SetName("PLA+".into()),
            ],
            ["Blue PLA", "PLA+"],
        ),
        (
            "Density",
            [
                MaterialChange::SetDensity(Some(1250.0)),
                MaterialChange::SetDensity(Some(1300.0)),
            ],
            ["1.25 g/cm³", "1.30 g/cm³"],
        ),
        (
            "Density",
            [
                MaterialChange::SetDensity(None),
                MaterialChange::SetDensity(Some(1234.0)),
            ],
            ["No density", "1.234 g/cm³"],
        ),
        (
            "Color",
            [
                MaterialChange::SetBaseColor([1.0, 0.0, 0.0]),
                MaterialChange::SetBaseColor([0.0, 0.0, 1.0]),
            ],
            ["#FF0000", "#0000FF"],
        ),
        (
            "Metalness",
            [
                MaterialChange::SetBaseMetalness(0.25),
                MaterialChange::SetBaseMetalness(1.0),
            ],
            ["0.25", "1"],
        ),
        (
            "Roughness",
            [
                MaterialChange::SetSpecularRoughness(0.5),
                MaterialChange::SetSpecularRoughness(0.0),
            ],
            ["0.5", "0"],
        ),
    ];
    for (label, [main, tall], mut texts) in fields {
        let mut shop = both_edited(main, tall);
        for into_main in [true, false] {
            let [into, from] = shop.sides(into_main);
            shop.peer.project.open_branch(into);
            let session = shop.review_of(from);
            let review = session.review();
            assert_eq!(review.groups.len(), 1);
            assert_eq!(review.groups[0].name, "Materials");
            assert_eq!(review.groups[0].document, None);
            let item = only(review);
            let field = field(&item);
            assert_eq!(field.label, label);
            let shown: Vec<&str> = field.inputs.iter().map(|i| i.text.as_str()).collect();
            assert_eq!(shown, texts, "the open branch comes first");
            if label != "Name" {
                assert_eq!(item.name.as_deref(), Some("PLA"));
            }
            texts.reverse();
        }
    }
}

#[test]
fn undo_of_the_tab_takes_back_a_choice_for_a_material() {
    for (into_main, late) in [(true, false), (true, true), (false, false), (false, true)] {
        let density = |value| MaterialChange::SetDensity(Some(value));
        let mut shop = both_edited(density(1250.0), density(1300.0));
        let [into, from] = shop.sides(into_main);
        shop.peer.project.open_branch(into);
        let mut session = shop.review_of(from);
        let item = only(session.review());
        let field = field(&item);
        // The input the merge does not use.
        let other = 1 - field.used_input.unwrap();
        let value = field.inputs[other].value.clone();
        let weighs = |shop: &Workshop, project: &Project| shop.weighed(project).unwrap().1;
        let before = field.inputs[1 - other].value.as_f64().unwrap();
        let chosen = value.as_f64().unwrap();

        let part = shop.peer.part;
        if late {
            shop.accept(&session).unwrap();
            let left = only(&review_left(&shop.peer.project, &shop.reg).unwrap());
            let item = workshop::field(&left).item.clone();
            let view = shop.view();
            let project = &mut shop.peer.project;
            merge_review::settle(project, &view, &shop.reg, &item, &value, part).unwrap();
        } else {
            let item = field.item.clone();
            session.choose(&shop.reg, &item, Some(value)).unwrap();
            shop.accept(&session).unwrap();
        }
        let open =
            |shop: &Workshop, project: &Project| review_left(project, &shop.reg).unwrap().left();
        for project in [&shop.peer.project, &shop.reloaded()] {
            assert_eq!(weighs(&shop, project), chosen, "late: {late}");
            assert_eq!(open(&shop, project), 0);
        }
        shop.peer.project.undo_in(part);
        for project in [&shop.peer.project, &shop.reloaded()] {
            assert_eq!(weighs(&shop, project), before, "late: {late}");
            assert_eq!(open(&shop, project), 1, "the item is open again");
        }
        shop.peer.project.redo_in(part);
        assert_eq!(weighs(&shop, &shop.peer.project), chosen);
        // The merge goes without the choice made in its review.
        shop.peer.project.undo();
        assert_eq!(weighs(&shop, &shop.peer.project), chosen, "late: {late}");
    }
}

#[test]
fn a_deleted_material_chosen_for_a_body_still_weighs_when_the_merge_is_undone() {
    for late in [false, true] {
        let mut shop = Workshop::new();
        let (main, tall, blue) = (BranchId::main(), shop.tall, BranchId::new());
        shop.on(tall, |shop| {
            shop.add_red();
            let project = &mut shop.peer.project;
            project.create_branch(blue, "Blue", &shop.reg).unwrap();
        });
        shop.on(tall, |shop| shop.delete(RED));
        shop.on(blue, |shop| shop.give(RED));
        shop.on(tall, |shop| {
            shop.peer.project.merge_branch(blue, tall);
        });
        shop.on(main, |shop| shop.give(built_in("Steel")));

        let mut session = shop.review_of(tall);
        if late {
            shop.accept(&session).unwrap();
            let left = review_left(&shop.peer.project, &shop.reg).unwrap();
            let (item, value) = choice(&left, RED);
            let view = shop.view();
            let (project, part) = (&mut shop.peer.project, shop.peer.part);
            merge_review::settle(project, &view, &shop.reg, &item, &value, part).unwrap();
        } else {
            let (item, value) = choice(session.review(), RED);
            session.choose(&shop.reg, &item, Some(value)).unwrap();
            shop.accept(&session).unwrap();
        }
        let holds = |shop: &Workshop, project: &Project, when: &str| {
            let red = Some(("Red".to_string(), 1234.0));
            assert_eq!(shop.weighed(project), red, "{when}, late: {late}");
            let view = project.create_view(&shop.reg).unwrap();
            let library = materials::library(&view, materials::library_id(project)).unwrap();
            assert!(library.get(RED).unwrap().deleted, "{when}, late: {late}");
        };
        holds(&shop, &shop.peer.project, "merged");
        shop.peer.project.undo();
        holds(&shop, &shop.peer.project, "undone");
        holds(&shop, &shop.reloaded(), "loaded again");
        shop.peer.project.redo();
        holds(&shop, &shop.peer.project, "redone");
    }
}

#[test]
fn someone_who_may_only_edit_their_branch_chooses_nothing_for_a_material() {
    chooses_nothing(false);
}

/// The material library an assistant may write is an exception for its commands only.
#[test]
fn a_copy_that_may_write_the_library_chooses_nothing_for_a_material_either() {
    chooses_nothing(true);
}

fn chooses_nothing(library: bool) {
    let own = |shop: &mut Workshop| {
        let project = &mut shop.peer.project;
        project.set_access(Access::OwnBranch(shop.tall));
        if library {
            project.allow_material_library();
        }
    };
    let shared = WriteRefusal::SharedByBranches;
    let conflict = || {
        let density = |value| MaterialChange::SetDensity(Some(value));
        let mut shop = both_edited(density(1250.0), density(1300.0));
        shop.peer.project.open_branch(shop.tall);
        shop
    };
    let chosen = |review: &merge_review::Review| {
        let item = only(review);
        let field = field(&item);
        let other = 1 - field.used_input.unwrap();
        (field.item.clone(), field.inputs[other].value.clone())
    };

    // An item left open.
    let mut shop = conflict();
    let session = shop.review_of(BranchId::main());
    shop.accept(&session).unwrap();
    own(&mut shop);
    let left = review_left(&shop.peer.project, &shop.reg).unwrap();
    let (item, value) = chosen(&left);
    let (view, part) = (shop.view(), shop.peer.part);
    let entries = shop.peer.project.log().len();
    let project = &mut shop.peer.project;
    let settled = merge_review::settle(project, &view, &shop.reg, &item, &value, part);
    assert_eq!(settled, Err(ChooseError::Refused(shared)));
    assert_eq!(project.log().len(), entries);
    let still = review_left(&shop.peer.project, &shop.reg).unwrap();
    assert_eq!(still, left, "it stays open for somebody else");

    // In the review of a merge, and one opened while they could still edit everything.
    let mut shop = conflict();
    let mut before = shop.review_of(BranchId::main());
    let (item, value) = chosen(before.review());
    before
        .choose(&shop.reg, &item, Some(value.clone()))
        .unwrap();
    own(&mut shop);
    let mut session = shop.review_of(BranchId::main());
    let refused = session.choose(&shop.reg, &item, Some(value));
    assert_eq!(refused, Err(ChooseError::Refused(shared)));
    let entries = shop.peer.project.log().len();
    let refused = MergeBranchError::Refused(shared);
    assert_eq!(shop.accept(&before), Err(refused.into()));
    assert_eq!(shop.peer.project.log().len(), entries);
    shop.accept(&session).unwrap();

    // The material of a body is their own branch's.
    let mut shop = Workshop::new();
    let steel = built_in("Steel");
    shop.on(BranchId::main(), |shop| shop.give(built_in("PLA")));
    shop.on(shop.tall, |shop| shop.give(steel));
    own(&mut shop);
    let mut session = shop.review_of(BranchId::main());
    let (item, value) = choice(session.review(), steel);
    session.choose(&shop.reg, &item, Some(value)).unwrap();
    shop.accept(&session).unwrap();
    assert_eq!(shop.weighed(&shop.peer.project).unwrap().0, "Steel");
}

#[test]
fn a_delete_its_writer_took_back_since_an_earlier_merge_is_no_item() {
    let pla = built_in("PLA");
    let mut shop = Workshop::new();
    let (main, tall, part) = (BranchId::main(), shop.tall, shop.peer.part);
    shop.use_material(pla);
    shop.bring_to_tall();
    shop.on(tall, |shop| shop.delete(pla));
    shop.on(main, |shop| {
        shop.peer.project.merge_branch(tall, main);
    });
    shop.on(tall, |shop| {
        shop.peer.project.undo_in(part);
        shop.set_density(pla, 1300.0);
    });
    let held = |session: &Session| {
        let view = session.result();
        let library = materials::library(view, materials::library_in(view).unwrap());
        library.unwrap().get(pla).unwrap().clone()
    };
    shop.peer.project.open_branch(main);
    let session = shop.review_of(tall);
    let now = held(&session);
    assert!(!now.deleted);
    assert_eq!(now.density, Some(1300.0));
    assert_eq!(session.review().groups, []);

    // The other way around the item says what the result has.
    shop.peer.project.open_branch(tall);
    let session = shop.review_of(main);
    let told = !session.review().groups.is_empty();
    assert_eq!(told, held(&session).deleted);
}

/// Tall gave the body Red, which was deleted there, and Main merged that.
fn deleted_on_tall() -> Workshop {
    let mut shop = Workshop::new();
    let (main, tall, blue) = (BranchId::main(), shop.tall, BranchId::new());
    shop.on(tall, |shop| {
        shop.add_red();
        let project = &mut shop.peer.project;
        project.create_branch(blue, "Blue", &shop.reg).unwrap();
    });
    shop.on(tall, |shop| shop.delete(RED));
    shop.on(blue, |shop| shop.give(RED));
    shop.on(tall, |shop| shop.peer.project.merge_branch(blue, tall));
    shop.on(main, |shop| shop.give(built_in("Steel")));
    shop
}

impl Workshop {
    /// Merges Tall into the open branch and chooses Red in its review.
    fn merge_choosing_red(&mut self) {
        let mut session = self.review_of(self.tall);
        let (item, value) = choice(session.review(), RED);
        session.choose(&self.reg, &item, Some(value)).unwrap();
        self.accept(&session).unwrap();
    }
}

#[test]
fn merging_and_choosing_again_and_again_keeps_the_material_once() {
    for deleted in [false, true] {
        let mut shop = if deleted {
            deleted_on_tall()
        } else {
            let mut shop = Workshop::new();
            shop.on(shop.tall, |shop| {
                shop.add_red();
                shop.give(RED);
            });
            shop.on(BranchId::main(), |shop| shop.give(built_in("Steel")));
            shop
        };
        let red = Some(("Red".to_string(), 1234.0));
        let part = shop.peer.part;
        let mut grown = Vec::new();
        for _ in 0..4 {
            let before = shop.peer.project.log().len();
            shop.merge_choosing_red();
            assert_eq!(shop.weighed(&shop.peer.project), red);
            // The choice and then the merge, back and forth, as a second person sees it too.
            for _ in 0..2 {
                shop.peer.project.undo();
                assert_eq!(shop.weighed(&shop.peer.project), red);
                shop.peer.project.redo();
            }
            let other = shop.peer.project.fork_replica(project::UserId::new());
            assert_eq!(shop.weighed(&other), red);
            shop.peer.project.undo();
            shop.peer.project.undo_in(part);
            let steel = shop.weighed(&shop.peer.project).unwrap();
            assert_eq!(steel.0, "Steel");
            grown.push(shop.peer.project.log().len() - before);
        }
        // Merge, choice, the undos and redos, and the first time the material.
        assert_eq!(grown, [9, 8, 8, 8], "deleted: {deleted}");
    }
}
