//! Texts in a font read from a file of the project: the letters, a file that is missing or broken, and who looks it up.

mod common;

use common::add;
use modeling_module::inputs::{HeldFiles, NoProject, ProjectInputs};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_text::{
    BuiltInFont, SketchFont, SketchText, TextAlign, TextPlace,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::operation::Operation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::{profile_with_texts, RegionRef};
use modeling_module::ModelingModule;
use project::{
    Attachment, AttachmentId, ChangeBuilder, ModuleRegistry, Project, TrackedProjectView,
};
use sketch_text::SOURCE_SERIF_SEMIBOLD;
use std::sync::Arc;
use uuid::Uuid;

const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;
const TEXT: Uuid = Uuid::from_u128(0x7e);
const LINE: Uuid = Uuid::from_u128(0x11);

/// Fails the test when anybody asks for a file.
struct Untouched;

impl ProjectInputs for Untouched {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        panic!("{id} was looked up")
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg
}

/// A project holding `bytes`.
fn project_with(bytes: &[u8]) -> (Project, AttachmentId) {
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let id = cb.add_attachment(bytes.to_vec());
    project.apply_changes(cb, &registry()).expect("it applies");
    (project, id)
}

fn own(file: AttachmentId) -> SketchFont {
    SketchFont::File {
        file,
        name: "Brand.ttf".into(),
    }
}

fn written(font: SketchFont) -> Sketch {
    let mut sketch = Sketch::default();
    for (n, x) in [(1, 0.0), (2, 40.0)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: Uuid::from_u128(n),
            point: SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: LINE,
        entity: SketchEntity::Line {
            start: Uuid::from_u128(1),
            end: Uuid::from_u128(2),
        },
    });
    sketch.apply_change(SketchChange::SetConstruction {
        id: LINE,
        construction: true,
    });
    sketch.apply_change(SketchChange::AddEntity {
        id: TEXT,
        entity: SketchEntity::Text(Box::new(SketchText {
            on: LINE,
            content: "Ab1".into(),
            font,
            height: 8.0,
            align: TextAlign::Left,
            stands: TextPlace::OnLine,
            mirrored: false,
            turned: false,
        })),
    });
    sketch
}

/// The letters of `sketch` extruded by 1, picked where `inputs` has them.
fn raised(sketch: Sketch, inputs: &dyn ProjectInputs, all: bool) -> PersistentData {
    let regions = if all {
        RegionSelection::All
    } else {
        let profile = profile_with_texts(Uuid::from_u128(SKETCH), &sketch, inputs);
        let probe = profile.texts[0].letters.regions[0].probe;
        let region = profile.region_containing(probe).expect("a letter is there");
        let pick: RegionRef = profile.pick(region, probe);
        RegionSelection::Regions(vec![pick])
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(SKETCH),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

#[test]
fn a_font_from_a_file_builds_like_the_same_font_of_the_app() {
    let (project, id) = project_with(SOURCE_SERIF_SEMIBOLD);
    let view = project.create_view(&registry()).expect("it opens");
    let built = raised(written(own(id)), &view, false).build_with(&view);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let serif = written(SketchFont::BuiltIn(BuiltInFont::Serif));
    let expected = raised(serif, &NoProject, false).build();
    assert!(built.shape.volume() > 1.0);
    assert_eq!(
        built.shape.volume().to_bits(),
        expected.shape.volume().to_bits()
    );
}

#[test]
fn a_missing_font_fails_its_step_and_draws_no_other_letters() {
    let (project, id) = project_with(SOURCE_SERIF_SEMIBOLD);
    let view = project.create_view(&registry()).expect("it opens");
    let sketch = written(own(id));
    assert!(sketch.placed_text(TEXT, &NoProject).is_none());
    for all in [false, true] {
        let built = raised(sketch.clone(), &view, all).build();
        let errors: Vec<(Uuid, String)> = built
            .errors
            .iter()
            .map(|e| (e.step, e.error.to_string()))
            .collect();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(errors[0].0, Uuid::from_u128(SKETCH));
        let says = "The font Brand.ttf is not here yet, so Text 1 can't be drawn.";
        assert!(errors[0].1.starts_with(says), "{errors:?}");
        assert_eq!(errors[1].0, Uuid::from_u128(EXTRUDE));
        assert!(errors[1].1.contains(" failed, so "), "{errors:?}");
        let warnings: Vec<&str> = built.warnings.iter().map(|w| &*w.message).collect();
        assert_eq!(warnings, ["Step 300 has errors, so Step 400 may be wrong."]);
        assert!(built.bodies.is_empty());
    }
}

#[test]
fn a_broken_font_file_is_told_from_a_missing_one() {
    let (project, id) = project_with(b"no font at all");
    let view = project.create_view(&registry()).expect("it opens");
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(written(own(id))));
    let built = pd.build_with(&view);
    let error = built.errors[0].error.to_string();
    assert!(
        error.starts_with("The font Brand.ttf can't be read, so Text 1 can't be drawn."),
        "{error}"
    );
}

#[test]
fn a_sketch_without_an_own_font_looks_no_file_up() {
    let sketch = written(SketchFont::default());
    assert_eq!(HeldFiles::of(&sketch, &Untouched), HeldFiles::default());
    let pd = raised(sketch, &Untouched, false);
    let built = pd.build_with(&Untouched);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn a_view_node_draws_the_letters_once_their_font_arrives() {
    let reg = registry();
    let (full, id) = project_with(SOURCE_SERIF_SEMIBOLD);
    let saved = full.to_bytes(&reg).expect("it saves");
    let mut project = Project::from_bytes(&saved, &reg).expect("it loads");
    let sketch = written(own(id));

    let before = Arc::new(project.create_view(&reg).expect("it opens"));
    let (tracked, reads) = TrackedProjectView::new(Arc::clone(&before));
    let without = HeldFiles::of(&sketch, &tracked);
    assert!(sketch.placed_text(TEXT, &without).is_none());
    let reads = reads.freeze();

    project
        .insert_attachment(id, SOURCE_SERIF_SEMIBOLD.to_vec())
        .expect("the log names it");
    let after = project.create_view(&reg).expect("it opens");
    assert!(
        !reads.is_cache_valid(&before, &after),
        "the node runs again"
    );
    let with = HeldFiles::of(&sketch, &after);
    assert_ne!(without, with, "what reads its output runs again too");
    assert!(sketch.placed_text(TEXT, &with).is_some());
}

#[test]
fn a_view_node_with_an_own_font_rests_while_nothing_it_reads_changes() {
    let reg = registry();
    let (mut project, id) = project_with(SOURCE_SERIF_SEMIBOLD);
    let sketch = written(own(id));
    let before = Arc::new(project.create_view(&reg).expect("it opens"));
    let (tracked, reads) = TrackedProjectView::new(Arc::clone(&before));
    let first = HeldFiles::of(&sketch, &tracked);
    let reads = reads.freeze();

    // Another file, and with it a new view of the project.
    let mut cb = ChangeBuilder::from(&project);
    cb.add_attachment(b"another".to_vec());
    project.apply_changes(cb, &reg).expect("it applies");
    let after = project.create_view(&reg).expect("it opens");
    assert!(reads.is_cache_valid(&before, &after), "the node rests");
    assert_eq!(first, HeldFiles::of(&sketch, &after));
}
