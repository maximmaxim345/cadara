//! A new file for an Import step: what lies where it lay keeps its name, everything else gets a
//! name no import gave before, so later steps never jump to another face in silence.

mod common;
use common::{add, rect_sketch};
use modeling_module::body::{Body, BodyId};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::import::{
    compare, FaceCounts, FileContents, FileFormat, FilePart, Import, ImportChange, Replacement,
    Revision, Scale,
};
use modeling_module::operation::sketch::{PlaneFrame, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::snap::{frame_at, FaceNormal, SnapGeometry};
use modeling_module::step_error::ImportError;
use modeling_module::topo::name::{NameTag, TopoRef};
use modeling_module::ModelingModule;
use module::DataSection;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Compound, Edge, Shape, Wire};
use occara::step::{Content, Product, IDENTITY};
use project::{Attachment, AttachmentId, ProjectView};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

const IMPORT: u128 = 1;
const FILLET: u128 = 2;

struct Files(ProjectView);

impl ProjectInputs for Files {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.0.attachment(id).cloned()
    }
}

/// A project of one part, which starts with an import.
struct Part {
    project: project::Project,
    steps: PersistentData,
}

impl Part {
    fn new(file: Vec<u8>, part: Option<FilePart>) -> Self {
        let mut this = Self {
            project: project::Project::new(),
            steps: PersistentData::default(),
        };
        let import = Import {
            attachment: this.attach(file),
            file_name: "revision_a.step".into(),
            placed_as_written: true,
            part,
            names: None,
            format: FileFormat::Step,
        };
        add(&mut this.steps, IMPORT, ModelingOperation::Import(import));
        this
    }

    fn attach(&mut self, bytes: Vec<u8>) -> AttachmentId {
        let mut cb = project::ChangeBuilder::from(&self.project);
        let id = cb.add_attachment(bytes);
        let reg = project::ModuleRegistry::new();
        self.project.apply_changes(cb, &reg).unwrap();
        id
    }

    fn view(&self) -> ProjectView {
        let reg = project::ModuleRegistry::new();
        self.project.create_view(&reg).unwrap()
    }

    fn import(&self) -> Import {
        match &self.steps.steps()[0].operation {
            ModelingOperation::Import(import) => import.clone(),
            other => panic!("the first step is no import: {other:?}"),
        }
    }

    fn built(&self) -> BuiltModel {
        self.steps.build_with(&Files(self.view()))
    }

    fn compared(&self, file: &[u8]) -> Result<Revision, ImportError> {
        let import = self.import();
        let part = import.part.clone();
        let replacement = Replacement {
            import,
            part,
            format: FileFormat::Step,
        };
        compare(&self.view(), &replacement, &Attachment::new(file.to_vec()))
    }

    fn replace(&mut self, file: Vec<u8>) -> FaceCounts {
        let Revision { names, faces, .. } = self.compared(&file).unwrap();
        let import = Import {
            attachment: self.attach(file),
            file_name: "revision_b.step".into(),
            placed_as_written: true,
            names: Some(self.attach(names.to_bytes())),
            part: self.import().part,
            format: FileFormat::Step,
        };
        self.steps.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(IMPORT),
            change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
        });
        faces
    }

    /// Rounds what `target` finds in the model.
    fn fillet(&mut self, target: impl Fn(&BuiltModel) -> FilletTarget) {
        let built = self.built();
        let target = target(&built);
        let radius = 0.5;
        add(
            &mut self.steps,
            FILLET,
            ModelingOperation::Fillet(rounding(radius, target)),
        );
        self.assert_silent();
    }

    /// Fails when a step has an error or a warning, and returns the number of faces.
    fn assert_silent(&self) -> usize {
        let built = self.built();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        built.shape.faces().count()
    }

    /// Fails when the fillet found what it rounds without a word.
    fn assert_asks(&self) {
        let built = self.built();
        let fillet = Uuid::from_u128(FILLET);
        assert!(
            built.errors.iter().any(|e| e.step == fillet)
                || built.warnings.iter().any(|w| w.step == fillet),
            "the fillet took another edge in silence"
        );
    }
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The edge whose middle lies at `at`.
fn edge_at(built: &BuiltModel, at: [f64; 3]) -> FilletTarget {
    let edge = built
        .shape
        .edges()
        .find(|edge| close(edge.centroid_and_length().unwrap().0, at))
        .expect("an edge lies there");
    FilletTarget::Edges(vec![reference(built, &Shape::from_edge(&edge))])
}

