//! Which fields of a part and an assembly two branches disagree on
//! (`docs/specs/history-semantics.md` sections 6 and 16).

#[path = "common/assemblies.rs"]
mod assemblies;
#[path = "common/peers.rs"]
mod peers;

use assemblies::{assemble, instance, joint, new_assembly, origin, JOINT, LEG, TOP};
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::explosion::{Along, ExplodeStep, Explosion, ExplosionChange};
use assembly_module::joint::{Joint, JointChange, JointKind};
use assembly_module::number::Number as AssemblyNumber;
use assembly_module::pattern::{
    CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
};
use assembly_module::AssemblyModule;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{
    Chamfer, ChamferChange, ChamferSide, ChamferTarget, SecondSize, Uneven,
};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::fillet::{
    ChainEnd, EndRadius, Fillet, FilletChange, FilletTarget, RadiusSet,
};
use modeling_module::operation::move_body::{MoveBody, MoveBodyChange};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::reference_image::{
    MovedImage, ReferenceImage, ReferenceImageChange,
};
use modeling_module::operation::shell::{Shell, ShellChange};
use modeling_module::operation::sketch::{
    DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sweep::{RoundProfile, Sweep, SweepChange};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::{MovedNumbers, Placement};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::ModelingModule;
use peers::{
    bracket_of, commit_all, create, hexagon, line, plain_rectangle, point, polygon, sketch_edit,
    Peer, EXTRUDE, POLYGON, SKETCH,
};
use project::{
    AttachmentId, BranchId, DataId, MergeProposal, ModuleRegistry, ProjectView, ReviewItem,
};
use serde_json::{json, Value};
use uuid::Uuid;

const SHELL: Uuid = Uuid::from_u128(0x601);
const CIRCLE: Uuid = Uuid::from_u128(0x602);
const CENTER: Uuid = Uuid::from_u128(0x603);
const DIAMETER: Uuid = Uuid::from_u128(0x604);
const COPIES: Uuid = Uuid::from_u128(0x60a);
const EXPLOSION: Uuid = Uuid::from_u128(0x606);
const FILLET: Uuid = Uuid::from_u128(0x607);
const SWEEP: Uuid = Uuid::from_u128(0x608);
/// The second set of edges of the fillet.
const SET: Uuid = Uuid::from_u128(0x609);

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

/// A workshop whose table has three copies of Top along X, 20 mm apart, and an exploded view.
fn copied() -> Workshop {
    let mut shop = Workshop::new();
    let pattern = InstancePattern {
        id: COPIES,
        name: "Pattern 1".into(),
        parts: vec![TOP],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count: 3,
            spacing: 20.0,
        },
        skipped: Vec::new(),
        expressions: Default::default(),
    };
    let explosion = Explosion {
        id: EXPLOSION,
        name: "Exploded 1".into(),
        steps: Vec::new(),
        trails: true,
    };
    let added = [
        AssemblyTransaction::AddPattern(pattern),
        AssemblyTransaction::AddExplosion(explosion),
    ];
    assemble(&mut shop.peer, &shop.reg, shop.table, added);
    shop
}

const fn pattern(change: InstancePatternChange) -> AssemblyTransaction {
    AssemblyTransaction::EditPattern { id: COPIES, change }
}

const fn exploded(change: ExplosionChange) -> AssemblyTransaction {
    AssemblyTransaction::EditExplosion {
        id: EXPLOSION,
        change,
    }
}

const fn circular(angle_deg: f64) -> InstancePatternChange {
    InstancePatternChange::SetKind(InstancePatternKind::Circular {
        axis: PatternAxis::world(WorldAxis::Z),
        count: 6,
        angle_deg,
    })
}

const fn linear(spacing: f64) -> InstancePatternChange {
    InstancePatternChange::SetKind(InstancePatternKind::Linear {
        direction: PatternAxis::world(WorldAxis::Z),
        count: 6,
        spacing,
    })
}

