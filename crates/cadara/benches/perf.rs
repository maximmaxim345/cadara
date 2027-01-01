//! Times what a user waits for on the workloads 0.1 promises: rebuilds of
//! saved parts, hover, clicks, box selection and orbiting through the real
//! viewport pipeline in a 1440 x 900 view, sketches of 50 to 300 curves,
//! part drags in assemblies and logs of 1,000 and 10,000 entries.
//!
//! `cargo bench -p cadara --bench perf -- [filter] [extra.cadara ...]` prints
//! the median, the 90th percentile and the slowest sample of each case whose
//! name contains `filter`. Extra `.cadara` files join the saved parts.
//! With `PERF_WRITE=<folder>` the generated parts, sketches and assemblies
//! are also written there as `.cadara` files the app opens.
//! Rendering on the GPU and the app's own update after a view change are not
//! part of these numbers.

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointKind, JointLimits, Snap};
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::{DraftItem, SessionChange as AssemblySessionChange};
use assembly_module::AssemblyModule;
use iced::widget::shader::Program;
use iced::{keyboard, mouse, Point, Rectangle};
use merge_review::Session;
use model_cache::ModelCache;
use model_mesh::mesh_cache::MeshCache;
use model_mesh::mesh_cache::SharedModel;
use model_mesh::rich_mesh::rich_mesh;
use modeling_module::expression::Parameter;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_solve::{
    classify_typed, sketch_definition, solve_sketch, typed_moves,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Rollback, SessionChange, SketchTool};
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use module::DataSection;
use project::{
    BranchId, ChangeBuilder, DataId, LogEntry, ModuleRegistry, Project, ProjectView, UserId,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::{archive_project, deserialize_project, serialize_project, unarchive_project};
use uuid::Uuid;

const VIEW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1440.0,
    height: 900.0,
};

fn main() {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let (files, filters): (Vec<String>, Vec<String>) =
        args.into_iter().partition(|a| a.ends_with(".cadara"));
    let filter = filters.first().cloned().unwrap_or_default();
    let mut table = Table::default();
    let baselines = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/baselines");
    let mut parts: Vec<(String, Loaded)> = ["Drybox", "Drybox-1"]
        .iter()
        .map(|name| {
            let path = baselines.join(format!("{name}.cadara"));
            ((*name).to_string(), load(&path))
        })
        .chain(files.iter().map(|file| {
            let path = PathBuf::from(file);
            let name = path
                .file_stem()
                .map_or_else(|| file.clone(), |stem| stem.to_string_lossy().into_owned());
            (name, load(&path))
        }))
        .collect();
    parts.push(("holes".to_string(), hole_plate()));
    for name in ["Riser", "Reach"] {
        if wanted(&filter, &format!("view {name}")) {
            let example = opened(cadara_lib::example::PROJECT_LOG);
            let data = example
                .view
                .documents()
                .find(|document| document.name() == name)
                .expect("the example holds the assembly")
                .primary();
            picking(&mut table, name, &example, data);
        }
    }
    if wanted(&filter, "view hundred dry boxes") {
        let hundred = hundred_instances(load(&baselines.join("Drybox.cadara")));
        let data = assembly_of(&hundred.view).expect("the assembly was just made");
        picking(&mut table, "hundred dry boxes", &hundred, data);
    }
    for (name, loaded) in &parts {
        let Some(data) = first_part(&loaded.view) else {
            continue;
        };
        if wanted(&filter, &format!("rebuild {name}")) {
            rebuild(&mut table, name, loaded, data);
        }
        if wanted(&filter, &format!("view {name}")) {
            picking(&mut table, name, loaded, data);
        }
        if name == "holes" && wanted(&filter, "sketch over holes") {
            sketch_over_holes(&mut table, loaded, data);
        }
    }
    for kind in [
        SketchKind::Rectangles,
        SketchKind::Outline,
        SketchKind::Circles,
    ] {
        for curves in [50, 100, 200, 300] {
            let name = format!("sketch {} {curves}", kind.name());
            if wanted(&filter, &name) {
                sketch_case(&mut table, &name, kind, curves);
            }
        }
    }
    for curves in [50, 200, 500] {
        for (kind, label) in [
            (SketchKind::Rectangles, "rectangles"),
            (SketchKind::Circles, "circles"),
        ] {
            let name = format!("four shown sketches {label} {curves}");
            if wanted(&filter, &name) {
                shown_sketches(&mut table, &name, kind, curves);
            }
        }
    }
    let tester_b = load(&baselines.join("tester-b.cadara"));
    if wanted(&filter, "assembly hinge") {
        assembly_drags(&mut table, "assembly hinge", &tester_b);
    }
    if wanted(&filter, "assembly four dry boxes") {
        let drybox = load(&baselines.join("Drybox.cadara"));
        let four = four_dry_boxes(drybox);
        assembly_drags(&mut table, "assembly four dry boxes", &four);
    }
    if wanted(&filter, "assembly twenty dry boxes") {
        let drybox = load(&baselines.join("Drybox.cadara"));
        let twenty = twenty_instances(drybox);
        assembly_drags(&mut table, "assembly twenty dry boxes", &twenty);
    }
    if wanted(&filter, "assembly twenty parts") {
        assembly_drags(
            &mut table,
            "assembly twenty parts",
            &placed_plates(20, false),
        );
    }
    if wanted(&filter, "assembly two hundred parts") {
        let name = "assembly two hundred parts";
        assembly_drag(&mut table, name, &placed_plates(200, false), Motion::Free);
        let name = "assembly two hundred parts, all moving";
        assembly_drag(&mut table, name, &placed_plates(200, true), Motion::Turn);
    }
    if wanted(&filter, "assembly hundred copies") {
        let copies = hundred_copies();
        assembly_drags(&mut table, "assembly hundred copies", &copies);
    }
    for file in &files {
        let path = PathBuf::from(file);
        let name = format!(
            "assembly {}",
            path.file_stem()
                .map_or_else(|| file.clone(), |s| s.to_string_lossy().into_owned())
        );
        if wanted(&filter, &name) {
            assembly_drags(&mut table, &name, &load(&path));
        }
    }
    for entries in [1_000, 10_000] {
        if wanted(&filter, &format!("log one writer {entries}")) {
            one_writer(&mut table, entries);
        }
        for behind in [0, 1] {
            let name = format!("log two writers {entries} behind {behind}");
            if wanted(&filter, &name) {
                let first = renamed_parameter();
                two_writers(&mut table, &name, &first, long_session, entries, behind);
            }
        }
    }
    let name = "log two writers 10000 one drawing";
    if wanted(&filter, name) {
        two_writers(&mut table, name, &renamed_parameter(), one_draws, 10_000, 1);
    }
    for entries in [2_500, 5_000, 10_000] {
        let name = format!("log two writers {entries} undone apart");
        if wanted(&filter, &name) {
            undone_apart(&mut table, &name, entries);
        }
    }
    let name = "log two writers 5000 on 200 parameters";
    if wanted(&filter, name) {
        two_writers(
            &mut table,
            name,
            &many_parameters(),
            set_one_of_many,
            5_000,
            1,
        );
    }
    for changes in [20, 200] {
        let name = format!("merge review {changes} changes");
        if wanted(&filter, &name) {
            merge_review(&mut table, &name, changes);
        }
    }
    table.print();
}

fn wanted(filter: &str, name: &str) -> bool {
    name.contains(filter)
}

#[derive(Default)]
struct Table {
    rows: Vec<(String, Vec<Duration>)>,
}

impl Table {
    fn add(&mut self, name: impl Into<String>, mut samples: Vec<Duration>) {
        let name = name.into();
        samples.sort();
        let Some([median, p90, max]) = percentiles(&samples) else {
            eprintln!("{name}: no samples");
            return;
        };
        eprintln!(
            "{name:<48} n {:>4}  median {median:>9.3} ms  p90 {p90:>9.3} ms  max {max:>9.3} ms",
            samples.len(),
        );
        self.rows.push((name, samples));
    }

    fn print(&self) {
        println!("| Case | Samples | Median ms | p90 ms | Max ms |");
        println!("|---|---|---|---|---|");
        for (name, samples) in &self.rows {
            let [median, p90, max] =
                percentiles(samples).expect("only cases with samples are kept");
            println!(
                "| {name} | {} | {median:.2} | {p90:.2} | {max:.2} |",
                samples.len()
            );
        }
    }
}

/// The median, 90th percentile and largest of sorted `samples`, in milliseconds.
fn percentiles(samples: &[Duration]) -> Option<[f64; 3]> {
    let last = samples.len().checked_sub(1)?;
    Some([0.5, 0.9, 1.0].map(|q| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let index = (last as f64 * q).round() as usize;
        samples[index].as_secs_f64() * 1e3
    }))
}

fn time<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let out = f();
    (out, start.elapsed())
}

struct Loaded {
    project: Project,
    view: Arc<ProjectView>,
}

