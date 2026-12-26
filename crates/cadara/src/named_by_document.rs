//! Projects named by their only document (`docs/specs/projects.md`).

use crate::App;
use std::path::{Path, PathBuf};

/// Whether `name` is one the button `+ New part` gives.
fn is_generated(name: &str) -> bool {
    let number = name.strip_prefix(texts::untranslated("Untitled "));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl App {
    /// The name of the document of the open project at `path`, `None` unless it has just one.
    pub(crate) fn only_document_name(&self, path: &Path) -> Option<String> {
        let mut documents = self.project_view_of(path)?.documents();
        let only = documents.next()?;
        documents.next().is_none().then(|| only.name().into_owned())
    }

    /// Names the project at `path` after its only document, which was called `before`, unless
    /// somebody named the project. Returns where it is now, `None` when it stayed.
    pub(crate) fn name_after_document(
        &mut self,
        path: &Path,
        before: Option<String>,
    ) -> Option<PathBuf> {
        let before = before?;
        let name = self
            .only_document_name(path)
            .filter(|name| *name != before)?;
        let follows = self.home.named_by_document.contains(path)
            || is_generated(&before) && path.file_name().is_some_and(|n| *n == *before);
        if !follows {
            return None;
        }
        self.home.named_by_document.insert(path.to_path_buf());
        if !storage::layout::valid_name(&name) {
            return None;
        }
        let dir = path.parent()?;
        let numbered = (2..).map(|n| format!("{name} ({n})"));
        let mut names = std::iter::once(name.clone()).chain(numbered);
        let free = |to: &Path| to == path || !crate::home::name_taken(path, to);
        let name = names.find(|name| free(&dir.join(name)))?;
        let to = dir.join(&name);
        (to != path && self.move_project_folder(path, &to, &name)).then_some(to)
    }
}
