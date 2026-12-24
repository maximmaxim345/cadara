//! Which fields of a part and an assembly two branches disagree on
//! (`docs/specs/history-semantics.md` sections 6 and 16).

#[path = "common/assemblies.rs"]
mod assemblies;
#[path = "common/peers.rs"]
mod peers;

use assemblies::{assemble, instance, joint, new_assembly, origin, JOINT, LEG, TOP};
use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::joint::{Joint, JointChange, JointKind};
use assembly_module::number::Number as AssemblyNumber;
use assembly_module::AssemblyModule;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::Input;
use modeling_module::operation::move_body::{MoveBody, MoveBodyChange};
use modeling_module::operation::reference_image::{
    MovedImage, ReferenceImage, ReferenceImageChange,
};
use modeling_module::operation::shell::{Shell, ShellChange};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::{MovedNumbers, Placement};
use modeling_module::ModelingModule;
use peers::{
    bracket_of, commit_all, create, hexagon, line, plain_rectangle, polygon, sketch_edit, Peer,
    POLYGON, SKETCH,
};
use project::{AttachmentId, BranchId, DataId, MergeProposal, ModuleRegistry, ReviewItem};
use serde_json::{json, Value};
use uuid::Uuid;

const SHELL: Uuid = Uuid::from_u128(0x601);
const CIRCLE: Uuid = Uuid::from_u128(0x602);
const CENTER: Uuid = Uuid::from_u128(0x603);
const DIAMETER: Uuid = Uuid::from_u128(0x604);

/// `/Bracket` and `/Table`, which places it as Leg and as Top, with the branch Tall once
/// `branch` makes it.
struct Workshop {
    reg: ModuleRegistry,
    peer: Peer,
    table: DataId,
    tall: BranchId,
}

type Entry<'e, T> = &'e [T];

impl Workshop {
    fn new() -> Self {
        let reg = modules::registry();
        let mut peer = bracket_of(&reg, plain_rectangle());
        let table = new_assembly(&mut peer, &reg, "/Table");
        let part = peer.part;
        let placed = [(LEG, "Leg", 0.0), (TOP, "Top", 100.0)];
        let placed = placed
            .map(|(id, name, x)| AssemblyTransaction::AddInstance(instance(id, part, name, x)));
        assemble(&mut peer, &reg, table, placed);
        Self {
            reg,
            peer,
            table,
            tall: BranchId::new(),
        }
    }

    /// With `made` in the part.
    fn with(made: Vec<ModelingTransaction>) -> Self {
        let mut shop = Self::new();
        commit_all(&mut shop.peer, &shop.reg, made);
        shop
    }

    /// The merge of Tall into Main after `main` and `tall`, one entry each, wrote to `/Bracket`.
    fn parts(
        mut self,
        main: Entry<ModelingTransaction>,
        tall: Entry<ModelingTransaction>,
    ) -> Merge {
        self.branch();
        commit_all(&mut self.peer, &self.reg, main.to_vec());
        self.peer.project.open_branch(self.tall);
        commit_all(&mut self.peer, &self.reg, tall.to_vec());
        self.merge()
    }

    /// The same for `/Table`.
    fn tables(
        mut self,
        main: Entry<AssemblyTransaction>,
        tall: Entry<AssemblyTransaction>,
    ) -> Merge {
        self.branch();
        assemble(&mut self.peer, &self.reg, self.table, main.to_vec());
        self.peer.project.open_branch(self.tall);
        assemble(&mut self.peer, &self.reg, self.table, tall.to_vec());
        self.merge()
    }

    fn branch(&mut self) {
        let project = &mut self.peer.project;
        project.create_branch(self.tall, "Tall", &self.reg).unwrap();
        project.open_branch(BranchId::main());
    }

    fn merge(mut self) -> Merge {
        self.peer.project.open_branch(BranchId::main());
        let proposal = self.peer.project.propose_merge(&self.reg, self.tall);
        Merge {
            proposal: proposal.unwrap(),
            shop: self,
        }
    }
}

/// `change` of the sketch of `data` with what its solve moves, as the app writes it.
fn drawn(peer: &Peer, reg: &ModuleRegistry, change: SketchChange) -> Vec<ModelingTransaction> {
    let changes = solve_edit(&peer.sketch(reg), None, vec![change], false).unwrap();
    changes.into_iter().map(sketch_edit).collect()
}

