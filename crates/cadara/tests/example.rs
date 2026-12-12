//! The example project a fresh library starts with.

use assembly_module::AssemblyModule;
use cadara_lib::ui::example::{add_to_fresh, PROJECT, PROJECT_LOG};
use cadara_lib::ui::files::deserialize_project;
use cadara_lib::ui::library::{log_path, scan, Listing};
use model_cache::{ModelCache, Shown};
use modeling_module::ModelingModule;
use project::ProjectSource;
use std::path::PathBuf;
use std::sync::Arc;

const DOCUMENTS: [&str; 33] = [
    "Axle",
    "Balance",
    "Boom",
    "Bushing",
    "Collar",
    "Desk lamp",
    "Elbow",
    "Eye",
    "Ferrule",
    "Fork",
    "Globe",
    "Grommet",
    "Kingpin",
    "Lampholder",
    "Lantern",
    "Lead",
    "Pedestal",
    "Plinth",
    "Reach",
    "Reflector",
    "Riser",
    "Rivet",
    "Saddle",
    "Sleeve",
    "Spine",
    "Spring-pin",
    "Stile",
    "Strap",
    "Stud",
    "Tension",
    "Tie",
    "Trunnion",
    "Yoke",
];

fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    reg
}

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-example-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn the_bundled_example_builds_without_errors_or_warnings() {
    let reg = registry();
    let project = deserialize_project(PROJECT_LOG, &reg).unwrap();
    let view = Arc::new(project.create_view(&reg).unwrap());
    let cache = ModelCache::new();
    let mut names = Vec::new();
    for document in view.documents() {
        names.push(document.name().into_owned());
        let shown = cache.shown(&view, document.primary()).unwrap();
        let model = shown.model();
        assert!(
            model.errors.is_empty(),
            "{}: {:?}",
            document.name(),
            model.errors
        );
        assert!(
            model.warnings.is_empty(),
            "{}: {:?}",
            document.name(),
            model.warnings
        );
        if let Shown::Assembly(assembly) = &shown {
            assert!(
                assembly.instance_errors.is_empty(),
                "{:?}",
                assembly.instance_errors
            );
            assert!(
                assembly.joint_errors.is_empty(),
                "{:?}",
                assembly.joint_errors
            );
            assert!(
                assembly.joint_warnings.is_empty(),
                "{:?}",
                assembly.joint_warnings
            );
        }
    }
    names.sort_unstable();
    assert_eq!(names, DOCUMENTS);
}

#[test]
fn a_fresh_library_gets_the_example_project() {
    let reg = registry();
    let root = fresh_root();
    std::fs::write(root.join(".DS_Store"), b"").unwrap();

    let path = add_to_fresh(&root, &reg).unwrap().unwrap();

    let listing = scan(&root, &reg, &Listing::default(), &[]);
    let card = listing.project(&path).unwrap();
    assert_eq!(
        (card.name.as_str(), card.collection.as_str()),
        (PROJECT, "Personal")
    );
    let mut names: Vec<_> = card.documents.iter().map(|d| d.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, DOCUMENTS);
}

#[test]
fn each_library_gets_an_example_project_of_its_own() {
    let reg = registry();
    let ids: Vec<_> = (0..2)
        .map(|_| {
            let path = add_to_fresh(&fresh_root(), &reg).unwrap().unwrap();
            deserialize_project(&std::fs::read(log_path(&path)).unwrap(), &reg)
                .unwrap()
                .uuid()
        })
        .collect();

    assert_ne!(ids[0], ids[1]);
}

#[test]
fn a_deleted_example_never_comes_back() {
    let reg = registry();
    let root = fresh_root();
    let path = add_to_fresh(&root, &reg).unwrap().unwrap();

    std::fs::remove_dir_all(&path).unwrap();

    assert_eq!(add_to_fresh(&root, &reg).unwrap(), None);
    assert!(scan(&root, &reg, &Listing::default(), &[])
        .projects
        .is_empty());
}

#[test]
fn a_library_with_projects_but_no_app_state_gets_no_example() {
    let reg = registry();
    let root = fresh_root();
    let project = root.join("Some project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(log_path(&project), b"a log").unwrap();

    assert_eq!(add_to_fresh(&root, &reg).unwrap(), None);
    let entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["Some project"]);
}
