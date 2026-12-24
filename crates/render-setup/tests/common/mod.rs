//! A document kind that exists only in these tests, saving and recalling views through its own
//! [`ViewKind`], and helpers for two replicas of one project.
#![allow(dead_code)]

use module::{DataSection, Module};
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, UserId};
use render_setup::{
    kind_view, Recalled, RenderSetup, RenderSetupChange, SavedView, ViewContent, ViewKind,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Debug, Clone, Default)]
pub struct NoteKind;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes(pub Vec<String>);

impl DataSection for Notes {
    type Args = String;
    fn apply(&mut self, args: String) {
        self.0.push(args);
    }
    fn undo_history_name(_: &String) -> String {
        "Add note".into()
    }
}

/// The notes a user hid.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hidden(pub BTreeSet<u32>);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SetHidden(pub u32, pub bool);

impl DataSection for Hidden {
    type Args = SetHidden;
    fn apply(&mut self, SetHidden(note, hidden): SetHidden) {
        if hidden {
            self.0.insert(note);
        } else {
            self.0.remove(&note);
        }
    }
    fn undo_history_name(_: &SetHidden) -> String {
        "Toggle".into()
    }
}

impl Module for NoteKind {
    type PersistentData = Notes;
    type PersistentUserData = Hidden;
    type SessionData = Notes;
    type SharedData = Notes;
    fn name() -> String {
        "Notes".into()
    }
    fn uuid() -> Uuid {
        Uuid::from_u128(0x5d1c_0f4e_8f1b_4c7e_9a3d_2b6e_7c40_1a99)
    }
    fn version() -> u32 {
        2
    }
}

impl ViewKind for NoteKind {
    fn view_state(
        _data: &Notes,
        user: &Hidden,
        _session: &Notes,
        _saved: &[(Uuid, serde_json::Value)],
    ) -> serde_json::Value {
        serde_json::json!({ "hidden": user.0 })
    }

    fn recall(
        user: &Hidden,
        _view: Uuid,
        _name: &str,
        mut state: serde_json::Value,
    ) -> Result<Recalled<Self>, serde_json::Error> {
        let hidden: BTreeSet<u32> = serde_json::from_value(state["hidden"].take())?;
        let changed = user.0.symmetric_difference(&hidden);
        Ok(Recalled {
            user: changed
                .map(|note| SetHidden(*note, hidden.contains(note)))
                .collect(),
            session: Vec::new(),
        })
    }

    /// Version 1 wrote the hidden notes as `"off"`.
    fn migrate_view_state(from_version: u32, state: &mut serde_json::Value) {
        if from_version == 1 {
            if let Some(off) = state.as_object_mut().and_then(|s| s.remove("off")) {
                state["hidden"] = off;
            }
        }
    }
}

pub fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<NoteKind>();
    render_setup::register(&mut reg);
    reg
}

/// A project holding one document of notes, its id and its primary data.
pub fn project(reg: &ModuleRegistry) -> (Project, DocumentId, DataId) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<NoteKind>(&mut cb, "/Notes".try_into().unwrap());
    let (document, data) = (planned.id, planned.primary);
    project.apply_changes(cb, reg).unwrap();
    (project, document, data)
}

pub fn camera(yaw: f32) -> SavedView {
    SavedView {
        target: [1.0, 2.0, 3.0],
        yaw,
        pitch: 0.4,
        roll: 0.0,
        distance: 120.0,
        orthographic: false,
        window: Some([1440.0, 900.0]),
        face_view: false,
    }
}

/// What the user of `project` sees of the notes, saved as a view content looking along `yaw`.
pub fn content(project: &Project, reg: &ModuleRegistry, data: DataId, yaw: f32) -> ViewContent {
    let view = project.create_view(reg).unwrap();
    let user = view.open_data_by_id::<NoteKind>(data).unwrap();
    ViewContent {
        camera: camera(yaw),
        lens: ViewContent::default_lens(),
        frame: Some([300.0, 60.0, 1140.0, 780.0]),
        aim: None,
        shown: kind_view::<NoteKind>(
            project,
            user.persistent,
            user.persistent_user,
            user.session_data,
        )
        .unwrap(),
    }
}

pub fn hide(project: &mut Project, reg: &ModuleRegistry, data: DataId, note: u32, hidden: bool) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<NoteKind>(data)
        .unwrap()
        .apply_persistent_user(SetHidden(note, hidden), &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

pub fn hidden(project: &Project, reg: &ModuleRegistry, data: DataId) -> BTreeSet<u32> {
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<NoteKind>(data)
        .unwrap()
        .persistent_user
        .0
        .clone()
}

pub fn setup(project: &Project, reg: &ModuleRegistry, document: DocumentId) -> RenderSetup {
    let view = project.create_view(reg).unwrap();
    render_setup::setup(&view, document)
        .cloned()
        .unwrap_or_default()
}

pub fn names(project: &Project, reg: &ModuleRegistry, document: DocumentId) -> Vec<String> {
    setup(project, reg, document)
        .shown_names()
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

pub fn save(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    data: DataId,
    yaw: f32,
) -> Uuid {
    let content = content(project, reg, data, yaw);
    render_setup::save_view(project, reg, document, data, content)
        .unwrap()
        .0
}

pub fn change(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    data: DataId,
    change: RenderSetupChange,
) {
    render_setup::change_view(project, reg, document, data, change).unwrap();
}

/// Recalls `view` for the user of `project`, as user state outside undo.
pub fn recall(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    data: DataId,
    id: Uuid,
) {
    let view = project.create_view(reg).unwrap();
    let named = render_setup::setup(&view, document)
        .unwrap()
        .view(id)
        .unwrap()
        .clone();
    let user = view.open_data_by_id::<NoteKind>(data).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let recalled = render_setup::recall_changes::<NoteKind>(user.persistent_user, &named).unwrap();
    for change in recalled.user {
        user.apply_persistent_user(change, &mut cb);
    }
    project.apply_user_state(cb, reg).unwrap();
}

/// A second replica of `project`, written by another user.
pub fn replica(project: &Project) -> Project {
    project.fork_replica(UserId::new())
}

/// Delivers every entry of `from` to `to`.
pub fn deliver(from: &Project, to: &mut Project, reg: &ModuleRegistry) {
    to.receive(from.log(), reg);
}