impl Merge {
    /// The project once `input` is chosen for the item at `at`, which leaves none for its field.
    fn view_of(&mut self, at: usize, input: usize) -> ProjectView {
        let reg = &self.shop.reg;
        let item = self.proposal.items()[at].clone();
        let value = item.alternatives[input].1.clone();
        self.proposal.choose(reg, &item, Some(value)).unwrap();
        let result = self.proposal.result();
        let open = result.review_items(reg, BranchId::main()).unwrap();
        assert!(open.iter().all(|open| open.target != item.target));
        let view = result.create_view(reg).unwrap();
        self.proposal.choose(reg, &item, None).unwrap();
        view
    }

    fn chosen(&mut self, at: usize, input: usize) -> Assembly {
        let view = self.view_of(at, input);
        let table = view.open_data_by_id::<AssemblyModule>(self.shop.table);
        table.unwrap().persistent.clone()
    }

    /// The operation of the step `id` of the part once `input` is chosen for the item at `at`.
    fn chosen_step(&mut self, at: usize, input: usize, id: Uuid) -> ModelingOperation {
        let view = self.view_of(at, input);
        let part = view.open_data_by_id::<ModelingModule>(self.shop.peer.part);
        let part = part.unwrap().persistent.clone();
        let step = part.steps().iter().find(|step| step.id == id);
        step.unwrap().operation.clone()
    }
}

#[test]
fn each_setting_of_a_pattern_of_placed_parts_is_a_field() {
    use InstancePatternChange::{Rename, SetAxis, SetCount, SetParts, SetSkipped, SetSpacing};
    let along = |axis, flip| PatternAxis {
        flip,
        ..PatternAxis::world(axis)
    };
    let main = [
        Rename("Legs".into()),
        SetParts(vec![LEG]),
        SetAxis(along(WorldAxis::Y, false)),
        SetCount(4),
        SetSpacing(25.0),
        SetSkipped(CopyKey::Index(1), true),
    ];
    let tall = [
        Rename("Feet".into()),
        SetParts(vec![LEG, TOP]),
        SetAxis(along(WorldAxis::Y, true)),
        SetCount(5),
        SetSpacing(30.0),
        SetSkipped(CopyKey::Index(1), false),
    ];
    let mut merge = copied().tables(&main.clone().map(pattern), &tall.map(pattern));
    let expected = [
        item(
            "Direction",
            ["Y axis", "Y axis, flipped"],
            "Y axis, flipped",
        ),
        item("Name", ["Legs", "Feet"], "Feet"),
        item("Parts", ["Leg", "Leg, Top"], "Leg, Top"),
        item("Copy 1 left out", ["Yes", "No"], "No"),
        item("Count", ["4 total", "5 total"], "5 total"),
        item("Spacing", ["25 mm", "30 mm"], "30 mm"),
    ];
    assert_eq!(merge.items(), expected);
    // The later writer's settings hold.
    let was = merge.chosen(0, 1).patterns()[0].clone();
    for (at, change) in [2, 0, 1, 5, 3, 4].into_iter().enumerate() {
        let mut expected = was.clone();
        expected.apply_change(main[change].clone());
        assert_eq!(merge.chosen(at, 0).patterns(), [expected]);
    }
}