/// Writes `project` as `<name>.cadara` into the folder `PERF_WRITE` names, if any.
fn write(name: &str, project: &Project) {
    let Some(folder) = std::env::var_os("PERF_WRITE") else {
        return;
    };
    let log = serialize_project(project, &modules::registry()).expect("a project serializes");
    let archive = archive_project(&log, []).expect("a project archives");
    let path = PathBuf::from(folder).join(format!("{name}.cadara"));
    std::fs::write(&path, archive).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn load(path: &Path) -> Loaded {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    opened(
        &unarchive_project(&bytes)
            .expect("the file unarchives")
            .project_file,
    )
}

/// The project of a log.
fn opened(log: &[u8]) -> Loaded {
    let reg = modules::registry();
    let project = deserialize_project(log, &reg).expect("the project loads");
    let view = Arc::new(project.create_view(&reg).expect("the project replays"));
    Loaded { project, view }
}

/// The part with the most steps.
fn first_part(view: &ProjectView) -> Option<DataId> {
    view.documents()
        .flat_map(|d| d.data().to_vec())
        .filter_map(|data| {
            let part = view.open_data_by_id::<ModelingModule>(data)?;
            Some((part.persistent.steps().len(), data))
        })
        .max_by_key(|(steps, _)| *steps)
        .map(|(_, data)| data)
}

fn persistent(view: &ProjectView, data: DataId) -> PersistentData {
    view.open_data_by_id::<ModelingModule>(data)
        .expect("the data is a part")
        .persistent
        .clone()
}

/// A 200 mm plate with a 10 x 10 grid of holes, its corners and hole rims filleted.
fn hole_plate() -> Loaded {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let mut doc =
        view.create_document::<ModelingModule>(&mut cb, "/holes".try_into().expect("a path"));
    let mut data = doc.primary_data::<ModelingModule>();
    let mut sketch = Builder::default();
    let corners = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)];
    let points = corners.map(|(x, y)| sketch.point(x, y));
    for i in 0..4 {
        sketch.line(points[i], points[(i + 1) % 4]);
    }
    let mut holes = Builder::default();
    for i in 0..10 {
        for j in 0..10 {
            let center = holes.point(
                f64::from(i).mul_add(18.0, 19.0),
                f64::from(j).mul_add(18.0, 19.0),
            );
            holes.circle(center, 4.0);
        }
    }
    let mut pd = PersistentData::default();
    let steps: Vec<(u128, &str, ModelingOperation)> = vec![
        (1, "Sketch 1", ModelingOperation::Sketch(sketch.sketch)),
        (
            2,
            "Extrude 1",
            ModelingOperation::Extrude(extrude(
                1,
                ExtrudeExtent::Blind { depth: 10.0 },
                ExtrudeMode::Add,
            )),
        ),
        (3, "Sketch 2", ModelingOperation::Sketch(holes.sketch)),
        (
            4,
            "Extrude 2",
            ModelingOperation::Extrude(extrude(
                3,
                ExtrudeExtent::Symmetric { depth: 30.0 },
                ExtrudeMode::Subtract,
            )),
        ),
    ];
    for (id, name, operation) in steps {
        let create = create(id, name, operation);
        pd.apply(create.clone());
        data.apply_persistent(create);
    }
    let built = pd.build();
    let reference = |edge: &occara::shape::Shape| {
        built
            .names
            .reference(edge, &built.shape)
            .expect("a built edge has a name")
    };
    let mut corners = Vec::new();
    let mut rims = Vec::new();
    for edge in built
        .shape
        .edges()
        .map(|e| occara::shape::Shape::from_edge(&e))
    {
        let Some((min, max)) = edge.bounding_box() else {
            continue;
        };
        let vertical = (max[2] - min[2] - 10.0).abs() < 1e-3;
        let top = (min[2] - 10.0).abs() < 1e-3 && (max[2] - 10.0).abs() < 1e-3;
        let span = (max[0] - min[0]).max(max[1] - min[1]);
        let on_outline = |v: f64| v.abs() < 1e-3 || (v - 200.0).abs() < 1e-3;
        if vertical
            && (max[0] - min[0]) < 1e-3
            && (max[1] - min[1]) < 1e-3
            && on_outline(min[0])
            && on_outline(min[1])
        {
            corners.push(reference(&edge));
        } else if top && (span - 8.0).abs() < 1e-2 {
            rims.push(reference(&edge));
        }
    }
    for (id, name, edges, radius) in [(5, "Fillet 1", corners, 5.0), (6, "Fillet 2", rims, 1.0)] {
        let create = create(
            id,
            name,
            ModelingOperation::Fillet(Fillet::new(radius, FilletTarget::Edges(edges))),
        );
        pd.apply(create.clone());
        data.apply_persistent(create);
    }
    project.apply_changes(cb, &reg).expect("the plate applies");
    let view = Arc::new(project.create_view(&reg).expect("the plate replays"));
    write("holes", &project);
    Loaded { project, view }
}

/// Hovers Line beside every hole rim in a sketch under the plate, where model snaps lie in reach.
fn sketch_over_holes(table: &mut Table, loaded: &Loaded, data: DataId) {
    let reg = modules::registry();
    let mut scene = Scene::new(clone_project(&loaded.project, &reg), data);
    scene.commit(|view, cb| {
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .expect("a part");
        part.apply_persistent(
            create(7, "Sketch 3", ModelingOperation::Sketch(Sketch::default())),
            cb,
        );
    });
    scene.commit(|view, cb| {
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .expect("a part");
        part.apply_session(SessionChange::EnterSketch(Uuid::from_u128(7)), cb);
        part.apply_session(SessionChange::SetTool(SketchTool::Line), cb);
    });
    scene.redraw();
    scene.with_state(ModelingViewportState::look_at_sketch);
    scene.redraw();
    let camera = scene.state().view.camera.clone();
    let points: Vec<Point> = (0..10)
        .flat_map(|i| (0..10).map(move |j| (i, j)))
        .filter_map(|(i, j)| {
            let x = f64::from(i).mul_add(18.0, 23.5);
            let y = f64::from(j).mul_add(18.0, 19.0);
            camera.world_to_screen([x, y, 0.0], VIEW)
        })
        .collect();
    let hover: Vec<Duration> = points.iter().map(|p| scene.moved(*p)).collect();
    let snapping = points
        .iter()
        .filter(|p| {
            scene.moved(**p);
            !scene.state().tools.tool_state.model.0.is_empty()
        })
        .count();
    eprintln!(
        "sketch over holes: {snapping} of {} hover points near model snaps",
        points.len()
    );
    table.add("sketch over holes: line hover", hover);
}

fn create(id: u128, name: &str, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: name.to_string(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    })
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> Extrude {
    Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    }
}

fn rebuild(table: &mut Table, name: &str, loaded: &Loaded, data: DataId) {
    let pd = persistent(&loaded.view, data);
    let view = &loaded.view;
    let full: Vec<Duration> = (0..5)
        .map(|_| time(|| pd.build_until_with(Rollback::End, view.as_ref())).1)
        .collect();
    table.add(format!("rebuild {name}: full walk"), full);
    let model = Arc::new(pd.build_until_with(Rollback::End, view.as_ref()));
    let meshes: Vec<Duration> = (0..5)
        .map(|_| {
            let cache = MeshCache::default();
            time(|| cache.mesh(&SharedModel(Arc::clone(&model), true))).1
        })
        .collect();
    table.add(format!("rebuild {name}: mesh"), meshes);
    let mut previous = Duration::ZERO;
    let mut steps: Vec<(String, Duration)> = Vec::new();
    for step in pd.steps() {
        let (_, took) = time(|| pd.build_until_with(Rollback::After(step.id), view.as_ref()));
        steps.push((step.name.clone(), took.saturating_sub(previous)));
        previous = took;
    }
    steps.sort_by_key(|step| std::cmp::Reverse(step.1));
    let slowest: Vec<String> = steps
        .iter()
        .take(4)
        .map(|(step, took)| format!("{step} {:.0} ms", took.as_secs_f64() * 1e3))
        .collect();
    eprintln!("rebuild {name}: slowest steps {}", slowest.join(", "));
    if let Some(edit) = early_edit(&pd) {
        let reg = modules::registry();
        let mut project = clone_project(&loaded.project, &reg);
        let samples: Vec<Duration> = (0..5)
            .map(|round| {
                let change = edit.at(round);
                let cache = ModelCache::new(modules::kinds());
                let (view, commit) = time(|| {
                    let view = project.create_view(&reg).expect("the project replays");
                    let mut cb = ChangeBuilder::from(&view);
                    let part = view
                        .open_data_by_id::<ModelingModule>(data)
                        .expect("a part");
                    for transaction in &change {
                        part.apply_persistent(transaction.clone(), &mut cb);
                    }
                    project.apply_changes(cb, &reg).expect("the edit applies");
                    Arc::new(project.create_view(&reg).expect("the edit replays"))
                });
                let (shown, build) = time(|| cache.shown(&view, data).expect("the part shows"));
                let (_, mesh) = time(|| {
                    cache
                        .attached::<MeshCache>()
                        .mesh(&SharedModel(Arc::clone(shown.model()), true))
                });
                if round == 0 {
                    eprintln!(
                        "rebuild {name}: {} commit {:.1} ms, build {:.1} ms, mesh {:.1} ms",
                        edit.label,
                        commit.as_secs_f64() * 1e3,
                        build.as_secs_f64() * 1e3,
                        mesh.as_secs_f64() * 1e3
                    );
                }
                commit + build + mesh
            })
            .collect();
        table.add(format!("rebuild {name}: {}", edit.label), samples);
    }
}

