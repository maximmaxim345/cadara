//! What a Delete question covered when it opened.

use super::{words, App};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use storage::fs::{store, FolderId, Hold, Revision};
use storage::layout::{log_path, projects_root};

#[derive(Debug, PartialEq, Eq)]
pub struct Project {
    pub path: PathBuf,
    folder: FolderId,
    log: Revision,
    pub documents: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    folder: FolderId,
    pub projects: BTreeMap<PathBuf, FolderId>,
}

impl App {
    pub(super) fn project_question(&self, path: &Path) -> Option<Project> {
        let documents = self.home_listing.project(path)?.documents.len();
        let folder = store().folder_id(path).ok()?;
        let bytes = store().read(&log_path(path)).ok()?;
        Some(Project {
            path: path.to_owned(),
            folder,
            log: Revision::of(&bytes),
            documents,
        })
    }

    pub(super) fn collection_question(&self, name: &str) -> Option<Collection> {
        let path = projects_root().join(name);
        let folder = store().folder_id(&path).ok()?;
        let mut projects = BTreeMap::new();
        let own_log = log_path(&path);
        for entry in store().list_whole(&path).ok()? {
            if entry.path == own_log {
                return None;
            }
            if !entry.is_dir {
                continue;
            }
            // A failed lookup must not count an unreadable project as absent.
            let log = log_path(&entry.path);
            if store()
                .list_whole(&entry.path)
                .ok()?
                .iter()
                .any(|file| file.path == log)
            {
                let id = store().folder_id(&entry.path).ok()?;
                projects.insert(entry.path, id);
            }
        }
        let listed = self.collection_projects(name);
        if projects.len() != listed.len() || !listed.iter().all(|p| projects.contains_key(p)) {
            return None;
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

    /// Keep other windows from replacing the folder or saving a new document
    /// between the last check and the move to Trash.
    pub(super) fn check_project(&self, question: &Project) -> Option<(Hold, Hold)> {
        let folders = storage::fs::lock_folders(&projects_root()).ok()?;
        if store().folder_id(&question.path).ok()? != question.folder {
            return None;
        }
        let log = store().lock_exclusive(&log_path(&question.path)).ok()?;
        (self.project_question(&question.path).as_ref() == Some(question)).then_some((folders, log))
    }

    pub(super) fn check_collection(&self, question: &Collection) -> Option<Hold> {
        let folders = storage::fs::lock_folders(&projects_root()).ok()?;
        (self.collection_question(&question.name).as_ref() == Some(question)).then_some(folders)
    }
}
