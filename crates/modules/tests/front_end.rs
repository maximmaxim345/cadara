//! A front end without iced: it reads the scene a renderer draws of a part, picks a face of its
//! image on the CPU, and pulls that face up through the step tool, from the selection through
//! a refusal, Cancel, the preview and Undo inside the draft to Accept and Undo. This crate's
//! dependencies and dev-dependencies hold no UI crate (`ci/check-layers.sh`).

use glam::{UVec2, Vec2, Vec3};
use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::RichMesh;
use modeling_module::inputs::NoProject;
use modeling_module::number::Number;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::{self, extrude, StepDialog, StepTool, Writes};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, Project, ProjectView};
use scene::{Clip, Geometry, Projection, Revision, Scene, View};
use std::sync::Arc;
use uuid::Uuid;

/// The size of the front end's image in pixels.
const IMAGE: UVec2 = UVec2::new(200, 200);

/// A part open in the front end: the project, the model cache and meshes it reads, and what
/// its Extrude dialog keeps between actions.
struct FrontEnd {
    reg: project::ModuleRegistry,
    project: Project,
    part: DataId,
    cache: ModelCache,
    meshes: MeshCache,
    dialog: StepDialog,
}

impl FrontEnd {
    /// A part holding a 40 x 25 mm rectangle on XY extruded 10 mm.
    fn with_a_box() -> Self {
        let reg = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let part = view
            .create_document::<ModelingModule>(&mut cb, "/Box".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut front = Self {
            reg,
            project,
            part,
            cache: ModelCache::new(modules::kinds()),
            meshes: MeshCache::default(),
            dialog: StepDialog::default(),
        };
        for (id, operation, part_number) in [
            (1, rectangle(), None),
            (2, extruded(Uuid::from_u128(1), 10.0), Some(1)),
        ] {
            let mut writes = Writes::new();
            writes.persistent(ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number,
                joins_touching: true,
                folder: None,
            }));
            front.act(|_, _| writes);
        }
        front
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    /// Runs one action of the Extrude tool and records what it writes as one change.
    fn act(&mut self, action: impl FnOnce(&StepTool, &mut StepDialog) -> Writes) {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        let writes = action(&StepTool::of(&data), &mut self.dialog);
        let mut cb = ChangeBuilder::from(&data);
        tool::record(writes, &data, &mut cb);
        self.project
            .apply_changes_in(cb, self.part, &self.reg)
            .unwrap();
    }

    /// The scene of the part as this session shows it, draft included, and the mesh it reads.
    fn scene(&self) -> (Scene, Arc<RichMesh>) {
        let shown = self.cache.shown(&self.view(), self.part).unwrap();
        let mesh = self
            .meshes
            .mesh(&SharedModel(Arc::clone(shown.model()), true));
        let geometry = Geometry::of(&mesh);
        let scene = Scene {
            materials: vec![None; geometry.body_count() as usize].into(),
            geometry: Arc::new(geometry),
            clip: Clip::default(),
            view: View {
                eye: Vec3::new(20.0, 12.5, 100.0),
                front: Vec3::NEG_Z,
                up: Vec3::Y,
                projection: Projection::Orthographic { height: 60.0 },
                near: 1.0,
                far: 200.0,
                lens_shift: Vec2::ZERO,
            },
            backdrop: None,
            light: glam::DQuat::IDENTITY,
        };
        (scene, mesh)
    }

    /// The highest point of the surface the scene draws.
    fn top(&self) -> f32 {
        highest(self.scene().0.geometry.world_positions())
    }

    /// The highest point of what the draft adds, which the overlays draw as a ghost over the
    /// surface, `None` without a preview.
    fn ghost_top(&self) -> Option<f32> {
        let (_, mesh) = self.scene();
        let added = &mesh.preview.as_ref()?.added.mesh.vertices;
        (!added.is_empty()).then(|| highest(added))
    }

    fn revision(&self) -> Revision {
        self.scene().0.revision()
    }

    fn read<R>(&self, read: impl FnOnce(&StepTool, &StepDialog) -> R) -> R {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        read(&StepTool::of(&data), &self.dialog)
    }

    /// The face under `pixel` of the image, as the front end's selection holds it.
    fn pick(&self, pixel: Vec2) -> TopoRef {
        let (scene, mesh) = self.scene();
        let triangle = hit(&scene, pixel).expect("the pixel shows the part");
        let face = mesh
            .faces
            .iter()
            .find(|f| (f.start..f.start + f.count).contains(&(3 * triangle)))
            .expect("every triangle of a part lies on a named face");
        TopoRef {
            name: face.name.clone(),
            selector: RefSelector::Single,
            fingerprint: face.fingerprint,
            adjacency: face.adjacency.to_vec(),
        }
    }

