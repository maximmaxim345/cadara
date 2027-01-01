//! What the review of a merge and of a branch lists (`docs/specs/branches.md` sections 6, 7 and
//! 11), on parts and assemblies that build.

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use assemblies::{assemble, instance, joint, new_assembly, origin, JOINT, LEG, TOP};
use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::flexible::{Flexible, Position};
use assembly_module::joint::{Joint, JointChange, JointKind, JointLimits, Limits};
use assembly_module::motion_link::{LinkedMotion, LinkedValue, MotionLink};
use assembly_module::number::Number as AssemblyNumber;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use merge_review::{review_left, About, Item, Review, Session};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget, RadiusSet};
use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::sketch::{
    Point2D, SketchChange, SketchConstraint, SketchEntity, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, SketchPattern,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use peers::{
    bracket_of, create, depth, line, new_part, plain_rectangle, point, sketch_edit, user, EXTRUDE,
    FILLET, SKETCH,
};
use project::{BranchId, ChangeBuilder, FolderPath, ModuleRegistry, Path, ProjectView};
use serde_json::json;
use uuid::Uuid;
use workshop::{built, delete_source, field, fillet_radius, only, placing, Placed, Workshop};

fn inputs(item: &Item) -> Vec<(&str, Option<&str>)> {
    let inputs = field(item).inputs.iter();
    inputs
        .map(|input| (input.text.as_str(), input.branch.as_deref()))
        .collect()
}

const BOTH_SIDES: [Option<&str>; 2] = [Some("Main"), Some("Tall")];

fn delete(id: Uuid, name: &str) -> ModelingTransaction {
    ModelingTransaction::Delete(Delete {
        id,
        name: name.into(),
    })
}

fn typed(text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

fn rename(from: &str, to: &str) -> ModelingTransaction {
    ModelingTransaction::RenameParameter {
        from: from.into(),
        to: to.into(),
    }
}

fn extrude(depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: SKETCH,
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// The reference to the one of `shapes` centered at `at`.
fn centered(model: &BuiltModel, shapes: impl Iterator<Item = Shape>, at: [f64; 3]) -> TopoRef {
    let mut shapes = shapes.filter(|shape| {
        let center = NameRegistry::fingerprint(shape).centroid;
        (0..3).all(|i| (center[i] - at[i]).abs() < 1e-6)
    });
    let found = shapes.next().expect("the part has one there");
    model.names.reference(&found, &model.shape).unwrap()
}

#[test]
fn a_field_both_branches_set_names_both_inputs_with_units_and_what_the_result_uses() {
    let mut shop = Workshop::new();
    shop.part(depth(720.0));
    shop.on_tall(|shop| shop.part(depth(900.0)));
    let mut session = shop.session();
    let review = built(&mut session, &shop.reg);

    assert_eq!(review.left(), 1);
    assert_eq!(review.groups.len(), 1);
    assert_eq!(review.groups[0].name, "/Bracket");
    let item = only(&review);
    assert!(item.needs_choice());
    assert_eq!(item.name.as_deref(), Some("Extrude 1"));
    assert_eq!(
        item.text,
        "Both branches changed this. The result uses 900 mm."
    );
    assert_eq!(field(&item).label, "Depth");
    let [into, from] = BOTH_SIDES;
    assert_eq!(inputs(&item), [("720 mm", into), ("900 mm", from)]);
    assert_eq!(field(&item).used_input, Some(1));
    let author = &field(&item).inputs[1].author;
    assert_eq!(author.user, Some(user(1)));
    assert_eq!(author.name.as_deref(), Some("Alex"));

    let choice = field(&item).inputs[0].value.clone();
    let open = field(&item).item.clone();
    session.choose(&shop.reg, &open, Some(choice)).unwrap();
    let review = built(&mut session, &shop.reg);
    let item = only(&review);
    assert_eq!(review.left(), 0);
    assert_eq!(field(&item).used.as_deref(), Some("720 mm"));
    assert_eq!(field(&item).used_input, Some(0));
}

#[test]
fn the_same_input_on_both_branches_is_no_item_and_an_expression_of_that_value_is() {
    let mut shop = Workshop::new();
    shop.part(depth(20.0));
    shop.on_tall(|shop| shop.part(depth(20.0)));
    assert_eq!(shop.review(), Review::default());

    let mut shop = Workshop::new();
    shop.part(typed("w * 2"));
    shop.on_tall(|shop| shop.part(depth(20.0)));
    let item = shop.only();
    let texts: Vec<&str> = inputs(&item).iter().map(|(text, _)| *text).collect();
    assert_eq!(texts, ["w * 2 = 20 mm", "20 mm"]);
}

#[test]
fn an_item_left_open_names_both_branches_and_the_value_now_until_a_choice_settles_it() {
    let mut shop = Workshop::new();
    shop.part(depth(720.0));
    shop.on_tall(|shop| shop.part(depth(900.0)));
    let proposal = shop.propose();
    proposal.accept(&mut shop.peer.project, &shop.reg).unwrap();
    shop.part(depth(760.0));

    let left = |shop: &Workshop| review_left(&shop.peer.project, &shop.reg).unwrap();
    let item = only(&left(&shop));
    assert_eq!(
        item.text,
        "Both branches changed this: 720 mm on Main, 900 mm on Tall. Main has 760 mm now."
    );
    let [into, from] = BOTH_SIDES;
    assert_eq!(inputs(&item), [("720 mm", into), ("900 mm", from)]);
    assert_eq!(field(&item).used_input, None);

    let open = field(&item).item.clone();
    let choice = field(&item).inputs[0].value.clone();
    let project = &mut shop.peer.project;
    project.choose(&shop.reg, &open, &choice).unwrap();
    assert_eq!(left(&shop), Review::default());
}

/// A branch `name` made of the open one, with `edits` on it and Main open again.
fn branch(shop: &mut Workshop, name: &str, edits: impl FnOnce(&mut Workshop)) -> BranchId {
    let id = BranchId::new();
    let project = &mut shop.peer.project;
    project.create_branch(id, name, &shop.reg).unwrap();
    project.open_branch(id);
    edits(shop);
    shop.peer.project.open_branch(BranchId::main());
    id
}

/// Merges `from` into the open branch and leaves every item open.
fn merge_open(shop: &mut Workshop, from: BranchId) {
    let project = &mut shop.peer.project;
    let proposal = project.propose_merge(&shop.reg, from).unwrap();
    proposal.accept(project, &shop.reg).unwrap();
}

#[test]
fn an_input_names_its_branch_after_a_merge_of_a_third_one() {
    let mut shop = Workshop::new();
    let wide = branch(&mut shop, "Wide", |shop| shop.part(depth(90.0)));
    shop.part(depth(50.0));
    shop.on_tall(|shop| shop.part(depth(70.0)));
    let tall = shop.tall;
    merge_open(&mut shop, tall);
    merge_open(&mut shop, wide);
    let left = review_left(&shop.peer.project, &shop.reg).unwrap();
    let item = only(&left);
    let expected = [
        ("50 mm", Some("Main")),
        ("70 mm", Some("Tall")),
        ("90 mm", Some("Wide")),
    ];
    let mut set = inputs(&item);
    set.sort_unstable();
    assert_eq!(set, expected);
    assert!(
        item.text
            .starts_with("3 branches changed this: 50 mm on Main, "),
        "{}",
        item.text
    );
}

#[test]
fn an_input_names_its_branch_after_a_merge_of_a_branch_with_the_item_open() {
    let mut shop = Workshop::new();
    let wide = branch(&mut shop, "Wide", |shop| shop.part(depth(90.0)));
    shop.on_tall(|shop| {
        shop.part(depth(70.0));
        merge_open(shop, wide);
    });
    let tall = shop.tall;
    merge_open(&mut shop, tall);
    let left = review_left(&shop.peer.project, &shop.reg).unwrap();
    let mut set = inputs(&only(&left))
        .into_iter()
        .map(|(text, branch)| (text.to_owned(), branch.map(str::to_owned)))
        .collect::<Vec<_>>();
    set.sort_unstable();
    let named = |text: &str, branch: &str| (text.to_owned(), Some(branch.to_owned()));
    assert_eq!(set, [named("70 mm", "Tall"), named("90 mm", "Wide")]);
}

#[test]
fn two_people_who_set_a_field_apart_on_one_branch_leave_an_item_with_their_names() {
    let reg = modules::registry();
    let mut alex = bracket_of(&reg, plain_rectangle());
    let mut robin = alex.fork(2);
    alex.commit(&reg, depth(720.0));
    robin.commit(&reg, depth(900.0));
    peers::sync(&mut [&mut alex, &mut robin], &reg);

    let review = review_left(&alex.project, &reg).unwrap();
    let item = only(&review);
    let mut set: Vec<_> = field(&item).inputs.iter().collect();
    set.sort_by_key(|input| input.text.clone());
    let set = set
        .iter()
        .map(|i| (i.author.user, i.text.as_str(), i.branch.as_deref()));
    assert_eq!(
        set.collect::<Vec<_>>(),
        [
            (Some(user(1)), "720 mm", None),
            (Some(user(2)), "900 mm", None)
        ]
    );
    assert!(item.text.starts_with("Two changes made apart set this: "));
    assert_eq!(review, review_left(&robin.project, &reg).unwrap());
}

#[test]
fn a_change_of_a_deleted_or_undone_step_says_that_it_has_no_effect() {
    let mut shop = Workshop::new();
    shop.part(delete(FILLET, "Fillet 2"));
    shop.on_tall(|shop| shop.part(fillet_radius(2.0)));
    let item = shop.only();
    assert_eq!(item.about, About::Deleted);
    assert_eq!(item.name.as_deref(), Some("Fillet 2"));
    assert_eq!(
        item.text,
        "Fillet 2 was deleted on Main, so this change has no effect."
    );

    let mut shop = Workshop::new();
    let shell = Uuid::from_u128(4);
    let step = create(
        shell,
        "Fillet 3",
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::WholeBody,
            end: None,
            more_sets: Vec::new(),
        }),
    );
    shop.part(step);
    shop.bring_to_tall();
    shop.on_tall(|shop| {
        shop.part(ModelingTransaction::Edit {
            step_id: shell,
            change: ModelingChange::Fillet(FilletChange::SetRadius(0.3)),
        });
    });
    let part = shop.peer.part;
    shop.peer.project.undo_in(part);
    let item = shop.only();
    assert_eq!(item.about, About::Undone);
    assert_eq!(
        item.text,
        "Fillet 3 was undone on Main, so this change has no effect."
    );
}

#[test]
fn a_change_of_a_removed_set_of_a_fillet_says_that_it_has_no_effect() {
    let set = Uuid::from_u128(5);
    let edit = |change| ModelingTransaction::Edit {
        step_id: FILLET,
        change: ModelingChange::Fillet(change),
    };
    let changes = [
        edit(FilletChange::SetRadiusOf { set, radius: 0.3 }),
        edit(FilletChange::SetEdgesOf {
            set,
            edges: Vec::new(),
        }),
    ];
    for change in changes {
        let mut shop = Workshop::new();
        shop.part(edit(FilletChange::AddSet(RadiusSet {
            id: set,
            radius: 0.2,
            edges: Vec::new(),
            end: None,
        })));
        shop.bring_to_tall();
        shop.part(change);
        shop.on_tall(|shop| shop.part(edit(FilletChange::RemoveSet(set))));
        let item = shop.only();
        assert_eq!(item.about, About::Deleted);
        assert_eq!(
            item.text,
            "Set 2 of Fillet 2 was deleted on Tall, so this change has no effect."
        );
    }
}

#[test]
fn a_deleted_sketch_stands_for_every_change_drawn_in_it() {
    let mut shop = Workshop::new();
    shop.part(delete(SKETCH, "Sketch 1"));
    shop.on_tall(|shop| {
        shop.part(sketch_edit(SketchChange::DeletePoint { id: point(3) }));
        shop.part(sketch_edit(SketchChange::MovePoint {
            id: point(2),
            pos: Point2D::new(50.0, 25.0),
        }));
    });
    let item = shop.only();
    assert_eq!(item.about, About::Deleted);
    assert_eq!(
        item.text,
        "Sketch 1 was deleted on Main, so this change has no effect."
    );
}

#[test]
fn a_curve_drawn_on_the_copy_of_a_corner_the_other_branch_trimmed_off_says_that_it_is_gone() {
    let mut shop = Workshop::new();
    let pattern = Uuid::from_u128(200);
    shop.part(sketch_edit(SketchChange::SetPattern {
        id: pattern,
        pattern: SketchPattern {
            sources: vec![line(0)],
            kind: PatternKind::Circular {
                center: ORIGIN,
                count: 3,
                angle: 1.0,
                spread: AngleSpread::Step,
            },
            mixed_ids: false,
        },
    }));
    shop.bring_to_tall();
    shop.part(sketch_edit(SketchChange::AddEntity {
        id: line(9),
        entity: SketchEntity::Line {
            start: copy_id(pattern, point(1), 1),
            end: point(2),
        },
    }));
    // The corner still ends the right side, so the trim deletes nothing itself.
    shop.on_tall(|shop| {
        shop.part(sketch_edit(SketchChange::AddPoint {
            id: point(9),
            point: SketchPoint {
                pos: Point2D::new(20.0, 0.0),
                fixed: false,
            },
        }));
        shop.part(sketch_edit(SketchChange::SetEntity {
            id: line(0),
            entity: SketchEntity::Line {
                start: point(0),
                end: point(9),
            },
        }));
    });
    let item = shop.only();
    assert_eq!(item.about, About::LostAnchor);
    assert_eq!(
        item.text,
        "A curve is gone, since a point it ends on is gone on Tall."
    );
}

#[test]
fn a_curve_drawn_on_a_point_the_other_branch_deleted_says_that_it_is_gone() {
    let mut shop = Workshop::new();
    shop.part(sketch_edit(SketchChange::DeletePoint { id: point(0) }));
    shop.on_tall(|shop| {
        shop.part(sketch_edit(SketchChange::AddEntity {
            id: line(9),
            entity: SketchEntity::Line {
                start: point(0),
                end: point(2),
            },
        }));
    });
    let review = shop.review();
    let gone = "A curve is gone, since a point it ends on is gone on Main.";
    assert!(review.items().any(|item| item.text == gone), "{review:#?}");
}

#[test]
fn a_constraint_on_a_deleted_point_is_a_lost_anchor() {
    let mut shop = Workshop::new();
    shop.part(sketch_edit(SketchChange::DeletePoint { id: point(0) }));
    shop.on_tall(|shop| {
        shop.part(sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(900),
            constraint: SketchConstraint::Horizontal { line: line(0) },
        }));
    });
    let review = shop.review();
    let anchors = review.items().filter(|i| i.about == About::LostAnchor);
    let anchors: Vec<&Item> = anchors.collect();
    assert_eq!(anchors.len(), 1, "{review:#?}");
    assert_eq!(anchors[0].name.as_deref(), Some("Sketch 1"));
}