/// The project's log in a fresh project, so edits leave the loaded one as it was.
fn clone_project(project: &Project, reg: &ModuleRegistry) -> Project {
    let bytes = project.to_bytes(reg).expect("a loaded project serializes");
    Project::from_bytes(&bytes, reg).expect("a serialized project loads")
}

struct EarlyEdit {
    label: String,
    step: Uuid,
    kind: EditKind,
}

enum EditKind {
    /// A dimension of the first sketch, with the sketch to solve it in.
    Dimension(Box<Sketch>, Uuid, f64),
    Depth(Extrude, f64),
}

impl EarlyEdit {
    /// The transactions of a slightly different value each round, as a typed value commits them.
    fn at(&self, round: u32) -> Vec<ModelingTransaction> {
        let factor = 1.0 + 0.01 * f64::from(round + 1);
        match &self.kind {
            EditKind::Dimension(sketch, id, value) => {
                let set = SketchChange::SetConstraintValue {
                    id: *id,
                    value: value * factor,
                };
                let mut solving = sketch.clone();
                solving.apply_change(set.clone());
                std::iter::once(set)
                    .chain(typed_moves(&solving))
                    .map(|change| ModelingTransaction::Edit {
                        step_id: self.step,
                        change: ModelingChange::Sketch(change),
                    })
                    .collect()
            }
            EditKind::Depth(extrude, depth) => {
                let mut extrude = extrude.clone();
                extrude.extent = ExtrudeExtent::Blind {
                    depth: depth * factor,
                };
                vec![ModelingTransaction::Edit {
                    step_id: self.step,
                    change: ModelingChange::Extrude(
                        modeling_module::operation::extrude::ExtrudeChange::SetExtent(
                            extrude.extent,
                        ),
                    ),
                }]
            }
        }
    }
}

/// A dimension of the first sketch holding one, else the depth of the first blind extrude.
fn early_edit(pd: &PersistentData) -> Option<EarlyEdit> {
    pd.steps()
        .iter()
        .find_map(|step| {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                return None;
            };
            sketch.constraints.iter().find_map(|(id, c)| {
                let value = match c {
                    SketchConstraint::Distance { value, .. }
                    | SketchConstraint::Radius { value, .. } => *value,
                    _ => return None,
                };
                (!sketch.driven.contains(id)).then(|| EarlyEdit {
                    label: format!("edit a dimension of {}", step.name),
                    step: step.id,
                    kind: EditKind::Dimension(Box::new(sketch.clone()), *id, value),
                })
            })
        })
        .or_else(|| {
            pd.steps().iter().find_map(|step| match &step.operation {
                ModelingOperation::Extrude(e) => match e.extent {
                    ExtrudeExtent::Blind { depth } => Some(EarlyEdit {
                        label: format!("edit the depth of {}", step.name),
                        step: step.id,
                        kind: EditKind::Depth(e.clone(), depth),
                    }),
                    _ => None,
                },
                _ => None,
            })
        })
}

/// A viewport of one data as a tab shows it, fed events as iced feeds the shader widget.
struct Scene {
    reg: ModuleRegistry,
    project: Project,
    viewport: viewport::Viewport,
    models: Arc<ModelCache>,
}

impl Scene {
    fn new(project: Project, data: DataId) -> Self {
        let reg = modules::registry();
        let view = Arc::new(project.create_view(&reg).expect("the project replays"));
        let cache = Arc::new(ModelCache::new(modules::kinds()));
        let mut viewport = viewport::Viewport::new(view);
        viewport
            .pipeline
            .add_dynamic_plugin(
                viewport::DynamicViewportPlugin::new(
                    ModelingViewportPlugin {
                        data_uuid: data,
                        cache: SharedCache(Arc::clone(&cache)),
                        embedding: workspace::Embedding::default(),
                    }
                    .into(),
                )
                .expect("the modeling plugin is a viewport plugin"),
            )
            .expect("a fresh pipeline takes one plugin");
        let scene = Self {
            reg,
            project,
            viewport,
            models: cache,
        };
        scene.redraw();
        scene
    }

    fn feed(&self, event: iced::Event, cursor: Point) -> Duration {
        let program = self.viewport.program(());
        time(|| {
            program.update(&mut (), &event, VIEW, mouse::Cursor::Available(cursor));
        })
        .1
    }

    fn redraw(&self) -> Duration {
        self.feed(
            iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
            Point::new(-10.0, -10.0),
        )
    }

    fn moved(&self, at: Point) -> Duration {
        self.feed(
            iced::Event::Mouse(mouse::Event::CursorMoved { position: at }),
            at,
        )
    }

    fn button(&self, button: mouse::Button, pressed: bool, at: Point) -> Duration {
        let event = if pressed {
            mouse::Event::ButtonPressed(button)
        } else {
            mouse::Event::ButtonReleased(button)
        };
        self.feed(iced::Event::Mouse(event), at)
    }

    fn modifiers(&self, modifiers: keyboard::Modifiers) {
        self.feed(
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
            Point::new(-10.0, -10.0),
        );
    }

    fn state(&self) -> Arc<ModelingViewportState> {
        self.viewport
            .state
            .plugin_state()
            .expect("the plugin state exists after the first event")
    }

    fn with_state(&self, f: impl FnOnce(&mut ModelingViewportState)) {
        self.viewport.state.with_plugin_state_mut(f);
    }

    /// Applies what `record` plans as the app commits it, and hands the new view to the viewport.
    fn commit(&mut self, record: impl FnOnce(&ProjectView, &mut ChangeBuilder)) -> Duration {
        let (view, took) = time(|| {
            let view = self.viewport.project_view.clone();
            let mut cb = ChangeBuilder::from(view.as_ref());
            record(&view, &mut cb);
            self.project
                .apply_changes(cb, &self.reg)
                .expect("the change applies");
            Arc::new(
                self.project
                    .create_view(&self.reg)
                    .expect("the change replays"),
            )
        });
        self.viewport.update(view);
        took
    }

    fn fit(&self) {
        self.redraw();
        self.with_state(ModelingViewportState::fit_all);
        self.redraw();
    }

    /// Screen points over the model's box on screen, `columns` by `rows`.
    fn grid(&self, columns: u16, rows: u16) -> Vec<Point> {
        let state = self.state();
        let Some((min, max)) = state.view.scene_bounds else {
            return Vec::new();
        };
        let corners: Vec<glam::Vec3> = (0..8)
            .map(|i| {
                glam::Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect();
        let Some(screen) = state.view.camera.screen_box(&corners, VIEW) else {
            return Vec::new();
        };
        let mut points = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                points.push(Point::new(
                    screen.x + screen.width * (f32::from(column) + 0.5) / f32::from(columns),
                    screen.y + screen.height * (f32::from(row) + 0.5) / f32::from(rows),
                ));
            }
        }
        points
    }
}

fn picking(table: &mut Table, name: &str, loaded: &Loaded, data: DataId) {
    let shown = ModelCache::new(modules::kinds())
        .shown(&loaded.view, data)
        .expect("the data builds");
    let (meshed, indexed) = (0..9)
        .map(|_| {
            let (mesh, meshed) = time(|| rich_mesh(shown.model()));
            let (_, indexed) = time(|| mesh.pick_index().triangle_count());
            (meshed, indexed)
        })
        .unzip();
    table.add(format!("view {name}: mesh of a built model"), meshed);
    table.add(format!("view {name}: pick index of a mesh"), indexed);
    let reg = modules::registry();
    let scene = Scene::new(clone_project(&loaded.project, &reg), data);
    let (_, first) = time(|| scene.fit());
    eprintln!(
        "view {name}: first frames (build, mesh, fit) {:.1} ms",
        first.as_secs_f64() * 1e3
    );
    let points = scene.grid(24, 15);
    let hover: Vec<Duration> = points.iter().map(|p| scene.moved(*p)).collect();
    let hovered = points
        .iter()
        .filter(|p| {
            scene.moved(**p);
            scene.state().view.hovered.is_some()
        })
        .count();
    eprintln!(
        "view {name}: {hovered} of {} hover points over the part",
        points.len()
    );
    table.add(format!("view {name}: hover"), hover);
    // A frame's worth of a 1000 Hz mouse while the app was busy for a fifth of a second.
    let bursts: Vec<Duration> = points
        .chunks(8)
        .map(|to| {
            let end = to[to.len() - 1];
            (0..200_u16)
                .map(|step| {
                    let position = Point::new(
                        end.x - f32::from(199 - step),
                        end.y - f32::from(199 - step) / 2.0,
                    );
                    // iced gives every event of a batch the pointer's last position.
                    scene.feed(
                        iced::Event::Mouse(mouse::Event::CursorMoved { position }),
                        end,
                    )
                })
                .sum()
        })
        .collect();
    table.add(format!("view {name}: 200 moves in one batch"), bursts);
    let clicks: Vec<Duration> = points
        .iter()
        .step_by(7)
        .map(|p| {
            scene.moved(*p)
                + scene.button(mouse::Button::Left, true, *p)
                + scene.button(mouse::Button::Left, false, *p)
        })
        .collect();
    table.add(format!("view {name}: click"), clicks);
    scene.with_state(|s| s.view.selected.clear());
    scene.redraw();
    let mut boxes = Vec::new();
    let mut releases = Vec::new();
    for round in 0..3u8 {
        let from = Point::new(12.0, 12.0 + f32::from(round));
        scene.modifiers(keyboard::Modifiers::COMMAND);
        scene.moved(from);
        scene.button(mouse::Button::Left, true, from);
        for step in 1..=30u16 {
            let t = f32::from(step) / 30.0;
            let at = Point::new(12.0 + t * 1400.0, 12.0 + t * 870.0);
            boxes.push(scene.moved(at));
        }
        let end = Point::new(1412.0, 882.0);
        releases.push(scene.button(mouse::Button::Left, false, end));
        scene.modifiers(keyboard::Modifiers::empty());
    }
    let selected = scene.state().view.selected.len();
    eprintln!("view {name}: box selection took {selected} picks");
    table.add(format!("view {name}: box select frame"), boxes);
    table.add(format!("view {name}: box select release"), releases);
    let center = Point::new(720.0, 450.0);
    let mut orbit = Vec::new();
    for round in 0..3 {
        scene.moved(center);
        scene.button(mouse::Button::Right, true, center);
        for step in 1..=40u16 {
            let at = Point::new(
                720.0 + f32::from(step) * 6.0,
                450.0 + f32::from(step) * 2.0 * if round % 2 == 0 { 1.0 } else { -1.0 },
            );
            orbit.push(scene.moved(at) + scene.redraw());
        }
        scene.button(mouse::Button::Right, false, Point::new(960.0, 450.0));
    }
    table.add(format!("view {name}: orbit frame"), orbit);
    let mut zooms = Vec::new();
    for at in points.iter().step_by(9) {
        scene.moved(*at);
        for lines in [1.0, 1.0, -1.0, -1.0] {
            let delta = mouse::ScrollDelta::Lines { x: 0.0, y: lines };
            zooms.push(scene.feed(
                iced::Event::Mouse(mouse::Event::WheelScrolled { delta }),
                *at,
            ));
        }
    }
    table.add(format!("view {name}: scroll zoom"), zooms);
}

