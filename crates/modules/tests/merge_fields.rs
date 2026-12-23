//! Which fields of a part and an assembly two branches disagree on
//! (`docs/specs/history-semantics.md` sections 6 and 16).

#[path = "common/assemblies.rs"]
mod assemblies;
#[path = "common/peers.rs"]
mod peers;

use assemblies::{assemble, instance, joint, new_assembly, origin, JOINT, LEG, TOP};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::joint::JointChange;
use assembly_module::number::Number as AssemblyNumber;
use modeling_module::expression::{Expression, Units};
use modeling_module::number::Input;
use modeling_module::operation::shell::{Shell, ShellChange};
use modeling_module::operation::sketch::{
    Point2D, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use peers::{bracket_of, commit_all, create, plain_rectangle, sketch_edit, Peer, SKETCH};
use project::{BranchId, DataId, MergeProposal, ModuleRegistry, ReviewItem};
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
