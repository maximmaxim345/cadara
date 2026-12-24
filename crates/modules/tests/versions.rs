//! A project this build saves holds both modules at version 4, a build that registers them at an
//! earlier version (`docs/specs/saved-format.md` section 2) refuses it as saved by a newer
//! `CADara`, and a project saved at version 1 opens.

use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use module::Module;
use project::{ChangeBuilder, ModuleRegistry, Project};
use serde_json::Value;
use std::io::Read;
use std::marker::PhantomData;

/// `M` as an earlier build registered it.
#[derive(Clone, Default, Debug)]
struct AtVersion<const VERSION: u32, M>(PhantomData<M>);

impl<const VERSION: u32, M: Module> Module for AtVersion<VERSION, M> {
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
        VERSION
    }
}

fn registry_at<const VERSION: u32>() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<AtVersion<VERSION, ModelingModule>>();
    reg.register::<AtVersion<VERSION, AssemblyModule>>();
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
fn a_new_project_holds_both_modules_at_version_4() {
    let modules = modules_of(&saved_project());
    assert_eq!(modules[ModelingModule::uuid().to_string()], 4);
    assert_eq!(modules[AssemblyModule::uuid().to_string()], 4);
}

#[test]
fn a_build_before_a_bump_refuses_a_new_project() {
    let saved = saved_project();
    for earlier in [registry_at::<1>(), registry_at::<2>(), registry_at::<3>()] {
        let error = Project::from_bytes(&saved, &earlier)
            .expect_err("earlier builds refuse files of later module versions");
        assert_eq!(
            error.to_string(),
            "This project was saved by a newer CADara. Update CADara to open it."
        );
    }
}

#[test]
fn a_project_saved_at_version_1_opens_and_saves_at_version_4() {
    let old = baseline("example-desk-lamp");
    let modeling = ModelingModule::uuid().to_string();
    let assembly = AssemblyModule::uuid().to_string();
    assert_eq!(modules_of(&old)[&modeling], 1);
    assert_eq!(modules_of(&old)[&assembly], 1);
    let reg = modules::registry();
    let project = Project::from_bytes(&old, &reg).expect("a version 1 project opens");
    project.create_view(&reg).expect("it replays");
    let resaved = project.to_bytes(&reg).expect("it saves");
    assert_eq!(modules_of(&resaved)[&modeling], 4);
    assert_eq!(modules_of(&resaved)[&assembly], 4);
}