/// Sketches built in place, with their geometry already where the constraints put it.
#[derive(Default)]
struct Builder {
    sketch: Sketch,
    next: u128,
}

impl Builder {
    fn id(&mut self) -> Uuid {
        self.next += 1;
        Uuid::from_u128(0x5000_0000 + self.next)
    }

    fn point(&mut self, x: f64, y: f64) -> Uuid {
        let id = self.id();
        self.sketch.points.push((
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
        id
    }

    fn line(&mut self, start: Uuid, end: Uuid) -> Uuid {
        let id = self.id();
        self.sketch
            .entities
            .push((id, SketchEntity::Line { start, end }));
        id
    }

    fn circle(&mut self, center: Uuid, radius: f64) -> Uuid {
        let id = self.id();
        self.sketch
            .entities
            .push((id, SketchEntity::Circle { center, radius }));
        id
    }

    fn arc(&mut self, center: Uuid, start: Uuid, end: Uuid) -> Uuid {
        let id = self.id();
        self.sketch
            .entities
            .push((id, SketchEntity::Arc { center, start, end }));
        id
    }

    fn constrain(&mut self, constraint: SketchConstraint) -> Uuid {
        let id = self.id();
        self.sketch.constraints.push((id, constraint));
        id
    }
}

#[derive(Clone, Copy)]
enum SketchKind {
    /// A grid of rectangles, each with its width and height dimensioned.
    Rectangles,
    /// One closed star outline of lines and tangent arcs, like a gear.
    Outline,
    /// A grid of circles of one radius, spaced by dimensions.
    Circles,
}

impl SketchKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Rectangles => "rectangles",
            Self::Outline => "outline",
            Self::Circles => "circles",
        }
    }
}

/// A sketch of about `curves` curves, a point to drag, a dimension to type and a contradicting constraint.
struct Generated {
    sketch: Sketch,
    drag: Uuid,
    dimension: (Uuid, f64),
    contradiction: SketchConstraint,
}

#[allow(clippy::too_many_lines)]
fn generate(kind: SketchKind, curves: u32) -> Generated {
    let mut b = Builder::default();
    match kind {
        SketchKind::Rectangles => {
            let count = curves / 4;
            let columns = f64::from(count).sqrt().ceil() as u32;
            let mut middle = None;
            let mut first = None;
            for k in 0..count {
                let (x, y) = (f64::from(k % columns) * 12.0, f64::from(k / columns) * 9.0);
                let p = [(x, y), (x + 8.0, y), (x + 8.0, y + 5.0), (x, y + 5.0)]
                    .map(|(x, y)| b.point(x, y));
                let l = [0, 1, 2, 3].map(|i| b.line(p[i], p[(i + 1) % 4]));
                b.constrain(SketchConstraint::Horizontal { line: l[0] });
                b.constrain(SketchConstraint::Horizontal { line: l[2] });
                b.constrain(SketchConstraint::Vertical { line: l[1] });
                b.constrain(SketchConstraint::Vertical { line: l[3] });
                let width = b.constrain(SketchConstraint::Distance {
                    a: p[0],
                    b: p[1],
                    value: 8.0,
                    axis: DistanceAxis::Horizontal,
                });
                b.constrain(SketchConstraint::Distance {
                    a: p[1],
                    b: p[2],
                    value: 5.0,
                    axis: DistanceAxis::Vertical,
                });
                if k == count / 2 {
                    middle = Some((p[2], width));
                }
                if k == 0 {
                    first = Some((p[0], p[2]));
                }
            }
            let (drag, width) = middle.expect("a sketch has a middle rectangle");
            let (a, c) = first.expect("a sketch has a first rectangle");
            Generated {
                sketch: b.sketch,
                drag,
                dimension: (width, 8.0),
                contradiction: SketchConstraint::Distance {
                    a,
                    b: c,
                    value: 10.0,
                    axis: DistanceAxis::Aligned,
                },
            }
        }
        SketchKind::Outline => {
            let teeth = curves / 4;
            let corners = 2 * teeth;
            let outer = 1.6f64.mul_add(f64::from(teeth), 20.0);
            let inner = outer - 8.0;
            let radius = 1.0;
            let vertex = |k: u32| {
                let angle = std::f64::consts::PI * f64::from(k) / f64::from(teeth);
                let r = if k.is_multiple_of(2) { outer } else { inner };
                (r * angle.cos(), r * angle.sin())
            };
            let mut ends = Vec::new();
            let mut arcs = Vec::new();
            for k in 0..corners {
                let v = vertex(k);
                let prev = vertex((k + corners - 1) % corners);
                let next = vertex((k + 1) % corners);
                let unit = |a: (f64, f64), b: (f64, f64)| {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let len = dx.hypot(dy);
                    (dx / len, dy / len)
                };
                let d1 = unit(prev, v);
                let d2 = unit(v, next);
                let turn = d1.0.mul_add(d2.1, -(d1.1 * d2.0));
                let cos = (-d1.0).mul_add(d2.0, -(d1.1 * d2.1));
                let half = cos.clamp(-1.0, 1.0).acos() / 2.0;
                let t = radius / half.tan();
                let t1 = b.point(d1.0.mul_add(-t, v.0), d1.1.mul_add(-t, v.1));
                let t2 = b.point(d2.0.mul_add(t, v.0), d2.1.mul_add(t, v.1));
                let bis = unit((0.0, 0.0), (d2.0 - d1.0, d2.1 - d1.1));
                let reach = radius / half.sin();
                let center = b.point(bis.0.mul_add(reach, v.0), bis.1.mul_add(reach, v.1));
                let arc = if turn > 0.0 {
                    b.arc(center, t1, t2)
                } else {
                    b.arc(center, t2, t1)
                };
                arcs.push(arc);
                ends.push((t1, t2));
            }
            let mut lines = Vec::new();
            for k in 0..corners as usize {
                let next = (k + 1) % corners as usize;
                let line = b.line(ends[k].1, ends[next].0);
                b.constrain(SketchConstraint::Tangent {
                    a: line,
                    b: arcs[k],
                    internal: false,
                });
                b.constrain(SketchConstraint::Tangent {
                    a: line,
                    b: arcs[next],
                    internal: false,
                });
                lines.push(line);
            }
            for k in 2..corners as usize {
                b.constrain(SketchConstraint::EqualRadius {
                    a: arcs[k - 2],
                    b: arcs[k],
                });
                b.constrain(SketchConstraint::EqualLength {
                    a: lines[k - 2],
                    b: lines[k],
                });
            }
            let outer_radius = b.constrain(SketchConstraint::Radius {
                entity: arcs[0],
                value: radius,
            });
            b.constrain(SketchConstraint::Radius {
                entity: arcs[1],
                value: radius,
            });
            Generated {
                drag: ends[corners as usize / 2].1,
                dimension: (outer_radius, radius),
                contradiction: SketchConstraint::Radius {
                    entity: arcs[2],
                    value: radius * 1.5,
                },
                sketch: b.sketch,
            }
        }
        SketchKind::Circles => {
            let columns = f64::from(curves).sqrt().ceil() as u32;
            let rows = curves.div_ceil(columns);
            let mut centers = vec![vec![Uuid::nil(); columns as usize]; rows as usize];
            let mut circles = Vec::new();
            for row in 0..rows {
                for column in 0..columns {
                    let center = b.point(f64::from(column) * 10.0, f64::from(row) * 10.0);
                    centers[row as usize][column as usize] = center;
                    circles.push(b.circle(center, 3.0));
                }
            }
            for pair in circles.windows(2) {
                b.constrain(SketchConstraint::EqualRadius {
                    a: pair[0],
                    b: pair[1],
                });
            }
            b.constrain(SketchConstraint::Radius {
                entity: circles[0],
                value: 3.0,
            });
            let mut spacing = None;
            for row in 0..rows as usize {
                for column in 0..columns as usize {
                    let here = centers[row][column];
                    if column > 0 {
                        let left = centers[row][column - 1];
                        b.constrain(SketchConstraint::HorizontalPoints { a: left, b: here });
                        if row == 0 {
                            let id = b.constrain(SketchConstraint::Distance {
                                a: left,
                                b: here,
                                value: 10.0,
                                axis: DistanceAxis::Horizontal,
                            });
                            spacing.get_or_insert(id);
                        }
                    }
                    if row > 0 {
                        let below = centers[row - 1][column];
                        b.constrain(SketchConstraint::VerticalPoints { a: below, b: here });
                        if column == 0 {
                            b.constrain(SketchConstraint::Distance {
                                a: below,
                                b: here,
                                value: 10.0,
                                axis: DistanceAxis::Vertical,
                            });
                        }
                    }
                }
            }
            let drag = centers[rows as usize / 2][columns as usize / 2];
            Generated {
                drag,
                dimension: (spacing.expect("a grid has two columns"), 10.0),
                contradiction: SketchConstraint::Distance {
                    a: centers[1][0],
                    b: centers[1][1],
                    value: 11.0,
                    axis: DistanceAxis::Horizontal,
                },
                sketch: b.sketch,
            }
        }
    }
}