#[test]
fn a_switched_type_of_a_pattern_competes_with_another_type_alone() {
    // The new type leaves the count, the axis and the number of the old type to the other branch.
    let others = [
        InstancePatternChange::SetCount(5),
        InstancePatternChange::SetSpacing(30.0),
        InstancePatternChange::SetAxis(PatternAxis::world(WorldAxis::Y)),
    ];
    for other in others {
        let (switch, other) = ([pattern(circular(180.0))], [pattern(other)]);
        assert_eq!(copied().tables(&switch, &other).items(), []);
        assert_eq!(copied().tables(&other, &switch).items(), []);
    }
    let angles = copied().tables(&[pattern(circular(180.0))], &[pattern(circular(90.0))]);
    assert_eq!(
        angles.items(),
        [item("Angle", ["180 deg", "90 deg"], "90 deg")]
    );

    let (main, tall) = ([pattern(circular(180.0))], [pattern(linear(30.0))]);
    let mut merge = copied().tables(&main, &tall);
    assert_eq!(
        merge.items(),
        [item("Type", ["Circular", "Linear"], "Linear")]
    );
    let kind = |axis, count, number: Option<f64>, angle_deg| match number {
        Some(spacing) => InstancePatternKind::Linear {
            direction: axis,
            count,
            spacing,
        },
        None => InstancePatternKind::Circular {
            axis,
            count,
            angle_deg,
        },
    };
    let x = PatternAxis::world(WorldAxis::X);
    let circle = kind(x.clone(), 3, None, 180.0);
    assert_eq!(merge.chosen(0, 0).patterns()[0].kind, circle);
    let line = kind(x, 3, Some(30.0), 0.0);
    assert_eq!(merge.chosen(0, 1).patterns()[0].kind, line);
}

#[test]
fn a_count_of_a_pattern_typed_and_stepped_is_one_input() {
    let count = Expression::new("5", Units::default());
    let typed = InstancePatternChange::SetExpression(AssemblyNumber::Count, Some(count));
    let stepped = |count| [pattern(InstancePatternChange::SetCount(count))];
    let merge = copied().tables(&stepped(5), &[pattern(typed.clone())]);
    assert_eq!(merge.items(), []);
    let merge = copied().tables(&stepped(4), &[pattern(typed)]);
    assert_eq!(
        merge.items(),
        [item("Count", ["4 total", "5 total"], "5 total")]
    );
}

#[test]
fn the_name_the_steps_and_the_lines_of_an_exploded_view_are_fields() {
    let step = |id, distance| ExplodeStep {
        id: Uuid::from_u128(id),
        instances: [TOP].into(),
        along: Along::of_assembly([0.0, 0.0, 1.0]),
        distance,
        evenly: false,
    };
    let steps = |steps: &[ExplodeStep]| exploded(ExplosionChange::SetSteps(steps.to_vec()));
    let first = step(1, 20.0);
    let main = [
        exploded(ExplosionChange::Rename("Open".into())),
        steps(std::slice::from_ref(&first)),
        exploded(ExplosionChange::SetTrails(false)),
    ];
    let tall = [
        exploded(ExplosionChange::Rename("Apart".into())),
        steps(&[step(2, 30.0), step(3, 10.0)]),
    ];
    let mut merge = copied().tables(&main, &tall);
    let expected = [
        item("Name", ["Open", "Apart"], "Apart"),
        item(
            "Steps",
            ["1 step: 20 mm", "2 steps: 30 mm, 10 mm"],
            "2 steps: 30 mm, 10 mm",
        ),
    ];
    assert_eq!(merge.items(), expected);
    assert_eq!(merge.chosen(0, 0).explosions()[0].name, "Open");
    let table = merge.chosen(1, 0);
    assert_eq!(table.explosions()[0].steps, [first]);
    assert!(!table.explosions()[0].trails);
}

fn edge() -> TopoRef {
    TopoRef {
        name: TopoName {
            step: SKETCH,
            kind: SubshapeKind::Edge,
            tag: NameTag::FaceExtrudeSpineEdge { index: 0 },
            parents: Vec::new(),
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::OtherCurve,
        },
        adjacency: Vec::new(),
    }
}