#[test]
fn a_pick_on_a_line_drawn_again_is_repaired_and_one_that_is_gone_is_lost() {
    let model = |shop: &Workshop| {
        let cache = ModelCache::new(modules::kinds());
        cache.built(&shop.view(), shop.peer.part).unwrap()
    };
    for again in [true, false] {
        let mut shop = Workshop::new();
        shop.part(delete(FILLET, "Fillet 2"));
        shop.on_tall(|shop| shop.part(delete(FILLET, "Fillet 2")));
        let whole = model(&shop);
        if again {
            shop.part(sketch_edit(SketchChange::DeleteEntity { id: line(0) }));
            shop.part(sketch_edit(SketchChange::AddEntity {
                id: line(9),
                entity: SketchEntity::Line {
                    start: point(0),
                    end: point(1),
                },
            }));
        } else {
            shop.part(delete(EXTRUDE, "Extrude 1"));
        }
        let edges = whole.shape.edges().map(|e| Shape::from_edge(&e));
        let edge = centered(&whole, edges, [0.0, 0.0, 5.0]);
        shop.on_tall(|shop| {
            shop.part(create(
                Uuid::from_u128(6),
                "Fillet 1",
                ModelingOperation::Fillet(Fillet {
                    radius: 1.0,
                    target: FilletTarget::Edges(vec![edge]),
                    end: None,
                    more_sets: Vec::new(),
                }),
            ));
        });
        let review = shop.review();
        let item = only(&review);
        assert_eq!(item.name.as_deref(), Some("Fillet 1"));
        if again {
            assert_eq!(item.about, About::RepairedPick, "{item:?}");
            assert_eq!(
                item.text,
                "A pick was repaired from its position, check it."
            );
        } else {
            assert!(
                matches!(item.about, About::LostAnchor | About::Error),
                "{item:?}"
            );
        }
        // Without the models the review lists what the changes alone tell.
        assert_eq!(*shop.session().review(), Review::default());
    }
}