/// Work the drawing thread handed over, run once the case asks.
#[derive(Default)]
struct HeldWork(std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for HeldWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeldWork")
    }
}

impl computegraph::Spawn for HeldWork {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        self.0.lock().expect("no work panics").push(work);
    }
}

impl HeldWork {
    fn run(&self) -> Duration {
        let held = std::mem::take(&mut *self.0.lock().expect("no work panics"));
        time(|| held.into_iter().for_each(|work| work())).1
    }
}

/// Edits one of four sketches on the same plane, all shown, with its model built and meshed
/// ahead as a build thread does. Times the drawing thread's frame, the work it hands over and
/// the frame that takes the results in.
fn shown_sketches(table: &mut Table, name: &str, kind: SketchKind, curves: u32) {
    let generated = generate(kind, curves);
    let (project, data) = sketch_project(&name.replace(' ', "-"), &generated.sketch);
    let mut scene = Scene::new(project, data);
    let held = Arc::new(HeldWork::default());
    scene
        .viewport
        .state
        .set_spawner(Arc::clone(&held) as Arc<dyn computegraph::Spawn>);
    let part = |view: &ProjectView, cb: &mut ChangeBuilder, change: SessionChange| {
        view.open_data_by_id::<ModelingModule>(data)
            .expect("a part")
            .apply_session(change, cb);
    };
    let settled = |scene: &Scene| {
        let shown = scene
            .models
            .shown(&scene.viewport.project_view, data)
            .expect("a part builds");
        let model = SharedModel(Arc::clone(shown.model()), true);
        let _ = scene.models.attached::<MeshCache>().mesh(&model);
        let drawn = scene.redraw();
        let away = held.run();
        [drawn, away, scene.redraw()]
    };
    let mut add = |case: &str, frames: Vec<[Duration; 3]>| {
        for (i, part) in ["", " (other thread)", " (landing)"].iter().enumerate() {
            let samples = frames.iter().map(|frame| frame[i]).collect();
            table.add(format!("{name}: {case}{part}"), samples);
        }
    };
    scene.commit(|view, cb| {
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .expect("a part");
        for id in 2..=4 {
            part.apply_persistent(
                create(
                    id,
                    &format!("Sketch {id}"),
                    ModelingOperation::Sketch(generated.sketch.clone()),
                ),
                cb,
            );
        }
    });
    add("first shown", vec![settled(&scene)]);
    let last = Uuid::from_u128(4);
    let hides = (0..4)
        .map(|round| {
            scene.commit(|view, cb| {
                part(
                    view,
                    cb,
                    SessionChange::SetStepVisibility(last, Some(round % 2 == 1)),
                );
            });
            settled(&scene)
        })
        .collect();
    add("hide or show another", hides);
    scene.commit(|view, cb| part(view, cb, SessionChange::EnterSketch(last)));
    add("enter", vec![settled(&scene)]);
    let tools = [
        SketchTool::Line,
        SketchTool::Circle,
        SketchTool::Line,
        SketchTool::Select,
    ]
    .map(|tool| {
        scene.commit(|view, cb| part(view, cb, SessionChange::SetTool(tool)));
        settled(&scene)
    });
    add("switch tool", tools.into());
    let (moved, at) = generated.sketch.points[0];
    let at = at.pos;
    let edits = (1..=5)
        .map(|round| {
            scene.commit(|view, cb| {
                view.open_data_by_id::<ModelingModule>(data)
                    .expect("a part")
                    .apply_persistent(
                        ModelingTransaction::Edit {
                            step_id: last,
                            change: ModelingChange::Sketch(SketchChange::MovePoint {
                                id: moved,
                                pos: Point2D::new(0.1f64.mul_add(f64::from(round), at.x), at.y),
                            }),
                        },
                        cb,
                    );
            });
            settled(&scene)
        })
        .collect();
    add("edit one", edits);
    scene.commit(|view, cb| part(view, cb, SessionChange::LeaveSketch));
    add("finish", vec![settled(&scene)]);
}

fn sketch_project(name: &str, sketch: &Sketch) -> (Project, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let mut doc =
        view.create_document::<ModelingModule>(&mut cb, "/sketch".try_into().expect("a path"));
    let mut data = doc.primary_data::<ModelingModule>();
    let id = *data;
    data.apply_persistent(create(
        1,
        "Sketch 1",
        ModelingOperation::Sketch(sketch.clone()),
    ));
    project.apply_changes(cb, &reg).expect("the sketch applies");
    write(name, &project);
    (project, id)
}

/// A part with a sketch, an extrude and a parameter somebody renamed.
fn renamed_parameter() -> (Project, DataId) {
    let (mut project, part) = sketch_project("log", &Sketch::default());
    let operation = ModelingOperation::Extrude(extrude(
        1,
        ExtrudeExtent::Blind { depth: 10.0 },
        ExtrudeMode::Add,
    ));
    let reg = modules::registry();
    let view = project.create_view(&reg).expect("the part replays");
    for args in [
        create(2, "Extrude 1", operation),
        ModelingTransaction::SetParameter(Parameter::new("w", "10")),
        ModelingTransaction::RenameParameter {
            from: "w".into(),
            to: "width".into(),
        },
    ] {
        write_entry(&mut project, &view, part, &reg, args);
    }
    (project, part)
}

/// The edit `n` of a long session: mostly values, and every 30 edits a step made and deleted.
fn long_session(n: u32) -> ModelingTransaction {
    let step = u128::from(10 + n / 30);
    match n % 30 {
        10 => create(step, "Sketch", ModelingOperation::Sketch(Sketch::default())),
        29 => ModelingTransaction::Delete(Delete {
            id: Uuid::from_u128(step),
            name: "Sketch".into(),
        }),
        k if k % 2 == 0 => {
            ModelingTransaction::SetParameter(Parameter::new("width", (10 + n % 7).to_string()))
        }
        _ => ModelingTransaction::Edit {
            step_id: Uuid::from_u128(2),
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: f64::from(5 + n % 9),
            })),
        },
    }
}

/// The edit `n` where one of two writers draws and the other sets a depth.
fn one_draws(n: u32) -> ModelingTransaction {
    if n % 2 == 1 {
        return long_session(1);
    }
    let point = SketchPoint {
        pos: Point2D::new(f64::from(n % 50), 0.0),
        fixed: false,
    };
    ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(match n {
            0 => SketchChange::AddPoint {
                id: Uuid::from_u128(100),
                point,
            },
            _ => SketchChange::MovePoint {
                id: Uuid::from_u128(100),
                pos: point.pos,
            },
        }),
    }
}

/// A part with 200 parameters.
fn many_parameters() -> (Project, DataId) {
    let (mut project, part) = renamed_parameter();
    let reg = modules::registry();
    let view = project.create_view(&reg).expect("the part replays");
    for n in 0..200 {
        write_entry(&mut project, &view, part, &reg, set_one_of_many(n));
    }
    (project, part)
}

/// Sets one of 200 parameters after the other.
fn set_one_of_many(n: u32) -> ModelingTransaction {
    let name = format!("p{}", n % 200);
    ModelingTransaction::SetParameter(Parameter::new(name, n.to_string()))
}

/// Writes `args` as one entry, for a `view` that can be older than the project.
fn write_entry(
    project: &mut Project,
    view: &ProjectView,
    part: DataId,
    reg: &ModuleRegistry,
    args: ModelingTransaction,
) {
    let mut cb = ChangeBuilder::from(view);
    view.open_data_by_id::<ModelingModule>(part)
        .expect("the part is there")
        .apply_persistent(args, &mut cb);
    project
        .apply_changes_in(cb, part, reg)
        .expect("an edit applies");
}

