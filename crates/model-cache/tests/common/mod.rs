#![allow(dead_code)]

pub mod machine;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::explosion::{Along, ExplodeStep, Explosion};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::session::{AssemblySession, DraftItem};
use assembly_module::AssemblyModule;
use model_cache::{PartStep, WalkedStep};
use modeling_module::expression::{Expression, ParameterOverrides, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, Step};
use modeling_module::placement::Placement;
use modeling_module::session_data;
use modeling_module::shared_data::{OthersDraft, SharedChange};
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Notes the steps a walk names to its project.
#[derive(Default)]
struct Walked(Mutex<Vec<WalkedStep>>);

impl ProjectInputs for Walked {
    fn walking(&self, step: WalkedStep) {
        self.0.lock().unwrap().push(step);
    }
}

/// Step `id` of `data` as a walk names it to its project.
pub fn walked(f: &Fixture, data: DataId, id: u128) -> PartStep {
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let walked = Walked::default();
    let _ = part.persistent.build_with(&walked);
    let step = walked
        .0
        .into_inner()
        .unwrap()
        .into_iter()
        .find(|walked| walked.step == uuid::Uuid::from_u128(id))
        .unwrap();
    PartStep { part: data, step }
}

pub struct Fixture {
    reg: ModuleRegistry,
    project: Project,
    documents: usize,
}

impl Fixture {
    pub fn new() -> Self {
        let reg = modules::registry();
        Self {
            reg,
            project: Project::new(),
            documents: 0,
        }
    }

    pub const fn registry(&self) -> &ModuleRegistry {
        &self.reg
    }

    pub const fn project(&self) -> &Project {
        &self.project
    }

    pub fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    /// Goes on writing on a new branch of the one written so far, returning that one.
    pub fn fork(&mut self) -> project::BranchId {
        let before = self.project.current_branch();
        self.project
            .create_branch(project::BranchId::new(), "Aside", &self.reg)
            .unwrap();
        before
    }

    pub fn switch(&mut self, branch: project::BranchId) {
        self.project.switch_branch(branch);
    }

    pub fn attach(&mut self, file: Arc<project::Attachment>) -> project::AttachmentId {
        let mut cb = ChangeBuilder::from(&*self.view());
        let id = cb.add_shared_attachment(file);
        self.project.apply_changes(cb, &self.reg).unwrap();
        id
    }

    pub fn document<M: module::Module>(&mut self) -> (DocumentId, DataId) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        self.documents += 1;
        let path = format!("/doc{}", self.documents);
        let document = view.create_document::<M>(&mut cb, path.as_str().try_into().unwrap());
        let (id, data) = (document.id, document.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        (id, data)
    }

    /// A new part document holding a unit cube with its corner at (`x0`, 0, 0).
    pub fn part(&mut self, x0: f64) -> (DocumentId, DataId) {
        let part = self.document::<ModelingModule>();
        self.cube(part.1, x0, 1);
        part
    }

    pub fn delete(&mut self, document: DocumentId) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        view.open_document(document).unwrap().delete(&mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// The project as it was right after the entry at `position` of its log.
    pub fn copy_at(&self, position: usize) -> Arc<ProjectView> {
        let history = self.project.history(&self.reg).unwrap();
        let key = history.entry(position).unwrap().key;
        let copy = self
            .project
            .read_only_at(&self.reg, Some(key), project::UserStateAt::Present)
            .unwrap();
        Arc::new(copy.create_view(&self.reg).unwrap())
    }

    /// A new part inside `document`, beside its primary data.
    pub fn inline_part(&mut self, document: DocumentId) -> DataId {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        let data = view
            .open_document(document)
            .unwrap()
            .create_data::<ModelingModule>(&mut cb)
            .id;
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.cube(data, 0.0, 1);
        data
    }

    pub fn assembly(&mut self) -> DataId {
        self.document::<AssemblyModule>().1
    }

    pub fn step(&mut self, data: DataId, id: u128, operation: ModelingOperation) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Adds a unit cube with its corner at (`x0`, 0, 0) as steps `step` and `step + 1`.
    pub fn cube(&mut self, data: DataId, x0: f64, step: u128) {
        self.block(data, [x0, x0 + 1.0], [0.0, 1.0], ExtrudeMode::Add, step);
    }

    /// Cuts a slot from `x0` to `x1` along Y through the unit cubes as steps `step` and `step + 1`.
    pub fn slot(&mut self, data: DataId, [x0, x1]: [f64; 2], step: u128) {
        self.block(data, [x0, x1], [-1.0, 2.0], ExtrudeMode::Subtract, step);
    }

    /// Extrudes a bar 1 mm wide and high from `x0` to `x1` as steps `step` and `step + 1`.
    pub fn bar(&mut self, data: DataId, x: [f64; 2], step: u128, mode: ExtrudeMode) {
        self.block(data, x, [0.0, 1.0], mode, step);
    }

    fn block(
        &mut self,
        data: DataId,
        [x0, x1]: [f64; 2],
        [y0, y1]: [f64; 2],
        mode: ExtrudeMode,
        step: u128,
    ) {
        let ids = step * 100;
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: (0..4)
                .map(|i| {
                    (
                        Uuid::from_u128(ids + i as u128),
                        SketchPoint {
                            pos: Point2D::new(corners[i].0, corners[i].1),
                            fixed: false,
                        },
                    )
                })
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    (
                        Uuid::from_u128(ids + 10 + i),
                        SketchEntity::Line {
                            start: Uuid::from_u128(ids + i),
                            end: Uuid::from_u128(ids + (i + 1) % 4),
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        };
        self.step(data, step, ModelingOperation::Sketch(sketch));
        self.step(
            data,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(mode),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
    }

    /// Drills holes of 0.4 mm through `data` at `centers` as step `step`.
    pub fn drill(&mut self, data: DataId, centers: &[(f64, f64)], step: u128) {
        let centers = centers.iter().map(|(x, y)| Point2D::new(*x, *y));
        self.step(
            data,
            step,
            ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::XY),
                centers: centers.collect(),
                kind: HoleKind::Simple { diameter: 0.4 },
                extent: ExtrudeExtent::ThroughAll,
                drill: None,
                ..Hole::default()
            }),
        );
    }