struct Merge {
    shop: Workshop,
    proposal: MergeProposal,
}

impl Merge {
    /// Each item as the label of its field, its inputs and the value the result has.
    fn items(&self) -> Vec<(String, Vec<String>, String)> {
        self.proposal.items().iter().map(|i| self.read(i)).collect()
    }

    fn read(&self, item: &ReviewItem) -> (String, Vec<String>, String) {
        let reg = &self.shop.reg;
        let view = self.proposal.result().create_view(reg).unwrap();
        let text = |value| {
            view.value_text(reg, item.data, &item.target, value)
                .unwrap()
        };
        (
            view.field_name(reg, item.data, &item.target).unwrap(),
            item.alternatives.iter().map(|(_, v)| text(v)).collect(),
            text(item.current.as_ref().unwrap()),
        )
    }
}

/// What a merge of `main` and `tall`, two changes of a sketch, lists, once each of its choices
/// shows the value chosen and builds. Hands the sketch each choice builds to `built`.
fn sketched(
    made: Vec<ModelingTransaction>,
    main: SketchChange,
    tall: SketchChange,
    mut built: impl FnMut(&str, &str, &Sketch),
) -> Vec<(String, Vec<String>, String)> {
    let shop = Workshop::with(made);
    let main = drawn(&shop.peer, &shop.reg, main);
    let tall = drawn(&shop.peer, &shop.reg, tall);
    let mut merge = shop.parts(&main, &tall);
    let items = merge.items();
    for (at, item) in merge.proposal.items().to_vec().into_iter().enumerate() {
        let (label, inputs, _) = &items[at];
        for ((_, value), input) in item.alternatives.iter().zip(inputs) {
            let reg = &merge.shop.reg;
            merge
                .proposal
                .choose(reg, &item, Some(value.clone()))
                .unwrap();
            let result = merge.proposal.result();
            let view = result.create_view(reg).unwrap();
            let part = view.open_data_by_id::<ModelingModule>(item.data).unwrap();
            let model = part.persistent.build();
            assert_eq!(model.errors, [], "{label} {input}");
            let sketch = model.sketches.iter().find(|(id, _)| *id == SKETCH);
            built(label, input, &sketch.unwrap().1);
            let open = result.review_items(reg, BranchId::main()).unwrap();
            assert!(open.iter().all(|open| open.target != item.target));
        }
        merge.proposal.choose(&merge.shop.reg, &item, None).unwrap();
    }
    items
}

fn item(label: &str, inputs: [&str; 2], now: &str) -> (String, Vec<String>, String) {
    let inputs = inputs.iter().map(ToString::to_string).collect();
    (label.into(), inputs, now.into())
}

fn step(step_id: Uuid, change: ModelingChange) -> ModelingTransaction {
    ModelingTransaction::Edit { step_id, change }
}

const fn offset(offset: [f64; 3]) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetOffset(offset),
    }
}

fn typed_offset(text: &str) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetExpression(
            AssemblyNumber::Offset,
            Some(Expression::new(text, Units::default())),
        ),
    }
}

