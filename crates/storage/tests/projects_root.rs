//! Which folder of the home folder holds the projects.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use storage::layout::projects_root_in;

struct Home(PathBuf);

impl Home {
    /// A home folder holding `folders` ([`Self::make`]).
    fn with(folders: &[&str]) -> Self {
        let home = std::env::temp_dir().join(format!("hinagata-home-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&home).unwrap();
        let home = Self(home);
        for folder in folders {
            home.make(folder);
        }
        home
    }

    /// Makes `folder`, a project when it ends with `*`.
    fn make(&self, folder: &str) {
        let name = folder.trim_end_matches('*');
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        if name != folder {
            std::fs::write(path.join("project.log"), b"a log").unwrap();
        }
    }

    fn root(&self) -> PathBuf {
        let root = projects_root_in(&self.0);
        root.strip_prefix(&self.0).unwrap().to_path_buf()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NEW: &str = "Hinagata";
const FORMER: &str = "CADara";

/// The root of a home folder holding `folders`.
fn root_with(folders: &[&str]) -> PathBuf {
    Home::with(folders).root()
}

#[test]
fn a_new_install_saves_to_hinagata() {
    assert_eq!(root_with(&[]), Path::new(NEW));
    assert_eq!(root_with(&["Hinagata"]), Path::new(NEW));
    // A clone of the repository is no projects folder.
    assert_eq!(root_with(&["CADara", "CADara/crates"]), Path::new(NEW));
}

#[test]
fn projects_of_before_the_rename_stay_in_use() {
    for former in ["CADara/.library", "CADara/Bench*", "CADara/Work/Bench*"] {
        assert_eq!(root_with(&[former]), Path::new(FORMER), "{former}");
    }
}

#[test]
fn a_folder_without_own_projects_hides_none() {
    for other in [
        &["Hinagata"][..],
        &["Hinagata/crates"],
        // What the Flatpak makes, which sees no other folder.
        &["Hinagata/.library", "Hinagata/Examples*"],
    ] {
        let folders = [&["CADara/.library", "CADara/Bench*"][..], other].concat();
        assert_eq!(root_with(&folders), Path::new(FORMER), "{other:?}");
    }
}

#[test]
fn renaming_the_folder_moves_the_app_along() {
    for project in ["CADara/Bench*", "CADara/Examples*"] {
        let home = Home::with(&["CADara/.library", project]);
        assert_eq!(home.root(), Path::new(FORMER));
        std::fs::rename(home.0.join(FORMER), home.0.join(NEW)).unwrap();
        assert_eq!(home.root(), Path::new(NEW));
        // An older app that still runs makes its folder anew.
        home.make("CADara/.library");
        home.make("CADara/Examples*");
        assert_eq!(home.root(), Path::new(NEW), "{project}");
    }
}

#[test]
fn projects_moved_by_hand_open_where_they_are() {
    let folders = ["CADara/.library", "Hinagata/Bench*"];
    assert_eq!(root_with(&folders), Path::new(NEW));
}

#[cfg(unix)]
#[test]
fn a_former_folder_that_cannot_be_read_is_not_passed_over() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::with(&["CADara/Bench*"]);
    let former = home.0.join(FORMER);
    let allow = |mode| std::fs::set_permissions(&former, PermissionsExt::from_mode(mode)).unwrap();
    allow(0o000);
    let root = home.root();
    allow(0o700);
    assert_eq!(root, Path::new(FORMER));
}

#[cfg(unix)]
#[test]
fn a_linked_former_folder_stays_in_use_while_its_drive_is_away() {
    let home = Home::with(&["empty mount point"]);
    for target in ["drive that is away", "empty mount point"] {
        let former = home.0.join(FORMER);
        std::os::unix::fs::symlink(home.0.join(target), &former).unwrap();
        assert_eq!(home.root(), Path::new(FORMER), "{target}");
        std::fs::remove_file(former).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_linked_folder_stays_in_use_while_its_drive_is_away() {
    let home = Home::with(&["CADara/.library", "CADara/Examples*", "empty mount point"]);
    for target in ["drive that is away", "empty mount point"] {
        let root = home.0.join(NEW);
        std::os::unix::fs::symlink(home.0.join(target), &root).unwrap();
        assert_eq!(home.root(), Path::new(NEW), "{target}");
        std::fs::remove_file(root).unwrap();
    }
}