    /// Joins the origin of the placement `part` rigidly to the rim at `center` of a hole in
    /// `source`, which the placement `plate` places.
    pub fn joined_in_hole(
        &self,
        id: u128,
        part: u128,
        (plate, source): (u128, DataId),
        center: [f64; 3],
    ) -> AssemblyTransaction {
        let view = self.view();
        let built = view.open_data_by_id::<ModelingModule>(source).unwrap();
        let built = built.persistent.build();
        let mut edges = built.shape.edges().map(|e| Shape::from_edge(&e));
        let rim = edges.find(|edge| {
            let at = edge.as_edge().unwrap().centroid().unwrap();
            let [x, y, z] = center;
            (at.x() - x).hypot(at.y() - y).hypot(at.z() - z) < 1e-6
        });
        let rim = built.names.reference(&rim.unwrap(), &built.shape).unwrap();
        let snap = |on, at| Some(Box::new(Snap::new(Uuid::from_u128(on), at, None)));
        AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(id),
            name: "Rigid 1".into(),
            kind: JointKind::Rigid,
            first: snap(part, SnapGeometry::Origin { axis: WorldAxis::Z }),
            second: snap(plate, SnapGeometry::CircleCenter(rim)),
            together: true,
            ..Joint::default()
        })
    }

    /// Adds as steps `step` and `step + 1` half a turn of a circle of `radius` in the XZ plane
    /// around an axis through two points of that plane.
    pub fn half_turn(
        &mut self,
        data: DataId,
        step: u128,
        center: [f64; 2],
        radius: f64,
        axis: [[f64; 2]; 2],
    ) {
        let ids = step * 100;
        let point = |[x, y]: [f64; 2]| SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        };
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XZ),
            points: vec![
                (Uuid::from_u128(ids), point(center)),
                (Uuid::from_u128(ids + 1), point(axis[0])),
                (Uuid::from_u128(ids + 2), point(axis[1])),
            ],
            entities: vec![
                (
                    Uuid::from_u128(ids + 10),
                    SketchEntity::Circle {
                        center: Uuid::from_u128(ids),
                        radius,
                    },
                ),
                (
                    Uuid::from_u128(ids + 11),
                    SketchEntity::Line {
                        start: Uuid::from_u128(ids + 1),
                        end: Uuid::from_u128(ids + 2),
                    },
                ),
            ],
            construction: vec![Uuid::from_u128(ids + 11)],
            ..Sketch::default()
        };
        self.step(data, step, ModelingOperation::Sketch(sketch));
        self.step(
            data,
            step + 1,
            ModelingOperation::Revolve(Revolve {
                sketch_id: Uuid::from_u128(step),
                axis: Some(Axis::picked(AxisRef::SketchLine {
                    sketch: Uuid::from_u128(step),
                    entity: Uuid::from_u128(ids + 11),
                })),
                angle: std::f64::consts::PI,
                mode: ExtrudeMode::Add,
                owns_faces: false,
                regions: RegionSelection::All,
                extent: RevolveExtent::OneSide,
            }),
        );
    }

    pub fn modeling(&mut self, data: DataId, change: ModelingTransaction) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_persistent(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Writes what `plan` plans for the project's material library, in the library's scope.
    pub fn library(&mut self, plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder)) {
        let library = materials::library_id(&self.project);
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        plan(&view, library, &mut cb);
        self.project
            .apply_changes_in(cb, library, &self.reg)
            .unwrap();
    }

    pub fn change(&mut self, assembly: DataId, change: AssemblyTransaction) {
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Applies `changes` as one undo step of `data`.
    pub fn apply_in(&mut self, changes: ChangeBuilder, data: DataId) {
        self.project
            .apply_changes_in(changes, data, &self.reg)
            .unwrap();
    }

    pub fn undo_in(&mut self, data: DataId) {
        self.project.undo_in(data);
    }

    pub fn part_change(&mut self, part: DataId, change: ModelingTransaction) {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    pub fn session<M: module::Module>(
        &mut self,
        data: DataId,
        change: <M::SessionData as module::DataSection>::Args,
    ) {
        let view = self.view();
        let data = view.open_data_by_id::<M>(data).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_session(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Opens a draft of the step `step` of `part` and types `depth` mm into its depth.
    pub fn open_depth_draft(&mut self, part: DataId, step: Uuid, depth: f64) {
        let item = self
            .view()
            .open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .persistent
            .steps()
            .iter()
            .find(|item| item.id == step)
            .unwrap()
            .clone();
        self.session::<ModelingModule>(
            part,
            session_data::SessionChange::OpenDraft(session_data::Draft {
                item,
                origin: session_data::DraftOrigin::Edit { edits: vec![] },
                preview: true,
                history: vec![],
                redo: vec![],
            }),
        );
        self.type_depth(part, step, depth);
    }

    /// Shows `step` as the draft `id` somebody else has open as a new step of `part`.
    pub fn show_others(&mut self, part: DataId, id: Uuid, step: Step) {
        let draft = session_data::Draft {
            item: step,
            origin: session_data::DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        };
        self.show_drafts(part, [(id, OthersDraft::from(&draft))].into());
    }

    /// Shows `drafts` of others in `part` and no other.
    pub fn show_drafts(&mut self, part: DataId, drafts: BTreeMap<Uuid, OthersDraft>) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_shared(SharedChange::ShowDrafts(drafts), &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Shows `item` as the draft `id` somebody else has open of an item of `assembly`.
    pub fn show_moved(&mut self, assembly: DataId, id: Uuid, item: DraftItem) {
        let mut session = AssemblySession::default();
        session.apply(assembly_module::session::SessionChange::Drag(vec![item]));
        let draft = assembly_module::shared_data::OthersDraft::of(&session).unwrap();
        let view = self.view();
        let assembly = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&assembly);
        let drafts = [(id, draft)].into();
        let change = assembly_module::shared_data::SharedChange::ShowDrafts(drafts);
        assembly.apply_shared(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Types `depth` mm into the depth of the step `step` in the open draft of `part`, as one
    /// undo step of the draft.
    pub fn type_depth(&mut self, part: DataId, step: Uuid, depth: f64) {
        self.session::<ModelingModule>(part, session_data::SessionChange::CheckpointDraft);
        self.session::<ModelingModule>(
            part,
            session_data::SessionChange::EditDraft(ModelingTransaction::SetExpression {
                step_id: step,
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new(format!("{depth} mm"), Units::default())),
                settled: None,
            }),
        );
    }

    /// Places `source` in `assembly` at `x` as instance `id`.
    pub fn place(&mut self, assembly: DataId, id: u128, source: DataId, x: f64) {
        self.change(
            assembly,
            AssemblyTransaction::AddInstance(instance(id, source, x)),
        );
    }
}

/// A part with a cube, and the step of another cube beside it, whose sketch is there.
pub fn part_and_step() -> (Fixture, DataId, Step) {
    let mut f = Fixture::new();
    let (part, other) = (f.part(0.0).1, f.part(3.0).1);
    let view = f.view();
    let steps = |data| {
        let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
        data.persistent.steps().to_vec()
    };
    let mut steps = steps(other);
    let mut step = steps.pop().unwrap();
    let sketch = steps.pop().unwrap();
    // The two parts have steps of the same ids.
    let sketch_id = Uuid::from_u128(501);
    let text = serde_json::to_string(&step).unwrap();
    let text = text.replace(&sketch.id.to_string(), &sketch_id.to_string());
    step = serde_json::from_str(&text).unwrap();
    step.id = Uuid::from_u128(502);
    f.step(part, 501, sketch.operation);
    (f, part, step)
}

pub fn instance(id: u128, source: DataId, x: f64) -> Instance {
    Instance {
        id: Uuid::from_u128(id),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: Placement {
            translation: [x, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        },
        grounded: false,
        expressions: Default::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    }
}

pub fn min_x(shape: &occara::shape::Shape) -> f64 {
    shape
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .fold(f64::INFINITY, |lo, v| lo.min(v.x()))
}

pub fn max_z(shape: &occara::shape::Shape) -> f64 {
    shape
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .fold(f64::NEG_INFINITY, |hi, v| hi.max(v.z()))
}

/// An exploded view `id` that moves the instance `part` by `by` with a trail.
pub fn pulled_apart(id: Uuid, part: u128, by: [f64; 3]) -> AssemblyTransaction {
    AssemblyTransaction::AddExplosion(Explosion {
        id,
        name: "Exploded 1".into(),
        steps: vec![ExplodeStep {
            id: Uuid::from_u128(1),
            instances: [Uuid::from_u128(part)].into(),
            along: Along::of_assembly(by),
            distance: nalgebra::Vector3::from(by).norm(),
            evenly: false,
        }],
        trails: true,
    })
}
