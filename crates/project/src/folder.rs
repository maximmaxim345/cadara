use crate::document::Document;
use crate::module_data::ErasedData;
use crate::{Change, ChangeBuilder, Path, PendingChange, ProjectSource, ProjectView};
use crate::{DataId, DocumentId};
use std::collections::{BTreeSet, HashMap};

/// Error planning [`ProjectView::create_folder`].
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum CreateFolderError {
    #[error("A document or folder with this name already exists here.")]
    NameTaken,
}

/// Error planning [`ProjectView::move_folder`].
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum MoveFolderError {
    #[error("The folder does not exist.")]
    NotFound,
    #[error("A document or folder with this name already exists here.")]
    NameTaken,
    #[error("A folder can not be moved into itself.")]
    IntoItself,
}

/// Error planning [`crate::DocumentView::move_to_folder`].
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum MoveDocumentError {
    #[error("A document or folder with this name already exists here.")]
    NameTaken,
}

impl ProjectView {
    /// Every folder of the project: created ones and those holding documents.
    #[must_use]
    pub fn folders(&self) -> BTreeSet<Path> {
        let mut folders = BTreeSet::new();
        let paths = self
            .folders
            .iter()
            .chain(self.documents.values().filter_map(|d| d.path.as_ref()));
        for path in paths {
            let mut parent = path.parent();
            while let crate::FolderPath::Path(folder) = parent {
                parent = folder.parent();
                folders.insert(folder);
            }
        }
        folders.extend(self.folders.iter().cloned());
        folders
    }

    /// Whether a document or folder already sits at `path`.
    #[must_use]
    pub fn path_taken(&self, path: &Path) -> bool {
        self.documents
            .values()
            .any(|d| d.path.as_ref() == Some(path))
            || self.folders().contains(path)
    }

    /// Plans creating an empty folder at `path`.
    ///
    /// This will not modify the [`crate::Project`], just record this change to `cb`.
    ///
    /// # Errors
    /// If a document or folder already sits at `path`.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different [`crate::Project`] was passed.
    pub fn create_folder(
        &self,
        cb: &mut ChangeBuilder,
        path: Path,
    ) -> Result<(), CreateFolderError> {
        assert!(
            cb.is_same_source_as(self),
            "ChangeBuilder must stem from the same project"
        );
        if self.path_taken(&path) {
            return Err(CreateFolderError::NameTaken);
        }
        cb.changes
            .push(PendingChange::Change(Change::CreateFolder(path)));
        Ok(())
    }

    /// Plans moving or renaming the folder at `from` to `to`, with
    /// everything inside it.
    ///
    /// This will not modify the [`crate::Project`], just record this change to `cb`.
    ///
    /// # Errors
    /// If `from` is no folder, `to` is taken, or `to` lies inside `from`.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different [`crate::Project`] was passed.
    pub fn move_folder(
        &self,
        cb: &mut ChangeBuilder,
        from: &Path,
        to: Path,
    ) -> Result<(), MoveFolderError> {
        assert!(
            cb.is_same_source_as(self),
            "ChangeBuilder must stem from the same project"
        );
        if !self.folders().contains(from) {
            return Err(MoveFolderError::NotFound);
        }
        if &to == from {
            return Ok(());
        }
        if to.is_inside(from) {
            return Err(MoveFolderError::IntoItself);
        }
        if self.path_taken(&to) {
            return Err(MoveFolderError::NameTaken);
        }
        cb.changes.push(PendingChange::Change(Change::MoveFolder {
            old_path: from.clone(),
            new_path: to,
        }));
        Ok(())
    }

    /// Plans deleting the folder at `path` with every document inside it.
    ///
    /// This will not modify the [`crate::Project`], just record this change to `cb`.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different [`crate::Project`] was passed.
    pub fn delete_folder(&self, cb: &mut ChangeBuilder, path: &Path) {
        assert!(
            cb.is_same_source_as(self),
            "ChangeBuilder must stem from the same project"
        );
        cb.changes
            .push(PendingChange::Change(Change::DeleteFolder(path.clone())));
    }
}

/// Replays one folder change onto the documents and folders of a view.
pub fn apply_folder_change(
    change: &Change,
    data: &mut HashMap<DataId, ErasedData>,
    documents: &mut HashMap<DocumentId, Document>,
    folders: &mut BTreeSet<Path>,
) {
    match change {
        Change::MoveDocument { id, new_folder } => {
            if let Some(document) = documents.get_mut(id) {
                let name = document
                    .path
                    .as_ref()
                    .map_or(std::borrow::Cow::Borrowed("Untitled"), Path::get_name);
                if let Ok(path) = Path::in_folder(new_folder, &name) {
                    document.path = Some(path);
                }
            }
        }
        Change::MoveFolder { old_path, new_path } => {
            *folders = std::mem::take(folders)
                .into_iter()
                .map(|f| f.rebased(old_path, new_path).unwrap_or(f))
                .collect();
            for document in documents.values_mut() {
                if let Some(moved) = document
                    .path
                    .as_ref()
                    .and_then(|p| p.rebased(old_path, new_path))
                {
                    document.path = Some(moved);
                }
            }
        }
        Change::CreateFolder(path) => {
            folders.insert(path.clone());
        }
        Change::DeleteFolder(path) => {
            folders.retain(|f| f != path && !f.is_inside(path));
            documents.retain(|_, document| {
                let inside = document.path.as_ref().is_some_and(|p| p.is_inside(path));
                if inside {
                    for data_id in &document.data {
                        data.remove(data_id);
                    }
                }
                !inside
            });
        }
        _ => {}
    }
}