/// A circle of 20 mm away from the rectangle.
fn circle() -> Vec<ModelingTransaction> {
    let changes = [
        SketchChange::AddPoint {
            id: CENTER,
            point: SketchPoint {
                pos: Point2D::new(90.0, 0.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: CIRCLE,
            entity: SketchEntity::Circle {
                center: CENTER,
                radius: 10.0,
            },
        },
    ];
    changes.into_iter().map(sketch_edit).collect()
}

fn dimension() -> ModelingTransaction {
    sketch_edit(SketchChange::AddConstraint {
        id: DIAMETER,
        constraint: SketchConstraint::Radius {
            entity: CIRCLE,
            value: 10.0,
        },
    })
}

#[test]
fn a_joint_offset_set_as_three_numbers_and_typed_as_one_is_one_input() {
    let shop = || {
        let mut shop = Workshop::new();
        let added = AssemblyTransaction::AddJoint(joint(origin(), origin()));
        assemble(&mut shop.peer, &shop.reg, shop.table, [added]);
        shop
    };
    let dragged = [offset([0.0, 0.0, 12.0])];
    let merge = shop().tables(&dragged, &[typed_offset("12")]);
    assert_eq!(merge.items(), []);
    let merge = shop().tables(&dragged, &[typed_offset("13")]);
    let expected = item("Offset", ["12 mm", "13 mm"], "13 mm");
    assert_eq!(merge.items(), [expected]);
}

#[test]
fn an_offset_of_a_planar_joint_names_its_shifts_across_the_axis() {
    let mut shop = Workshop::new();
    let planar = Joint {
        kind: JointKind::Planar,
        ..joint(origin(), origin())
    };
    let added = AssemblyTransaction::AddJoint(planar);
    assemble(&mut shop.peer, &shop.reg, shop.table, [added]);
    let merge = shop.tables(&[offset([5.0, 0.0, 0.0])], &[offset([0.0, 7.0, 0.0])]);
    let inputs = [
        "0 mm, X offset 5 mm, Y offset 0 mm",
        "0 mm, X offset 0 mm, Y offset 7 mm",
    ];
    assert_eq!(merge.items(), [item("Offset", inputs, inputs[1])]);
}

#[test]
fn a_shell_hollowed_inward_and_outward_differs_in_its_side() {
    let thickness = |thickness| {
        step(
            SHELL,
            ModelingChange::Shell(ShellChange::SetThickness(thickness)),
        )
    };
    let shell = ModelingOperation::Shell(Shell {
        thickness: -1.0,
        faces: Vec::new(),
    });
    let shop = || Workshop::with(vec![create(SHELL, "Shell 1", shell.clone())]);
    let merge = shop().parts(&[thickness(-2.0)], &[thickness(3.0)]);
    let side = item("Side", ["Inward", "Outward"], "Outward");
    let size = item("Thickness", ["2 mm", "3 mm"], "3 mm");
    assert_eq!(merge.items(), [side, size.clone()]);
    let merge = shop().parts(&[thickness(2.0)], &[thickness(3.0)]);
    assert_eq!(merge.items(), [size]);
}

#[test]
fn a_dimension_typed_as_plain_text_is_the_number_it_shows() {
    let text = |text| ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(DIAMETER),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let radius = |value| {
        sketch_edit(SketchChange::SetConstraintValue {
            id: DIAMETER,
            value,
        })
    };
    let shop = || Workshop::with(circle().into_iter().chain([dimension()]).collect());
    assert_eq!(shop().parts(&[text("36")], &[radius(18.0)]).items(), []);
    let merge = shop().parts(&[text("36")], &[radius(19.0)]);
    let expected = item("Diameter", ["36 mm", "38 mm"], "38 mm");
    assert_eq!(merge.items(), [expected]);
}

#[test]
fn the_plane_and_the_offset_of_a_sketch_are_two_fields() {
    let on = |plane| SketchChange::SetPlane(SketchPlane::World(plane));
    let away = |distance| SketchChange::SetPlane(SketchPlane::default().with_offset(distance));

    let items = sketched(Vec::new(), away(10.0), away(20.0), |_, input, sketch| {
        assert_eq!(format!("{} mm", sketch.plane.offset()), input);
    });
    assert_eq!(items, [item("Offset", ["10 mm", "20 mm"], "20 mm")]);

    let items = sketched(
        Vec::new(),
        on(Plane::XZ),
        on(Plane::YZ),
        |_, input, sketch| {
            let plane = if input == "XZ plane" {
                Plane::XZ
            } else {
                Plane::YZ
            };
            assert_eq!(sketch.plane, SketchPlane::World(plane));
        },
    );
    assert_eq!(items, [item("Plane", ["XZ plane", "YZ plane"], "YZ plane")]);

    // A chosen plane keeps the offset the sketch has.
    let both =
        |plane, distance| SketchChange::SetPlane(SketchPlane::World(plane).with_offset(distance));
    let main = both(Plane::XZ, 5.0);
    let items = sketched(Vec::new(), main, both(Plane::YZ, 5.0), |_, _, sketch| {
        assert_eq!(sketch.plane.offset(), 5.0)
    });
    assert_eq!(items, [item("Plane", ["XZ plane", "YZ plane"], "YZ plane")]);
}

#[test]
fn an_offset_typed_as_an_expression_competes_with_a_plain_one() {
    let typed = ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::SketchOffset,
        expression: Some(Expression::new("w * 2", Units::default())),
        settled: None,
    };
    let plain = SketchPlane::default().with_offset(5.0);
    let plain = sketch_edit(SketchChange::SetPlane(plain));
    let merge = Workshop::new().parts(&[plain], &[typed]);
    let used = "w * 2 = 20 mm";
    let expected = item("Offset", ["5 mm", used], used);
    assert_eq!(merge.items(), [expected]);
}

const PATTERN: Uuid = Uuid::from_u128(0x605);

/// The circle three times along the bottom of the rectangle.
fn row(count: u32, spacing: f64) -> SketchChange {
    SketchChange::SetPattern {
        id: PATTERN,
        pattern: SketchPattern {
            sources: vec![CIRCLE],
            kind: PatternKind::Linear {
                first: PatternRow {
                    direction: line(0),
                    count,
                    spacing,
                },
                second: None,
            },
            mixed_ids: true,
        },
    }
}

#[test]
fn the_numbers_of_a_sketch_pattern_are_fields() {
    let made = || {
        let changes = circle().into_iter().chain([sketch_edit(row(3, 30.0))]);
        changes.collect()
    };
    let items = sketched(
        made(),
        row(4, 40.0),
        row(5, 50.0),
        |label, input, sketch| {
            let copies = sketch.pattern_copies().len();
            let PatternKind::Linear { first, .. } = &sketch.pattern(PATTERN).unwrap().kind else {
                panic!("a row");
            };
            match label {
                "Count" => assert_eq!(format!("{} total", first.count), input),
                _ => assert_eq!(format!("{} mm", first.spacing), input),
            }
            assert!(copies >= first.count as usize - 1, "{copies}");
        },
    );
    let count = item("Count", ["4 total", "5 total"], "5 total");
    let spacing = item("Spacing", ["40 mm", "50 mm"], "50 mm");
    assert_eq!(items, [count, spacing]);
}

#[test]
fn the_sides_of_a_polygon_are_a_field() {
    let made = hexagon().into_iter().map(sketch_edit).collect();
    let items = sketched(made, polygon(8), polygon(5), |_, input, sketch| {
        let sides = sketch.polygon(POLYGON).unwrap().sides;
        assert_eq!(sides.to_string(), input);
        let lines = sketch.entities.iter().filter(|(id, entity)| {
            matches!(entity, SketchEntity::Line { .. }) && sketch.polygon_of(*id).is_some()
        });
        assert_eq!(lines.count(), sides as usize);
    });
    assert_eq!(items, [item("Sides", ["8", "5"], "5")]);
}

#[test]
fn the_size_of_a_circle_is_a_field_unless_a_dimension_holds_it() {
    let radius = |radius| SketchChange::SetCircleRadius { id: CIRCLE, radius };
    let items = sketched(circle(), radius(12.0), radius(15.0), |_, input, sketch| {
        let Some(SketchEntity::Circle { radius, .. }) = sketch.entity(CIRCLE) else {
            panic!("a circle");
        };
        assert_eq!(format!("{} mm", radius * 2.0), input);
    });
    assert_eq!(items, [item("Diameter", ["24 mm", "30 mm"], "30 mm")]);
    // Two solves end a hair apart.
    let same = sketched(circle(), radius(12.0), radius(12.0 + 1e-9), |_, _, _| {});
    assert_eq!(same, []);

    let sized = circle().into_iter().chain([dimension()]).collect();
    let main = sketch_edit(radius(12.0));
    let merge = Workshop::with(sized).parts(&[main], &[sketch_edit(radius(15.0))]);
    assert_eq!(merge.items(), []);
}

#[test]
fn a_point_dragged_on_both_branches_is_no_field() {
    let moved = |x| SketchChange::MovePoint {
        id: CENTER,
        pos: Point2D::new(x, 0.0),
    };
    let items = sketched(circle(), moved(95.0), moved(99.0), |_, _, _| {});
    assert_eq!(items, []);
}

const MOVE: Uuid = Uuid::from_u128(0x606);

const fn at(x: f64, y: f64) -> Placement {
    Placement {
        translation: [x, y, 0.0],
        rotation_deg: [0.0; 3],
    }
}

const fn leg(change: InstanceChange) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance { id: LEG, change }
}