/// Opens the project of one long session, draws after each further edit and reads its history.
fn one_writer(table: &mut Table, entries: u32) {
    let reg = modules::registry();
    let (mut project, part) = renamed_parameter();
    let view = project.create_view(&reg).expect("the part replays");
    for n in 0..entries {
        write_entry(&mut project, &view, part, &reg, long_session(n));
    }
    let name = format!("log one writer {entries}");
    open_log(table, &name, &project, &reg);
    let edits = (entries..entries + 60).map(|n| {
        write_entry(&mut project, &view, part, &reg, long_session(n));
        time(|| project.create_view(&reg).expect("an edit replays")).1
    });
    let edits = edits.collect();
    table.add(format!("{name}: edit"), edits);
    let history = time(|| project.history(&reg).expect("the log has a history"));
    table.add(format!("{name}: history"), vec![history.1]);
    let lost = time(|| {
        project
            .lost_edits(&reg, BranchId::main())
            .expect("it replays")
    });
    table.add(format!("{name}: lost edits"), vec![lost.1]);
}

/// Opens a copy of `project` as a file does.
fn open_log(table: &mut Table, name: &str, project: &Project, reg: &ModuleRegistry) {
    let opens = (0..5).map(|_| {
        let opened = clone_project(project, reg);
        time(|| opened.create_view(reg).expect("the log replays")).1
    });
    table.add(format!("{name}: open"), opens.collect());
}

/// Two people write `edit` to the `part` of `first` in turns. Each draws what the other wrote as
/// it arrives, the last `behind` entries of the other still on their way.
fn two_writers(
    table: &mut Table,
    name: &str,
    (first, part): &(Project, DataId),
    edit: impl Fn(u32) -> ModelingTransaction,
    entries: u32,
    behind: usize,
) {
    let reg = modules::registry();
    let mut peers = [1, 2].map(|user| {
        let mut peer = first.fork_replica(UserId::from_uuid(Uuid::from_u128(user)));
        peer.start_session();
        peer
    });
    let view = first.create_view(&reg).expect("the part replays");
    let mut sent = [1, 0].map(|other: usize| peers[other].log().last().cloned());
    let mut waiting: [Vec<LogEntry>; 2] = [Vec::new(), Vec::new()];
    let mut drawn = Vec::new();
    for n in 0..entries {
        let writer = (n % 2) as usize;
        let peer = &mut peers[writer];
        let ready = waiting[writer].len().saturating_sub(behind);
        let arrived: Vec<LogEntry> = sent[writer]
            .take()
            .into_iter()
            .chain(waiting[writer].drain(..ready))
            .collect();
        let held = peer.log().len();
        let delivery = peer.receive(&arrived, &reg);
        assert_eq!(delivery.refused, 0, "a peer writes valid entries");
        assert_eq!(peer.log().len(), held + arrived.len(), "none waits");
        if n + 100 >= entries {
            drawn.push(time(|| peer.create_view(&reg).expect("an entry replays")).1);
        }
        write_entry(peer, &view, *part, &reg, edit(n));
        waiting[1 - writer].extend(peer.log().last().cloned());
    }
    table.add(format!("{name}: received"), drawn);
    open_log(table, name, &peers[0], &reg);
}

/// Reviews a merge of two branches with `changes` changes each: every second one sets a parameter
/// both set, the others set the depth of the part or draw it another way.
fn merge_review(table: &mut Table, name: &str, changes: u32) {
    let reg = modules::registry();
    let (mut project, part) = many_parameters();
    let tall = BranchId::new();
    project
        .create_branch(tall, "Tall", &reg)
        .expect("the branch is new");
    for (branch, value) in [(tall, 20), (BranchId::main(), 30)] {
        project.open_branch(branch);
        let view = project.create_view(&reg).expect("the part replays");
        for n in 0..changes {
            let args = if n % 2 == 0 {
                let name = format!("p{}", n / 2);
                ModelingTransaction::SetParameter(Parameter::new(name, value.to_string()))
            } else {
                ModelingTransaction::Edit {
                    step_id: Uuid::from_u128(2),
                    change: ModelingChange::Extrude(ExtrudeChange::SetExtent(
                        ExtrudeExtent::Blind {
                            depth: f64::from(value + n % 9),
                        },
                    )),
                }
            };
            write_entry(&mut project, &view, part, &reg, args);
        }
    }
    let propose = || project.propose_merge(&reg, tall).expect("it merges");
    let made = (0..5).map(|_| time(propose).1).collect();
    table.add(format!("{name}: proposal"), made);
    let list = |proposal| time(|| Session::new(proposal, &reg).expect("it replays"));
    let listed = (0..5).map(|_| list(propose()).1).collect();
    table.add(format!("{name}: list"), listed);
    let mut session = list(propose()).0;
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let check = |session: &mut Session| {
        let run = || {
            while session.checking().is_some() {
                session.check(&reg, &cache, None);
            }
        };
        time(run).1
    };
    table.add(format!("{name}: first check"), vec![check(&mut session)]);
    let left = session.review().left();
    eprintln!("{name}: {left} items to choose, {}", session.brings());
    let mut chosen = Vec::new();
    let mut again = Vec::new();
    let items = session.proposal().items().iter().take(5).cloned();
    for item in items.collect::<Vec<_>>() {
        let value = item.alternatives[0].1.clone();
        let choice = time(|| session.choose(&reg, &item, Some(value)));
        choice.0.expect("the item is there");
        chosen.push(choice.1);
        again.push(check(&mut session));
    }
    table.add(format!("{name}: choice"), chosen);
    table.add(format!("{name}: check after a choice"), again);
    let accepted = time(|| {
        session
            .accept(&mut project, &reg, part)
            .expect("nothing changed since")
    })
    .1;
    table.add(format!("{name}: merge"), vec![accepted]);
}

/// Opens a log of `entries` entries in which two writers offline moved the point of one sketch
/// again and again, one of them taking every move back.
fn undone_apart(table: &mut Table, name: &str, entries: u32) {
    let reg = modules::registry();
    let (mut first, part) = renamed_parameter();
    let view = first.create_view(&reg).expect("the part replays");
    write_entry(&mut first, &view, part, &reg, one_draws(0));
    let view = first.create_view(&reg).expect("the point replays");
    let [mut merged, mut other] = [1, 2].map(|user| {
        let mut peer = first.fork_replica(UserId::from_uuid(Uuid::from_u128(user)));
        peer.start_session();
        peer
    });
    for n in 1..=entries / 4 {
        write_entry(&mut other, &view, part, &reg, one_draws(2 * n));
        other.undo_in(part);
        for turn in 0..2 {
            write_entry(&mut merged, &view, part, &reg, one_draws(4 * n + 2 * turn));
        }
    }
    merged.receive(other.log(), &reg);
    open_log(table, name, &merged, &reg);
}

fn sketch_case(table: &mut Table, name: &str, kind: SketchKind, curves: u32) {
    let generated = generate(kind, curves);
    let sketch = &generated.sketch;
    let solves: Vec<Duration> = (0..5)
        .map(|_| time(|| solve_sketch(sketch, None)).1)
        .collect();
    table.add(format!("{name}: solve"), solves);
    let definition: Vec<Duration> = (0..5)
        .map(|_| time(|| sketch_definition(sketch)).1)
        .collect();
    let defined = sketch_definition(sketch);
    if !defined.conflicts.is_empty() {
        eprintln!(
            "{name}: the generated sketch over defines: {:?}",
            defined.conflicts.len()
        );
    }
    table.add(format!("{name}: definition"), definition);
    let mut contradicted = sketch.clone();
    contradicted.constraints.push((
        Uuid::from_u128(0x9000_0001),
        generated.contradiction.clone(),
    ));
    let (found, _) = time(|| sketch_definition(&contradicted));
    let conflict: Vec<Duration> = (0..if curves > 200 { 1 } else { 3 })
        .map(|_| time(|| sketch_definition(&contradicted)).1)
        .collect();
    eprintln!(
        "{name}: conflict search names {} constraints",
        found.conflicts.len()
    );
    table.add(format!("{name}: conflict search"), conflict);

    let (dimension, value) = generated.dimension;
    let set = SketchChange::SetConstraintValue {
        id: dimension,
        value: value * 1.1,
    };
    let typed: Vec<Duration> = (0..3)
        .map(|_| {
            time(|| {
                let _ = classify_typed(sketch, std::slice::from_ref(&set));
                let mut solving = sketch.clone();
                solving.apply_change(set.clone());
                let moves = typed_moves(&solving);
                for change in moves {
                    solving.apply_change(change);
                }
                let _ = solving.new_collapse(sketch);
                sketch_definition(&solving)
            })
            .1
        })
        .collect();
    table.add(format!("{name}: typed value (solver part)"), typed);

    let (project, data) = sketch_project(&name.replace(' ', "-"), sketch);
    if curves == 200 {
        let merged = edited_apart(&project, data, sketch);
        sketch_scene(table, &format!("{name} merged"), &generated, merged, data);
    }
    sketch_scene(table, name, &generated, project, data);
}

