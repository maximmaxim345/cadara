//! A guest keeps the session key locally, even with a file left by an interrupted save.
#![cfg(not(target_arch = "wasm32"))]

use project::{Access, Admission, ModuleRegistry, Project, UserId};
use storage::files::{archive_project, deserialize_project, unarchive_project, write_project};
use storage::{beside, layout};
use uuid::Uuid;

#[test]
fn a_session_key_stays_beside_the_log_and_out_of_the_export() {
    let registry = ModuleRegistry::new();
    let mut project = Project::new();
    let original = project.to_bytes(&registry).unwrap();
    let mut admission = Admission::new(&project);
    let user = UserId::new();
    let id = admission
        .admit(&project, user, "Alex".into(), Access::View)
        .unwrap();
    let grant = admission.grant(id).unwrap();
    project.set_user(user, None);
    project.set_grant(grant);

    let folder = std::env::temp_dir().join(format!("cadara-session-{}", Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    // The first write in this process finds a temp file from a previous use of its pid.
    let stale = folder.join(format!(".viewer.state.{}-0.tmp", std::process::id()));
    std::fs::write(&stale, b"old").unwrap();
    beside::write(&folder, &project, &registry).unwrap();
    assert_eq!(std::fs::read(stale).unwrap(), b"old");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let viewer = std::fs::metadata(layout::viewer_path(&folder)).unwrap();
        assert_eq!(viewer.permissions().mode() & 0o777, 0o600);
    }

    let path = layout::log_path(&folder);
    write_project(&path, &project, &registry).unwrap();
    let log = std::fs::read(path).unwrap();
    assert!(log == original, "the grant changed the log");
    let archive = archive_project(&log, []).unwrap();
    let exported = unarchive_project(&archive).unwrap();
    assert!(exported.project_file == original);
    let zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
    assert_eq!(zip.len(), 1);

    let mut opened = deserialize_project(&exported.project_file, &registry).unwrap();
    opened.set_user(user, None);
    assert!(opened.viewer_to_bytes(&registry).unwrap().is_none());
    beside::read(&folder, &folder, &mut opened, &registry);
    assert_eq!(opened.access(), Access::View);
    let before = opened.beside_mark();
    opened.set_grant(grant);
    assert_eq!(opened.beside_mark(), before, "the same key was restored");
    std::fs::remove_dir_all(&folder).unwrap();
}