/// The top face of the bracket, which another extrude then makes on Main.
fn top_of_a_bracket_built_again(shop: &mut Workshop) -> TopoRef {
    let whole = ModelCache::new(modules::kinds())
        .built(&shop.view(), shop.peer.part)
        .unwrap();
    let faces = whole.shape.faces().map(|f| Shape::from_face(&f));
    let top = centered(&whole, faces, [20.0, 12.5, 10.0]);
    shop.part(delete(EXTRUDE, "Extrude 1"));
    shop.part(create(Uuid::from_u128(5), "Extrude 2", extrude(10.0)));
    shop.part(ModelingTransaction::Reorder(
        modeling_module::persistent_data::Reorder {
            id: Uuid::from_u128(5),
            before: Some(FILLET),
            folder: None,
        },
    ));
    top
}

#[test]
fn a_joint_whose_part_or_face_the_other_branch_changed_shows_in_the_assembly() {
    let mut shop = Workshop::new();
    shop.assemble(AssemblyTransaction::RemoveInstance(TOP));
    shop.on_tall(|shop| {
        shop.assemble(AssemblyTransaction::AddJoint(joint(origin(), origin())));
    });
    let item = shop.only();
    assert_eq!(item.about, About::LostAnchor);
    assert_eq!(item.object, Some(json!({ "joint": JOINT })));
    assert_eq!(item.name.as_deref(), Some("Joint 1"));

    let mut shop = Workshop::new();
    let top = top_of_a_bracket_built_again(&mut shop);
    shop.on_tall(|shop| {
        let snap = SnapGeometry::FaceCenter(top);
        shop.assemble(AssemblyTransaction::AddJoint(joint(snap, origin())));
    });
    let review = shop.review();
    let item = only(&review);
    assert_eq!(review.groups[0].name, "/Table");
    assert_eq!(item.about, About::RepairedPick);
    assert_eq!(item.text, "Snap 1 was found by its position, check it.");
}