/// `project` once two people moved a point of its sketch apart to where it is, so every build
/// solves the sketch.
fn edited_apart(project: &Project, data: DataId, sketch: &Sketch) -> Project {
    let reg = modules::registry();
    let view = project.create_view(&reg).expect("the part replays");
    let (id, point) = &sketch.points[0];
    let stays = ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: *id,
            pos: point.pos,
        }),
    };
    let [mut merged, other] = [1, 2].map(|user| {
        let mut peer = project.fork_replica(UserId::from_uuid(Uuid::from_u128(user)));
        peer.start_session();
        write_entry(&mut peer, &view, data, &reg, stays.clone());
        peer
    });
    merged.receive(other.log(), &reg);
    let view = merged.create_view(&reg).expect("the entries replay");
    assert!(persistent(&view, data).steps()[0].merged);
    merged
}

/// Opens the sketch of `project`, drags its point and types its dimension.
fn sketch_scene(
    table: &mut Table,
    name: &str,
    generated: &Generated,
    project: Project,
    data: DataId,
) {
    let (sketch, curves) = (&generated.sketch, generated.sketch.entities.len());
    let (dimension, value) = generated.dimension;
    let mut scene = Scene::new(project, data);
    let mut opens = Vec::new();
    for round in 0..3 {
        let enter = scene.commit(|view, cb| {
            let part = view
                .open_data_by_id::<ModelingModule>(data)
                .expect("a part");
            part.apply_session(SessionChange::EnterSketch(Uuid::from_u128(1)), cb);
        });
        let first = scene.redraw();
        let second = scene.redraw();
        opens.push(enter + first + second);
        if round < 2 {
            scene.commit(|view, cb| {
                let part = view
                    .open_data_by_id::<ModelingModule>(data)
                    .expect("a part");
                part.apply_session(SessionChange::LeaveSketch, cb);
            });
            scene.redraw();
        }
    }
    table.add(format!("{name}: open sketch"), opens);
    for _ in 0..3 {
        scene.redraw();
    }
    scene.with_state(|s| s.view.view_animation = None);
    let pos = {
        let point = sketch
            .points
            .iter()
            .find(|(id, _)| *id == generated.drag)
            .expect("the dragged point exists")
            .1
            .pos;
        scene
            .state()
            .view
            .camera
            .world_to_screen([point.x, point.y, 0.0], VIEW)
            .expect("the dragged point is in view")
    };
    scene.moved(pos);
    scene.button(mouse::Button::Left, true, pos);
    let mut frames = Vec::new();
    let steps: u16 = if curves > 100 { 5 } else { 30 };
    for step in 1..=steps {
        let at = Point::new(pos.x + 4.0 + f32::from(step), pos.y + f32::from(step) * 0.5);
        frames.push(scene.moved(at) + scene.redraw());
    }
    let dragging = scene.state().tools.point_drag.is_some();
    let end = Point::new(
        pos.x + 4.0 + f32::from(steps),
        pos.y + f32::from(steps) * 0.5,
    );
    let (_, release) = time(|| scene.button(mouse::Button::Left, false, end));
    if !dragging {
        eprintln!("{name}: the press at {pos:?} started no point drag");
    }
    table.add(format!("{name}: point drag frame"), frames);
    table.add(format!("{name}: point drag release (view)"), vec![release]);
    let rebuilds: Vec<Duration> = (0..3)
        .map(|round| {
            let set = SketchChange::SetConstraintValue {
                id: dimension,
                value: value * (1.0 + 0.05 * f64::from(round + 1)),
            };
            scene.commit(|view, cb| {
                let part = view
                    .open_data_by_id::<ModelingModule>(data)
                    .expect("a part");
                part.apply_persistent(
                    ModelingTransaction::Edit {
                        step_id: Uuid::from_u128(1),
                        change: ModelingChange::Sketch(set),
                    },
                    cb,
                );
            }) + scene.redraw()
        })
        .collect();
    table.add(format!("{name}: typed value (commit and redraw)"), rebuilds);
}

/// The assembly no other data places, else the first one.
fn assembly_of(view: &ProjectView) -> Option<DataId> {
    let assemblies: Vec<DataId> = view
        .documents()
        .flat_map(|d| d.data().to_vec())
        .filter(|data| view.open_data_by_id::<AssemblyModule>(*data).is_some())
        .collect();
    assemblies
        .iter()
        .copied()
        .find(|data| view.users(*data).is_empty())
        .or_else(|| assemblies.first().copied())
}

/// The Drybox project with an assembly of four dry boxes, the second and third turning on Revolute joints.
fn four_dry_boxes(drybox: Loaded) -> Loaded {
    let reg = modules::registry();
    let Loaded { mut project, view } = drybox;
    let part = first_part(&view).expect("the Drybox holds a part");
    let mut cb = ChangeBuilder::from(view.as_ref());
    let mut doc =
        view.create_document::<AssemblyModule>(&mut cb, "/Four".try_into().expect("a path"));
    let mut data = doc.primary_data::<AssemblyModule>();
    for k in 0..4u32 {
        data.apply_persistent(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(u128::from(k) + 1),
            source: part,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: k + 1,
            placement: Placement {
                translation: [f64::from(k) * 250.0, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            grounded: k == 0,
            expressions: Default::default(),
            overrides: Default::default(),
            origin: None,
            flexible: None,
        }));
    }
    let origin = |instance: u128| {
        Some(Box::new(Snap::new(
            Uuid::from_u128(instance),
            SnapGeometry::Origin { axis: WorldAxis::Z },
            None,
        )))
    };
    for (id, first, second) in [(11, 2, 1), (12, 3, 2)] {
        data.apply_persistent(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(id),
            name: format!("Revolute {}", id - 10),
            kind: JointKind::Revolute,
            first: origin(first),
            second: origin(second),
            axis: JointAxis::Z,
            offset: [250.0, 0.0, 0.0],
            angle_deg: 0.0,
            flip: false,
            limits: JointLimits::default(),
            ..Joint::default()
        }));
    }
    project
        .apply_changes(cb, &reg)
        .expect("the assembly applies");
    let view = Arc::new(project.create_view(&reg).expect("the assembly replays"));
    write("four-dry-boxes", &project);
    Loaded { project, view }
}

/// How a drag in an assembly changes it each frame.
#[derive(Clone, Copy)]
enum Motion {
    /// A free part moved in the view plane.
    Free,
    /// A part turning on its Revolute or Cylindrical joint.
    Turn,
    /// A part sliding on its Slider or Cylindrical joint.
    Slide,
    /// The manipulator of a Move draft dragging a free part.
    Move,
}

impl Motion {
    const fn name(self) -> &'static str {
        match self {
            Self::Free => "free drag",
            Self::Turn => "joint turn",
            Self::Slide => "joint slide",
            Self::Move => "move draft",
        }
    }
}

fn assembly_drags(table: &mut Table, name: &str, loaded: &Loaded) {
    for motion in [Motion::Free, Motion::Turn, Motion::Slide, Motion::Move] {
        assembly_drag(table, name, loaded, motion);
    }
}

/// The Drybox project with an assembly of twenty dry boxes: the first grounded, the
/// second turning on a Revolute joint, the third sliding on a Slider joint, the rest free.
fn twenty_instances(drybox: Loaded) -> Loaded {
    let part = first_part(&drybox.view).expect("the Drybox holds a part");
    with_assembly(drybox, "twenty-dry-boxes", &[part; 20], 250.0, false)
}

/// The Drybox project with an assembly of a hundred dry boxes, jointed like [`twenty_instances`].
fn hundred_instances(drybox: Loaded) -> Loaded {
    let part = first_part(&drybox.view).expect("the Drybox holds a part");
    with_assembly(drybox, "hundred-dry-boxes", &[part; 100], 250.0, false)
}

/// Twenty parts, each a plate of its own size with its own count of holes, in an
/// assembly placing `count` in turn, jointed like [`twenty_instances`], or with
/// all others rigid on the second when `tied`.
fn placed_plates(count: usize, tied: bool) -> Loaded {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let mut parts = Vec::new();
    for k in 0..20u32 {
        let path = format!("/Plate {}", k + 1);
        let mut doc = view
            .create_document::<ModelingModule>(&mut cb, path.as_str().try_into().expect("a path"));
        let mut data = doc.primary_data::<ModelingModule>();
        parts.push(data.id);
        let side = f64::from(k).mul_add(2.0, 40.0);
        let mut outline = Builder::default();
        let corners = [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)];
        let points = corners.map(|(x, y)| outline.point(x, y));
        for i in 0..4 {
            outline.line(points[i], points[(i + 1) % 4]);
        }
        let mut holes = Builder::default();
        for i in 0..=k {
            let center = holes.point(f64::from(i).mul_add(1.8, 5.0), side / 2.0);
            holes.circle(center, 0.6);
        }
        for (id, name, operation) in [
            (1, "Sketch 1", ModelingOperation::Sketch(outline.sketch)),
            (
                2,
                "Extrude 1",
                ModelingOperation::Extrude(extrude(
                    1,
                    ExtrudeExtent::Blind {
                        depth: 5.0 + f64::from(k),
                    },
                    ExtrudeMode::Add,
                )),
            ),
            (3, "Sketch 2", ModelingOperation::Sketch(holes.sketch)),
            (
                4,
                "Extrude 2",
                ModelingOperation::Extrude(extrude(
                    3,
                    ExtrudeExtent::Symmetric { depth: 100.0 },
                    ExtrudeMode::Subtract,
                )),
            ),
        ] {
            data.apply_persistent(create(id, name, operation));
        }
    }
    project.apply_changes(cb, &reg).expect("the plates apply");
    let view = Arc::new(project.create_view(&reg).expect("the plates replay"));
    let placed: Vec<DataId> = parts.into_iter().cycle().take(count).collect();
    let name = format!("{count}-plates{}", if tied { "-tied" } else { "" });
    with_assembly(Loaded { project, view }, &name, &placed, 90.0, tied)
}

