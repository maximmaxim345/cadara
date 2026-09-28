//! The projects root on disk: collections as folders, projects as
//! `.cadara` files.

use std::path::PathBuf;

/// One project file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub path: PathBuf,
    pub collection: String,
    /// Seconds since the epoch, for recency sorting.
    pub modified: u64,
}

/// Cached directory scan backing the Projects tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    pub projects: Vec<ProjectCard>,
    pub collections: Vec<String>,
}

/// Root folder holding all projects, `$CADARA_PROJECTS_DIR` or
/// `~/CADara`.
#[must_use]
pub fn projects_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CADARA_PROJECTS_DIR") {
        return dir.into();
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("CADara")
}

/// Scans the projects root: `.cadara` files in the root count as the
/// Personal collection, each subfolder is its own collection.
#[must_use]
pub fn scan(root: &std::path::Path) -> Listing {
    let mut projects: Vec<ProjectCard> = Vec::new();
    let mut collections = vec!["Personal".to_string()];
    let mut visit = |dir: &std::path::Path, collection: &str| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "cadara") {
                let name = path
                    .file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                projects.push(ProjectCard {
                    name,
                    path,
                    collection: collection.to_string(),
                    modified,
                });
            }
        }
    };
    visit(root, "Personal");
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                if !collections.contains(&name) {
                    collections.push(name.clone());
                }
                visit(&path, &name);
            }
        }
    }
    projects.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    // Personal leads, the rest alphabetical.
    collections.sort_by(|a, b| (a != "Personal").cmp(&(b != "Personal")).then(a.cmp(b)));
    Listing {
        projects,
        collections,
    }
}

/// A fresh file path for a new project in the given collection,
/// `New Project.cadara` with a numeric suffix when taken.
#[must_use]
pub fn new_project_path(root: &std::path::Path, collection: &str) -> PathBuf {
    let dir = if collection == "Personal" {
        root.to_path_buf()
    } else {
        root.join(collection)
    };
    free_project_path(&dir, "New Project")
}

/// `<dir>/<stem>.cadara`, with a numeric suffix when taken.
#[must_use]
pub fn free_project_path(dir: &std::path::Path, stem: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.cadara"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}).cadara"));
        n += 1;
    }
    candidate
}