fn face_at(built: &BuiltModel, at: [f64; 3]) -> FilletTarget {
    let face = built
        .shape
        .faces()
        .find(|face| close(face.centroid_and_area().unwrap().0, at))
        .expect("a face lies there");
    FilletTarget::Face(Box::new(reference(built, &Shape::from_face(&face))))
}

fn reference(built: &BuiltModel, sub: &Shape) -> TopoRef {
    built.names.reference(sub, &built.shape).unwrap()
}

/// The centers of the circles of a model, sorted.
fn circles(built: &BuiltModel) -> Vec<[f64; 3]> {
    let mut centers: Vec<_> = built
        .shape
        .edges()
        .filter_map(|edge| edge.circle_axis())
        .map(|axis| {
            let at = axis.location();
            [at.x(), at.y(), at.z()]
        })
        .collect();
    centers.sort_by(|a, b| a.partial_cmp(b).unwrap());
    centers
}

/// A block between two corners.
fn block(min: [f64; 3], max: [f64; 3]) -> Shape {
    prism(min, max, 0, false)
}

/// A block whose outline starts at corner `first`, extruded up or `down`, which orders its faces.
fn prism(min: [f64; 3], max: [f64; 3], first: usize, down: bool) -> Shape {
    let z = if down { max[2] } else { min[2] };
    let corners = [
        Point::new(min[0], min[1], z),
        Point::new(max[0], min[1], z),
        Point::new(max[0], max[1], z),
        Point::new(min[0], max[1], z),
    ];
    let at = |n: usize| &corners[(first + n) % 4];
    let edges: Vec<Edge> = (0..4)
        .map(|n| Edge::line(at(n), at(n + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let height = if down {
        min[2] - max[2]
    } else {
        max[2] - min[2]
    };
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    outline.extrude(&Vector::new(0.0, 0.0, height)).unwrap()
}

fn rounding(radius: f64, target: FilletTarget) -> Fillet {
    Fillet {
        radius,
        target,
        more_sets: Vec::new(),
        end: None,
    }
}

/// `shape` with a hole of radius 2 down through it at `x`, `y`.
fn drilled(shape: &Shape, x: f64, y: f64) -> Shape {
    let axis = Point::new(x, y, -50.0).plane_axis_with(&Direction::z());
    let drill = Shape::cylinder(&axis, 2.0, 100.0).unwrap();
    shape.subtract(&drill).unwrap()
}

fn part(name: &str, shape: Shape) -> Product {
    Product {
        name: name.into(),
        content: Content::Part(shape, None),
    }
}

fn step(name: &str, shape: Shape) -> Vec<u8> {
    occara::step::write(&part(name, shape)).unwrap()
}

/// A file placing each of `parts` where its shape lies.
fn together(parts: Vec<Product>) -> Vec<u8> {
    let parts = parts.into_iter().map(|part| (IDENTITY, part)).collect();
    occara::step::write(&Product {
        name: "Both".into(),
        content: Content::Assembly(parts),
    })
    .unwrap()
}

const SLAB: ([f64; 3], [f64; 3]) = ([0.0; 3], [40.0, 20.0, 5.0]);

fn slab() -> Shape {
    block(SLAB.0, SLAB.1)
}

/// The middle of the upper edge along X at Y 0.
const FRONT_EDGE: [f64; 3] = [20.0, 0.0, 5.0];

fn filleted_slab() -> Part {
    let mut part = Part::new(step("Slab", slab()), None);
    part.fillet(|built| edge_at(built, FRONT_EDGE));
    part
}

#[test]
fn a_file_with_its_faces_in_another_order_keeps_everything() {
    for (first, down) in [(0, false), (1, false), (2, true), (3, true)] {
        let mut part = filleted_slab();
        let before = part.built();
        let same = prism(SLAB.0, SLAB.1, first, down);
        let faces = part.replace(step("Slab", same));
        let all = FaceCounts {
            before: 6,
            kept: 6,
            after: 6,
        };
        assert_eq!(faces, all);
        assert_eq!(part.assert_silent(), 7);
        let after = part.built();
        assert_eq!(before.bodies[0].id, after.bodies[0].id);
        let rounded = |built: &BuiltModel| -> usize {
            let faces = built.shape.faces();
            faces
                .filter(|face| {
                    let ([_, y, z], _) = face.centroid_and_area().unwrap();
                    y < 0.5 && z > 4.5
                })
                .count()
        };
        assert_eq!(
            (rounded(&before), rounded(&after)),
            (1, 1),
            "{first} {down}"
        );
    }
}

#[test]
fn sketches_holes_and_joint_snaps_stay_on_a_file_with_its_faces_in_another_order() {
    let drilled_block =
        |first: usize, down: bool| drilled(&prism(SLAB.0, SLAB.1, first, down), 30.0, 10.0);
    let volume = drilled_block(0, false).volume();
    // The faces of a drilled slab have their centers off the middle, so the top is found by height.
    let top_of = |built: &BuiltModel| {
        let face = built
            .shape
            .faces()
            .find(|face| (face.centroid_and_area().unwrap().0[2] - 5.0).abs() < 1e-6)
            .unwrap();
        reference(built, &Shape::from_face(&face))
    };
    let rim_of = |built: &BuiltModel| {
        let edge = built
            .shape
            .edges()
            .find(|edge| {
                close(edge.centroid_and_length().unwrap().0, [30.0, 10.0, 5.0])
                    && edge.circle_axis().is_some()
            })
            .unwrap();
        reference(built, &Shape::from_edge(&edge))
    };

    for (first, down) in [(1, false), (2, true)] {
        let mut part = Part::new(step("Slab", drilled_block(0, false)), None);
        let imported = part.built();
        let on_top = || SketchPlane::Face {
            reference: Box::new(top_of(&imported)),
            frame_hint: PlaneFrame::new([0.0, 0.0, 5.0], [1.0, 0.0, 0.0]),
        };
        let snaps = [
            (SnapGeometry::FaceCenter(top_of(&imported)), None),
            (
                SnapGeometry::CircleCenter(rim_of(&imported)),
                Some(top_of(&imported)),
            ),
        ];
        let frames = |built: &BuiltModel| {
            snaps.clone().map(|(at, on)| {
                let normal = FaceNormal::new(true);
                frame_at(&built.names, &built.shape, &at, on.as_ref(), normal).unwrap()
            })
        };
        let snapped = frames(&imported);

        let sketch = rect_sketch(on_top(), 100, (0.0, 0.0), (4.0, 4.0));
        add(&mut part.steps, 3, ModelingOperation::Sketch(sketch));
        let hole = Hole {
            plane: on_top(),
            centers: vec![Point2D::new(5.0, 5.0)],
            extent: ExtrudeExtent::ThroughAll,
            ..Hole::new(3.0)
        };
        add(&mut part.steps, 4, ModelingOperation::Hole(hole));
        part.assert_silent();
        let before = part.built();
        assert!(before.shape.volume() < volume - 30.0, "the hole cuts");

        let faces = part.replace(step("Slab", drilled_block(first, down)));
        assert!(faces.unchanged(), "{faces:?}");
        part.assert_silent();
        let after = part.built();
        assert!((before.shape.volume() - after.shape.volume()).abs() < 1e-6);
        let (holes, moved) = (circles(&before), circles(&after));
        assert_eq!(holes.len(), moved.len());
        assert!(holes.iter().zip(&moved).all(|(a, b)| close(*a, *b)));

        // A joint keeps the names it was picked with, on the imported body alone.
        let alone = Part {
            steps: {
                let mut steps = PersistentData::default();
                let import = ModelingOperation::Import(part.import());
                add(&mut steps, IMPORT, import);
                steps
            },
            project: part.project,
        };
        for (was, is) in snapped.iter().zip(frames(&alone.built())) {
            assert!((was.to_homogeneous() - is.to_homogeneous()).norm() < 1e-6);
        }
    }
}

#[test]
fn a_new_hole_keeps_the_faces_it_goes_through() {
    let mut part = filleted_slab();
    let faces = part.replace(step("Slab", drilled(&slab(), 20.0, 10.0)));
    assert_eq!(
        faces,
        FaceCounts {
            before: 6,
            kept: 6,
            after: 7
        }
    );
    assert_eq!(part.assert_silent(), 8);
}

#[test]
fn a_moved_wall_asks_about_its_edges_and_keeps_the_others() {
    let longer = || step("Slab", block(SLAB.0, [42.0, 20.0, 5.0]));

    let mut kept = filleted_slab();
    let faces = kept.replace(longer());
    assert_eq!((faces.kept, faces.after), (5, 6));
    // The edge between two kept faces is longer and still the same edge.
    assert_eq!(kept.assert_silent(), 7);

    let mut moved = Part::new(step("Slab", slab()), None);
    moved.fillet(|built| edge_at(built, [40.0, 10.0, 5.0]));
    moved.replace(longer());
    moved.assert_asks();
}

#[test]
fn a_split_face_keeps_no_name() {
    let mut part = Part::new(step("Slab", slab()), None);
    part.fillet(|built| face_at(built, [20.0, 10.0, 5.0]));
    let half = |from: f64, to: f64| block([from, 0.0, 0.0], [to, 20.0, 5.0]);
    let split = half(0.0, 15.0).fuse(&half(15.0, 40.0)).unwrap();
    assert_eq!(split.faces().count(), 10);
    let faces = part.replace(step("Slab", split));
    assert_eq!(
        faces,
        FaceCounts {
            before: 6,
            kept: 2,
            after: 10
        },
        "the two end walls"
    );
    part.assert_asks();
}

#[test]
fn a_removed_body_leaves_the_names_of_the_others() {
    let far = || block([100.0, 0.0, 0.0], [120.0, 20.0, 5.0]);
    let both = || together(vec![part("Slab", slab()), part("Far", far())]);
    let alone = || step("Far", far());

    let mut kept = Part::new(both(), None);
    kept.fillet(|built| edge_at(built, [110.0, 0.0, 5.0]));
    let before = kept.built();
    let faces = kept.replace(alone());
    assert_eq!(
        faces,
        FaceCounts {
            before: 12,
            kept: 6,
            after: 6
        }
    );
    kept.assert_silent();
    let after = kept.built();
    assert_eq!((before.bodies.len(), after.bodies.len()), (2, 1));
    assert_eq!(before.bodies[1].id, after.bodies[0].id);
    assert_eq!(after.bodies[0].default_name(), "Far");

    let mut gone = Part::new(both(), None);
    gone.fillet(|built| edge_at(built, FRONT_EDGE));
    gone.replace(alone());
    gone.assert_asks();
}

#[test]
fn a_part_at_another_origin_keeps_nothing() {
    let mut part = filleted_slab();
    let moved = block([500.0, 0.0, 0.0], [540.0, 20.0, 5.0]);
    let faces = part.replace(step("Slab", moved));
    assert_eq!(
        faces,
        FaceCounts {
            before: 6,
            kept: 0,
            after: 6
        }
    );
    part.assert_asks();
}

#[test]
fn a_body_stays_itself_whichever_wall_moves() {
    for side in 0..6 {
        let mut part = Part::new(step("Slab", slab()), None);
        let id = part.built().bodies[0].id.clone();
        let (mut min, mut max) = SLAB;
        if side < 3 {
            min[side] -= 3.0;
        } else {
            max[side - 3] += 3.0;
        }
        for _ in 0..2 {
            let faces = part.replace(step("Slab", block(min, max)));
            assert!(faces.kept >= 5, "{faces:?}");
            assert_eq!(part.built().bodies[0].id, id, "side {side}");
        }
    }
}

#[test]
fn names_given_by_one_replacement_last_through_the_next() {
    let mut part = Part::new(step("Slab", slab()), None);
    let once = drilled(&slab(), 10.0, 10.0);
    part.replace(step("Slab", once.clone()));
    part.fillet(|built| edge_at(built, [10.0, 10.0, 5.0]));
    let faces = part.replace(step("Slab", drilled(&once, 30.0, 10.0)));
    assert_eq!((faces.kept, faces.after), (7, 8));
    assert_eq!(part.assert_silent(), 9);
}

#[test]
fn two_replacements_at_once_give_no_new_face_the_same_name() {
    let new_names = |x: f64| -> BTreeSet<(u32, u32)> {
        let mut replaced = Part::new(step("Slab", slab()), None);
        replaced.replace(step("Slab", drilled(&slab(), x, 10.0)));
        let built = replaced.built();
        let model = &built.shape;
        model
            .faces()
            .filter_map(|face| {
                let name = built.names.reference(&Shape::from_face(&face), model)?.name;
                match name.tag {
                    NameTag::Imported { body, index } if index >= 6 => Some((body, index)),
                    _ => None,
                }
            })
            .collect()
    };
    let (one, other) = (new_names(10.0), new_names(30.0));
    assert_eq!((one.len(), other.len()), (1, 1));
    assert!(one.is_disjoint(&other));
}

#[test]
fn numbers_a_step_has_are_told_before_new_ones_are_given() {
    let old = Part::new(step("Slab", slab()), None);
    let names = old
        .compared(&step("Slab", drilled(&slab(), 10.0, 10.0)))
        .unwrap()
        .names;
    assert!(names.meet(&(0..1)) && !names.meet(&(100..1 << 31)));
    let mut given = 1 << 31..u32::MAX;
    while given.len() > 1 {
        let middle = given.start + (given.end - given.start) / 2;
        if names.meet(&(given.start..middle)) {
            given.end = middle;
        } else {
            given.start = middle;
        }
    }
    assert!(names.meet(&given), "a new face has a number from 2^31 on");
}

#[test]
fn a_tip_keeps_its_name_so_an_unchanged_cone_saves_none() {
    let base = Point::new(3.0, 4.0, 0.0).plane_axis_with(&Direction::z());
    let cone = || step("Cone", Shape::cone(&base, 5.0, 0.0, 8.0).unwrap());
    let compared = Part::new(cone(), None).compared(&cone()).unwrap();
    assert!(compared.faces.unchanged(), "{:?}", compared.faces);
    assert!(!compared.names.meet(&(1 << 31..u32::MAX)), "{compared:?}");
}

#[test]
fn one_part_of_a_file_is_compared_with_the_same_part() {
    let pin = |z: f64| block([200.0, 0.0, 0.0], [204.0, 4.0, z]);
    let file = |z: f64| together(vec![part("Slab", slab()), part("Pin", pin(z))]);
    let slab = FilePart {
        product: "Slab".into(),
        nth: 0,
        scale: Scale::default(),
    };
    let mut only = Part::new(file(9.0), Some(slab));
    let faces = only.replace(file(11.0));
    assert_eq!(
        faces,
        FaceCounts {
            before: 6,
            kept: 6,
            after: 6
        }
    );
    assert_eq!(only.assert_silent(), 6);
}

#[test]
fn a_file_without_the_part_can_not_be_compared() {
    let slab_part = FilePart {
        product: "Slab".into(),
        nth: 0,
        scale: Scale::default(),
    };
    let file = together(vec![part("Slab", slab()), part("Slab 2", slab())]);
    let part = Part::new(file, Some(slab_part));
    let other = step("Plate", slab());
    assert_eq!(part.compared(&other), Err(ImportError::MissingPart));
    assert_eq!(part.compared(b"no STEP file"), Err(ImportError::Unreadable));
}

#[test]
fn names_of_another_file_are_refused() {
    // Written once, since a STEP file holds the second it was written in.
    let file = step("Slab", slab());
    let mut part = Part::new(file.clone(), None);
    let first = part.import().attachment;
    part.replace(step("Slab", drilled(&slab(), 10.0, 10.0)));
    let mut import = part.import();
    import.attachment = part.attach(file);
    assert_eq!(import.attachment, first);
    part.steps.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(IMPORT),
        change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
    });
    let built = part.built();
    assert_eq!(built.errors[0].error, ImportError::Names.into());
}

/// A project of one Part, which imports the slab and rounds its front edge.
struct Shared {
    project: project::Project,
    reg: project::ModuleRegistry,
    data: project::DataId,
}

impl Shared {
    fn new() -> Self {
        let mut this = Self::importing(step("Slab", slab()), true);
        let target = edge_at(&this.built(), FRONT_EDGE);
        let radius = 0.5;
        this.commit(|_| create(FILLET, ModelingOperation::Fillet(rounding(radius, target))));
        this
    }

    fn importing(file: Vec<u8>, placed_as_written: bool) -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut this = Self { project, reg, data };
        this.commit(|cb| {
            let attachment = cb.add_attachment(file);
            create(
                IMPORT,
                ModelingOperation::Import(Import {
                    attachment,
                    file_name: "slab.step".into(),
                    placed_as_written,
                    part: None,
                    names: None,
                    format: FileFormat::Step,
                }),
            )
        });
        this
    }

    fn commit(&mut self, change: impl FnOnce(&mut project::ChangeBuilder) -> ModelingTransaction) {
        let view = self.project.create_view(&self.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = project::ChangeBuilder::from(&part);
        let transaction = change(&mut cb);
        part.apply_persistent(transaction, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn steps(&self) -> PersistentData {
        let view = self.project.create_view(&self.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        part.persistent.clone()
    }

    fn built(&self) -> BuiltModel {
        let view = self.project.create_view(&self.reg).unwrap();
        self.steps().build_with(&Files(view))
    }

    fn file_name(&self) -> String {
        match &self.steps().steps()[0].operation {
            ModelingOperation::Import(import) => import.file_name.clone(),
            other => panic!("the first step is no import: {other:?}"),
        }
    }

    fn replace(&mut self, name: &str, file: Vec<u8>) {
        let view = self.project.create_view(&self.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let ModelingOperation::Import(import) = part.persistent.steps()[0].operation.clone() else {
            panic!("the first step is an import");
        };
        let replacement = Replacement {
            import,
            part: None,
            format: FileFormat::Step,
        };
        let revision = compare(&view, &replacement, &Attachment::new(file.clone())).unwrap();
        let mut cb = project::ChangeBuilder::from(&part);
        let attachment = cb.add_attachment(file);
        let step = Uuid::from_u128(IMPORT);
        replacement.record(&part, &mut cb, step, name, attachment, &revision);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// The faces of the part, which builds without an error or a warning.
    fn silent_faces(&self) -> usize {
        let built = self.built();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        built.shape.faces().count()
    }
}

fn create(id: u128, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        folder: None,
        joins_touching: true,
    })
}

#[test]
fn two_people_replacing_the_file_at_once_end_with_one_file_and_its_names() {
    let mut one = Shared::new();
    let mut other = Shared {
        project: one.project.fork_replica(project::UserId::new()),
        reg: {
            let mut reg = project::ModuleRegistry::new();
            reg.register::<ModelingModule>();
            reg
        },
        data: one.data,
    };
    let hole = drilled(&slab(), 10.0, 10.0);
    one.replace("one_hole.step", step("Slab", hole.clone()));
    other.replace("two_holes.step", step("Slab", drilled(&hole, 30.0, 10.0)));
    assert_eq!((one.silent_faces(), other.silent_faces()), (8, 9));

    one.project
        .merge_remote(&other.project, &other.reg)
        .unwrap();
    other.project.merge_remote(&one.project, &one.reg).unwrap();
    assert_eq!(one.steps(), other.steps());
    let faces = one.silent_faces();
    assert_eq!(faces, other.silent_faces());
    let last = one.file_name();
    let expected = if last == "two_holes.step" { 9 } else { 8 };
    assert_eq!(faces, expected, "{last} comes with its own names");
}

#[test]
fn the_same_file_again_corrects_mirrored_parts_saved_wrong() {
    let file = include_bytes!("../../occara/tests/data/mirrored.step").to_vec();
    let mut saved_before = Shared::importing(file.clone(), false);
    assert_eq!(
        saved_before.built().warnings[0].message,
        "The file mirrors or scales parts and they came in wrong. Use Replace file\u{2026} with the same file to correct them."
    );
    saved_before.replace("mirrored.step", file.clone());
    saved_before.silent_faces();
    let corrected = saved_before.built().shape.volume();
    let new = Shared::importing(file, true).built().shape.volume();
    assert!((corrected - new).abs() < 1e-6, "{corrected} {new}");
}

/// A slab, a round post and a slab beside each other. The post has a number no shape can have when
/// `damaged`.
fn three_parts(damaged: bool, names: [&str; 3]) -> Vec<u8> {
    let slab = |x: f64| block([x, 0.0, 0.0], [x + 10.0, 20.0, 5.0]);
    let axis = Point::new(100.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let post = Shape::cylinder(&axis, 7.375, 5.0).unwrap();
    let parts = names.into_iter().zip([slab(0.0), post, slab(200.0)]);
    let file = together(parts.map(|(name, shape)| part(name, shape)).collect());
    let file = String::from_utf8(file).unwrap();
    assert!(file.contains("(107.375,"));
    let file = if damaged {
        file.replacen("(107.375,", "(2E11,", 1)
    } else {
        file
    };
    file.into_bytes()
}

const PARTS: [&str; 3] = ["Left", "Middle", "Right"];

/// A part saved while its file was read whole, whose `Middle` counts as damaged now.
fn saved_before(import: Option<FilePart>) -> (Part, BuiltModel) {
    let mut saved = Part::new(three_parts(false, PARTS), import);
    saved.fillet(|built| edge_at(built, [100.0, 0.0, 5.0]));
    let healthy = saved.built();
    let import = Import {
        attachment: saved.attach(three_parts(true, PARTS)),
        ..saved.import()
    };
    saved.steps.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(IMPORT),
        change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
    });
    (saved, healthy)
}

/// The ids of the bodies from left to right.
fn ids(built: &BuiltModel) -> Vec<BodyId> {
    let mut bodies: Vec<_> = built.bodies.iter().collect();
    let left = |body: &Body| body.shape.bounding_box().unwrap().0[0];
    bodies.sort_by(|a, b| left(a).total_cmp(&left(b)));
    bodies.iter().map(|body| body.id.clone()).collect()
}

fn middle() -> FilePart {
    FilePart {
        product: "Middle".into(),
        nth: 0,
        scale: Scale::default(),
    }
}

#[test]
fn a_repaired_file_gives_a_damaged_body_back_and_what_uses_its_faces_asks() {
    let (mut whole, healthy) = saved_before(None);
    let left = ids(&healthy);
    assert_eq!(ids(&whole.built()), [left[0].clone(), left[2].clone()]);
    let repaired = three_parts(false, PARTS);
    let revision = whole.compared(&repaired).unwrap();
    assert_eq!(revision.not_compared, ["Middle"]);
    let faces = whole.replace(repaired.clone());
    assert_eq!((faces.before, faces.kept, faces.after), (12, 12, 15));
    assert_eq!(ids(&whole.built()), left, "each body stays itself");
    whole.assert_asks();
    // It lasts through the next file.
    whole.replace(repaired);
    assert_eq!(ids(&whole.built()), left);
}

#[test]
fn a_step_of_the_damaged_part_alone_takes_the_repaired_one() {
    let (mut alone, healthy) = saved_before(Some(middle()));
    assert_eq!(alone.built().errors[0].error, ImportError::Numbers.into());
    let repaired = three_parts(false, PARTS);
    assert_eq!(alone.compared(&repaired).unwrap().not_compared, ["Middle"]);
    alone.replace(repaired);
    assert_eq!(ids(&alone.built()), ids(&healthy));
    alone.assert_asks();
}

#[test]
fn a_damaged_body_no_name_leads_to_comes_back_as_a_new_one() {
    for names in [["Left", "Hub", "Right"], ["Middle", "Middle", "Right"]] {
        let (mut whole, healthy) = saved_before(None);
        // The left one keeps its faces, but the names of the others say nothing.
        whole.replace(three_parts(false, names));
        let (before, after) = (ids(&healthy), ids(&whole.built()));
        assert_eq!(after.len(), 3);
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
        assert_eq!(after[1] == before[1], names[1] == "Middle", "{names:?}");
    }
}

#[test]
fn an_old_file_that_crashes_the_kernel_keeps_no_new_one_out() {
    let part = Part::new(step("Slab", slab()), None);
    let (view, import) = (part.view(), part.import());
    // As the process that reads it for the app answers.
    let old = view.attachment(import.attachment).unwrap();
    old.memo(|_| FileContents::Err(ImportError::Damaged));
    let replacement = Replacement {
        import,
        part: None,
        format: FileFormat::Step,
    };
    let new = Attachment::new(step("Slab", drilled(&slab(), 10.0, 10.0)));
    let revision = compare(&view, &replacement, &new).unwrap();
    assert_eq!(revision.not_compared, ["revision_a.step"]);
    assert_eq!((revision.faces.kept, revision.faces.after), (0, 7));
}

/// The kernel makes no solid of a block without one of its corners.
#[test]
fn an_old_part_without_a_solid_keeps_no_new_one_out() {
    let healthy = String::from_utf8(step("Slab", slab())).unwrap();
    let broken = healthy.replace("(40.,20.,5.)", "(1E400,20.,5.)");
    let mut part = Part::new(broken.into_bytes(), None);
    assert_eq!(part.built().errors[0].error, ImportError::NoSolids.into());
    let faces = part.replace(healthy.into_bytes());
    assert_eq!((faces.before, faces.kept, faces.after), (0, 0, 6));
    assert_eq!(part.assert_silent(), 6);
}

/// Two parts with the same rod in the same place, the first of them damaged when asked.
fn twins(damaged: bool) -> Vec<u8> {
    let axis = Point::new(100.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let rod = |name| part(name, Shape::cylinder(&axis, 7.375, 5.0).unwrap());
    let file = String::from_utf8(together(vec![rod("Rod"), rod("Spare")])).unwrap();
    assert!(file.contains("(107.375,"));
    let odd = if damaged { "(2E11," } else { "(107.375," };
    file.replacen("(107.375,", odd, 1).into_bytes()
}

/// Fails unless the fillet is lost and the only rod left is as its file has it.
fn assert_nothing_moved(part: &Part) {
    let built = part.built();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(FILLET)),
        "the fillet moved to the other rod: {:?}",
        built.warnings
    );
    assert_eq!(built.bodies.len(), 1);
    assert_eq!(built.shape.faces().count(), 3);
}

#[test]
fn a_pick_on_a_body_the_file_lost_does_not_move_to_another_one() {
    let mut saved = Part::new(twins(false), None);
    saved.fillet(|built| edge_at(built, [100.0, 0.0, 5.0]));
    let whole = saved.steps.clone();
    let import = Import {
        attachment: saved.attach(twins(true)),
        ..saved.import()
    };
    saved.steps.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(IMPORT),
        change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
    });
    assert_nothing_moved(&saved);
    // Nor when the damaged file came in by Replace file, which then gives the body back.
    saved.steps = whole;
    let before = ids(&saved.built());
    saved.replace(twins(true));
    assert_nothing_moved(&saved);
    saved.replace(twins(false));
    let after = ids(&saved.built());
    assert!(before.iter().all(|id| after.contains(id)));
    saved.assert_asks();
}