#[test]
fn each_set_of_edges_of_a_fillet_has_its_own_fields() {
    let set = |id| RadiusSet {
        id: Uuid::from_u128(id),
        radius: 2.0,
        edges: Vec::new(),
        end: None,
    };
    let shop = || {
        let mut fillet = Fillet::new(1.0, FilletTarget::Edges(Vec::new()));
        fillet.more_sets = vec![set(1), set(2)];
        Workshop::with(vec![create(
            FILLET,
            "Fillet 1",
            ModelingOperation::Fillet(fillet),
        )])
    };
    let edit = |change| step(FILLET, ModelingChange::Fillet(change));
    let edges = |of, count| {
        edit(FilletChange::SetEdgesOf {
            set: Uuid::from_u128(of),
            edges: vec![edge(); count],
        })
    };
    assert_eq!(shop().parts(&[edges(1, 1)], &[edges(2, 2)]).items(), []);
    let merge = shop().parts(&[edges(1, 1)], &[edges(1, 2)]);
    assert_eq!(
        merge.items(),
        [item("Edges", ["1 edge", "2 edges"], "2 edges")]
    );
    // Both sets stand, so there is nothing to choose.
    let add = |id| edit(FilletChange::AddSet(set(id)));
    assert_eq!(shop().parts(&[add(3)], &[add(4)]).items(), []);
}

#[test]
fn a_round_profile_competes_only_for_the_size_that_changed() {
    let round = |diameter, wall| {
        let round = RoundProfile { diameter, wall };
        step(
            SWEEP,
            ModelingChange::Sweep(SweepChange::SetRound(Some(round))),
        )
    };
    let shop = || {
        let sweep = Sweep {
            round: Some(RoundProfile {
                diameter: 8.0,
                wall: Some(1.0),
            }),
            ..Sweep::default()
        };
        Workshop::with(vec![create(
            SWEEP,
            "Sweep 1",
            ModelingOperation::Sweep(sweep),
        )])
    };
    let merge = shop().parts(&[round(10.0, Some(1.0))], &[round(12.0, Some(1.0))]);
    let sizes = item("Diameter", ["10 mm", "12 mm"], "12 mm");
    assert_eq!(merge.items(), [sizes]);
    // Tall's thicker wall puts back the hollow Main took out.
    let merge = shop().parts(&[round(8.0, None)], &[round(8.0, Some(2.0))]);
    let hollow = item("Profile", ["Round", "Round, hollow"], "Round, hollow");
    assert_eq!(merge.items(), [hollow]);
}

#[test]
fn a_type_of_a_pattern_brings_what_its_branch_set_after_the_switch() {
    let left_out = || pattern(InstancePatternChange::SetSkipped(CopyKey::Index(1), true));
    let typed = |number, text: &str| {
        let typed = Expression::new(text, Units::default());
        pattern(InstancePatternChange::SetExpression(number, Some(typed)))
    };
    let angles = [
        pattern(InstancePatternChange::SetAngle(180.0)),
        typed(AssemblyNumber::Angle, "180"),
        typed(AssemblyNumber::Angle, "90 * 2"),
    ];
    let written = |changes: &[AssemblyTransaction]| {
        let mut shop = copied();
        assemble(&mut shop.peer, &shop.reg, shop.table, changes.to_vec());
        let view = shop.peer.project.create_view(&shop.reg).unwrap();
        let table = view.open_data_by_id::<AssemblyModule>(shop.table).unwrap();
        table.persistent.patterns().to_vec()
    };
    for angle in angles {
        // The dialog writes a whole turn with the switch, and Tall ends on the type it had.
        let main = [pattern(circular(360.0)), angle, left_out()];
        let tall = [pattern(linear(20.0))];
        let mut merge = copied().tables(&main, &tall);
        let types = item("Type", ["Circular", "Linear"], "Linear");
        assert_eq!(merge.items(), [types]);
        let turned = merge.chosen(0, 0).patterns().to_vec();
        assert!(matches!(turned[0].kind,
            InstancePatternKind::Circular { angle_deg, .. } if (angle_deg - 180.0).abs() < 1e-9));
        assert_eq!(turned[0].expressions, written(&main)[0].expressions);
        assert_eq!(turned[0].skipped, [CopyKey::Index(1)]);
    }

    // The way back, from the other type and with this type there already.
    let spacing = typed(AssemblyNumber::Spacing, "15 * 2");
    let line = [pattern(linear(20.0)), spacing, left_out()];
    let circle = [pattern(circular(360.0))];
    let mut merge = copied().tables(&line, &circle);
    assert_eq!(
        merge.chosen(0, 0).patterns()[0].expressions,
        written(&line)[0].expressions
    );
    assert_eq!(
        merge.chosen(0, 0).patterns()[0].skipped,
        [CopyKey::Index(1)]
    );
    let mut merge = copied().tables(&circle, &line);
    assert_eq!(merge.chosen(0, 1).patterns(), written(&line));
}

