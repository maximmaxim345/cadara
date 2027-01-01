//! Projects of the size somebody has after some weeks, some months and a year of work.
//!
//! The same [`Size`] gives the same documents, steps and edits each time. Only what the project
//! crate draws at random differs: the ids of documents and sessions and the wall clocks.

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange, InstanceTarget};
use assembly_module::AssemblyModule;
use modeling_module::expression::Parameter;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::persistent_user_data::UserChange;
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{BranchId, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use uuid::Uuid;

/// How much a project holds.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub name: &'static str,
    /// Parts, beside the one assembly.
    pub parts: u32,
    /// Steps of the first three parts, half of them sketches. The others have a quarter.
    pub steps: u32,
    /// Parts placed in the assembly.
    pub placements: u32,
    /// Entries of the log.
    pub entries: usize,
    /// Branches beside Main and the one [`IMPORTED`]. Every second one was imported into Main.
    pub branches: u32,
    /// Documents duplicated on the way.
    pub copies: u32,
}

pub const SIZES: [Size; 3] = [
    Size {
        name: "small",
        parts: 4,
        steps: 20,
        placements: 30,
        entries: 2_000,
        branches: 1,
        copies: 1,
    },
    Size {
        name: "medium",
        parts: 9,
        steps: 80,
        placements: 100,
        entries: 10_000,
        branches: 2,
        copies: 2,
    },
    Size {
        name: "large",
        parts: 19,
        steps: 200,
        placements: 300,
        entries: 50_000,
        branches: 4,
        copies: 5,
    },
];

/// The branch with edits Main lacks.
pub const IMPORTED: &str = "Variant";
/// The first part and the assembly, whose names sort before all others.
pub const FIRST_PART: &str = "A part";
pub const ASSEMBLY: &str = "An assembly";
/// Entries one sitting writes.
const SITTING: usize = 200;
/// Rectangles of the first sketch of a part, the one a bench drags in.
const RECTANGLES: u32 = 12;
/// The spacing of the bosses on a plate and of the placed parts.
const GRID: f64 = 12.0;
pub const SPACING: f64 = 260.0;

/// A project with what the bench acts on.
pub struct Generated {
    pub project: Project,
    pub part: DataId,
}

/// A linear congruential generator, so every run draws the same edits.
struct Draws(u64);

impl Draws {
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from((self.0 >> 33) % u64::from(end)).expect("it is below a u32")
    }
}

/// The id of the sketch of boss `n`, whose extrude has the next one. Boss 0 is the plate.
pub fn sketch_id(n: u32) -> Uuid {
    Uuid::from_u128(u128::from(n) * 2 + 1)
}

pub fn extrude_id(n: u32) -> Uuid {
    Uuid::from_u128(u128::from(n) * 2 + 2)
}

fn point_id(n: u32) -> Uuid {
    Uuid::from_u128(0x5000_0000 + u128::from(n))
}

fn steps_of(size: &Size, part: u32) -> u32 {
    if part < 3 {
        size.steps
    } else {
        (size.steps / 4).max(4)
    }
}

/// Rectangles with their sides level and upright and their sizes dimensioned.
fn rectangles(corners: impl IntoIterator<Item = ([f64; 2], [f64; 2])>) -> Sketch {
    let mut sketch = Sketch::default();
    let mut next = 0;
    let mut id = || {
        next += 1;
        point_id(next - 1)
    };
    for ([x, y], [width, height]) in corners {
        let points = [
            (x, y),
            (x + width, y),
            (x + width, y + height),
            (x, y + height),
        ]
        .map(|(x, y)| {
            let id = id();
            let pos = Point2D::new(x, y);
            sketch.points.push((id, SketchPoint { pos, fixed: false }));
            id
        });
        let lines = [0, 1, 2, 3].map(|i| {
            let id = id();
            let line = SketchEntity::Line {
                start: points[i],
                end: points[(i + 1) % 4],
            };
            sketch.entities.push((id, line));
            id
        });
        for constraint in [
            SketchConstraint::Horizontal { line: lines[0] },
            SketchConstraint::Horizontal { line: lines[2] },
            SketchConstraint::Vertical { line: lines[1] },
            SketchConstraint::Vertical { line: lines[3] },
            SketchConstraint::Distance {
                a: points[0],
                b: points[1],
                value: width,
                axis: DistanceAxis::Horizontal,
            },
            SketchConstraint::Distance {
                a: points[1],
                b: points[2],
                value: height,
                axis: DistanceAxis::Vertical,
            },
        ] {
            sketch.constraints.push((id(), constraint));
        }
    }
    sketch
}