#[test]
fn a_pick_on_a_file_that_fails_as_a_whole_does_not_move_to_another_import() {
    let rod = |name: &str| FilePart {
        product: name.into(),
        nth: 0,
        scale: Scale::default(),
    };
    let mut saved = Part::new(twins(false), Some(rod("Rod")));
    let spare = Import {
        part: Some(rod("Spare")),
        ..saved.import()
    };
    add(&mut saved.steps, 3, ModelingOperation::Import(spare));
    saved.fillet(|built| edge_at(built, [100.0, 0.0, 5.0]));
    let import = Import {
        attachment: saved.attach(twins(true)),
        ..saved.import()
    };
    saved.steps.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(IMPORT),
        change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
    });
    assert_nothing_moved(&saved);
}

/// A part of three rods in a row, those at `broken` damaged.
fn row(broken: &[&str]) -> Vec<u8> {
    let mut rods = Compound::builder();
    for (x, radius) in [(0.0, 1.25), (20.0, 7.5), (40.0, 3.0)] {
        let axis = Point::new(x, 0.0, 0.0).plane_axis_with(&Direction::z());
        rods.add(&Shape::cylinder(&axis, radius, 5.0).unwrap());
    }
    let mut file = String::from_utf8(step("Gearbox", rods.build())).unwrap();
    for number in broken {
        assert!(file.contains(number));
        file = file.replacen(number, "(2E11,", 1);
    }
    file.into_bytes()
}

