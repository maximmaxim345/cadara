//! The bodies of an imported STEP file show the colors the file gives them, in a Part and in an
//! Assembly, until the user gives them a material (`docs/specs/materials.md` section 1, Import).

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::number::Expressions;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use materials::{of_bodies, of_occurrence, of_solids, Material, Resolved};
use model_cache::{ModelCache, PartStep, Remote};
use model_io::step_import::{add_assembly, add_document};
use modeling_module::body::BodyId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::inputs::{Halt, ProjectInputs, WalkedStep};
use modeling_module::operation::combine::Combine;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::import::{read_ahead, FileContents, FileFormat};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, SetBodyMaterial};
use modeling_module::placement::Placement;
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use occara::step::{ReadWatch, Srgb};
use project::{Attachment, ChangeBuilder, DataId, FolderPath, Project, ProjectView};
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

#[path = "../../occara/tests/common/styled.rs"]
mod styled;
use styled::Styled;

const PLATE: Srgb = [0, 160, 80];
const PIN: Srgb = [30, 60, 220];
const SECOND_PIN: Srgb = [200, 30, 30];

/// A plate and a pin placed twice, the second time in a color of its own.
fn bracket() -> Arc<Attachment> {
    let mut file = Styled::new(include_bytes!("../../occara/tests/data/bracket.step").to_vec());
    let solids = file.all("MANIFOLD_SOLID_BREP");
    let usages = file.all("NEXT_ASSEMBLY_USAGE_OCCURRENCE");
    file.color(&solids[0], PLATE);
    file.color(&solids[1], PIN);
    file.color_placed(&usages[2], &solids[1], SECOND_PIN);
    Arc::new(Attachment::new(file.text.into_bytes()))
}

fn view(project: &Project) -> Arc<ProjectView> {
    Arc::new(project.create_view(&modules::registry()).unwrap())
}

fn change(project: &mut Project, plan: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
    let view = view(project);
    let mut cb = ChangeBuilder::from(&*view);
    plan(&view, &mut cb);
    project.apply_changes(cb, &modules::registry()).unwrap();
}

fn import_part(project: &mut Project) -> DataId {
    let mut id = None;
    change(project, |view, cb| {
        let file = Path::new("bracket.step");
        id = add_document(
            view,
            cb,
            &FolderPath::Root,
            file,
            bracket(),
            FileFormat::Step,
            modeling_module::expression::LengthUnit::Millimeter,
        )
        .ok();
    });
    id.unwrap().1
}

/// The file as an Assembly, unread like in a project opened again.
fn import_assembly(project: &mut Project) -> DataId {
    let contents = bracket();
    let outline = read_ahead(&bracket(), &ReadWatch::new()).unwrap().unwrap();
    let mut id = None;
    change(project, |view, cb| {
        let file = Path::new("bracket.step");
        id = add_assembly(
            view,
            cb,
            &FolderPath::Root,
            file,
            contents,
            &outline,
            modeling_module::expression::LengthUnit::Millimeter,
        )
        .ok();
    });
    id.unwrap().1
}

fn built(project: &Project, data: DataId) -> Arc<BuiltModel> {
    let cache = ModelCache::new(modules::kinds());
    cache.built(&view(project), data).unwrap()
}

/// The color of the file each body shows, checked to be the one it looks like, and to be the
/// same for the solids of the shape, which lie in another order once a body is cut.
fn shown(project: &Project, data: DataId) -> Vec<Option<Srgb>> {
    let view = view(project);
    let model = built(project, data);
    let color = |body: &Option<Arc<Resolved>>| {
        let body = body.as_ref()?;
        let from = body.shown_file_color()?;
        assert_eq!(from.file, "bracket.step");
        assert_eq!(materials::srgb8(body.look()?.base_color), from.color);
        Some(from.color)
    };
    let bodies: Vec<_> = of_bodies(&*view, data, &model).iter().map(color).collect();
    let mut solids: Vec<_> = of_solids(&*view, data, &model).iter().map(color).collect();
    solids.sort_unstable();
    let mut sorted = bodies.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, solids);
    bodies
}

fn assign(project: &mut Project, part: DataId, id: BodyId, material: Option<Uuid>) {
    change(project, |view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let set = SetBodyMaterial { id, material };
        part.apply_persistent(ModelingTransaction::SetBodyMaterial(set), cb);
    });
}

/// Adds `operation` to `part` as step `id`.
fn add(project: &mut Project, part: DataId, id: u128, operation: ModelingOperation) {
    change(project, |view, cb| {
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let step = Create {
            id: Uuid::from_u128(id),
            before: None,
            folder: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
        };
        data.apply_persistent(ModelingTransaction::Create(step), cb);
    });
}