const fn placed(x: f64, y: f64) -> AssemblyTransaction {
    leg(InstanceChange::SetPlacement(at(x, y)))
}

fn typed_x(text: Option<&str>) -> AssemblyTransaction {
    let expression = text.map(|text| Expression::new(text, Units::default()));
    leg(InstanceChange::SetExpression(
        AssemblyNumber::Position(0),
        expression,
    ))
}

/// The writes of `merge` that only put a value back, as their values.
fn put_back(merge: &Merge) -> Vec<Value> {
    let items = merge.proposal.items().iter();
    let values = items.flat_map(|item| {
        let restored = |(key, _): &&(_, _)| item.put_back.contains(key);
        item.alternatives.iter().filter(restored)
    });
    values.map(|(_, value)| value.clone()).collect()
}

#[test]
fn a_drag_competes_only_for_what_it_moved_or_put_back() {
    let shop = Workshop::new;
    // Tall's placement is the later one, so the X Main dragged goes back to 0.
    let merge = shop().tables(&[placed(10.0, 0.0)], &[placed(0.0, 20.0)]);
    let x = item("X", ["10 mm", "0 mm"], "0 mm");
    assert_eq!(merge.items(), [x]);
    assert_eq!(put_back(&merge), [json!(0.0)]);

    let merge = shop().tables(&[placed(10.0, 0.0)], &[placed(15.0, 0.0)]);
    let x = item("X", ["10 mm", "15 mm"], "15 mm");
    assert_eq!(merge.items(), [x]);
    assert!(put_back(&merge).is_empty());

    let merge = shop().tables(&[placed(10.0, 0.0)], &[placed(10.0, 0.0)]);
    assert_eq!(merge.items(), []);
}

