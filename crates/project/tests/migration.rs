mod common;
use common::MinimalTestModule;
use module::{DataSection, Module};
use project::*;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

thread_local! {
    static STEPS: RefCell<Vec<(&'static str, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Renamed its args field `a` to `b` in version 2 and `b` to `num` in version 3.
#[derive(Clone, Default, Debug)]
struct RenamingModule;

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
struct Count {
    num: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct SetNum {
    num: i32,
}

impl DataSection for Count {
    type Args = SetNum;

    fn apply(&mut self, args: SetNum) {
        self.num = args.num;
    }

    fn undo_history_name(_: &SetNum) -> String {
        String::new()
    }
}

fn rename(kind: &'static str, from_version: u32, args: &mut serde_json::Value) {
    STEPS.with(|steps| steps.borrow_mut().push((kind, from_version)));
    let (old, new) = match from_version {
        1 => ("a", "b"),
        2 => ("b", "num"),
        _ => unreachable!("version 3 is the newest"),
    };
    let args = args.as_object_mut().unwrap();
    let value = args.remove(old).unwrap();
    args.insert(new.to_string(), value);
}

impl Module for RenamingModule {
    type PersistentData = Count;
    type PersistentUserData = Count;
    type SessionData = Count;
    type SharedData = Count;

    fn name() -> String {
        String::new()
    }
    fn uuid() -> uuid::Uuid {
        uuid::uuid!("d3dc3179-d7fa-47d4-88c5-eb9120ad1b8b")
    }
    fn version() -> u32 {
        3
    }
    fn migrate_args(from_version: u32, args: &mut serde_json::Value) {
        rename("args", from_version, args);
    }
    fn migrate_user_args(from_version: u32, args: &mut serde_json::Value) {
        rename("user args", from_version, args);
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<RenamingModule>();
    reg.register::<MinimalTestModule>();
    reg
}

/// A project whose data of [`RenamingModule`] got 5 as persistent and 7 as user args, and the data.
fn project(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = *view
        .create_document::<RenamingModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<RenamingModule>();
    let _ = view.create_document::<MinimalTestModule>(&mut cb, "/m".try_into().unwrap());
    project.apply_changes(cb, reg).unwrap();

    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data_view = view.open_data_by_id::<RenamingModule>(data).unwrap();
    data_view.apply_persistent(SetNum { num: 5 }, &mut cb);
    project.apply_changes(cb, reg).unwrap();

    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data_view = view.open_data_by_id::<RenamingModule>(data).unwrap();
    data_view.apply_persistent_user(SetNum { num: 7 }, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
    (project, data)
}

/// `project` saved with its [`RenamingModule`] args in their version 1 form and `modules` as its module versions.
fn saved_at(project: &Project, reg: &ModuleRegistry, modules: &[(uuid::Uuid, u32)]) -> Vec<u8> {
    let json = format::decode(&project.to_bytes(reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    for (module, version) in modules {
        body["modules"][module.to_string()] = (*version).into();
    }
    for entry in body["log"].as_array_mut().unwrap() {
        let Some(payload) = entry["payload"].as_object_mut() else {
            continue;
        };
        for (_, changes) in payload
            .iter_mut()
            .filter(|(kind, _)| matches!(kind.as_str(), "Changes" | "UserState"))
        {
            for change in changes.as_array_mut().unwrap() {
                for kind in ["Transaction", "UserTransaction"] {
                    let Some(args) = change.get_mut(kind).map(|change| &mut change["args"]) else {
                        continue;
                    };
                    if args["module"] == RenamingModule::uuid().to_string() {
                        args["data"] = serde_json::json!({ "a": args["data"]["num"] });
                    }
                }
            }
        }
    }
    format::encode(&serde_json::to_vec(&body).unwrap())
}

fn steps() -> Vec<(&'static str, u32)> {
    STEPS.with(|steps| steps.take())
}

#[test]
fn older_args_load_migrated_one_step_at_a_time() {
    let reg = registry();
    let (project, data) = project(&reg);
    let bytes = saved_at(&project, &reg, &[(RenamingModule::uuid(), 1)]);

    let loaded = Project::from_bytes(&bytes, &reg).unwrap();

    assert_eq!(
        steps(),
        [("args", 1), ("args", 2), ("user args", 1), ("user args", 2)]
    );
    let view = loaded.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<RenamingModule>(data).unwrap();
    assert_eq!((data.persistent.num, data.persistent_user.num), (5, 7));
}

#[test]
fn current_files_load_without_migrating() {
    let reg = registry();
    let (project, _) = project(&reg);
    let bytes = project.to_bytes(&reg).unwrap();

    Project::from_bytes(&bytes, &reg).unwrap();

    assert_eq!(steps(), []);
}

#[test]
fn a_newer_module_is_refused_before_migrating_the_others() {
    let reg = registry();
    let (project, _) = project(&reg);
    let modules = [(RenamingModule::uuid(), 1), (MinimalTestModule::uuid(), 2)];
    let bytes = saved_at(&project, &reg, &modules);

    assert!(matches!(
        Project::from_bytes(&bytes, &reg),
        Err(FromBytesError::Version(VersionError::Newer(module)))
            if module == ModuleId::from_module::<MinimalTestModule>()
    ));
    assert_eq!(steps(), []);
}
