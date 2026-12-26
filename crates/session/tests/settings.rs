//! The connection settings an install keeps.
#![cfg(not(target_arch = "wasm32"))]

use session::{ReadStateError, Relay, ServiceAddress, Settings};
use std::path::{Path, PathBuf};

/// A projects root of its own and the file with the settings in it.
fn root(test: &str) -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("settings-{test}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let file = storage::layout::connection_path(&root);
    (root, file)
}

#[test]
fn what_the_user_chose_is_there_after_a_restart() {
    let (root, file) = root("chosen");
    assert_eq!(Settings::stored(&root).unwrap(), Settings::of_this_build());
    let chosen = Settings {
        service: Some(ServiceAddress::parse("wss://signaling.example").unwrap()),
        relay: Some(Relay::new("turn:relay.example:3478", "alex", "secret").unwrap()),
        local_network: false,
    };
    chosen.store(&root).unwrap();
    assert_eq!(Settings::stored(&root).unwrap(), chosen);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the file holds a password");
    }
    // One chosen away stays away, and not the one of the build comes back.
    let none = Settings {
        service: None,
        ..Settings::of_this_build()
    };
    none.store(&root).unwrap();
    assert_eq!(Settings::stored(&root).unwrap(), none);
    assert!(file.exists());
}

#[test]
fn the_service_of_the_build_is_not_kept_as_a_choice() {
    let (root, file) = root("build");
    let build = Settings::of_this_build();
    build.store(&root).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(kept.get("service"), None);
    assert_eq!(Settings::stored(&root).unwrap(), build);
}

#[test]
fn a_file_that_does_not_read_is_an_error_without_what_it_holds() {
    let (root, file) = root("damaged");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"version":1,"relay":"secret"}"#).unwrap();
    let error = Settings::stored(&root).unwrap_err();
    assert!(matches!(error, ReadStateError::Damaged));
    assert!(!format!("{error:?} {error}").contains("secret"));
    std::fs::write(&file, r#"{"version":2}"#).unwrap();
    assert!(matches!(
        Settings::stored(&root),
        Err(ReadStateError::Newer)
    ));
}
