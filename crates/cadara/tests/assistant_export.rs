//! Exercise file handoff at the live delivery boundary with real model exports.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/assistants/authority.rs"]
pub mod authority;
#[path = "../src/assistants/chooser.rs"]
mod chooser;
#[path = "assistant_export/chooser.rs"]
mod chooser_tests;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "common/damaged_pin.rs"]
mod damaged_pin;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;
#[path = "assistant_export/step.rs"]
mod step_tests;

use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use authority::{Authority, Completion, Dispatch, Open, Target};
use desktop_mcp::policy::{Call, Error, ExportFormat, Role};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{Change, ChangeBuilder, DocumentId, ModuleRegistry, Project};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

struct Window {
    auth: Authority,
    reg: ModuleRegistry,
    project: Project,
    cache: Arc<ModelCache>,
    part: Uuid,
    drawing: Uuid,
    dir: PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        // Windows keeps a directory in use while a grant holds its handle.
        self.auth.clear();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

impl Window {
    fn new() -> Self {
        let reg = modules::registry();
        let project =
            Project::from_bytes(include_bytes!("data/assistant-drawing/box"), &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let drawing = view
            .documents()
            .find(|doc| {
                view.open_data_by_id::<DrawingModule>(doc.primary())
                    .is_some()
            })
            .unwrap()
            .id
            .uuid();
        let part = view
            .documents()
            .find(|doc| doc.id.uuid() != drawing)
            .unwrap()
            .id
            .uuid();
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        Self {
            auth: Authority::default(),
            reg,
            project,
            cache: Arc::new(ModelCache::new(modules::kinds())),
            part,
            drawing,
            dir,
        }
    }

    fn connect(&mut self) -> Uuid {
        let channel = Uuid::new_v4();
        self.approve(channel);
        channel
    }

    fn two_boxes(&mut self) -> Uuid {
        self.boxes(2)
    }

    fn boxes(&mut self, count: u32) -> Uuid {
        let view = self.project.create_view(&self.reg).unwrap();
        let source = view
            .open_document(DocumentId::from_uuid(self.part))
            .unwrap()
            .primary();
        let mut changes = ChangeBuilder::from(&view);
        let doc = view.create_document::<AssemblyModule>(&mut changes, "/Pair".try_into().unwrap());
        let (assembly, data) = (doc.id.uuid(), doc.primary);
        for index in 0..count {
            let id = u128::from(index) + 1;
            let x = f64::from(index) * 200.;
            changes.push(Change::new_transaction::<AssemblyModule>(
                data,
                AssemblyTransaction::AddInstance(common::instance(id, source, x)),
            ));
        }
        self.project.apply_changes(changes, &self.reg).unwrap();
        assembly
    }

    fn approve(&mut self, channel: Uuid) {
        self.approve_as(channel, Role::View);
    }

    fn approve_as(&mut self, channel: Uuid, role: Role) {
        self.auth.connect(channel, channel.to_string());
        let target = Target::new(
            self.dir.clone(),
            "Sample".into(),
            &self.project,
            &self.cache,
            &self.project.create_view(&self.reg).unwrap(),
        )
        .unwrap();
        let open = Open {
            project: &mut self.project,
            cache: &self.cache,
            reg: &self.reg,
        };
        let approved = if role == Role::Main {
            self.auth.confirm_main(channel, &target, open, || true)
        } else {
            self.auth.approve(channel, &target, role, open, || true)
        };
        approved.unwrap();
    }

    fn begin(&mut self, channel: Uuid, name: &str, mut args: Value) -> Result<Dispatch, Error> {
        args["grant"] = json!(self.auth.get(channel).unwrap().id);
        self.auth.begin(
            channel,
            &self.project,
            &self.cache,
            &self.reg,
            Call::parse(name, args)?,
        )
    }

    fn run(&mut self, channel: Uuid, name: &str, args: Value) -> Completion {
        let Dispatch::Run(work) = self.begin(channel, name, args).unwrap() else {
            panic!("expected worker")
        };
        work.spawn(
            Arc::new(ModelCache::new(modules::kinds())),
            Default::default(),
            design::execute,
        )
        .unwrap()
        .recv()
        .unwrap()
    }

    fn pause_sync(&mut self, id: Uuid, handle: Uuid) -> (Sender<()>, authority::Worker) {
        let Dispatch::Run(work) = self
            .begin(id, "export_file", json!({"handle":handle}))
            .unwrap()
        else {
            panic!()
        };
        let (started, waiting) = channel();
        let (resume, paused) = channel();
        let worker = work
            .spawn_with_sync(
                Arc::new(ModelCache::new(modules::kinds())),
                Default::default(),
                design::execute,
                move |file| {
                    started.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(30)).unwrap();
                    file.sync_all()
                },
            )
            .unwrap();
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        (resume, worker)
    }

    fn finish(&mut self, channel: Uuid, done: Completion) -> Result<Value, Error> {
        self.auth.finish(
            channel,
            &mut self.project,
            &self.cache,
            &self.reg,
            done,
            || true,
        )
    }