const SHELF: Uuid = Uuid::from_u128(0x504);
const SHELF_JOINT: Uuid = Uuid::from_u128(0x505);

/// The table with a Shelf, where Top and Shelf each turn on Leg, on both branches.
fn turning() -> Workshop {
    let mut shop = Workshop::new();
    let shelf = instance(SHELF, shop.peer.part, "Shelf", 200.0);
    shop.assemble(AssemblyTransaction::AddInstance(shelf));
    let mut hinge = joint(origin(), origin());
    hinge.kind = JointKind::Revolute;
    // Motion links need joints that hold together.
    hinge.together = true;
    let mut second = hinge.clone();
    second.id = SHELF_JOINT;
    second.name = "Joint 2".into();
    second.second.as_mut().unwrap().instance = SHELF;
    for joint in [hinge, second] {
        shop.assemble(AssemblyTransaction::AddJoint(joint));
    }
    shop.bring_to_tall();
    shop
}

/// A motion link that turns Top and Shelf together.
fn linked() -> AssemblyTransaction {
    let side = |joint| {
        Some(LinkedValue {
            joint,
            number: AssemblyNumber::Angle,
            per: 1.0,
            at: 0.0,
        })
    };
    AssemblyTransaction::AddMotionLink(MotionLink {
        id: Uuid::from_u128(0x506),
        name: "Motion link 1".into(),
        motion: LinkedMotion {
            sides: [side(JOINT), side(SHELF_JOINT)],
            ..LinkedMotion::default()
        },
    })
}

/// Copies Top along `reference` of the instance `on`.
fn along(on: Uuid, reference: TopoRef) -> AssemblyTransaction {
    AssemblyTransaction::AddPattern(InstancePattern {
        id: Uuid::from_u128(0x507),
        name: "Pattern 1".into(),
        parts: vec![TOP],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis {
                on: Some(on),
                reference: AxisRef::Face(Box::new(reference)),
                flip: false,
            },
            count: 3,
            spacing: 60.0,
        },
        skipped: Vec::new(),
        expressions: Default::default(),
    })
}

#[test]
fn a_motion_link_whose_joint_the_other_branch_removed_is_a_lost_anchor() {
    let mut shop = turning();
    shop.assemble(AssemblyTransaction::RemoveJoint(SHELF_JOINT));
    shop.on_tall(|shop| shop.assemble(linked()));
    let item = shop.only();
    assert_eq!(item.about, About::LostAnchor);
    let link = Uuid::from_u128(0x506);
    assert_eq!(item.object, Some(json!({ "link": link })));
    assert_eq!(item.name.as_deref(), Some("Motion link 1"));
}

#[test]
fn a_pattern_whose_axis_the_other_branch_changed_shows_in_the_assembly() {
    let pattern = json!({ "pattern": Uuid::from_u128(0x507) });
    let mut shop = turning();
    let top = top_of_a_bracket_built_again(&mut shop);
    shop.on_tall(|shop| shop.assemble(along(LEG, top.clone())));
    let item = shop.only();
    assert_eq!(item.about, About::RepairedPick);
    assert_eq!(item.object.as_ref(), Some(&pattern));
    assert_eq!(item.text, "Direction was found by its position, check it.");

    let mut shop = turning();
    shop.assemble(AssemblyTransaction::RemoveInstance(SHELF));
    shop.on_tall(|shop| shop.assemble(along(SHELF, top)));
    let item = shop.only();
    assert_eq!(item.about, About::LostAnchor);
    assert_eq!(item.object, Some(pattern));
    assert_eq!(item.name.as_deref(), Some("Pattern 1"));
}

#[test]
fn positions_of_a_flexible_assembly_that_fail_only_in_the_result_are_an_item() {
    let mut shop = turning();
    let room = new_assembly(&mut shop.peer, &shop.reg, "/Room");
    let placed = instance(LEG, shop.table, "Table", 0.0);
    let edit = |change| AssemblyTransaction::EditInstance { id: LEG, change };
    let flexible = edit(InstanceChange::SetFlexible(true));
    let all = [AssemblyTransaction::AddInstance(placed), flexible];
    assemble(&mut shop.peer, &shop.reg, room, all);
    shop.bring_to_tall();

    shop.assemble(linked());
    shop.on_tall(|shop| {
        let turned = [(JOINT, 90.0), (SHELF_JOINT, 10.0)].map(|(joint, angle)| {
            edit(InstanceChange::SetPosition(Position {
                path: Vec::new(),
                joint,
                number: AssemblyNumber::Angle,
                value: Some(angle),
            }))
        });
        assemble(&mut shop.peer, &shop.reg, room, turned);
    });
    let review = shop.review();
    let item = only(&review);
    assert_eq!(review.groups[0].name, "/Room");
    assert_eq!(item.about, About::Error);
    assert_eq!(item.object, Some(json!({ "instance": LEG })));
    assert!(item.text.starts_with("Motion link 1 "), "{}", item.text);
}

#[test]
fn a_step_that_fails_only_in_the_result_is_an_item() {
    let mut shop = Workshop::new();
    // 3 mm of rounding fit the 10 mm bracket, and the rounding of 1 mm fits one of 3 mm.
    shop.part(depth(3.0));
    shop.on_tall(|shop| shop.part(fillet_radius(3.0)));
    let item = shop.only();
    assert_eq!(item.about, About::Error, "{item:?}");
    assert_eq!(item.name.as_deref(), Some("Fillet 2"));
}

#[test]
fn a_parameter_both_branches_renamed_tells_the_name_that_holds() {
    let mut shop = Workshop::new();
    shop.part(rename("w", "width"));
    shop.on_tall(|shop| {
        shop.part(rename("w", "breadth"));
        shop.part(rename("breadth", "span"));
    });
    let item = shop.only();
    assert_eq!(item.about, About::Renamed);
    let name = item.name.clone().unwrap();
    assert!(name == "width" || name == "span", "{name}");
    let text = format!("Both branches renamed w. The result names it {name}.");
    assert_eq!(item.text, text);

    let mut shop = Workshop::new();
    shop.part(rename("w", "width"));
    shop.on_tall(|shop| shop.part(rename("w", "width")));
    assert_eq!(shop.review(), Review::default());
}

