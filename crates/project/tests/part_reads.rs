//! A cache that read one part of a data holds while that part holds, as the module compares it.

use module::{DataSection, Module};
use project::{
    CacheValidator, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, TrackedProjectView,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

const SHAPE: &str = "shape";

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct Labeled {
    shape: i32,
    label: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Set {
    Shape(i32),
    Label(i32),
}

impl DataSection for Labeled {
    type Args = Set;

    fn apply(&mut self, args: Set) {
        match args {
            Set::Shape(shape) => self.shape = shape,
            Set::Label(label) => self.label = label,
        }
    }

    fn undo_history_name(_: &Set) -> String {
        "Set".into()
    }

    fn part_eq(&self, other: &Self, part: &str) -> bool {
        match part {
            SHAPE => self.shape == other.shape,
            _ => self == other,
        }
    }
}

#[derive(Clone, Default, Debug)]
struct LabeledModule;

impl Module for LabeledModule {
    type PersistentData = Labeled;
    type PersistentUserData = Labeled;
    type SessionData = Labeled;
    type SharedData = Labeled;

    fn name() -> String {
        "Labeled".into()
    }

    fn uuid() -> Uuid {
        uuid::uuid!("2f7d5c0e-56a4-4c55-a0f3-6b1f4f7d1a01")
    }

    fn version() -> u32 {
        1
    }
}

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
    data: DataId,
}

impl Fixture {
    fn new() -> Self {
        let mut reg = ModuleRegistry::new();
        reg.register::<LabeledModule>();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.create_data::<LabeledModule>(&mut cb);
        project.apply_changes(cb, &reg).unwrap();
        Self { reg, project, data }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn set(&mut self, set: Set) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        view.open_data_by_id::<LabeledModule>(self.data)
            .unwrap()
            .apply_persistent(set, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// What reading `part` of the data on `view` records, the whole data for `None`.
    fn read(&self, view: &Arc<ProjectView>, part: Option<&'static str>) -> CacheValidator {
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        let data = tracked.open_data_by_id::<LabeledModule>(self.data).unwrap();
        let _ = match part {
            Some(part) => data.persistent_part(part),
            None => data.persistent(),
        };
        recorder.freeze()
    }
}

#[test]
fn a_part_read_holds_through_a_change_outside_the_part() {
    let mut f = Fixture::new();
    let before = f.view();
    let (part, whole) = (f.read(&before, Some(SHAPE)), f.read(&before, None));
    f.set(Set::Label(4));
    let labeled = f.view();
    assert!(part.is_cache_valid(&before, &labeled));
    assert!(!whole.is_cache_valid(&before, &labeled));
    f.set(Set::Shape(2));
    assert!(!part.is_cache_valid(&before, &f.view()));
}

#[test]
fn a_part_the_module_does_not_name_is_the_whole_data() {
    let mut f = Fixture::new();
    let before = f.view();
    let unnamed = f.read(&before, Some("colour"));
    f.set(Set::Label(4));
    assert!(!unnamed.is_cache_valid(&before, &f.view()));
}

#[test]
fn a_part_read_keeps_its_part_through_serde() {
    let mut f = Fixture::new();
    let before = f.view();
    let json = serde_json::to_string(&f.read(&before, Some(SHAPE))).unwrap();
    let read: CacheValidator = serde_json::from_str(&json).unwrap();
    f.set(Set::Label(4));
    assert!(read.is_cache_valid(&before, &f.view()));
    f.set(Set::Shape(2));
    assert!(!read.is_cache_valid(&before, &f.view()));
}