#[test]
fn what_was_set_in_a_later_entry_than_the_switch_goes_along_too() {
    let mut shop = copied();
    shop.branch();
    let angle = pattern(InstancePatternChange::SetAngle(180.0));
    for change in [pattern(circular(360.0)), angle] {
        assemble(&mut shop.peer, &shop.reg, shop.table, [change]);
    }
    shop.peer.project.open_branch(shop.tall);
    let line = pattern(linear(20.0));
    assemble(&mut shop.peer, &shop.reg, shop.table, [line]);
    let mut merge = shop.merge();
    assert!(matches!(merge.chosen(0, 0).patterns()[0].kind,
        InstancePatternKind::Circular { angle_deg, .. } if angle_deg == 180.0));
}

/// The kind of the one pattern of `/Table` on the open branch of `shop`.
fn kind_of(project: &project::Project, shop: &Workshop) -> InstancePatternKind {
    let view = project.create_view(&shop.reg).unwrap();
    let table = view.open_data_by_id::<AssemblyModule>(shop.table).unwrap();
    table.persistent.patterns()[0].kind.clone()
}

#[test]
fn a_type_chosen_later_brings_the_angle_an_earlier_review_chose() {
    let angle_of = |kind: InstancePatternKind| match kind {
        InstancePatternKind::Circular { angle_deg, .. } => angle_deg,
        kind => panic!("circular, not {kind:?}"),
    };
    for (chosen, angle) in [(0, 180.0), (1, 90.0)] {
        let mut shop = copied();
        shop.branch();
        let wide = BranchId::new();
        let write = |shop: &mut Workshop, on, change| {
            shop.peer.project.open_branch(on);
            assemble(&mut shop.peer, &shop.reg, shop.table, [pattern(change)]);
        };
        let main = BranchId::main();
        write(&mut shop, main, circular(360.0));
        let project = &mut shop.peer.project;
        project.create_branch(wide, "Wide", &shop.reg).unwrap();
        write(&mut shop, main, InstancePatternChange::SetAngle(180.0));
        write(&mut shop, wide, InstancePatternChange::SetAngle(90.0));
        shop.peer.project.open_branch(main);
        let mut first = shop.peer.project.propose_merge(&shop.reg, wide).unwrap();
        let angles = first.items()[0].clone();
        let value = angles.alternatives[chosen].1.clone();
        assert_eq!(value, json!(angle));
        first.choose(&shop.reg, &angles, Some(value)).unwrap();
        first.accept(&mut shop.peer.project, &shop.reg).unwrap();
        assert_eq!(angle_of(kind_of(&shop.peer.project, &shop)), angle);

        let tall = shop.tall;
        write(&mut shop, tall, linear(20.0));
        let mut merge = shop.merge();
        assert_eq!(
            merge.items(),
            [item("Type", ["Circular", "Linear"], "Linear")]
        );
        assert_eq!(
            angle_of(merge.chosen(0, 0).patterns()[0].kind.clone()),
            angle
        );
        let Merge { shop, mut proposal } = merge;
        let types = proposal.items()[0].clone();
        let value = types.alternatives[0].1.clone();
        proposal.choose(&shop.reg, &types, Some(value)).unwrap();
        let mut project = shop.peer.project.fork_replica(peers::user(1));
        project.start_session();
        proposal.accept(&mut project, &shop.reg).unwrap();
        let bytes = project.to_bytes(&shop.reg).unwrap();
        let loaded = project::Project::from_bytes(&bytes, &shop.reg).unwrap();
        for project in [&project, &loaded] {
            assert_eq!(angle_of(kind_of(project, &shop)), angle);
            let left = project.review_items(&shop.reg, main).unwrap();
            assert_eq!(left, []);
        }
    }
}