/// Three plates jointed like [`twenty_instances`], and a hundred copies of the turning one.
fn hundred_copies() -> Loaded {
    let loaded = placed_plates(3, false);
    let data = assembly_of(&loaded.view).expect("the project holds an assembly");
    let reg = modules::registry();
    let Loaded { mut project, view } = loaded;
    let mut cb = ChangeBuilder::from(view.as_ref());
    view.open_data_by_id::<AssemblyModule>(data)
        .expect("an assembly")
        .apply_persistent(
            AssemblyTransaction::AddPattern(InstancePattern {
                id: Uuid::from_u128(201),
                name: "Pattern 1".into(),
                parts: vec![Uuid::from_u128(2)],
                kind: InstancePatternKind::Circular {
                    axis: PatternAxis::world(WorldAxis::Z),
                    count: 101,
                    angle_deg: 360.0,
                },
                skipped: Vec::new(),
                expressions: Default::default(),
            }),
            &mut cb,
        );
    project
        .apply_changes(cb, &reg)
        .expect("the pattern applies");
    let view = Arc::new(project.create_view(&reg).expect("the pattern replays"));
    Loaded { project, view }
}

/// `loaded` with an assembly placing `sources` in a row `spacing` apart: the first
/// grounded, the second on a Revolute and the third on a Slider joint to it, the rest free.
/// `tied` puts all from the third on rigidly on the second instead.
fn with_assembly(
    loaded: Loaded,
    name: &str,
    sources: &[DataId],
    spacing: f64,
    tied: bool,
) -> Loaded {
    let reg = modules::registry();
    let Loaded { mut project, view } = loaded;
    let mut cb = ChangeBuilder::from(view.as_ref());
    let path = format!("/{name}");
    let mut doc =
        view.create_document::<AssemblyModule>(&mut cb, path.as_str().try_into().expect("a path"));
    let mut data = doc.primary_data::<AssemblyModule>();
    for (k, source) in (0u32..).zip(sources) {
        data.apply_persistent(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(u128::from(k) + 1),
            source: *source,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: k + 1,
            placement: Placement {
                translation: [f64::from(k) * spacing, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            grounded: k == 0,
            expressions: Default::default(),
            overrides: Default::default(),
            origin: None,
            flexible: None,
        }));
    }
    let origin = |instance: u128| {
        Some(Box::new(Snap::new(
            Uuid::from_u128(instance),
            SnapGeometry::Origin { axis: WorldAxis::Z },
            None,
        )))
    };
    let mut joints = vec![(JointKind::Revolute, 2, 1, spacing)];
    if tied {
        let rest = (3u32..).take(sources.len() - 2);
        joints.extend(rest.map(|k| (JointKind::Rigid, k, 2, f64::from(k - 2) * spacing)));
    } else {
        joints.push((JointKind::Slider, 3, 1, 2.0 * spacing));
    }
    for (number, (kind, first, second, offset)) in (1u128..).zip(joints) {
        data.apply_persistent(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(1000 + number),
            name: format!("Joint {number}"),
            kind,
            first: origin(first.into()),
            second: origin(second),
            axis: JointAxis::Z,
            offset: [offset, 0.0, 0.0],
            angle_deg: 0.0,
            flip: false,
            limits: JointLimits::default(),
            ..Joint::default()
        }));
    }
    project
        .apply_changes(cb, &reg)
        .expect("the assembly applies");
    let view = Arc::new(project.create_view(&reg).expect("the assembly replays"));
    write(name, &project);
    Loaded { project, view }
}

/// The session change of frame `step` of a drag of `motion`, `None` when no part moves that way.
fn drag_frame(
    assembly: &assembly_module::assembly::Assembly,
    built: &assembly_module::build::BuiltAssembly,
    motion: Motion,
) -> Option<Box<dyn Fn(u32) -> AssemblySessionChange>> {
    let free = || {
        assembly.instances().iter().find_map(|instance| {
            matches!(built.freedom(instance.id), Freedom::Free { root } if root == instance.id)
                .then(|| instance.clone())
        })
    };
    let jointed = |turns_wanted: bool| {
        assembly
            .instances()
            .iter()
            .find_map(|instance| match built.freedom(instance.id) {
                Freedom::Joint {
                    joint,
                    turns,
                    slides,
                    ..
                } if (turns_wanted && turns) || (!turns_wanted && slides) => {
                    assembly.joint(joint).cloned()
                }
                _ => None,
            })
    };
    let shifted = |instance: &Instance, step: u32| {
        let mut moved = instance.clone();
        moved.placement.translation[0] += f64::from(step) * 2.0;
        moved.placement.translation[1] += f64::from(step);
        moved
    };
    match motion {
        Motion::Free => {
            let instance = free()?;
            Some(Box::new(move |step| {
                AssemblySessionChange::Drag(vec![DraftItem::Instance(shifted(&instance, step))])
            }))
        }
        Motion::Turn => {
            let joint = jointed(true)?;
            Some(Box::new(move |step| {
                let mut turned = joint.clone();
                turned.angle_deg += f64::from(step) * 2.0;
                AssemblySessionChange::Drag(vec![DraftItem::Joint(turned)])
            }))
        }
        Motion::Slide => {
            let joint = jointed(false)?;
            Some(Box::new(move |step| {
                let mut slid = joint.clone();
                let along = match slid.axis {
                    JointAxis::X => 0,
                    JointAxis::Y => 1,
                    JointAxis::Z => 2,
                };
                slid.offset[along] += f64::from(step) * 2.0;
                AssemblySessionChange::Drag(vec![DraftItem::Joint(slid)])
            }))
        }
        Motion::Move => {
            let instance = free()?;
            Some(Box::new(move |step| {
                AssemblySessionChange::EditDraft(AssemblyTransaction::EditInstance {
                    id: instance.id,
                    change: assembly_module::assembly::InstanceChange::SetPlacement(
                        shifted(&instance, step).placement,
                    ),
                })
            }))
        }
    }
}

/// Frames of a drag of `motion`, as the app commits them, and where the time of each goes.
fn assembly_drag(table: &mut Table, name: &str, loaded: &Loaded, motion: Motion) {
    let Some(data) = assembly_of(&loaded.view) else {
        eprintln!("{name}: no assembly");
        return;
    };
    let Some(built) = ModelCache::new(modules::kinds())
        .shown(&loaded.view, data)
        .and_then(|shown| shown.output::<assembly_module::build::BuiltAssembly>())
    else {
        eprintln!("{name}: the assembly does not build");
        return;
    };
    let assembly = loaded
        .view
        .open_data_by_id::<AssemblyModule>(data)
        .expect("an assembly")
        .persistent
        .clone();
    let Some(frame) = drag_frame(&assembly, &built, motion) else {
        eprintln!("{name}: no part takes a {}", motion.name());
        return;
    };
    let reg = modules::registry();
    let mut scene = Scene::new(clone_project(&loaded.project, &reg), data);
    scene.fit();
    if let Motion::Move = motion {
        if let AssemblySessionChange::EditDraft(AssemblyTransaction::EditInstance { id, .. }) =
            frame(0)
        {
            let instance = assembly.instance(id).expect("the moved instance").clone();
            scene.commit(|view, cb| {
                let assembly = view
                    .open_data_by_id::<AssemblyModule>(data)
                    .expect("an assembly");
                assembly.apply_session(
                    AssemblySessionChange::OpenDraft(assembly_module::session::AssemblyDraft {
                        draft: assembly_module::session::ItemDraft {
                            item: DraftItem::Instance(instance),
                            origin: assembly_module::session::DraftOrigin::Edit {
                                edits: Vec::new(),
                            },
                            preview: true,
                            history: Vec::new(),
                            redo: Vec::new(),
                        },
                        parameters_only: false,
                    }),
                    cb,
                );
            });
            scene.redraw();
        }
    }
    let split = ModelCache::new(modules::kinds());
    let _ = split.shown(&scene.viewport.project_view, data);
    let (mut commits, mut frames, mut builds, mut meshes) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for step in 1..=30u32 {
        let change = frame(step);
        let commit = scene.commit(|view, cb| {
            let assembly = view
                .open_data_by_id::<AssemblyModule>(data)
                .expect("an assembly");
            assembly.apply_session(change, cb);
        });
        let redraw = scene.redraw();
        commits.push(commit);
        frames.push(commit + redraw);
        let view = Arc::clone(&scene.viewport.project_view);
        let (shown, build) = time(|| split.shown(&view, data).expect("the assembly shows"));
        let (_, mesh) = time(|| {
            split
                .attached::<MeshCache>()
                .mesh(&SharedModel(Arc::clone(shown.model()), true))
        });
        builds.push(build);
        meshes.push(mesh);
    }
    let motion = motion.name();
    table.add(format!("{name}: {motion} commit"), commits);
    table.add(format!("{name}: {motion} build"), builds);
    table.add(format!("{name}: {motion} mesh"), meshes);
    table.add(format!("{name}: {motion} frame"), frames);
}