    fn request(&mut self, channel: Uuid, document: Uuid, format: &str) -> Uuid {
        let done = self.run(channel, "documents", json!({}));
        let revision = self.finish(channel, done).unwrap()["revision"].clone();
        let args = json!({"revision":revision,"document":document,"format":format});
        let Dispatch::Retry(reply) = self.begin(channel, "request_export", args).unwrap() else {
            panic!()
        };
        assert_eq!(reply["result"]["state"], "pending");
        assert_eq!(reply["result"]["format"], format);
        assert_eq!(reply["result"]["document"], json!(document));
        serde_json::from_value(reply["result"]["handle"].clone()).unwrap()
    }
}

#[test]
fn the_encoded_file_limit_includes_exactly_64_mib() {
    let limit = 64 * 1024 * 1024;
    assert_eq!(design::export::check_file_size(limit), Ok(()));
    let refused = design::export::check_file_size(limit + 1).unwrap_err();
    let named = refused.limit().unwrap();
    assert_eq!(
        (named.most, named.needs),
        (limit as u64, Some(limit as u64 + 1))
    );
}

#[test]
fn view_grant_needs_separate_approval_for_each_file() {
    let mut w = Window::new();
    let assembly = w.two_boxes();
    let a = w.connect();
    let b = w.connect();
    let before = w.project.log_len();
    for (doc, ext) in [
        (w.part, "step"),
        (w.drawing, "pdf"),
        (w.part, "stl"),
        (w.part, "3mf"),
        (w.part, "obj"),
        (assembly, "step"),
        (assembly, "stl"),
        (assembly, "3mf"),
        (assembly, "obj"),
    ] {
        let handle = w.request(a, doc, ext);
        let args = json!({"handle":handle});
        let path = w.dir.join(format!("private-{doc}.{ext}"));
        let Dispatch::Retry(pending) = w.begin(a, "export_file", args.clone()).unwrap() else {
            panic!()
        };
        assert_eq!(pending["result"]["state"], "pending");
        assert!(w.auth.approve_export(b, handle, &path).is_err());
        for wrong in ["cadara", "step", "stl", "3mf", "obj", "pdf"] {
            if wrong != ext {
                assert_eq!(
                    w.auth
                        .approve_export(a, handle, &path.with_extension(wrong)),
                    Err(Error::Invalid)
                );
            }
        }
        w.auth.approve_export(a, handle, &path).unwrap();
        assert!(w.auth.approve_export(a, handle, &path).is_err());
        assert!(w.begin(b, "export_file", args.clone()).is_err());
        let done = w.run(a, "export_file", args.clone());
        assert!(!path.exists());
        assert!(w.begin(a, "export_file", args.clone()).is_err());
        let reply = w.finish(a, done).unwrap();
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(
            reply["result"],
            json!({"state":"exported","bytes":bytes.len(),"document":doc,"format":ext})
        );
        assert!(!reply.to_string().contains("private"));
        match ext {
            "step" => {
                let file = occara::step::read(&bytes).unwrap();
                assert_eq!(file.skipped, 0);
                assert_eq!(file.solids.len(), if doc == assembly { 2 } else { 1 });
                assert!(file
                    .solids
                    .iter()
                    .all(|body| body.shape.is_valid() && body.shape.is_closed_solid()));
            }
            "pdf" => {
                assert!(bytes.starts_with(b"%PDF-"));
                assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
            }
            _ => check_boxes(&bytes, ext, doc == assembly),
        }
        assert!(w.begin(a, "export_file", args).is_err());
        assert_eq!(w.project.log_len(), before);
    }
}

#[test]
fn direct_edits_on_main_allow_no_file_without_its_own_approval() {
    let mut w = Window::new();
    let main = Uuid::new_v4();
    w.approve_as(main, Role::Main);
    let role = w.auth.status(main).unwrap()["role"].clone();
    assert_eq!(role, "main");
    let mut used = None;
    let files = [(w.part, "step"), (w.part, "stl"), (w.drawing, "pdf")];
    for (n, (doc, ext)) in files.into_iter().enumerate() {
        let handle = w.request(main, doc, ext);
        // However often it asks.
        for _ in 0..3 {
            let waits = w.begin(main, "export_file", json!({"handle":handle}));
            let Ok(Dispatch::Retry(reply)) = waits else {
                panic!("the {ext} file starts without an approval")
            };
            assert_eq!(reply["result"]["state"], "pending");
        }
        if let Some(used) = used.replace(handle) {
            assert_ne!(used, handle);
            let again = w.begin(main, "export_file", json!({"handle":used}));
            assert!(matches!(again, Err(Error::Stale)));
        }
        let files = |w: &Window| std::fs::read_dir(&w.dir).unwrap().count();
        assert_eq!(files(&w), n);

        let path = w.dir.join(format!("file.{ext}"));
        w.auth.approve_export(main, handle, &path).unwrap();
        let done = w.run(main, "export_file", json!({"handle":handle}));
        let reply = w.finish(main, done).unwrap();
        assert_eq!(reply["result"]["state"], "exported");
        assert!(path.exists());
        assert_eq!(files(&w), n + 1);
        // The approval is used up, also for the same file once it is gone.
        std::fs::rename(&path, path.with_extension(format!("{ext}.kept"))).unwrap();
        let again = w.begin(main, "export_file", json!({"handle":handle}));
        assert!(matches!(again, Err(Error::Stale)));
        assert!(w.auth.approve_export(main, handle, &path).is_err());
    }
}

#[test]
fn an_export_says_which_parts_of_an_imported_file_were_damaged() {
    let mut w = Window::new();
    let view = w.project.create_view(&w.reg).unwrap();
    let part = view.open_document(DocumentId::from_uuid(w.part)).unwrap();
    let part = part.primary();
    let mut cb = ChangeBuilder::from(&view);
    let file = damaged_pin::with_a_damaged_pin().into_bytes();
    let create = Create {
        id: Uuid::from_u128(1),
        before: None,
        name: "Import 1".into(),
        operation: ModelingOperation::Import(Import {
            attachment: cb.add_attachment(file),
            file_name: "gift.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    };
    cb.push(Change::new_transaction::<ModelingModule>(
        part,
        ModelingTransaction::Create(create),
    ));
    w.project.apply_changes(cb, &w.reg).unwrap();
    let pair = w.two_boxes();
    let channel = w.connect();
    for (document, format) in [(w.part, "stl"), (pair, "obj"), (w.drawing, "pdf")] {
        let handle = w.request(channel, document, format);
        let path = w.dir.join(format!("rods.{format}"));
        w.auth.approve_export(channel, handle, &path).unwrap();
        let done = w.run(channel, "export_file", json!({"handle":handle}));
        let reply = w.finish(channel, done).unwrap();
        assert_eq!(
            reply["result"]["warnings"],
            json!(["Damaged in gift.step, so missing from the exported file: Pin. Replace gift.step with a repaired file to get them."]),
            "{format}"
        );
    }
}

// The Part goes from -50 to 50 mm in X. The Assembly places a second
// copy 200 mm to the right, so a flattened mesh must reach 250 mm.
fn check_boxes(bytes: &[u8], ext: &str, pair: bool) {
    let boxes = if pair { 2 } else { 1 };
    let right = if pair { 250 } else { 50 };
    match ext {
        "stl" => {
            let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
            assert_eq!(count, 12 * boxes);
            assert_eq!(bytes.len(), 84 + 50 * count);
            let xs = bytes[84..].as_chunks::<50>().0.iter().flat_map(|triangle| {
                triangle[12..48]
                    .as_chunks::<12>()
                    .0
                    .iter()
                    .map(|p| f32::from_le_bytes(p[..4].try_into().unwrap()))
            });
            assert_eq!(xs.fold(f32::NEG_INFINITY, f32::max), right as f32);
        }
        "3mf" => {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            let model =
                std::io::read_to_string(archive.by_name("3D/3dmodel.model").unwrap()).unwrap();
            assert!(model.contains(r#"unit="millimeter""#));
            assert_eq!(model.matches("<item ").count(), boxes);
            assert_eq!(model.matches("<triangle ").count(), 12 * boxes);
            assert!(model.contains(&format!(r#"<vertex x="{right}""#)));
        }
        "obj" => {
            let obj = std::str::from_utf8(bytes).unwrap();
            assert_eq!(obj.matches("\no ").count(), boxes);
            assert_eq!(obj.matches("\nf ").count(), 12 * boxes);
            assert!(obj.contains(&format!("\nv {right} ")));
            assert!(obj.contains("\nvn "));
        }
        _ => panic!("unexpected mesh format {ext}"),
    }
}

#[test]
fn incomplete_nested_sources_and_excessive_names_block_the_whole_mesh() {
    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    let (_, empty) = f.document::<modeling_module::ModelingModule>();
    let inner = f.assembly();
    f.place(inner, 10, part, 1.);
    let (outer, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 20, part, 0.);
    f.place(assembly, 21, inner, 4.);
    let cache = ModelCache::new(modules::kinds());
    let formats = [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Obj];
    let export = |f: &common::Fixture, format| {
        design::export::build(f.project(), &cache, outer.uuid(), format, || {
            Some(Arc::default())
        })
    };
    for format in formats {
        assert!(!export(&f, format).unwrap().is_empty());
    }
    f.place(inner, 11, empty, 4.);
    for format in formats {
        assert_eq!(export(&f, format), Err(Error::Failed));
    }
    f.change(
        inner,
        AssemblyTransaction::RemoveInstance(Uuid::from_u128(11)),
    );
    let mut oversized = common::instance(12, part, 4.);
    oversized.name = "x".repeat(64 * 1024);
    f.change(inner, AssemblyTransaction::AddInstance(oversized));
    for format in formats {
        assert_eq!(export(&f, format), Err(Error::TooLarge));
    }
}

#[test]
fn a_slab_that_collapses_in_file_coordinates_blocks_the_whole_export() {
    use modeling_module::operation::extrude::ExtrudeMode;
    use modeling_module::ModelingModule;

    // At 1,000,000 mm a step of f32 is 0.0625 mm. A 0.01 mm side
    // disappears either in the part itself or when the assembly places it.
    let mut f = common::Fixture::new();
    let (near, slab) = f.document::<ModelingModule>();
    f.bar(slab, [0., 0.01], 1, ExtrudeMode::Add);
    let (far, thin) = f.document::<ModelingModule>();
    f.bar(thin, [1e6, 1e6 + 0.01], 1, ExtrudeMode::Add);
    let (_, cube) = f.part(0.);
    let (pair, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, cube, 0.);
    f.place(assembly, 11, slab, 1e6);
    let view = f.view();
    let cache = ModelCache::new(modules::kinds());
    for data in [slab, thin] {
        let built = design_tools::inspection::complete(&cache, &view, data).unwrap();
        assert!((built.bodies[0].shape.volume() - 0.01).abs() < 1e-8);
    }
    check_file_precision(&f, near, far, pair);
}

fn check_file_precision(
    f: &common::Fixture,
    near: DocumentId,
    far: DocumentId,
    placed: DocumentId,
) {
    let mut w = Window::new();
    w.project = f.project().fork_replica(f.project().user());
    let channel = w.connect();
    for (ext, format) in [
        ("stl", ExportFormat::Stl),
        ("3mf", ExportFormat::ThreeMf),
        ("obj", ExportFormat::Obj),
    ] {
        assert!(
            design::export::build(f.project(), &w.cache, near.uuid(), format, || Some(
                Arc::default()
            ))
            .is_ok()
        );
        for doc in [far, placed] {
            let handle = w.request(channel, doc.uuid(), ext);
            let path = w.dir.join(format!("model.{ext}"));
            w.auth.approve_export(channel, handle, &path).unwrap();
            let done = w.run(channel, "export_file", json!({"handle":handle}));
            assert_eq!(
                w.finish(channel, done).map(|_| ()),
                Err(Error::Failed),
                "{doc:?} {ext}"
            );
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
        }
    }
}

#[test]
fn nested_three_mf_uses_the_volume_at_the_writers_actual_placement() {
    use modeling_module::operation::extrude::ExtrudeMode;
    use modeling_module::ModelingModule;

    let mut f = common::Fixture::new();
    let (_, part) = f.document::<ModelingModule>();
    f.bar(part, [0., 0.3125], 1, ExtrudeMode::Add);
    let (_, inner) = f.document::<AssemblyModule>();
    f.place(inner, 10, part, 899_999.918_75);
    let (_, middle) = f.document::<AssemblyModule>();
    f.place(middle, 11, inner, 0.2);
    let (doc, outer) = f.document::<AssemblyModule>();
    f.place(outer, 12, middle, 0.1);
    let (nearby, control) = f.document::<AssemblyModule>();
    f.place(control, 13, middle, 0.125);
    let mut w = Window::new();
    w.project = f.project().fork_replica(f.project().user());
    // Inside-out composition preserves the bar's width. 3MF groups bodies
    // outside-in, which rounds the ends to just 0.25 mm apart.
    for format in [ExportFormat::Stl, ExportFormat::Obj] {
        assert!(
            design::export::build(f.project(), &w.cache, doc.uuid(), format, || Some(
                Arc::default()
            ))
            .is_ok()
        );
    }
    // The same nested bar 0.025 mm further along X retains its width in 3MF.
    assert!(design::export::build(
        f.project(),
        &w.cache,
        nearby.uuid(),
        ExportFormat::ThreeMf,
        || Some(Arc::default())
    )
    .is_ok());
    let channel = w.connect();
    let handle = w.request(channel, doc.uuid(), "3mf");
    let path = w.dir.join("bar.3mf");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    assert_eq!(w.finish(channel, done).map(|_| ()), Err(Error::Failed));
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[test]
fn rounding_away_a_shell_floor_also_refuses_the_whole_export() {
    use modeling_module::operation::{move_body::MoveBody, shell::Shell, ModelingOperation};
    use modeling_module::placement::Placement;
    use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoRef};
    use modeling_module::topo::registry::NameRegistry;
    use occara::shape::Shape;

    let mut f = common::Fixture::new();
    let cache = ModelCache::new(modules::kinds());
    let mut shell = || {
        let (doc, data) = f.part(0.);
        let built = cache.built(&f.view(), data).unwrap();
        let top = built
            .shape
            .faces()
            .find_map(|face| {
                let shape = Shape::from_face(&face);
                let name = built.names.name_of(&shape)?;
                matches!(
                    name.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::End,
                        ..
                    }
                )
                .then(|| TopoRef {
                    name: name.clone(),
                    selector: RefSelector::Single,
                    fingerprint: NameRegistry::fingerprint(&shape),
                    adjacency: vec![],
                })
            })
            .unwrap();
        f.step(
            data,
            3,
            ModelingOperation::Shell(Shell {
                thickness: -0.02,
                faces: vec![top],
            }),
        );
        (doc, data)
    };
    let (near, source) = shell();
    let (far, moved) = shell();
    let placement = Placement {
        translation: [0., 0., 900_000.],
        rotation_deg: [0.; 3],
    };
    let body = cache.built(&f.view(), moved).unwrap().bodies[0].id.clone();
    f.step(
        moved,
        4,
        ModelingOperation::Move(MoveBody {
            body: Some(body),
            placement,
            ..MoveBody::default()
        }),
    );
    let (placed, assembly) = f.document::<AssemblyModule>();
    let mut instance = common::instance(10, source, 0.);
    instance.placement = placement;
    f.change(assembly, AssemblyTransaction::AddInstance(instance));
    // The bottom faces have different footprints. Both still have area
    // after rounding, but without a floor only 0.0784 mm³ would survive.
    for data in [source, moved] {
        let built = design_tools::inspection::complete(&cache, &f.view(), data).unwrap();
        assert!((built.bodies[0].shape.volume() - 0.096832).abs() < 1e-6);
    }
    check_file_precision(&f, near, far, placed);
}

#[test]
fn curved_bodies_keep_their_closed_mesh_after_placement() {
    let mut f = common::Fixture::new();
    let (_, part) = f.document::<modeling_module::ModelingModule>();
    f.half_turn(part, 1, [22.5, 0.], 2.5, [[0., -5.], [0., 5.]]);
    let (doc, assembly) = f.document::<AssemblyModule>();
    let mut instance = common::instance(10, part, 500.);
    instance.placement.rotation_deg = [25., 35., 15.];
    f.change(assembly, AssemblyTransaction::AddInstance(instance));
    let cache = ModelCache::new(modules::kinds());
    for format in [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Obj] {
        assert!(
            !design::export::build(f.project(), &cache, doc.uuid(), format, || Some(
                Arc::default()
            ))
            .unwrap()
            .is_empty()
        );
    }
}

#[test]
fn material_name_bytes_count_again_at_each_placement() {
    use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};

    let mut f = common::Fixture::new();
    let (single, part) = f.part(0.);
    let cache = ModelCache::new(modules::kinds());
    let body = cache.built(&f.view(), part).unwrap().bodies[0].id.clone();
    let material = Uuid::new_v4();
    f.library(|view, library, cb| {
        let mut plastic = materials::built_in_named("PLA").unwrap().material();
        plastic.id = material;
        plastic.name = "p".repeat(33_000);
        materials::plan_add(view, library, plastic, cb).unwrap();
    });
    f.modeling(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: body,
            material: Some(material),
        }),
    );
    let (pair, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    f.place(assembly, 11, part, 5.);
    // Refuse the product itself, before there is a mesh or encoded file to check.
    let view = f.view();
    let doc = view.open_document(pair).unwrap();
    let built = cache.built(&view, assembly).unwrap();
    assert!(matches!(
        workspace_kit::export::mesh_product(&view, &doc, &built, 64 * 1024),
        Err(workspace_kit::export::ExportError::TooLarge)
    ));
    for format in [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Obj] {
        assert!(
            design::export::build(f.project(), &cache, single.uuid(), format, || Some(
                Arc::default()
            ))
            .is_ok()
        );
        assert_eq!(
            design::export::build(f.project(), &cache, pair.uuid(), format, || Some(
                Arc::default()
            ))
            .map(|_| ()),
            Err(Error::TooLarge)
        );
    }
}

#[test]
fn each_disjoint_three_mf_object_pays_for_its_placement_label() {
    use workspace_kit::export::{mesh_bytes, mesh_product, ExportError, Format};

    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    f.cube(part, 3., 3);
    let (doc, assembly) = f.document::<AssemblyModule>();
    let mut instance = common::instance(10, part, 5.);
    instance.name = "x".repeat(33_000);
    f.change(assembly, AssemblyTransaction::AddInstance(instance));
    let cache = ModelCache::new(modules::kinds());
    let export = |format| {
        design::export::build(f.project(), &cache, doc.uuid(), format, || {
            Some(Arc::default())
        })
    };
    assert!(export(ExportFormat::Obj).is_ok());
    assert!(export(ExportFormat::Stl).is_ok());
    assert_eq!(
        export(ExportFormat::ThreeMf).map(|_| ()),
        Err(Error::TooLarge)
    );
    let view = f.view();
    let document = view.open_document(doc).unwrap();
    let built = cache.built(&view, assembly).unwrap();
    let product = mesh_product(&view, &document, &built, 64 * 1024).unwrap();
    // Both object labels include the placement and ", " before the body name.
    let labels = product
        .parts()
        .into_iter()
        .map(|(_, name, _, _)| 33_000 + 2 + name.len());
    let bytes = product.name.len() + labels.sum::<usize>();
    assert!(mesh_bytes(&product, Format::ThreeMf, bytes, 40).is_ok());
    assert!(matches!(
        mesh_bytes(&product, Format::ThreeMf, bytes - 1, 40),
        Err(ExportError::TooLarge)
    ));
}

#[test]
fn disambiguating_obj_labels_must_fit_the_total_byte_limit() {
    use occara::step::{Content, Product, IDENTITY};
    use workspace_kit::export::{assembled, mesh_bytes, ExportError, Format};

    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    let cache = ModelCache::new(modules::kinds());
    let built = cache.built(&f.view(), part).unwrap();
    let body = Product {
        name: "x".repeat(21_845),
        content: Content::Part(built.bodies[0].shape.clone(), None),
    };
    let product = assembled("A".into(), vec![(IDENTITY, body); 3]).unwrap();
    // The names just fit 64 KiB before the writer adds "_2" and "_3".
    for bytes in [65_536, 65_539] {
        assert!(matches!(
            mesh_bytes(&product, Format::Obj, bytes, 78),
            Err(ExportError::TooLarge)
        ));
    }
    let bytes = mesh_bytes(&product, Format::Obj, 65_540, 78).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let names: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("o "))
        .collect();
    assert_eq!(names.len(), 3);
    assert!(names[1].ends_with("_2") && names[2].ends_with("_3"));
}

#[test]
fn each_placement_costs_a_full_mesh_and_must_fit_the_file_coordinates() {
    use occara::step::{Content, Product, IDENTITY};
    use workspace_kit::export::{assembled, mesh_bytes, ExportError, Format};

    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    let cache = ModelCache::new(modules::kinds());
    let built = cache.built(&f.view(), part).unwrap();
    let cube = Product {
        name: "Cube".into(),
        content: Content::Part(built.bodies[0].shape.clone(), None),
    };
    let pair = |x| {
        let mut shifted = IDENTITY;
        shifted[0][3] = x;
        assembled(
            "Pair".into(),
            vec![(IDENTITY, cube.clone()), (shifted, cube.clone())],
        )
        .unwrap()
    };
    for format in [Format::Step, Format::Dxf] {
        assert!(matches!(
            mesh_bytes(&cube, format, 12, 52),
            Err(ExportError::Failed)
        ));
    }
    // Each cube has 12 triangles, 8 welded vertices and, in OBJ, 6 normals.
    // The second cube's OBJ name also needs the suffix "_2".
    for (format, items, names) in [
        (Format::Stl, 40, 12),
        (Format::ThreeMf, 40, 12),
        (Format::Obj, 52, 14),
    ] {
        assert!(mesh_bytes(&pair(4.), format, names, items).is_ok());
        for (names, count) in [(names - 1, items), (names, 23), (names, items - 1)] {
            assert!(matches!(
                mesh_bytes(&pair(4.), format, names, count),
                Err(ExportError::TooLarge)
            ));
        }
        assert!(matches!(
            mesh_bytes(&pair(f64::MAX), format, names, items),
            Err(ExportError::Failed)
        ));
    }
}

#[test]
fn a_ball_with_more_triangles_than_the_view_shows_is_too_large_for_a_file() {
    use occara::geom::{Direction, Point};
    use occara::shape::{Edge, Wire};
    use occara::step::{Content, Product};
    use workspace_kit::export::{mesh_bytes, ExportError, Format};

    let export = |radius: f64| {
        let [bottom, side, top] =
            [(0., -radius), (radius, 0.), (0., radius)].map(|(x, z)| Point::new(x, 0., z));
        let arc = Edge::arc_of_circle(&bottom, &side, &top).unwrap();
        let line = Edge::line(&top, &bottom).unwrap();
        let half = Wire::new(&[&arc, &line]).unwrap().face().unwrap();
        let axis = Point::origin().axis_with(&Direction::z());
        let turned = half.revolve_op(&axis, 2. * std::f64::consts::PI);
        let shape = turned.shape().unwrap();
        // Like the cache, which shows a large ball with fewer triangles than a file has.
        shape.triangulate_bounded(0.01).unwrap();
        let ball = Product {
            name: "Ball".into(),
            content: Content::Part(shape, None),
        };
        mesh_bytes(&ball, Format::Stl, 4, 1_000_000)
    };
    assert!(export(100.).is_ok());
    assert!(matches!(export(2000.), Err(ExportError::TooLarge)));
}

#[test]
fn an_empty_assembly_consumes_approval_without_leaving_a_file() {
    let mut w = Window::new();
    let view = w.project.create_view(&w.reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let empty = view
        .create_document::<AssemblyModule>(&mut changes, "/Empty".try_into().unwrap())
        .id
        .uuid();
    w.project.apply_changes(changes, &w.reg).unwrap();
    let channel = w.connect();
    let handle = w.request(channel, empty, "stl");
    w.auth
        .approve_export(channel, handle, &w.dir.join("empty.stl"))
        .unwrap();
    let args = json!({"handle":handle});
    let done = w.run(channel, "export_file", args.clone());
    assert_eq!(w.finish(channel, done), Err(Error::Failed));
    assert!(matches!(
        w.begin(channel, "export_file", args),
        Err(Error::Stale)
    ));
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[test]
fn a_mesh_request_cannot_change_format_or_reuse_a_stale_approval() {
    let mut w = Window::new();
    let channel = w.connect();
    let done = w.run(channel, "documents", json!({}));
    let revision = w.finish(channel, done).unwrap()["revision"].clone();
    let request = json!({"revision":revision,"document":w.part,"format":"3mf"});
    let handle = w.request(channel, w.part, "3mf");
    let path = w.dir.join("chosen.3mf");
    for bad in [
        PathBuf::from("relative.3mf"),
        w.dir.join("directory.3mf/"),
        w.dir.join("directory.3mf/."),
        w.dir.join("wrong.3mf.zip"),
    ] {
        assert_eq!(
            w.auth.approve_export(channel, handle, &bad),
            Err(Error::Invalid),
            "{bad:?}"
        );
    }
    w.auth.approve_export(channel, handle, &path).unwrap();
    let Dispatch::Retry(retry) = w.begin(channel, "request_export", request.clone()).unwrap()
    else {
        panic!()
    };
    assert_eq!(retry["result"]["handle"], json!(handle));
    assert_eq!(retry["result"]["state"], "approved");
    let mut changed = request.clone();
    changed["format"] = json!("obj");
    assert!(matches!(
        w.begin(channel, "request_export", changed),
        Err(Error::Busy)
    ));
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    w.two_boxes();
    assert_eq!(w.finish(channel, done), Err(Error::Stale));
    assert!(matches!(
        w.begin(channel, "request_export", request),
        Err(Error::Stale)
    ));
    assert!(w
        .begin(channel, "export_file", json!({"handle":handle}))
        .is_err());
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[test]
fn existing_files_win_even_after_approval() {
    for format in ["step", "stl", "3mf", "obj"] {
        let mut w = Window::new();
        let channel = w.connect();
        let handle = w.request(channel, w.part, format);
        let path = w.dir.join(format!("existing.{format}"));
        std::fs::write(&path, b"existing").unwrap();
        assert!(w.auth.approve_export(channel, handle, &path).is_err());
        std::fs::remove_file(&path).unwrap();
        w.auth.approve_export(channel, handle, &path).unwrap();
        let done = w.run(channel, "export_file", json!({"handle":handle}));
        std::fs::write(&path, b"another writer").unwrap();
        assert!(w.finish(channel, done).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"another writer");
        assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 1);
    }
}

#[cfg(unix)]
#[test]
fn a_dangling_symlink_blocks_mesh_approval_and_delivery() {
    use std::os::unix::fs::symlink;
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "3mf");
    let path = w.dir.join("chosen.3mf");
    let target = w.dir.join("missing");
    symlink(&target, &path).unwrap();
    assert_eq!(
        w.auth.approve_export(channel, handle, &path),
        Err(Error::Invalid)
    );
    std::fs::remove_file(&path).unwrap();
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    symlink(&target, &path).unwrap();
    assert!(w.finish(channel, done).is_err());
    assert_eq!(std::fs::read_link(path).unwrap(), target);
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 1);
}

#[test]
fn a_truncated_staged_mesh_is_never_delivered() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "obj");
    let path = w.dir.join("chosen.obj");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let temp = std::fs::read_dir(&w.dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(temp, b"truncated").unwrap();
    assert_eq!(w.finish(channel, done), Err(Error::Denied));
    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[test]
fn delivery_rechecks_revocation_expiry_project_instance_revision_and_liveness() {
    for case in ["revoke", "stop", "expire", "reopen", "edit", "disconnect"] {
        let mut w = Window::new();
        let channel = w.connect();
        let handle = w.request(channel, w.part, "step");
        let path = w.dir.join("new.step");
        w.auth.approve_export(channel, handle, &path).unwrap();
        let done = w.run(channel, "export_file", json!({"handle":handle}));
        match case {
            "revoke" => w.auth.dismiss_export(channel, handle),
            "stop" => w.auth.stop(channel),
            "expire" => w.auth.retain(|_, g| {
                g.unwrap()
                    .expire_export(std::time::Instant::now() + std::time::Duration::from_secs(301));
                true
            }),
            "reopen" => w.cache = Arc::new(ModelCache::new(modules::kinds())),
            "edit" => {
                let view = w.project.create_view(&w.reg).unwrap();
                let mut cb = project::ChangeBuilder::from(&view);
                let _ =
                    view.create_document::<DrawingModule>(&mut cb, "/Later".try_into().unwrap());
                w.project.apply_changes(cb, &w.reg).unwrap();
            }
            "disconnect" => (),
            _ => unreachable!(),
        }
        let live = || case != "disconnect" || std::fs::read_dir(&w.dir).unwrap().next().is_none();
        let result = w
            .auth
            .finish(channel, &mut w.project, &w.cache, &w.reg, done, live);
        assert!(result.is_err(), "{case}");
        assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0, "{case}");
    }
}

#[test]
fn no_path_overwrite_archive_or_retargeting_on_the_wire() {
    let grant = Uuid::new_v4();
    let mut request =
        json!({"grant":grant,"document":Uuid::new_v4(),"format":"step","revision":Uuid::new_v4()});
    let delivery = json!({"grant":grant,"handle":Uuid::new_v4()});
    for (name, args) in [("request_export", &request), ("export_file", &delivery)] {
        assert!(Call::parse(name, args.clone()).is_ok());
        for key in [
            "path",
            "file",
            "destination",
            "overwrite",
            "branch",
            "project",
            "request_id",
        ] {
            let mut changed = args.clone();
            changed[key] = json!("private");
            assert_eq!(Call::parse(name, changed), Err(Error::Invalid));
        }
    }
    for key in ["format", "document", "revision"] {
        let mut changed = delivery.clone();
        changed[key] = request[key].clone();
        assert_eq!(Call::parse("export_file", changed), Err(Error::Invalid));
    }
    for kind in [
        "cadara",
        "zip",
        "ascii_stl",
        "STL",
        ".obj",
        "three_mf",
        "project",
    ] {
        request["format"] = json!(kind);
        assert_eq!(
            Call::parse("request_export", request.clone()),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn cancel_or_stop_while_the_worker_is_staging_cleans_every_format() {
    for stop in [false, true] {
        for fmt in ["step", "pdf", "3mf", "stl", "obj"] {
            let mut w = Window::new();
            let id = w.connect();
            let doc = if fmt == "pdf" { w.drawing } else { w.part };
            let handle = w.request(id, doc, fmt);
            let path = w.dir.join(format!("pending.{fmt}"));
            w.auth.approve_export(id, handle, &path).unwrap();
            let (resume, worker) = w.pause_sync(id, handle);
            assert!(!path.exists());
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 1);
            if stop {
                w.auth.stop(id);
            } else {
                w.auth.dismiss_export(id, handle);
            }
            resume.send(()).unwrap();
            let done = worker.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(w.finish(id, done).is_err());
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
        }
    }
}

#[cfg(unix)]
#[test]
fn replacing_the_folder_cannot_move_delivery_or_cleanup() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let dir = w.dir.join("chosen");
    let old = w.dir.join("old");
    std::fs::create_dir(&dir).unwrap();
    w.auth
        .approve_export(channel, handle, &dir.join("part.step"))
        .unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let name = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    std::fs::rename(&dir, &old).unwrap();
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join(&name), b"another writer").unwrap();
    assert!(w.finish(channel, done).is_err());
    assert_eq!(std::fs::read_dir(&old).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"another writer");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn approval_observing_an_edit_cannot_refresh_a_partly_delivered_render() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mut w = Window::new();
    let ipc = PathBuf::from(format!("/tmp/cadara-export-{}", Uuid::new_v4()));
    let mut listener = desktop_mcp::transport::Listener::start_in(&ipc).unwrap();
    let mut socket = UnixStream::connect(ipc.join("window.sock")).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    socket.write_all(b"CADARA/1\n").unwrap();
    assert!(listener.poll().is_empty());
    socket.read_exact(&mut [0; 10]).unwrap();
    socket.write_all(b"{\"name\":\"render\"}\n").unwrap();
    let id = listener.poll()[0].channel.id;
    w.approve(id);
    let handle = w.request(id, w.part, "step");
    w.auth.respond(
        &mut listener,
        id,
        json!({"result":{"image_png":"x".repeat(1024*1024)}}),
    );
    assert!(listener.sending(id));
    let view = w.project.create_view(&w.reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<DrawingModule>(&mut cb, "/Later".try_into().unwrap());
    w.project.apply_changes(cb, &w.reg).unwrap();
    w.auth.check(id, &w.project, &w.cache, &w.reg).unwrap();
    assert!(w
        .auth
        .approve_export(id, handle, &w.dir.join("model.step"))
        .is_err());
    w.auth.guard_replies(&mut listener, |auth, id| {
        auth.check(id, &w.project, &w.cache, &w.reg)
    });
    assert!(!listener.is_live(id));
    let mut partial = Vec::new();
    socket.read_to_end(&mut partial).unwrap();
    assert!(!partial.is_empty() && !partial.ends_with(b"\n"));
    drop(listener);
    std::fs::remove_dir_all(ipc).unwrap();
}

#[test]
fn branch_switch_does_not_make_another_document_exportable() {
    let mut w = Window::new();
    let channel = w.connect();
    let other = project::BranchId::new();
    w.project.create_branch(other, "Private", &w.reg).unwrap();
    w.project.switch_branch(other);
    let view = w.project.create_view(&w.reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let private = view
        .create_document::<DrawingModule>(&mut cb, "/Private".try_into().unwrap())
        .id
        .uuid();
    w.project.apply_changes(cb, &w.reg).unwrap();
    let done = w.run(channel, "documents", json!({}));
    let revision = w.finish(channel, done).unwrap()["revision"].clone();
    for (doc, fmt, rev) in [
        (private, "pdf", revision.clone()),
        (w.part, "pdf", revision.clone()),
        (w.drawing, "step", revision.clone()),
        (w.drawing, "stl", revision.clone()),
        (w.drawing, "3mf", revision.clone()),
        (w.drawing, "obj", revision),
        (w.part, "step", json!(Uuid::new_v4())),
    ] {
        assert!(w
            .begin(
                channel,
                "request_export",
                json!({"document":doc,"format":fmt,"revision":rev})
            )
            .is_err());
    }
    let handle = w.request(channel, w.part, "step");
    let path = w.dir.join("original.step");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let mut other_project = Project::new();
    assert!(w
        .auth
        .finish(channel, &mut other_project, &w.cache, &w.reg, done, || true)
        .is_err());
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn replacing_the_temporary_file_does_not_publish_or_remove_the_substitute() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let path = w.dir.join("approved.step");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let temp = std::fs::read_dir(&w.dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::remove_file(&temp).unwrap();
    std::fs::write(&temp, b"substitute").unwrap();
    assert!(w.finish(channel, done).is_err());
    assert!(!path.exists());
    assert_eq!(std::fs::read(temp).unwrap(), b"substitute");
}

#[test]
fn quitting_during_sync_removes_the_temporary_file_before_kernel_exit() {
    const CHILD: &str = "CADARA_TEST_EXPORT_QUIT_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut w = Window::new();
        let id = w.connect();
        let handle = w.request(id, w.drawing, "pdf");
        let path = PathBuf::from(dir).join("quit.pdf");
        w.auth.approve_export(id, handle, &path).unwrap();
        let (_resume, worker) = w.pause_sync(id, handle);
        w.auth.workers.push((id, worker));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        // As in close_window: discard the grants and receivers, then end
        // the process even if the kernel thread is still stuck in sync.
        println!("sync paused");
        w.auth.clear();
        drop(w);
        workspace_kit::background::exit();
        panic!("the paused worker is still running");
    }
    let w = Window::new();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--nocapture",
            "quitting_during_sync_removes_the_temporary_file_before_kernel_exit",
        ])
        .env(CHILD, &w.dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("sync paused"));
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

impl Window {
    fn approve_own(&mut self, channel: Uuid) {
        let view = self.project.create_view(&self.reg).unwrap();
        let name = "Sample".to_owned();
        let target =
            Target::new(self.dir.clone(), name, &self.project, &self.cache, &view).unwrap();
        let open = Open {
            project: &mut self.project,
            cache: &self.cache,
            reg: &self.reg,
        };
        self.auth
            .approve(channel, &target, Role::Own, open, || true)
            .unwrap();
    }

    fn idea(&mut self, channel: Uuid, name: &str) -> Value {
        let args = json!({"grant":self.auth.get(channel).unwrap().id,"name":name});
        let call = Call::parse("create_branch", args).unwrap();
        let open = Open {
            project: &mut self.project,
            cache: &self.cache,
            reg: &self.reg,
        };
        let made = self.auth.create_branch(channel, open, &call, || true);
        made.unwrap()["branch"].clone()
    }
}

#[test]
fn a_file_comes_from_the_branch_that_asked_and_the_person_sees_one_request() {
    let mut w = Window::new();
    let channel = Uuid::new_v4();
    w.auth.connect(channel, "A".into());
    w.approve_own(channel);
    let first = w.auth.get(channel).unwrap().target.branch;
    let handle = w.request(channel, w.part, "stl");
    let second = w.idea(channel, "round base");
    let done = w.run(channel, "documents", json!({}));
    let revision = w.finish(channel, done).unwrap()["revision"].clone();
    let args = json!({"revision":revision,"document":w.part,"format":"stl"});
    assert!(matches!(
        w.begin(channel, "request_export", args.clone()),
        Err(Error::ExportWaiting)
    ));
    let path = w.dir.join("first.stl");
    let (on, export) = w.auth.export(channel).unwrap();
    assert_eq!((on.target.branch, export.handle), (first, handle));
    w.auth.approve_export(channel, handle, &path).unwrap();
    // The current branch is the second, which never issued this handle.
    for branch in [None, Some(&second)] {
        let mut args = json!({"handle":handle});
        if let Some(branch) = branch {
            args["branch"] = branch.clone();
        }
        assert!(matches!(
            w.begin(channel, "export_file", args),
            Err(Error::Stale)
        ));
    }
    let done = w.run(
        channel,
        "export_file",
        json!({"handle":handle,"branch":first}),
    );
    // Another idea does not withdraw the approval.
    w.idea(channel, "square base");
    let reply = w.finish(channel, done).unwrap();
    assert_eq!(reply["result"]["state"], "exported");
    assert_eq!(reply["branch"], json!(first));
    check_boxes(&std::fs::read(path).unwrap(), "stl", false);
    let mut args = args;
    args["branch"] = second;
    let Dispatch::Retry(reply) = w.begin(channel, "request_export", args).unwrap() else {
        panic!()
    };
    assert_eq!(reply["result"]["state"], "pending");
}

/// A connection with the ideas `first` and `second` that waits for the reply to a call.
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct Waiting {
    w: Window,
    listener: desktop_mcp::transport::Listener,
    _socket: std::os::unix::net::UnixStream,
    ipc: PathBuf,
    id: Uuid,
    first: project::BranchId,
    second: project::BranchId,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Waiting {
    fn new() -> Self {
        use std::io::{Read, Write};
        let mut w = Window::new();
        let ipc = PathBuf::from(format!("/tmp/cadara-export-{}", Uuid::new_v4()));
        let mut listener = desktop_mcp::transport::Listener::start_in(&ipc).unwrap();
        let mut socket = std::os::unix::net::UnixStream::connect(ipc.join("window.sock")).unwrap();
        socket.write_all(b"CADARA/1\n").unwrap();
        assert!(listener.poll().is_empty());
        socket.read_exact(&mut [0; 10]).unwrap();
        socket.write_all(b"{\"name\":\"render\"}\n").unwrap();
        let id = listener.poll()[0].channel.id;
        w.auth.connect(id, "A".into());
        w.approve_own(id);
        let first = w.auth.get(id).unwrap().target.branch;
        let second = serde_json::from_value(w.idea(id, "round base")).unwrap();
        Self {
            w,
            listener,
            _socket: socket,
            ipc,
            id,
            first,
            second,
        }
    }

    /// Sends the start of a long reply to the call `name` with `args`.
    fn half_send(&mut self, name: &str, args: Value) {
        let done = self.w.run(self.id, name, args);
        self.w.finish(self.id, done).unwrap();
        let image = json!({"result":{"image_png":"x".repeat(1024*1024)}});
        self.w.auth.respond(&mut self.listener, self.id, image);
        assert!(self.listener.sending(self.id));
    }

    /// Whether the connection goes on, as the window finds before it sends more.
    fn goes_on(&mut self) -> bool {
        let w = &mut self.w;
        w.auth.guard_replies(&mut self.listener, |auth, id| {
            auth.check(id, &w.project, &w.cache, &w.reg)
        });
        self.listener.is_live(self.id)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.ipc);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_partly_sent_reply_stops_only_when_its_own_branch_changes() {
    let mut waiting = Waiting::new();
    let (first, second) = (waiting.first, waiting.second);
    // The reply is about the first branch while the second is current.
    waiting.half_send("documents", json!({"branch":first}));
    for (branch, live) in [(second, true), (first, false)] {
        let w = &mut waiting.w;
        w.project.switch_branch(branch);
        let view = w.project.create_view(&w.reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let _ = view.create_document::<DrawingModule>(&mut cb, "/Later".try_into().unwrap());
        w.project.apply_changes(cb, &w.reg).unwrap();
        assert_eq!(waiting.goes_on(), live);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_partly_sent_comparison_stops_when_either_of_its_branches_goes() {
    for compared in [true, false] {
        let mut waiting = Waiting::new();
        let (first, second) = (waiting.first, waiting.second);
        let third = waiting.w.idea(waiting.id, "tall");
        let with = if compared { json!(second) } else { third };
        let args = json!({"branch":first,"with":with});
        waiting.half_send("compare_branches", args);
        let w = &mut waiting.w;
        w.project.delete_branch(second, &w.reg).unwrap();
        assert_eq!(waiting.goes_on(), !compared);
    }
}