fn end(radius: f64) -> EndRadius {
    EndRadius {
        radius,
        start: ChainEnd {
            edge: edge(),
            face: edge(),
            along: true,
            corner: edge(),
            named: true,
        },
    }
}

/// Fillet 1 with an end radius of 3 mm on its first set and on its second, `SET`.
fn changing_fillet() -> Workshop {
    let mut fillet = Fillet::new(1.0, FilletTarget::Edges(vec![edge()]));
    fillet.end = Some(Box::new(end(3.0)));
    fillet.more_sets = vec![RadiusSet {
        id: SET,
        radius: 2.0,
        edges: vec![edge()],
        end: Some(Box::new(end(3.0))),
    }];
    let fillet = ModelingOperation::Fillet(fillet);
    Workshop::with(vec![create(FILLET, "Fillet 1", fillet)])
}

#[test]
fn a_changing_radius_brings_the_end_radius_set_with_or_after_it() {
    let edit = |change| step(FILLET, ModelingChange::Fillet(change));
    for set in [None, Some(SET)] {
        let input = set.map_or(Number::EndRadius, Number::EndRadiusOf);
        let changing = |end: Option<EndRadius>| {
            let end = end.map(Box::new);
            edit(FilletChange::SetEnd { set, end })
        };
        let typed = ModelingTransaction::SetExpression {
            step_id: FILLET,
            input: Input::Number(input),
            expression: Some(Expression::new("2.5 * 2", Units::default())),
            settled: None,
        };
        let plain = edit(FilletChange::SetEndRadius { set, radius: 5.0 });
        let kind = item("Change along the edge", ["Yes", "No"], "No");
        for main in [
            vec![changing(Some(end(3.0))), typed.clone()],
            vec![changing(Some(end(3.0))), plain.clone()],
            vec![typed],
            vec![plain],
        ] {
            let mut merge = changing_fillet().parts(&main, &[changing(None)]);
            assert_eq!(merge.items(), std::slice::from_ref(&kind));
            let ModelingOperation::Fillet(fillet) = merge.chosen_step(0, 0, FILLET) else {
                panic!("a fillet");
            };
            assert_eq!(fillet.end_of(set).unwrap().radius, 5.0);
            let ModelingOperation::Fillet(fillet) = merge.chosen_step(0, 1, FILLET) else {
                panic!("a fillet");
            };
            assert_eq!(fillet.end_of(set), None);
        }
    }
}

#[test]
fn an_extent_brings_the_depth_typed_after_it() {
    let extent = |extent| {
        step(
            EXTRUDE,
            ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
        )
    };
    let depth = ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("5 * 3", Units::default())),
        settled: None,
    };
    let symmetric = extent(ExtrudeExtent::Symmetric { depth: 10.0 });
    let through = extent(ExtrudeExtent::ThroughAll);
    let mut merge = Workshop::new().parts(&[symmetric, depth], &[through]);
    let ModelingOperation::Extrude(extrude) = merge.chosen_step(0, 0, EXTRUDE) else {
        panic!("an extrude");
    };
    assert_eq!(extrude.extent, ExtrudeExtent::Symmetric { depth: 15.0 });
}

#[test]
fn a_removed_set_of_a_fillet_leaves_nothing_to_choose() {
    let edit = |change| step(FILLET, ModelingChange::Fillet(change));
    let edges = |count| {
        edit(FilletChange::SetEdgesOf {
            set: SET,
            edges: vec![edge(); count],
        })
    };
    let end = edit(FilletChange::SetEnd {
        set: Some(SET),
        end: None,
    });
    let removed = [edges(3), edit(FilletChange::RemoveSet(SET))];
    let merge = changing_fillet().parts(&[edges(2), end], &removed);
    assert_eq!(merge.items(), []);
}