#[test]
fn a_drag_after_another_one_of_its_branch_competes_with_the_newest() {
    let mut shop = Workshop::new();
    shop.branch();
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(10.0, 0.0)]);
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(10.0, 5.0)]);
    shop.peer.project.open_branch(shop.tall);
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(30.0, 0.0)]);
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(30.0, 0.0)]);
    let merge = shop.merge();
    let x = item("X", ["10 mm", "30 mm"], "30 mm");
    let y = item("Y", ["5 mm", "0 mm"], "0 mm");
    assert_eq!(merge.items(), [x, y]);
    assert_eq!(put_back(&merge), [json!(0.0)]);
}

#[test]
fn a_drag_leaves_an_expression_on_another_axis_alone() {
    let with = |also: Option<[AssemblyTransaction; 2]>| {
        let mut shop = Workshop::new();
        let side = AssemblyTransaction::SetParameter(Parameter::new("side", "12"));
        let made = std::iter::once(side).chain(also.into_iter().flatten());
        assemble(&mut shop.peer, &shop.reg, shop.table, made);
        shop
    };
    // Main types X, Tall drags along Y.
    let typed = [typed_x(Some("side"))];
    let merge = with(None).tables(&typed, &[placed(0.0, 20.0)]);
    assert_eq!(merge.items(), []);

    // X is typed on both. Main drops it for a number and Tall drags along Y, which stores the
    // number the expression had.
    let base = || with(Some([typed_x(Some("side")), placed(12.0, 0.0)]));
    let dragged = [typed_x(None), placed(50.0, 0.0)];
    let merge = base().tables(&dragged, &[placed(12.0, 20.0)]);
    let x = item("X", ["50 mm", "12 mm"], "12 mm");
    assert_eq!(merge.items(), [x]);
    assert_eq!(put_back(&merge), [json!(12.0)]);

    let back = [placed(12.0, 0.0)];
    assert_eq!(base().tables(&back, &[placed(12.0, 20.0)]).items(), []);
    let merge = base().tables(&back, &dragged);
    assert_eq!(merge.items(), []);
}