/// A step of a plate with bosses on a grid, each a sketch and its extrude.
fn step(n: u32) -> ModelingTransaction {
    let boss = n / 2;
    let (id, name, operation) = if n.is_multiple_of(2) {
        let sketch = if boss == 0 {
            // The plate as a row of touching rectangles, enough curves for a sketch of its own.
            let width = 240.0 / f64::from(RECTANGLES);
            rectangles((0..RECTANGLES).map(|k| ([f64::from(k) * width, 0.0], [width, 240.0])))
        } else {
            let (column, row) = ((boss - 1) % 18, (boss - 1) / 18);
            let at = [
                f64::from(column).mul_add(GRID, 10.0),
                f64::from(row).mul_add(GRID, 10.0),
            ];
            rectangles([(at, [6.0, 5.0])])
        };
        (
            sketch_id(boss),
            format!("Sketch {}", boss + 1),
            ModelingOperation::Sketch(sketch),
        )
    } else {
        let depth = if boss == 0 { 10.0 } else { 20.0 };
        let extrude = Extrude {
            sketch_id: sketch_id(boss),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        };
        (
            extrude_id(boss),
            format!("Extrude {}", boss + 1),
            ModelingOperation::Extrude(extrude),
        )
    };
    ModelingTransaction::Create(Create {
        id,
        before: None,
        name,
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    })
}

/// An edit a user makes of an extrude: another depth.
pub fn depth(boss: u32, depth: f64) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: extrude_id(boss),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
    }
}

/// The points an accepted sketch moved, as its solve wrote them.
fn moved_boss(boss: u32, by: f64) -> impl Iterator<Item = ModelingTransaction> {
    let (column, row) = ((boss - 1) % 18, (boss - 1) / 18);
    let x = f64::from(column).mul_add(GRID, 10.0) + by;
    let y = f64::from(row).mul_add(GRID, 10.0);
    [(x, y), (x + 6.0, y), (x + 6.0, y + 5.0), (x, y + 5.0)]
        .into_iter()
        .zip(0..)
        .map(move |((x, y), n)| ModelingTransaction::Edit {
            step_id: sketch_id(boss),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: point_id(n),
                pos: Point2D::new(x, y),
            }),
        })
}

/// Writes entries as sittings at the app do.
struct Writer {
    project: Project,
    reg: ModuleRegistry,
    /// A view with every document, which the changes are made of.
    view: ProjectView,
    parts: Vec<DataId>,
    assembly: DataId,
    size: Size,
    draws: Draws,
}

impl Writer {
    fn part(&mut self, part: DataId, edits: impl IntoIterator<Item = ModelingTransaction>) {
        let mut cb = ChangeBuilder::from(&self.view);
        let data = self.view.open_data_by_id::<ModelingModule>(part);
        let data = data.expect("the part is there");
        for edit in edits {
            data.apply_persistent(edit, &mut cb);
        }
        let applied = self.project.apply_changes_in(cb, part, &self.reg);
        applied.expect("an edit applies");
    }

    /// One entry of a sitting at the part `index`, sometimes of the assembly beside it.
    fn edit(&mut self, index: u32) {
        let part = self.parts[index as usize];
        let bosses = steps_of(&self.size, index) / 2;
        let boss = 1 + self.draws.below(bosses - 1);
        match self.draws.below(100) {
            0..35 => {
                let name = format!("p{}", self.draws.below(20));
                let value = self.draws.below(1000).to_string();
                let set = ModelingTransaction::SetParameter(Parameter::new(name, value));
                self.part(part, [set]);
            }
            35..60 => {
                let height = f64::from(15 + self.draws.below(10));
                self.part(part, [depth(boss, height)]);
            }
            60..80 => {
                let by = f64::from(self.draws.below(50)) / 10.0;
                self.part(part, moved_boss(boss, by));
            }
            80..88 => self.project.undo_in(part),
            88..92 => self.project.redo_in(part),
            92..98 => {
                let mut cb = ChangeBuilder::from(&self.view);
                let data = self.view.open_data_by_id::<ModelingModule>(part);
                let hides = UserChange::SetStepVisibility(sketch_id(boss), Some(false));
                data.expect("the part is there")
                    .apply_persistent_user(hides, &mut cb);
                let applied = self.project.apply_user_state(cb, &self.reg);
                applied.expect("user state applies");
            }
            _ => {
                let instance = self.draws.below(self.size.placements);
                let mut placement = placed(instance);
                placement.translation[2] = f64::from(self.draws.below(40));
                let mut cb = ChangeBuilder::from(&self.view);
                let data = self.view.open_data_by_id::<AssemblyModule>(self.assembly);
                data.expect("the assembly is there").apply_persistent(
                    AssemblyTransaction::EditInstance {
                        id: instance_id(instance),
                        change: InstanceChange::SetPlacement(placement),
                    },
                    &mut cb,
                );
                let applied = self.project.apply_changes_in(cb, self.assembly, &self.reg);
                applied.expect("a placement applies");
            }
        }
    }