#[test]
fn an_equal_chamfer_competes_with_what_only_an_uneven_one_has() {
    const CHAMFER: Uuid = Uuid::from_u128(0x60b);
    let edit = |change| step(CHAMFER, ModelingChange::Chamfer(change));
    let uneven = Uneven {
        size: SecondSize::Distance(2.0),
        sides: Vec::new(),
        flip: false,
    };
    let shop = || {
        let mut chamfer = Chamfer::new(1.0, ChamferTarget::Edges(vec![edge()]));
        chamfer.uneven = Some(Box::new(uneven.clone()));
        let chamfer = ModelingOperation::Chamfer(chamfer);
        Workshop::with(vec![create(CHAMFER, "Chamfer 1", chamfer)])
    };
    let side = ChamferSide {
        edge: edge(),
        face: edge(),
    };
    let equal = [edit(ChamferChange::SetUneven(None))];
    let size = SecondSize::Distance(4.0);
    let changes = [
        (
            edit(ChamferChange::SetSecondSize(size)),
            Uneven {
                size,
                ..uneven.clone()
            },
        ),
        (
            edit(ChamferChange::SetFlip(true)),
            Uneven {
                flip: true,
                ..uneven.clone()
            },
        ),
        (
            edit(ChamferChange::SetSides(vec![side.clone()])),
            Uneven {
                sides: vec![side],
                ..uneven.clone()
            },
        ),
    ];
    for (change, expected) in changes {
        let of = |merge: &mut Merge, input| match merge.chosen_step(0, input, CHAMFER) {
            ModelingOperation::Chamfer(chamfer) => chamfer.uneven.map(|uneven| *uneven),
            _ => panic!("a chamfer"),
        };
        let change = [change];
        let mut merge = shop().parts(&equal, &change);
        assert_eq!(merge.items().len(), 1, "{:?}", merge.items());
        assert_eq!(merge.items()[0].0, "Chamfer type");
        assert_eq!(of(&mut merge, 0), None);
        assert_eq!(of(&mut merge, 1), Some(expected.clone()));
        let mut merge = shop().parts(&change, &equal);
        assert_eq!(merge.items().len(), 1, "{:?}", merge.items());
        assert_eq!(of(&mut merge, 0), Some(expected));
        assert_eq!(of(&mut merge, 1), None);
    }
}

#[test]
fn the_direction_of_a_dimension_is_a_setting() {
    const LENGTH: Uuid = Uuid::from_u128(0x60c);
    let between = sketch_edit(SketchChange::AddConstraint {
        id: LENGTH,
        constraint: SketchConstraint::Distance {
            a: point(1),
            b: point(3),
            value: 50.0,
            axis: DistanceAxis::Aligned,
        },
    });
    let axis = |axis| {
        [sketch_edit(SketchChange::SetDistanceAxis {
            id: LENGTH,
            axis,
        })]
    };
    let (across, up) = (axis(DistanceAxis::Horizontal), axis(DistanceAxis::Vertical));
    let mut merge = Workshop::with(vec![between]).parts(&across, &up);
    let expected = item("Direction", ["Horizontal", "Vertical"], "Vertical");
    assert_eq!(merge.items(), [expected]);
    let ModelingOperation::Sketch(sketch) = merge.chosen_step(0, 0, SKETCH) else {
        panic!("a sketch");
    };
    let chosen = sketch.constraints.iter().find(|(id, _)| *id == LENGTH);
    assert!(matches!(
        chosen.unwrap().1,
        SketchConstraint::Distance {
            axis: DistanceAxis::Horizontal,
            ..
        }
    ));
}

/// A move as the app writes it since version 72 of the Part module and 21 of the Assembly module,
/// holding only the numbers it changed.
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