/// The names were saved as the file was replaced, before a damaged body was left out.
#[test]
fn saved_names_keep_their_bodies_when_a_body_of_the_file_is_damaged() {
    let mut saved = Part::new(row(&[]), None);
    saved.fillet(|built| edge_at(built, [40.0, 0.0, 5.0]));
    let mut again = row(&[]);
    again.push(b'\n');
    saved.replace(again);
    let healthy = ids(&saved.built());
    let import = Import {
        attachment: saved.attach(row(&["(27.5,"])),
        ..saved.import()
    };
    assert!(import.names.is_some());
    saved.steps.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(IMPORT),
        change: ModelingChange::Import(ImportChange::ReplaceFile(import)),
    });
    let built = saved.built();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(ids(&built), [healthy[0].clone(), healthy[2].clone()]);
    assert_eq!(
        built.shape.faces().count(),
        3 + 4,
        "the last one is rounded"
    );
}

#[test]
fn several_damaged_bodies_of_one_part_come_back_as_themselves() {
    let mut saved = Part::new(row(&[]), None);
    let healthy = ids(&saved.built());
    saved.replace(row(&["(27.5,", "(1.25,"]));
    assert_eq!(ids(&saved.built()), healthy[2..]);
    saved.replace(row(&[]));
    assert_eq!(ids(&saved.built()), healthy);
}