    /// Writes until the log holds `entries`, each sitting at one part, the first ones most often.
    fn write(&mut self, entries: usize) {
        while self.project.log_len() < entries {
            self.project.reset_session();
            let few = self.size.parts.min(4);
            let index = if self.draws.below(3) == 0 {
                self.draws.below(self.size.parts)
            } else {
                self.draws.below(few)
            };
            let end = entries.min(self.project.log_len() + SITTING);
            while self.project.log_len() < end {
                self.edit(index);
            }
        }
    }

    fn branch(&mut self, name: &str) -> BranchId {
        let branch = BranchId::new();
        self.project.reset_session();
        let created = self.project.create_branch(branch, name, &self.reg);
        created.expect("the branch is new");
        branch
    }
}

fn instance_id(n: u32) -> Uuid {
    Uuid::from_u128(u128::from(n) + 1)
}

fn placed(n: u32) -> Placement {
    Placement {
        translation: [
            f64::from(n % 20) * SPACING,
            f64::from(n / 20) * SPACING,
            0.0,
        ],
        rotation_deg: [0.0; 3],
    }
}

/// The documents of `size` as their first entry, with the ids of the parts and the assembly.
fn documents(project: &mut Project, reg: &ModuleRegistry, size: &Size) -> (Vec<DataId>, DataId) {
    let view = project.create_view(reg).expect("an empty project replays");
    let mut parts = Vec::new();
    for index in 0..size.parts {
        let mut cb = ChangeBuilder::from(&view);
        let path = if index == 0 {
            format!("/{FIRST_PART}")
        } else {
            format!("/Part {index}")
        };
        let path = path.as_str().try_into().expect("a path");
        let mut document = view.create_document::<ModelingModule>(&mut cb, path);
        let mut data = document.primary_data::<ModelingModule>();
        parts.push(data.id);
        for n in 0..steps_of(size, index) {
            data.apply_persistent(step(n));
        }
        project.apply_changes(cb, reg).expect("a part is made");
    }
    let mut cb = ChangeBuilder::from(&view);
    let path = format!("/{ASSEMBLY}");
    let path = path.as_str().try_into().expect("a path");
    let mut document = view.create_document::<AssemblyModule>(&mut cb, path);
    let mut data = document.primary_data::<AssemblyModule>();
    let assembly = data.id;
    for n in 0..size.placements {
        data.apply_persistent(AssemblyTransaction::AddInstance(Instance {
            id: instance_id(n),
            source: parts[(n % size.parts) as usize],
            target: InstanceTarget::Whole,
            name: String::new(),
            number: n + 1,
            placement: placed(n),
            grounded: n == 0,
            expressions: Default::default(),
            overrides: Default::default(),
            origin: None,
            flexible: None,
        }));
    }
    project
        .apply_changes(cb, reg)
        .expect("the assembly is made");
    (parts, assembly)
}

/// A project of `size`, Main open.
pub fn generate(size: &Size) -> Generated {
    let reg = modules::registry();
    let mut project = Project::new();
    let (parts, assembly) = documents(&mut project, &reg, size);
    let view = project.create_view(&reg).expect("the documents replay");
    let sources: Vec<DocumentId> = parts
        .iter()
        .map(|part| view.owner_of(*part).expect("a document holds the part"))
        .collect();
    let part = parts[0];
    let mut writer = Writer {
        project,
        reg,
        view,
        parts,
        assembly,
        size: *size,
        draws: Draws(1),
    };
    // Each stretch of the log ends in a branch, a copy or the branch to import.
    let stretches = (size.branches + size.copies + 1) as usize;
    let stretch = size.entries / (stretches + 1);
    let aside = (stretch / 4).min(1_000);
    let mut names = 0;
    for n in 0..stretches as u32 {
        writer.write(stretch * (n as usize + 1) - aside);
        if n < size.copies {
            let source = sources[(n % size.parts.min(3) + 1) as usize % sources.len()];
            let path = format!("/Copy {}", n + 1);
            let path = path.as_str().try_into().expect("a path");
            let copied = writer.project.duplicate_document(source, path, &writer.reg);
            copied.expect("the source is there");
            continue;
        }
        let last = n as usize + 1 == stretches;
        names += 1;
        let name = if last {
            IMPORTED.to_string()
        } else {
            format!("Try {names}")
        };
        let branch = writer.branch(&name);
        writer.write(stretch * (n as usize + 1));
        writer.project.reset_session();
        writer.project.open_branch(BranchId::main());
        if !last && names % 2 == 1 {
            let taken = writer.project.heads();
            let merged = writer
                .project
                .merge_branch_at(branch, BranchId::main(), taken);
            merged.expect("Main is open");
        }
    }
    writer.write(size.entries);
    Generated {
        project: writer.project,
        part,
    }
}
