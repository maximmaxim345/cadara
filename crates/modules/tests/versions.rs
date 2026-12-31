//! A project this build saves holds the module versions of `docs/specs/saved-format.md` section 2,
//! a build that registers an older one refuses it as saved by a newer `CADara`, and a project
//! saved at version 1 opens.

use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use modeling_module::ModelingModule;
use module::Module;
use project::{ChangeBuilder, ModuleRegistry, Project};
use serde_json::Value;
use std::io::Read;
use std::marker::PhantomData;

/// `M` as a build at its version `V` registered it.
#[derive(Clone, Default, Debug)]
struct AtVersion<M, const V: u32>(PhantomData<M>);

impl<M: Module, const V: u32> Module for AtVersion<M, V> {
    type PersistentData = M::PersistentData;
    type PersistentUserData = M::PersistentUserData;
    type SessionData = M::SessionData;
    type SharedData = M::SharedData;

    fn name() -> String {
        M::name()
    }

    fn uuid() -> uuid::Uuid {
        M::uuid()
    }

    fn version() -> u32 {
        V
    }
}

fn registry_at<const V: u32>() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<AtVersion<ModelingModule, V>>();
    reg.register::<AtVersion<AssemblyModule, V>>();
    reg
}

/// A project holding a part and an assembly, saved by this build.
fn saved_project() -> Vec<u8> {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let _ =
        view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().expect("a valid path"));
    let _ = view
        .create_document::<AssemblyModule>(&mut cb, "/Assembly".try_into().expect("a valid path"));
    project
        .apply_changes(cb, &reg)
        .expect("the documents apply");
    project.to_bytes(&reg).expect("the project saves")
}

fn modules_of(bytes: &[u8]) -> Value {
    let body: Value =
        serde_json::from_slice(&project::format::decode(bytes).expect("a CADara file"))
            .expect("the body is JSON");
    body["modules"].clone()
}

fn baseline(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../cadara/tests/data/baselines/{name}.cadara",
        env!("CARGO_MANIFEST_DIR")
    );
    let file = std::fs::File::open(path).expect("the baseline exists");
    let mut zip = zip::ZipArchive::new(file).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    log
}

#[test]
fn a_new_project_holds_today_s_module_versions() {
    let modules = modules_of(&saved_project());
    assert_eq!(
        modules[ModelingModule::uuid().to_string()],
        ModelingModule::version()
    );
    assert_eq!(
        modules[AssemblyModule::uuid().to_string()],
        AssemblyModule::version()
    );
}

#[test]
fn a_build_before_a_bump_refuses_a_new_project() {
    for older in [registry_at::<1>(), registry_at::<2>()] {
        let error = Project::from_bytes(&saved_project(), &older)
            .expect_err("older builds refuse files of this one");
        assert_eq!(error.to_string(), project::format::NEWER_CADARA);
    }
}

#[test]
fn a_project_saved_at_version_1_opens_and_saves_at_today_s_versions() {
    let old = baseline("example-desk-lamp");
    let modeling = ModelingModule::uuid().to_string();
    let assembly = AssemblyModule::uuid().to_string();
    assert_eq!(modules_of(&old)[&modeling], 1);
    assert_eq!(modules_of(&old)[&assembly], 1);
    let reg = modules::registry();
    let project = Project::from_bytes(&old, &reg).expect("a version 1 project opens");
    project.create_view(&reg).expect("it replays");
    let resaved = project.to_bytes(&reg).expect("it saves");
    assert_eq!(modules_of(&resaved)[&modeling], ModelingModule::version());
    assert_eq!(modules_of(&resaved)[&assembly], AssemblyModule::version());
}

#[test]
fn a_project_without_a_drawing_opens_in_a_build_without_drawings() {
    let modules = modules_of(&saved_project());
    let drawing = DrawingModule::uuid().to_string();
    assert!(modules.get(&drawing).is_none(), "{modules}");
}

#[test]
fn a_build_without_drawings_refuses_a_project_with_one() {
    let with_drawing = baseline("drawing");
    let drawing = DrawingModule::uuid().to_string();
    assert_eq!(modules_of(&with_drawing)[&drawing], 1);

    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register::<AssemblyModule>();
    let versions = serde_json::from_value(modules_of(&with_drawing)).expect("module versions");
    assert!(matches!(
        reg.check_versions(&versions),
        Err(project::VersionError::Unknown(_))
    ));
    assert!(Project::from_bytes(&with_drawing, &reg).is_err());
}

/// A build that knows only some of what a drawing can hold would drop the rest on its next save.
#[test]
fn a_build_before_a_bump_of_the_drawings_refuses_a_project_with_one() {
    let reg = modules::registry();
    let opened = Project::from_bytes(&baseline("drawing"), &reg).expect("an older drawing opens");
    let saved = opened.to_bytes(&reg).expect("it saves");
    let drawing = DrawingModule::uuid().to_string();
    assert_eq!(modules_of(&saved)[&drawing], DrawingModule::version());

    let mut older = ModuleRegistry::new();
    older.register::<ModelingModule>();
    older.register::<AssemblyModule>();
    older.register::<AtVersion<DrawingModule, 4>>();
    let error = Project::from_bytes(&saved, &older).expect_err("the drawing is newer");
    assert_eq!(error.to_string(), project::format::NEWER_CADARA);
}
