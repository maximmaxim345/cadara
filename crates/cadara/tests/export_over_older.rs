//! Exporting over an older file leaves that file whole until the new one is on the disk.
#![cfg(all(unix, debug_driver))]

use cadara_lib::harness::ShellHarness;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const OLDER: &str = "an older export";

/// What writes a file over the one at a path, and what the new file starts with.
type Export = (fn(&mut ShellHarness, &Path), &'static [u8]);

/// The project export, and the one of drawings and part lists.
const EXPORTS: [Export; 2] = [
    (
        |shell, target| shell.msg(&format!("exportproject:0:{}", target.display())),
        b"PK",
    ),
    (
        |_, target| {
            workspace_kit::save::write(target, b"%PDF new").expect("the folder takes the file");
        },
        b"%PDF new",
    ),
];

fn shell() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    ShellHarness::with_projects(&projects)
}

/// An empty folder that goes away with the shell.
fn folder(shell: &ShellHarness, name: &str) -> std::path::PathBuf {
    let folder = shell.projects_dir().join(".library").join(name);
    std::fs::create_dir_all(&folder).expect("the projects folder is writable");
    folder
}

fn allow(path: &Path, mode: u32) {
    std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).expect("the file is ours");
}

fn names_in(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .expect("the folder is there")
        .map(|entry| entry.expect("it reads").file_name().into_string().unwrap())
        .collect()
}

/// Whoever still reads the older file reads all of it, so it was never emptied to take the new one.
#[test]
fn an_older_file_is_replaced_whole_and_keeps_its_link_and_permissions() {
    let mut shell = shell();
    let folder = folder(&shell, "replaced");
    let (kept, links) = (folder.join("kept"), folder.join("links"));
    for folder in [&kept, &links] {
        std::fs::create_dir(folder).unwrap();
    }
    for (export, start) in EXPORTS {
        let (file, link) = (kept.join("backup"), links.join("Backup.cadara"));
        std::fs::write(&file, OLDER).unwrap();
        allow(&file, 0o640);
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let mut older = std::fs::File::open(&file).unwrap();

        export(&mut shell, &link);

        assert_eq!(shell.file_error(), None);
        assert!(std::fs::read(&file).unwrap().starts_with(start));
        let mut text = String::new();
        older.read_to_string(&mut text).unwrap();
        assert_eq!(text, OLDER);
        assert!(link.is_symlink());
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(names_in(&kept), ["backup"]);
        std::fs::remove_file(&link).unwrap();
    }
}

/// As the file chooser of a sandbox gives, or a folder of somebody else.
#[test]
fn a_file_is_written_where_its_folder_takes_no_other() {
    let mut shell = shell();
    let folder = folder(&shell, "closed");
    for (export, start) in EXPORTS {
        let file = folder.join("Backup.cadara");
        std::fs::write(&file, OLDER.repeat(100_000)).unwrap();
        allow(&folder, 0o500);

        export(&mut shell, &file);

        allow(&folder, 0o700);
        assert_eq!(shell.file_error(), None);
        let new = std::fs::read(&file).unwrap();
        assert!(new.starts_with(start) && !new.ends_with(OLDER.as_bytes()));
        assert_eq!(names_in(&folder), ["Backup.cadara"]);
    }
}

#[test]
fn a_read_only_file_stays_and_the_export_says_so() {
    let mut shell = shell();
    let folder = folder(&shell, "read-only");
    let file = folder.join("Backup.cadara");
    std::fs::write(&file, OLDER).unwrap();
    allow(&file, 0o400);
    if std::fs::OpenOptions::new().write(true).open(&file).is_ok() {
        // Root is not held to permissions.
        return;
    }

    EXPORTS[0].0(&mut shell, &file);

    let error = shell.file_error().expect("the export failed");
    assert!(error.contains("ermission denied"), "{error}");
    assert!(workspace_kit::save::write(&file, b"new").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), OLDER);
    assert_eq!(names_in(&folder), ["Backup.cadara"]);
}