#[test]
fn a_parameter_both_branches_renamed_is_not_mistaken_for_one_with_the_name_that_lost() {
    let width = || ModelingTransaction::SetParameter(Parameter::new("width", "7"));
    for main_first in [true, false] {
        let mut shop = Workshop::new();
        let on_tall = |shop: &mut Workshop| {
            shop.part(rename("w", "span"));
            shop.part(width());
        };
        if main_first {
            shop.part(rename("w", "width"));
            shop.on_tall(on_tall);
        } else {
            shop.on_tall(on_tall);
            shop.part(rename("w", "width"));
        }
        // The earlier rename holds.
        let holds = if main_first { "width" } else { "span" };
        for [into, from] in [[BranchId::main(), shop.tall], [shop.tall, BranchId::main()]] {
            let review = review_into(&mut shop, into, from);
            let mut items = review.items().filter(|item| item.about == About::Renamed);
            let item = items.next().unwrap();
            let text = format!("Both branches renamed w. The result names it {holds}.");
            assert_eq!(item.text, text);
            assert_eq!(item.name.as_deref(), Some(holds));
            assert_eq!(item.object, Some(json!({ "parameter": holds })));
            assert_eq!(items.next(), None);
        }
    }
}

#[test]
fn a_parameter_both_branches_renamed_shows_when_its_old_name_was_used_again() {
    let again = || ModelingTransaction::SetParameter(Parameter::new("w", "7"));
    for main_first in [true, false] {
        let mut shop = Workshop::new();
        let on_main = |shop: &mut Workshop| {
            shop.part(rename("w", "width"));
            shop.part(again());
            shop.part(rename("w", "spare"));
        };
        if main_first {
            on_main(&mut shop);
        }
        shop.on_tall(|shop| shop.part(rename("w", "span")));
        if !main_first {
            on_main(&mut shop);
        }
        let holds = if main_first { "width" } else { "span" };
        for [into, from] in [[BranchId::main(), shop.tall], [shop.tall, BranchId::main()]] {
            let review = review_into(&mut shop, into, from);
            let mut items = review.items().filter(|item| item.about == About::Renamed);
            let item = items.next().unwrap();
            let text = format!("Both branches renamed w. The result names it {holds}.");
            assert_eq!(item.text, text);
            assert_eq!(item.object, Some(json!({ "parameter": holds })));
            assert_eq!(items.next(), None);
        }
    }
}

#[test]
fn names_and_folders_that_met_show_with_the_document_they_changed() {
    let mut shop = Workshop::new();
    new_part(&mut shop.peer, &shop.reg, "/Pin");
    shop.on_tall(|shop| {
        new_part(&mut shop.peer, &shop.reg, "/Pin");
    });
    let review = shop.review();
    let item = only(&review);
    assert_eq!(item.about, About::Numbered);
    assert_eq!(
        item.text,
        "Two documents are named Pin. This one shows as Pin (2)."
    );
    assert_eq!(review.groups[0].name, "/Pin (2)");

    let reg = modules::registry();
    let mut shop = Workshop::new();
    let folder = Path::new("/Frames".into()).unwrap();
    let arrange = |shop: &mut Workshop, change: &dyn Fn(&ProjectView, &mut ChangeBuilder)| {
        let view = shop.view();
        let mut cb = ChangeBuilder::from(&*view);
        change(&view, &mut cb);
        shop.peer.project.apply_changes(cb, &reg).unwrap();
    };
    arrange(&mut shop, &|view, cb| {
        view.create_folder(cb, folder.clone()).unwrap();
    });
    shop.bring_to_tall();
    arrange(&mut shop, &|view, cb| view.delete_folder(cb, &folder));
    shop.on_tall(|shop| {
        let part = shop.peer.part;
        arrange(shop, &|view, cb| {
            let document = view.open_document(view.owner_of(part).unwrap()).unwrap();
            document
                .move_to_folder(cb, FolderPath::Path(folder.clone()))
                .unwrap();
        });
    });
    let review = shop.review();
    let item = only(&review);
    assert_eq!(item.about, About::Folder);
    assert_eq!(review.groups[0].name, "/Bracket");
    assert_eq!(
        item.text,
        "Its folder Frames was deleted on the other branch, so it is in the folder above."
    );
}

#[test]
fn assemblies_that_place_each_other_after_the_merge_are_a_loop() {
    let mut shop = Workshop::new();
    let room = new_assembly(&mut shop.peer, &shop.reg, "/Room");
    shop.bring_to_tall();
    let table = shop.table;
    let in_room = Uuid::from_u128(0x601);
    let in_table = Uuid::from_u128(0x602);
    let add = |shop: &mut Workshop, into, source, id| {
        let mut placed = instance(id, source, "", 0.0);
        placed.flexible = Some(Flexible::default());
        let add = AssemblyTransaction::AddInstance(placed);
        assemble(&mut shop.peer, &shop.reg, into, [add]);
    };
    add(&mut shop, room, table, in_room);
    shop.on_tall(|shop| add(shop, table, room, in_table));
    let review = shop.review();
    assert!(!review.groups.is_empty());
    assert!(
        review.items().all(|item| item.about == About::Loop),
        "{review:#?}"
    );
    let names: Vec<&str> = review.items().filter_map(|i| i.name.as_deref()).collect();
    assert!(names.contains(&"Room"), "{names:?}");

    shop.propose()
        .accept(&mut shop.peer.project, &shop.reg)
        .unwrap();
    let view = shop.peer.project.create_view(&shop.reg).unwrap();
    for (host, id) in [(room, in_room), (table, in_table)] {
        let data = view
            .open_data_by_id::<assembly_module::AssemblyModule>(host)
            .unwrap();
        let placed = data.persistent.instance(id).unwrap();
        assert!(assembly_module::tool::positions::moving_joints(&view, placed).is_empty());
    }
}

