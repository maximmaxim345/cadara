//! What a Delete question named when it opened, which another window may have replaced since.

use super::{words, App};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use storage::fs::{store, FolderId};

#[derive(Debug, PartialEq, Eq)]
pub struct Project {
    pub path: PathBuf,
    folder: FolderId,
    pub documents: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    folder: FolderId,
    /// Every folder in it with a log, as the listing may not know of one another window made.
    pub projects: BTreeMap<PathBuf, FolderId>,
}

impl App {
    /// The question about the project at `path` as it is now, `None` when its folder is gone.
    pub(super) fn project_question(&mut self, path: &Path) -> Option<Project> {
        // The listing keeps a card whose log is of the same second, so this one is read again.
        self.home_listing.projects.retain(|card| card.path != path);
        self.rescan();
        Some(Project {
            path: path.to_owned(),
            folder: self.project_folder(path)?,
            documents: self.home_listing.project(path)?.documents.read()?.len(),
        })
    }

    /// The question about the collection `name`, `None` when its folder is gone or now a project.
    pub(super) fn collection_question(name: &str) -> Option<Collection> {
        let path = storage::layout::projects_root().join(name);
        let holds_log = |dir: &Path| store().exists(&storage::layout::log_path(dir));
        let folder = store().folder_id(&path).ok()?;
        if holds_log(&path) {
            return None;
        }
        let mut projects = BTreeMap::new();
        for entry in store().list(&path).ok()? {
            if entry.is_dir && holds_log(&entry.path) {
                let id = store().folder_id(&entry.path).ok()?;
                projects.insert(entry.path, id);
            }
        }
        Some(Collection {
            name: name.to_owned(),
            folder,
            projects,
        })
    }

    pub(super) fn delete_expired(&mut self) {
        self.rescan();
        self.report_file_error(words::projects_delete_changed().to_string());
    }
}