#[test]
fn a_choice_settles_a_number_a_drag_put_back() {
    let mut merge = Workshop::new().tables(&[placed(10.0, 0.0)], &[placed(0.0, 20.0)]);
    let reg = &merge.shop.reg;
    let x = merge.proposal.items()[0].clone();
    let main = x.alternatives[0].1.clone();
    merge.proposal.choose(reg, &x, Some(main)).unwrap();
    let project = &mut merge.shop.peer.project;
    merge.proposal.accept(project, reg).unwrap();
    assert_eq!(project.review_items(reg, BranchId::main()).unwrap(), []);
    let view = project.create_view(reg).unwrap();
    let table = view.open_data_by_id::<AssemblyModule>(merge.shop.table);
    let leg = table.unwrap().persistent.instance(LEG).unwrap().clone();
    assert_eq!(leg.placement, at(10.0, 20.0));
}

#[test]
fn an_item_a_drag_put_back_stays_after_the_merge_and_a_further_drag() {
    let merge = Workshop::new().tables(&[placed(10.0, 0.0)], &[placed(0.0, 20.0)]);
    let Merge { mut shop, proposal } = merge;
    let project = &mut shop.peer.project;
    proposal.accept(project, &shop.reg).unwrap();
    let left = project.review_items(&shop.reg, BranchId::main()).unwrap();
    assert_eq!(left, proposal.items());
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(0.0, 25.0)]);
    let project = &shop.peer.project;
    let still = project.review_items(&shop.reg, BranchId::main()).unwrap();
    assert_eq!(still, left);
}

#[test]
fn a_copied_assembly_tells_what_a_drag_moved_too() {
    let mut shop = Workshop::new();
    assemble(&mut shop.peer, &shop.reg, shop.table, [placed(7.0, 0.0)]);
    let view = shop.peer.project.create_view(&shop.reg).unwrap();
    let source = view.owner_of(shop.table).unwrap();
    let project = &mut shop.peer.project;
    let path = "/Table copy".try_into().unwrap();
    let copy = project.duplicate_document(source, path, &shop.reg).unwrap();
    let view = project.create_view(&shop.reg).unwrap();
    shop.table = view.open_document(copy).unwrap().primary();
    let merge = shop.tables(&[placed(10.0, 0.0)], &[placed(7.0, 20.0)]);
    let x = item("X", ["10 mm", "7 mm"], "7 mm");
    assert_eq!(merge.items(), [x]);
    assert_eq!(put_back(&merge), [json!(7.0)]);
}

#[test]
fn a_move_step_and_a_sketch_compete_only_for_what_changed() {
    let made = ModelingOperation::Move(MoveBody::default());
    let to = |x, y| {
        let placement = MoveBodyChange::SetPlacement(at(x, y));
        [step(MOVE, ModelingChange::Move(placement))]
    };
    let shop = Workshop::with(vec![create(MOVE, "Move 1", made)]);
    let merge = shop.parts(&to(10.0, 0.0), &to(0.0, 20.0));
    assert_eq!(merge.items(), [item("X", ["10 mm", "0 mm"], "0 mm")]);

    // Main moves the plane away, Tall picks another one.
    let away = SketchChange::SetPlane(SketchPlane::default().with_offset(10.0));
    let other = SketchChange::SetPlane(SketchPlane::World(Plane::XZ));
    let items = sketched(Vec::new(), away, other, |_, _, _| {});
    assert_eq!(items, [item("Offset", ["10 mm", "0 mm"], "0 mm")]);

    let made = circle().into_iter().chain([sketch_edit(row(3, 30.0))]);
    let items = sketched(made.collect(), row(4, 30.0), row(3, 50.0), |_, _, _| {});
    let count = item("Count", ["4 total", "3 total"], "3 total");
    assert_eq!(items, [count]);
}

/// A move as the app writes it since module version 3, holding only the numbers it changed.
const fn moves(translation: [Option<f64>; 3], rotation_deg: Option<[f64; 3]>) -> MovedNumbers {
    MovedNumbers {
        translation,
        rotation_deg,
    }
}

const fn along_x(x: f64) -> MovedNumbers {
    moves([Some(x), None, None], None)
}

const fn along_y(y: f64) -> MovedNumbers {
    moves([None, Some(y), None], None)
}

const fn turned(degrees: [f64; 3]) -> MovedNumbers {
    moves([None; 3], Some(degrees))
}