#[test]
fn fields_of_an_assembly_read_like_its_dialogs() {
    let mut shop = Workshop::new();
    shop.assemble(AssemblyTransaction::AddJoint(joint(origin(), origin())));
    shop.bring_to_tall();
    let angle = |angle| AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetAngle(angle),
    };
    let named = |name: &str| AssemblyTransaction::EditInstance {
        id: TOP,
        change: InstanceChange::Rename(name.into()),
    };
    let across = |text: &str| AssemblyTransaction::EditInstance {
        id: LEG,
        change: InstanceChange::SetExpression(
            AssemblyNumber::PLACEMENT[0],
            Some(Expression::new(text, Units::default())),
        ),
    };
    for args in [angle(30.0), named("Lid"), across("5")] {
        shop.assemble(args);
    }
    shop.on_tall(|shop| {
        for args in [angle(45.0), named("Board"), across("7")] {
            shop.assemble(args);
        }
    });
    let review = shop.review();
    assert_eq!(review.left(), 3, "{review:#?}");
    let mut fields: Vec<_> = review
        .items()
        .map(|item| (field(item).label.clone(), inputs(item)))
        .collect();
    fields.sort();
    let [into, from] = BOTH_SIDES;
    let labels: Vec<&str> = fields.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels[0], "Angle");
    assert_eq!(fields[0].1, [("30 deg", into), ("45 deg", from)]);
    let placed = fields.iter().find(|(_, i)| i[0].0.ends_with("mm")).unwrap();
    assert_eq!(placed.1, [("5 mm", into), ("7 mm", from)]);
    let name = fields.iter().find(|(label, _)| label == "Name").unwrap();
    assert_eq!(name.1, [("Lid", into), ("Board", from)]);
}

#[test]
fn a_part_deleted_on_one_branch_is_missing_from_the_assembly_that_places_it() {
    let mut shop = Workshop::new();
    let view = shop.view();
    let mut cb = ChangeBuilder::from(&*view);
    let bracket = view.owner_of(shop.peer.part).unwrap();
    view.open_document(bracket).unwrap().delete(&mut cb);
    shop.peer.project.apply_changes(cb, &shop.reg).unwrap();
    shop.on_tall(|shop| {
        shop.part(depth(12.0));
        let part = shop.peer.part;
        let add = instance(Uuid::from_u128(0x504), part, "Shelf", 200.0);
        shop.assemble(AssemblyTransaction::AddInstance(add));
    });
    let review = shop.review();
    let deleted: Vec<&Item> = review
        .items()
        .filter(|item| item.about == About::Deleted)
        .collect();
    assert_eq!(deleted.len(), 1, "{review:#?}");
    assert_eq!(
        deleted[0].text,
        "Bracket was deleted on Main, so this change has no effect."
    );
    let shelf = review
        .items()
        .find(|item| item.name.as_deref() == Some("Shelf"));
    assert_eq!(shelf.map(|item| &item.about), Some(&About::LostAnchor));
    assert_eq!(review.items().count(), 2, "{review:#?}");
}

const AGAIN: Uuid = Uuid::from_u128(0x506);

/// Places `what` again on one branch while the other deletes it, and merges Tall into Main.
fn placed_again_and_deleted(what: Placed, name: &str, placed_on_tall: bool) {
    let (mut shop, source) = placing(what);
    let place = |shop: &mut Workshop| {
        let mut again = instance(AGAIN, source, "", 200.0);
        again.number = 2;
        shop.assemble(AssemblyTransaction::AddInstance(again));
    };
    let deleted_on = if placed_on_tall {
        delete_source(&mut shop, what, source);
        shop.on_tall(place);
        "Main"
    } else {
        place(&mut shop);
        shop.on_tall(|shop| delete_source(shop, what, source));
        "Tall"
    };
    let mut session = shop.session();
    let at_once = only(session.review());
    assert_eq!(at_once.about, About::LostAnchor);
    assert_eq!(at_once.object, Some(json!({ "instance": AGAIN })));
    let row = match what {
        Placed::InlinePart => format!("{name} (2)"),
        _ => format!("{name} 2"),
    };
    assert_eq!(at_once.name, Some(row));
    let said = format!("{name} was deleted on {deleted_on}, so this placement shows nothing.");
    assert_eq!(at_once.text, said);
    let checked = built(&mut session, &shop.reg);
    assert_eq!(checked.groups[0].name, "/Table");
    assert_eq!(only(&checked), at_once, "the models tell it no second time");
    assert_eq!(checked.left(), 0);

    shop.accept(&session).expect("Main did not change");
    let view = shop.view();
    let table = view.open_data_by_id::<AssemblyModule>(shop.table).unwrap();
    assert!(table.persistent.instance(AGAIN).is_some());
    assert_eq!(view.owner_of(source), None);
}

#[test]
fn a_part_placed_again_and_deleted_on_the_other_branch_is_named() {
    placed_again_and_deleted(Placed::Part, "Bracket", true);
    placed_again_and_deleted(Placed::Part, "Bracket", false);
}

#[test]
fn an_inline_part_placed_again_and_deleted_on_the_other_branch_is_named() {
    placed_again_and_deleted(Placed::InlinePart, "Part 1", true);
    placed_again_and_deleted(Placed::InlinePart, "Part 1", false);
}

#[test]
fn an_assembly_placed_again_and_deleted_on_the_other_branch_is_named() {
    placed_again_and_deleted(Placed::Assembly, "Frame", true);
    placed_again_and_deleted(Placed::Assembly, "Frame", false);
}

#[test]
fn a_placement_whose_part_was_gone_on_its_own_branch_is_no_item() {
    let (mut shop, source) = placing(Placed::Part);
    delete_source(&mut shop, Placed::Part, source);
    shop.on_tall(|shop| shop.assemble(AssemblyTransaction::RemoveInstance(TOP)));
    let review = shop.review();
    assert_eq!(review.items().count(), 0, "{review:#?}");
}

fn extent(extent: ExtrudeExtent) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: EXTRUDE,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
    }
}

/// The one item of `session` whose field is labeled `label`, without building models.
fn labeled(session: &Session, label: &str) -> Item {
    let mut fields = session
        .review()
        .items()
        .filter(|item| field(item).label == label);
    fields.next().unwrap().clone()
}

/// Chooses the input of `item` that reads `text`.
fn choose(session: &mut Session, reg: &ModuleRegistry, item: &Item, text: &str) {
    let field = field(item);
    let input = field.inputs.iter().find(|input| input.text == text);
    let value = input.unwrap().value.clone();
    session.choose(reg, &field.item, Some(value)).unwrap();
}

