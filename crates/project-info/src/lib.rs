#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What a project says about itself, kept in its log so it travels with
//! every copy and export (`docs/specs/projects.md`, "Descriptions" and "Tags").
//!
//! It lies in one data without a document that every branch shows alike, at the id fixed for its
//! purpose, so whoever writes first apart writes into the same one. The first text or tag
//! written creates it:
//!
//! ```
//! use project::{ModuleRegistry, Project};
//! use project_info::{info, info_id, set_description};
//!
//! let mut reg = ModuleRegistry::new();
//! project_info::register(&mut reg);
//! let mut project = Project::new();
//! set_description(&mut project, &reg, "Small combustion engine").unwrap();
//!
//! let view = project.create_view(&reg).unwrap();
//! let said = info(&view, info_id(&project));
//! assert_eq!(said.description, "Small combustion engine");
//! ```

use module::{DataSection, Module};
use project::{
    fixed, ApplyError, Change, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView,
    ProjectViewError,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default)]
pub struct ProjectInfoModule {}

impl Module for ProjectInfoModule {
    type PersistentData = ProjectInfo;
    type PersistentUserData = Nothing;
    type SessionData = Nothing;
    type SharedData = Nothing;

    fn name() -> String {
        "Project info".to_string()
    }

    fn uuid() -> uuid::Uuid {
        fixed::PROJECT_INFO_MODULE.uuid()
    }

    fn version() -> u32 {
        2
    }
}

/// What a project says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    /// One paragraph saying what the project is, empty for none.
    #[serde(default)]
    pub description: String,
    /// Words the project is found by, as they were written.
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

impl ProjectInfo {
    /// The tags to show, sorted ignoring case. One written in two ways at the same time shows once.
    #[must_use]
    pub fn shown_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.tags.iter().cloned().collect();
        tags.sort_by_key(|tag| tag.to_lowercase());
        tags.dedup_by(|a, b| same_tag(a, b));
        tags
    }
}

/// A stored change of [`ProjectInfo`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InfoChange {
    SetDescription(String),
    AddTag(String),
    RemoveTag(String),
}

impl DataSection for ProjectInfo {
    type Args = InfoChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            InfoChange::SetDescription(text) => self.description = text,
            InfoChange::AddTag(tag) => {
                self.tags.insert(tag);
            }
            InfoChange::RemoveTag(tag) => {
                self.tags.remove(&tag);
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            InfoChange::SetDescription(_) => "Edit description".to_string(),
            InfoChange::AddTag(_) => "Add tag".to_string(),
            InfoChange::RemoveTag(_) => "Remove tag".to_string(),
        }
    }
}

/// The data sections the module keeps nothing in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nothing {}

impl DataSection for Nothing {
    type Args = ();

    fn apply(&mut self, _args: Self::Args) {}

    fn undo_history_name(_args: &Self::Args) -> String {
        String::new()
    }
}

/// Registers the module in `reg`, its data shown alike on every branch.
pub fn register(reg: &mut ModuleRegistry) {
    reg.register_project_wide::<ProjectInfoModule>();
}

/// The id of the data holding what `project` says about itself, whether or not it exists yet.
#[must_use]
pub fn info_id(project: &Project) -> DataId {
    project.fixed_id(None, fixed::PROJECT_INFO)
}

/// What the project of `view` says about itself in the data `id`, see [`info_id`].
#[must_use]
pub fn info(view: &ProjectView, id: DataId) -> ProjectInfo {
    view.open_data_by_id::<ProjectInfoModule>(id)
        .map_or_default(|data| data.persistent.clone())
}

/// `text` as one paragraph: line breaks, control characters and runs of spaces become one space.
#[must_use]
pub fn paragraph(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Error of changing what a project says about itself.
#[derive(thiserror::Error, Debug)]
pub enum WriteError {
    #[error(transparent)]
    View(#[from] ProjectViewError),
    #[error(transparent)]
    Apply(#[from] ApplyError),
}

/// Makes `text` the project's description as one [`paragraph`], writing nothing when it is already.
///
/// # Errors
/// Returns an error when a module of the project is not registered or it takes no change now.
pub fn set_description(
    project: &mut Project,
    reg: &ModuleRegistry,
    text: &str,
) -> Result<(), WriteError> {
    let text = paragraph(text);
    write(project, reg, |info| {
        (text != info.description)
            .then_some(InfoChange::SetDescription(text))
            .into_iter()
            .collect()
    })
}

/// Whether two tags are the same word, whatever their case.
#[must_use]
pub fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The tags in `text`: a comma separates them, a `#` before one is dropped.
#[must_use]
pub fn split_tags(text: &str) -> Vec<String> {
    text.split(',')
        .map(|tag| paragraph(tag.trim_start().trim_start_matches('#')))
        .filter(|tag| !tag.is_empty())
        .collect()
}

/// Gives the project each of `tags` it does not have yet, in any case, in one entry.
///
/// # Errors
/// Returns an error when a module of the project is not registered or it takes no change now.
pub fn add_tags(
    project: &mut Project,
    reg: &ModuleRegistry,
    tags: impl IntoIterator<Item = String>,
) -> Result<(), WriteError> {
    write(project, reg, |info| {
        let mut has = info.tags.clone();
        let mut changes = Vec::new();
        for tag in tags {
            if !has.iter().any(|other| same_tag(other, &tag)) {
                has.insert(tag.clone());
                changes.push(InfoChange::AddTag(tag));
            }
        }
        changes
    })
}

/// Takes `tag` from the project, in every case it was written.
///
/// # Errors
/// Returns an error when a module of the project is not registered or it takes no change now.
pub fn remove_tag(
    project: &mut Project,
    reg: &ModuleRegistry,
    tag: &str,
) -> Result<(), WriteError> {
    write(project, reg, |info| {
        let written = info.tags.iter().filter(|t| same_tag(t, tag));
        written.cloned().map(InfoChange::RemoveTag).collect()
    })
}

/// Applies what `plan` answers to what the project says now, in one entry Undo of the project
/// takes back. The data is created before it in an entry of its own that no Undo takes back, so
/// it stays for what others write into it.
fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    plan: impl FnOnce(&ProjectInfo) -> Vec<InfoChange>,
) -> Result<(), WriteError> {
    let id = info_id(project);
    let view = project.create_view(reg)?;
    let changes = plan(&info(&view, id));
    if changes.is_empty() {
        return Ok(());
    }
    if view.module_of(id).is_none() {
        let mut ensure = ChangeBuilder::from(&view);
        ensure.push(Change::EnsureData {
            id,
            module: fixed::PROJECT_INFO_MODULE,
            owner: None,
            purpose: fixed::PROJECT_INFO.to_string(),
        });
        project.apply_changes_in(ensure, id, reg)?;
    }
    let mut cb = ChangeBuilder::from(&view);
    for change in changes {
        cb.push(Change::new_transaction::<ProjectInfoModule>(id, change));
    }
    project.apply_changes(cb, reg)?;
    Ok(())
}