const fn leg_moves(moved: MovedNumbers) -> AssemblyTransaction {
    leg(InstanceChange::MoveNumbers(moved))
}

/// Where Leg ends up in the result of `merge`.
fn leg_after(merge: &Merge) -> Placement {
    let view = merge.proposal.result().create_view(&merge.shop.reg);
    let view = view.unwrap();
    let table = view.open_data_by_id::<AssemblyModule>(merge.shop.table);
    table.unwrap().persistent.instance(LEG).unwrap().placement
}

#[test]
fn moves_of_a_part_along_other_axes_both_stay() {
    for (main, tall) in [
        (along_x(10.0), along_y(20.0)),
        (along_y(20.0), along_x(10.0)),
    ] {
        let merge = Workshop::new().tables(&[leg_moves(main)], &[leg_moves(tall)]);
        assert_eq!(merge.items(), []);
        assert_eq!(leg_after(&merge), at(10.0, 20.0));
    }

    let turn = turned([0.0, 0.0, 30.0]);
    let merge = Workshop::new().tables(&[leg_moves(turn)], &[leg_moves(along_x(10.0))]);
    assert_eq!(merge.items(), []);
    let both = Placement {
        rotation_deg: [0.0, 0.0, 30.0],
        ..at(10.0, 0.0)
    };
    assert_eq!(leg_after(&merge), both);
}

#[test]
fn moves_of_a_part_along_the_same_axis_compete() {
    let tall = moves([Some(15.0), Some(20.0), None], None);
    let merge = Workshop::new().tables(&[leg_moves(along_x(10.0))], &[leg_moves(tall)]);
    assert_eq!(merge.items(), [item("X", ["10 mm", "15 mm"], "15 mm")]);
    assert!(put_back(&merge).is_empty());
}

#[test]
fn a_later_turn_brings_all_its_angles() {
    let main = turned([20.0, 0.0, 0.0]);
    let tall = turned([0.0, 0.0, 30.0]);
    let merge = Workshop::new().tables(&[leg_moves(main)], &[leg_moves(tall)]);
    assert_eq!(leg_after(&merge).rotation_deg, [0.0, 0.0, 30.0]);
    let angle = item("Rotate X", ["20 deg", "0 deg"], "0 deg");
    assert_eq!(merge.items(), [angle]);
    assert_eq!(put_back(&merge), [json!(0.0)]);
}

#[test]
fn a_move_meets_one_an_older_build_wrote_whole() {
    let x = [leg_moves(along_x(10.0))];
    let merge = Workshop::new().tables(&x, &[placed(0.0, 20.0)]);
    assert_eq!(merge.items(), [item("X", ["10 mm", "0 mm"], "0 mm")]);
    assert_eq!(put_back(&merge), [json!(0.0)]);

    let merge = Workshop::new().tables(&[placed(0.0, 20.0)], &x);
    assert_eq!(merge.items(), []);
    assert_eq!(leg_after(&merge), at(10.0, 20.0));
}

#[test]
fn a_move_keeps_an_expression_typed_apart_on_another_axis() {
    let mut shop = Workshop::new();
    let side = AssemblyTransaction::SetParameter(Parameter::new("side", "12"));
    assemble(&mut shop.peer, &shop.reg, shop.table, [side]);
    let merge = shop.tables(&[typed_x(Some("side"))], &[leg_moves(along_y(20.0))]);
    assert_eq!(merge.items(), []);
    assert_eq!(leg_after(&merge), at(12.0, 20.0));
}

#[test]
fn move_steps_along_other_axes_both_stay() {
    let to = |moved| {
        let change = MoveBodyChange::MoveNumbers(moved);
        [step(MOVE, ModelingChange::Move(change))]
    };
    let shop = || {
        let made = ModelingOperation::Move(MoveBody::default());
        Workshop::with(vec![create(MOVE, "Move 1", made)])
    };
    for (main, tall) in [
        (along_x(10.0), along_y(20.0)),
        (along_y(20.0), along_x(10.0)),
    ] {
        let merge = shop().parts(&to(main), &to(tall));
        assert_eq!(merge.items(), []);
        let view = merge.proposal.result().create_view(&merge.shop.reg);
        let view = view.unwrap();
        let part = view.open_data_by_id::<ModelingModule>(merge.shop.peer.part);
        let part = part.unwrap();
        let steps = part.persistent.steps();
        let moved = steps.iter().find(|step| step.id == MOVE).unwrap();
        let ModelingOperation::Move(moved) = &moved.operation else {
            panic!("a Move step stays one");
        };
        assert_eq!(moved.placement, at(10.0, 20.0));
    }
    let merge = shop().parts(&to(along_x(10.0)), &to(along_x(15.0)));
    assert_eq!(merge.items(), [item("X", ["10 mm", "15 mm"], "15 mm")]);
}