#[test]
fn an_item_tells_the_value_the_result_has_where_it_is_not_the_chosen_one() {
    let mut shop = Workshop::new();
    shop.assemble(AssemblyTransaction::AddJoint(Joint {
        kind: JointKind::Slider,
        ..joint(origin(), origin())
    }));
    shop.bring_to_tall();
    let edit = |change| AssemblyTransaction::EditJoint { id: JOINT, change };
    let offset = |offset| edit(JointChange::SetOffset([0.0, 0.0, offset]));
    shop.assemble(offset(10.0));
    shop.assemble(edit(JointChange::SetLimits(JointLimits {
        offset: Limits {
            max: Some(20.0),
            ..Limits::default()
        },
        ..JointLimits::default()
    })));
    shop.on_tall(|shop| shop.assemble(offset(50.0)));

    let mut session = shop.session();
    let item = labeled(&session, "Offset");
    choose(&mut session, &shop.reg, &item, "50 mm");
    let item = labeled(&session, "Offset");
    assert_eq!(
        item.text,
        "Both branches changed this. You chose 50 mm, but the result uses 20 mm."
    );
    assert_eq!(field(&item).used.as_deref(), Some("20 mm"));
    assert_eq!(field(&item).used_input, None);
    assert!(!item.needs_choice());

    choose(&mut session, &shop.reg, &item, "10 mm");
    let item = labeled(&session, "Offset");
    assert_eq!(
        item.text,
        "Both branches changed this. The result uses 10 mm."
    );
    assert_eq!(field(&item).used_input, Some(0));
}

#[test]
fn a_chosen_depth_the_result_has_no_place_for_says_so() {
    let mut shop = Workshop::new();
    shop.part(depth(8.0));
    shop.part(extent(ExtrudeExtent::ThroughAll));
    shop.on_tall(|shop| shop.part(extent(ExtrudeExtent::Symmetric { depth: 12.0 })));
    let mut session = shop.session();
    let item = labeled(&session, "Depth");
    choose(&mut session, &shop.reg, &item, "8 mm");
    let item = labeled(&session, "Extent");
    choose(&mut session, &shop.reg, &item, "All");

    let item = labeled(&session, "Depth");
    assert_eq!(
        item.text,
        "Both branches changed this. The result no longer has this setting."
    );
    assert_eq!(field(&item).used, None);
    assert_eq!(field(&item).used_input, None);
}

#[test]
fn a_drag_that_put_back_another_one_says_whose_it_was() {
    let placed = |x, y| AssemblyTransaction::EditInstance {
        id: LEG,
        change: InstanceChange::SetPlacement(Placement {
            translation: [x, y, 0.0],
            rotation_deg: [0.0; 3],
        }),
    };
    let mut shop = Workshop::new();
    shop.assemble(placed(10.0, 0.0));
    shop.on_tall(|shop| shop.assemble(placed(0.0, 20.0)));
    let item = shop.only();
    assert_eq!(field(&item).label, "X");
    assert_eq!(
        item.text,
        "Main changed this, and a later change on Tall put it back. The result uses 0 mm."
    );
    let [into, from] = BOTH_SIDES;
    assert_eq!(inputs(&item), [("10 mm", into), ("0 mm", from)]);

    let proposal = shop.propose();
    proposal.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let left = review_left(&shop.peer.project, &shop.reg).unwrap();
    assert_eq!(
        only(&left).text,
        "Main changed this, and a later change on Tall put it back: 10 mm on Main, 0 mm on Tall. \
         Main has 0 mm now."
    );
}

#[test]
fn a_parameter_added_under_a_name_the_other_branch_renamed_one_to_blames_nobody() {
    let mut shop = Workshop::new();
    shop.part(rename("w", "width"));
    shop.on_tall(|shop| {
        shop.part(ModelingTransaction::SetParameter(Parameter::new(
            "width", "4",
        )));
    });
    let item = shop.only();
    assert_eq!(item.about, About::Numbered);
    let name = item.name.clone().unwrap();
    assert_ne!(name, "width");
    let text = format!("Two parameters are named width. This one shows as {name}.");
    assert_eq!(item.text, text);
}