/// Extrudes the rectangle from `low` to `high` in the XY plane as steps `id` and `id + 1`.
fn extrude(
    project: &mut Project,
    part: DataId,
    id: u128,
    (low, high): ([f64; 2], [f64; 2]),
    (mode, extent): (ExtrudeMode, ExtrudeExtent),
) {
    let corner = |i: u128| Uuid::from_u128(id * 100 + i % 4);
    let corners = [low, [high[0], low[1]], high, [low[0], high[1]]];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..)
            .zip(corners)
            .map(|(i, [x, y])| {
                let pos = Point2D::new(x, y);
                (corner(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                let (start, end) = (corner(i), corner(i + 1));
                let line = SketchEntity::Line { start, end };
                (Uuid::from_u128(id * 100 + 10 + i), line)
            })
            .collect(),
        ..Sketch::default()
    };
    add(project, part, id, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(id),
        extent,
        picked_mode: Some(mode),
        ..Extrude::default()
    };
    add(project, part, id + 1, ModelingOperation::Extrude(extrude));
}

#[wasm_bindgen_test(unsupported = test)]
fn the_bodies_of_a_part_show_the_colors_their_file_places_them_in() {
    wasm_libc::init();
    let mut project = Project::new();
    let part = import_part(&mut project);
    let colors = [Some(PLATE), Some(PIN), Some(SECOND_PIN)];
    assert_eq!(shown(&project, part), colors);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_assembly_shows_the_same_colors_as_a_part_of_the_file() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import_assembly(&mut project);
    let colors = [Some(PLATE), Some(PIN), Some(SECOND_PIN)];
    assert_eq!(shown(&project, assembly), colors);

    let model = built(&project, assembly);
    let placed = &model.occurrences[2];
    let bodies = of_occurrence(&*view(&project), placed);
    let body = bodies[0].as_ref().unwrap();
    assert_eq!(body.shown_file_color().unwrap().color, SECOND_PIN);
    let pin = placed.data;
    assert_eq!(shown(&project, pin), [Some(PIN)], "a Part shows its own");

    let mut outer = None;
    change(&mut project, |view, cb| {
        let path = "/outer".try_into().unwrap();
        outer = Some(view.create_document::<AssemblyModule>(cb, path).primary);
    });
    let outer = outer.unwrap();
    change(&mut project, |view, cb| {
        let data = view.open_data_by_id::<AssemblyModule>(outer).unwrap();
        let instance = Instance {
            id: Uuid::from_u128(1),
            source: assembly,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement: Placement::default(),
            grounded: true,
            overrides: ParameterOverrides::default(),
            expressions: Expressions::default(),
            origin: None,
            flexible: None,
        };
        data.apply_persistent(AssemblyTransaction::AddInstance(instance), cb);
    });
    assert_eq!(shown(&project, outer), colors, "also placed in another");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_a_pattern_of_placed_parts_makes_has_the_color_of_its_placement() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import_assembly(&mut project);
    change(&mut project, |view, cb| {
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let pattern = InstancePattern {
            id: Uuid::from_u128(1),
            name: "Pattern 1".into(),
            parts: vec![data.persistent.instances()[2].id],
            kind: InstancePatternKind::Linear {
                direction: PatternAxis::world(WorldAxis::X),
                count: 2,
                spacing: 200.0,
            },
            skipped: Vec::new(),
            expressions: Expressions::default(),
        };
        data.apply_persistent(AssemblyTransaction::AddPattern(pattern), cb);
    });
    let pins = [Some(SECOND_PIN); 2];
    assert_eq!(shown(&project, assembly)[2..], pins);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_material_shows_over_the_color_of_the_file_until_it_is_taken_away() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import_assembly(&mut project);
    let pin = built(&project, assembly).occurrences[1].data;
    let id = built(&project, pin).bodies[0].id.clone();
    let steel = Uuid::from_u128(0x57ee1);
    let library = materials::library_id(&project);
    change(&mut project, |view, cb| {
        materials::plan_add(view, library, Material::new(steel, "Steel"), cb).unwrap();
    });
    assign(&mut project, pin, id.clone(), Some(steel));
    assert_eq!(shown(&project, pin), [None]);
    assert_eq!(shown(&project, assembly), [Some(PLATE), None, None]);

    assign(&mut project, pin, id, None);
    assert_eq!(shown(&project, pin), [Some(PIN)]);
    assert_eq!(
        shown(&project, assembly),
        [Some(PLATE), Some(PIN), Some(SECOND_PIN)]
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_of_an_imported_body_has_its_color() {
    wasm_libc::init();
    let mut project = Project::new();
    let part = import_part(&mut project);
    let pin = built(&project, part).bodies[1].id.clone();
    let mirror = Pattern::Mirror {
        source: PatternSource::Bodies {
            bodies: vec![pin],
            new_body: true,
        },
        plane: SketchPlane::World(Plane::XY),
    };
    add(&mut project, part, 7, ModelingOperation::Pattern(mirror));
    let colors = [Some(PLATE), Some(PIN), Some(SECOND_PIN), Some(PIN)];
    assert_eq!(shown(&project, part), colors);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_piece_cut_from_an_imported_body_has_its_color() {
    wasm_libc::init();
    let mut project = Project::new();
    let part = import_part(&mut project);
    let slot = ([19.0, -1.0], [21.0, 21.0]);
    let through = (ExtrudeMode::Subtract, ExtrudeExtent::ThroughAll);
    extrude(&mut project, part, 7, slot, through);
    let colors = [Some(PLATE), Some(PIN), Some(SECOND_PIN), Some(PLATE)];
    assert_eq!(shown(&project, part), colors);
}

#[wasm_bindgen_test(unsupported = test)]
fn joined_bodies_have_the_color_of_the_one_they_stay() {
    wasm_libc::init();
    let mut project = Project::new();
    let part = import_part(&mut project);
    let bodies = &built(&project, part).bodies;
    let combine = Combine {
        target: Some(bodies[0].id.clone()),
        tools: vec![bodies[1].id.clone()],
        ..Combine::default()
    };
    add(&mut project, part, 7, ModelingOperation::Combine(combine));
    assert_eq!(shown(&project, part), [Some(PLATE), Some(SECOND_PIN)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_placement_leaves_a_body_modeled_in_its_part_without_a_color() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import_assembly(&mut project);
    let pin = built(&project, assembly).occurrences[1].data;
    let block = ([100.0, 0.0], [110.0, 10.0]);
    let new = (ExtrudeMode::NewBody, ExtrudeExtent::Blind { depth: 5.0 });
    extrude(&mut project, pin, 7, block, new);
    let copies = Pattern::Linear {
        source: PatternSource::Bodies {
            bodies: vec![built(&project, pin).bodies[0].id.clone()],
            new_body: true,
        },
        direction: Axis::world(WorldAxis::Y),
        count: 2,
        spacing: 50.0,
        second: None,
    };
    add(&mut project, pin, 9, ModelingOperation::Pattern(copies));

    assert_eq!(shown(&project, pin), [Some(PIN), None, Some(PIN)]);
    let [first, second] = [PIN, SECOND_PIN].map(|color| [Some(color), None, Some(color)]);
    let colors = [vec![Some(PLATE)], first.to_vec(), second.to_vec()].concat();
    assert_eq!(shown(&project, assembly), colors);
}

/// A replica that never answers, with the last request sent to it.
#[derive(Debug, Default)]
struct Silent(Mutex<u64>);

impl Remote for Silent {
    fn send(&self, id: u64, _request: Vec<u8>) {
        *self.0.lock().unwrap() = id;
    }

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

    fn read(&self, _id: u64, _file: &[u8], _to_store: bool) {}

    fn compare(&self, _id: u64, _request: Vec<u8>) {}

    fn drop_read(&self, _id: u64) {}

    fn restart(&self) {}

    fn first_away(&self) -> bool {
        true
    }
}

/// Notes the steps a walk names to its project.
#[derive(Default)]
struct Walked(Mutex<Vec<WalkedStep>>);

impl ProjectInputs for Walked {
    fn walking(&self, step: WalkedStep) {
        self.0.lock().unwrap().push(step);
    }
}

/// Reading a file for its colors outside of its Import step would leave Stop and a worker that
/// ends on the file without a step to name and leave out (`docs/specs/pending-nodes.md`).
#[wasm_bindgen_test(unsupported = test)]
fn an_assembly_reads_no_file_whose_import_steps_were_stopped() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import_assembly(&mut project);
    let mut parts: Vec<_> = {
        let view = view(&project);
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let instances = data.persistent.instances().iter();
        instances.map(|instance| instance.source).collect()
    };
    parts.dedup();
    assert_eq!(parts.len(), 2, "the plate and the pin");
    // A body of its own keeps each part placed without the bodies of the file.
    for part in &parts {
        let block = ([100.0, 0.0], [110.0, 10.0]);
        let new = (ExtrudeMode::NewBody, ExtrudeExtent::Blind { depth: 5.0 });
        extrude(&mut project, *part, 7, block, new);
    }
    let view = view(&project);

    let worker = Arc::new(Silent::default());
    let cache = Arc::new(ModelCache::remote(modules::kinds(), worker.clone()));
    let _ = cache.shown_ready(&view, assembly);
    for part in &parts {
        let walked = Walked::default();
        let data = view.open_data_by_id::<ModelingModule>(*part).unwrap();
        let _ = data.persistent.build_with(&walked);
        let step = walked.0.into_inner().unwrap()[0];
        let request = *worker.0.lock().unwrap();
        cache.walking(request, Some(PartStep { part: *part, step }));
        cache.stop(assembly);
    }
    // From here on it builds in place, without the stopped steps.
    cache.abandon_remote();
    let model = cache.built(&view, assembly).unwrap();

    assert_eq!(model.occurrences.len(), 3);
    for part in parts {
        let errors = &cache.built(&view, part).unwrap().errors;
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].error, WalkError::Halted(Halt::Stopped));
    }
    let file = view.attachment(bracket().id()).unwrap();
    assert!(file.memoized::<FileContents>().is_none(), "nothing read it");
}