/// The step `id` in the result of `merge`.
fn step_after(merge: &Merge, id: Uuid) -> ModelingOperation {
    let view = merge.proposal.result().create_view(&merge.shop.reg);
    let view = view.unwrap();
    let part = view.open_data_by_id::<ModelingModule>(merge.shop.peer.part);
    let part = part.unwrap();
    let found = part.persistent.steps().iter().find(|step| step.id == id);
    found.unwrap().operation.clone()
}

#[test]
fn moves_of_a_reference_image_that_differ_all_stay() {
    let made = ReferenceImage {
        image: AttachmentId::of(b"image"),
        pixels: [400, 200],
        plane: SketchPlane::default(),
        center: [0.0; 2],
        rotation_deg: 0.0,
        width: 100.0,
        flipped: false,
        opacity: 50.0,
    };
    let shop = || {
        let made = ModelingOperation::ReferenceImage(made.clone());
        Workshop::with(vec![create(MOVE, "Image 1", made)])
    };
    let to = |change| [step(MOVE, ModelingChange::ReferenceImage(change))];
    let moves = |center, rotation_deg| {
        to(ReferenceImageChange::MoveNumbers(MovedImage {
            center,
            rotation_deg,
        }))
    };
    let x = moves([Some(10.0), None], None);
    let rest = moves([None, Some(20.0)], Some(30.0));
    for (main, tall) in [(&x, &rest), (&rest, &x)] {
        let merge = shop().parts(main, tall);
        assert_eq!(merge.items(), []);
        let ModelingOperation::ReferenceImage(image) = step_after(&merge, MOVE) else {
            panic!("an image stays one");
        };
        assert_eq!((image.center, image.rotation_deg), ([10.0, 20.0], 30.0));
    }

    // A build before wrote the whole place.
    let whole = to(ReferenceImageChange::SetPlacement {
        center: [0.0, 20.0],
        rotation_deg: 0.0,
    });
    let merge = shop().parts(&x, &whole);
    assert_eq!(merge.items(), [item("X", ["10 mm", "0 mm"], "0 mm")]);
    assert_eq!(shop().parts(&whole, &x).items(), []);
}

#[test]
fn a_new_plane_and_a_new_offset_of_a_sketch_both_stay() {
    let plane = || SketchChange::SetBase(SketchPlane::World(Plane::XZ));
    let offset = SketchChange::SetOffset;
    let there = SketchPlane::World(Plane::XZ).with_offset(10.0);
    for (main, tall) in [(plane(), offset(10.0)), (offset(10.0), plane())] {
        let shop = Workshop::new();
        let merge = shop.parts(&[sketch_edit(main)], &[sketch_edit(tall)]);
        assert_eq!(merge.items(), []);
        let ModelingOperation::Sketch(sketch) = step_after(&merge, SKETCH) else {
            panic!("a sketch stays one");
        };
        assert_eq!(sketch.plane, there);
    }

    let items = sketched(
        Vec::new(),
        offset(10.0),
        offset(20.0),
        |_, input, sketch| {
            assert_eq!(format!("{} mm", sketch.plane.offset()), input);
        },
    );
    assert_eq!(items, [item("Offset", ["10 mm", "20 mm"], "20 mm")]);

    // A build before wrote the plane with its offset.
    let whole = SketchChange::SetPlane(SketchPlane::World(Plane::XZ));
    let items = sketched(Vec::new(), offset(10.0), whole, |_, _, _| {});
    assert_eq!(items, [item("Offset", ["10 mm", "0 mm"], "0 mm")]);
}