impl Workshop {
    /// Changes documents and folders in one entry.
    fn arrange(&mut self, change: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        change(&view, &mut cb);
        self.peer.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn rename_bracket(&mut self, name: &str) {
        let part = self.peer.part;
        self.arrange(|view, cb| {
            let bracket = view.open_document(view.owner_of(part).unwrap());
            bracket.unwrap().rename(cb, name);
        });
    }

    fn move_bracket(&mut self, folder: FolderPath) {
        let part = self.peer.part;
        self.arrange(|view, cb| {
            let bracket = view.open_document(view.owner_of(part).unwrap());
            bracket.unwrap().move_to_folder(cb, folder).unwrap();
        });
    }

    fn move_folder(&mut self, from: &str, to: &str) {
        self.arrange(|view, cb| view.move_folder(cb, &path(from), path(to)).unwrap());
    }

    /// With the folders `folders` on both branches.
    fn with_folders(folders: &[&str]) -> Self {
        let mut shop = Self::new();
        shop.arrange(|view, cb| {
            for folder in folders {
                view.create_folder(cb, path(folder)).unwrap();
            }
        });
        shop.bring_to_tall();
        shop
    }

    /// What the one item of the review says, with its group.
    fn told(&self) -> (String, About, String) {
        let review = self.review();
        let item = only(&review);
        assert!(!item.needs_choice());
        (review.groups[0].name.clone(), item.about, item.text)
    }
}

fn path(path: &str) -> Path {
    Path::new(path.into()).unwrap()
}

fn inside(folder: &str) -> FolderPath {
    FolderPath::Path(path(folder))
}

#[test]
fn a_document_both_branches_renamed_or_moved_tells_what_holds() {
    let mut shop = Workshop::new();
    shop.rename_bracket("Arm");
    shop.on_tall(|shop| {
        shop.rename_bracket("Foot");
        shop.rename_bracket("Leg");
    });
    let text = "Both branches renamed Bracket. The result names it Leg.";
    assert_eq!(shop.told(), ("/Leg".into(), About::Renamed, text.into()));

    let mut shop = Workshop::with_folders(&["/Frames", "/Metal", "/Metal/Bent"]);
    shop.move_bracket(inside("/Frames"));
    shop.on_tall(|shop| shop.move_bracket(inside("/Metal/Bent")));
    let text = "Both branches moved Bracket. The result has it in Metal / Bent.";
    let bent = "/Metal/Bent/Bracket".into();
    assert_eq!(shop.told(), (bent, About::Folder, text.into()));

    // Another name on one branch and another folder on the other both hold.
    let mut shop = Workshop::with_folders(&["/Frames"]);
    shop.rename_bracket("Arm");
    shop.on_tall(|shop| shop.move_bracket(inside("/Frames")));
    assert_eq!(shop.review(), Review::default());

    let mut shop = Workshop::with_folders(&["/Frames"]);
    shop.rename_bracket("Arm");
    shop.move_bracket(inside("/Frames"));
    shop.on_tall(|shop| {
        shop.rename_bracket("Arm");
        shop.move_bracket(inside("/Frames"));
    });
    assert_eq!(shop.review(), Review::default());
}

#[test]
fn a_document_put_back_at_the_top_level_says_so() {
    let mut shop = Workshop::with_folders(&["/Frames", "/Metal"]);
    shop.move_bracket(inside("/Metal"));
    shop.bring_to_tall();
    shop.move_bracket(inside("/Frames"));
    shop.on_tall(|shop| shop.move_bracket(FolderPath::Root));
    let text = "Both branches moved Bracket. The result has it at the top level.";
    let top = "/Bracket".into();
    assert_eq!(shop.told(), (top, About::Folder, text.into()));
}

/// The review of a merge of `from` into `into`.
fn review_into(shop: &mut Workshop, into: BranchId, from: BranchId) -> Review {
    shop.peer.project.open_branch(into);
    let proposal = shop.peer.project.propose_merge(&shop.reg, from).unwrap();
    built(&mut Session::new(proposal, &shop.reg).unwrap(), &shop.reg)
}

/// Bracket in the folder Frames on both branches, beside the folder Metal.
fn bracket_in_frames() -> Workshop {
    let mut shop = Workshop::with_folders(&["/Frames", "/Metal"]);
    shop.move_bracket(inside("/Frames"));
    shop.bring_to_tall();
    shop
}

fn delete_bracket(shop: &mut Workshop) {
    let part = shop.peer.part;
    shop.arrange(|view, cb| {
        let bracket = view.open_document(view.owner_of(part).unwrap());
        bracket.unwrap().delete(cb);
    });
}

#[test]
fn a_document_one_branch_renamed_or_moved_and_the_other_deleted_shows_once() {
    type Work = fn(&mut Workshop);
    let works: [(Work, &str, &str); 3] = [
        (|shop| shop.rename_bracket("Arm"), "/Frames/Arm", "Arm"),
        (
            |shop| shop.move_bracket(inside("/Metal")),
            "/Metal/Bracket",
            "Bracket",
        ),
        (
            |shop| {
                shop.part(depth(9.0));
                shop.rename_bracket("Arm");
                shop.part(fillet_radius(2.0));
            },
            "/Frames/Arm",
            "Arm",
        ),
    ];
    let with_folder: Work =
        |shop| shop.arrange(|view, cb| view.delete_folder(cb, &path("/Frames")));
    for (work, group, name) in works {
        let text = format!("{name} was deleted on Main, so this change has no effect.");
        for delete in [delete_bracket as Work, with_folder] {
            for deleted_first in [true, false] {
                let mut shop = bracket_in_frames();
                if deleted_first {
                    delete(&mut shop);
                    shop.on_tall(work);
                } else {
                    shop.on_tall(work);
                    delete(&mut shop);
                }
                for [into, from] in [[BranchId::main(), shop.tall], [shop.tall, BranchId::main()]] {
                    let review = review_into(&mut shop, into, from);
                    let item = only(&review);
                    assert_eq!((item.about, &item.text), (About::Deleted, &text));
                    assert_eq!(review.groups[0].name, group);
                }
            }
        }
    }
}

#[test]
fn a_document_deleted_in_sight_of_its_new_name_or_on_both_branches_is_no_item() {
    let mut shop = bracket_in_frames();
    shop.on_tall(|shop| shop.rename_bracket("Arm"));
    let project = &mut shop.peer.project;
    project.merge_branch(shop.tall, BranchId::main());
    delete_bracket(&mut shop);
    assert_eq!(shop.review(), Review::default());

    let mut shop = bracket_in_frames();
    shop.on_tall(|shop| {
        shop.rename_bracket("Arm");
        delete_bracket(shop);
    });
    delete_bracket(&mut shop);
    assert_eq!(shop.review(), Review::default());
}

#[test]
fn a_renamed_document_the_other_branch_never_made_after_all_was_undone() {
    let mut shop = Workshop::new();
    let (pin, _) = new_part(&mut shop.peer, &shop.reg, "/Pin");
    shop.bring_to_tall();
    shop.on_tall(|shop| {
        shop.arrange(|view, cb| {
            view.open_document(pin).unwrap().rename(cb, "Nail");
        });
    });
    shop.peer.project.undo();
    let text = "Nail was undone on Main, so this change has no effect.";
    assert_eq!(shop.told(), ("/Nail".into(), About::Undone, text.into()));
}

#[test]
fn a_folder_both_branches_renamed_or_moved_tells_what_holds() {
    let case = |main: &str, tall: &str| {
        let mut shop = Workshop::with_folders(&["/Frames", "/Metal", "/Wood"]);
        shop.move_folder("/Frames", main);
        shop.on_tall(|shop| shop.move_folder("/Frames", tall));
        shop.told()
    };
    let text = "Both branches renamed Frames. The result names it Bars.";
    let expected = |about, text: &str| (String::new(), about, text.to_string());
    assert_eq!(case("/Beams", "/Bars"), expected(About::Renamed, text));
    let text = "Both branches moved Frames. The result has it in Wood.";
    let moved = case("/Metal/Frames", "/Wood/Frames");
    assert_eq!(moved, expected(About::Folder, text));
    let text = "Both branches renamed or moved Frames. The result has it as Wood / Frames.";
    let mixed = case("/Beams", "/Wood/Frames");
    assert_eq!(mixed, expected(About::Folder, text));

    let mut shop = Workshop::with_folders(&["/Frames"]);
    shop.move_folder("/Frames", "/Beams");
    shop.on_tall(|shop| {
        shop.move_folder("/Frames", "/Bars");
        shop.move_folder("/Bars", "/Beams");
    });
    assert_eq!(shop.review(), Review::default());
}