    /// Opens a new Extrude of the selected `faces`, as a dialog opened with them selected does.
    fn open_extrude_of(&mut self, faces: Vec<TopoRef>) {
        self.act(|tool, dialog| {
            *dialog = StepDialog::default();
            let mut extrude = Extrude::default();
            extrude::start(
                &mut extrude,
                tool.built_steps(),
                &NoProject,
                Rounding::Millimeters,
            );
            extrude::take_faces(&mut extrude, faces);
            extrude::size_to_profiles(&mut extrude, None, &NoProject, Rounding::Millimeters);
            let operation = ModelingOperation::Extrude(extrude);
            let part = tool.part_number(&operation, None, []);
            StepTool::open(StepTool::new_draft(
                Uuid::from_u128(3),
                "Extrude 2".into(),
                operation,
                None,
                part,
            ))
        });
    }

    /// Types `value` into the depth as its own undo step of the draft.
    fn type_depth(&mut self, value: f64) {
        self.act(|tool, dialog| {
            let operation = tool.with_number(Number::Depth, value).unwrap();
            StepTool::edit(&mut dialog.batch, None, tool.edits(&operation), false)
        });
    }

    fn volume(&self) -> f64 {
        self.cache
            .built(&self.view(), self.part)
            .unwrap()
            .shape
            .volume()
    }

    fn steps(&self) -> usize {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        data.persistent.steps().len()
    }
}

fn rectangle() -> ModelingOperation {
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)];
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(100 + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(110 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(100 + i),
                        end: Uuid::from_u128(100 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    })
}

fn extruded(sketch_id: Uuid, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id,
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// The highest z of `points` in whole micrometers, as kernels agree on it to far less.
fn highest(points: &[Vec3]) -> f32 {
    let z = points.iter().map(|p| p.z).fold(f32::MIN, f32::max);
    (z * 1e3).round() / 1e3
}

/// The nearest triangle of the scene's world mesh under `pixel`.
fn hit(scene: &Scene, pixel: Vec2) -> Option<usize> {
    let size = IMAGE.as_vec2();
    let inverse = scene.view.view_projection_matrix(size.x / size.y).inverse();
    let ndc = Vec2::new(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0);
    let near = inverse.project_point3(ndc.extend(0.0));
    let far = inverse.project_point3(ndc.extend(1.0));
    let (origin, direction) = (near, far - near);
    let positions = scene.geometry.world_positions();
    scene
        .geometry
        .world_indices()
        .chunks(3)
        .enumerate()
        .filter_map(|(i, t)| {
            let [a, b, c] = [0, 1, 2].map(|k| positions[t[k] as usize]);
            let (ab, ac) = (b - a, c - a);
            let p = direction.cross(ac);
            let det = ab.dot(p);
            if det.abs() < 1e-9 {
                return None;
            }
            let to = origin - a;
            let u = to.dot(p) / det;
            let q = to.cross(ab);
            let v = direction.dot(q) / det;
            let t = ac.dot(q) / det;
            ((0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0 && t >= 0.0).then_some((i, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[test]
fn a_face_picked_in_the_scene_is_pulled_up_accepted_and_undone() {
    let mut front = FrontEnd::with_a_box();
    let before = front.revision();
    assert_eq!(front.top(), 10.0);

    front.open_extrude_of(vec![]);
    assert_eq!(
        front.read(|tool, dialog| tool.refusal(dialog)).as_deref(),
        Some("Pick the regions or faces to extrude.")
    );
    front.act(|tool, _| tool.cancel());
    assert!(front.read(|tool, _| tool.draft().is_none()));
    assert_eq!(front.steps(), 2);

    // Far from the diagonal and the rims of the top face, which a ray could meet on either side.
    let top = front.pick(Vec2::new(100.0, 130.0));
    assert_eq!(top.name.step, Uuid::from_u128(2), "the box's top face");
    front.open_extrude_of(vec![top.clone()]);
    assert_eq!(front.read(|tool, dialog| tool.refusal(dialog)), None);
    assert_eq!(
        front.read(|tool, _| tool.evaluate(Number::Depth, "0", &[])),
        Err("Enter a length other than 0, like 10 or 5 mm.".into())
    );
    front.type_depth(4.0);
    front.type_depth(5.0);
    assert_eq!(front.ghost_top(), Some(15.0), "the preview adds a ghost");
    assert_eq!(
        front.top(),
        10.0,
        "the surface keeps the part without the draft"
    );
    assert_eq!(front.steps(), 2, "the draft is not a step yet");

    front.act(|_, dialog| StepTool::undo(dialog, false));
    assert_eq!(
        front.ghost_top(),
        Some(14.0),
        "undo inside the draft steps back one value"
    );
    front.act(|_, dialog| StepTool::undo(dialog, true));
    front.act(|tool, _| tool.accept());
    assert_eq!(front.steps(), 3);
    assert_eq!((front.top(), front.ghost_top()), (15.0, None));
    assert_ne!(front.revision(), before);
    assert!((front.volume() - 40.0 * 25.0 * 15.0).abs() < 1e-6);
    let view = front.view();
    let data = view.open_data_by_id::<ModelingModule>(front.part).unwrap();
    let ModelingOperation::Extrude(accepted) = &data.persistent.steps()[2].operation else {
        panic!("the accepted step is an extrude");
    };
    assert_eq!(accepted.faces, [top]);

    front.project.undo_in(front.part);
    assert_eq!(front.steps(), 2);
    assert_eq!(front.top(), 10.0);
}
