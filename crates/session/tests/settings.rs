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

#[cfg(unix)]
#[test]
fn an_unreadable_library_does_not_count_as_a_first_start() {
    let (root, file) = root("unreadable");
    // The path to the file can't be traversed, even by an account that can read everything.
    std::fs::write(file.parent().unwrap(), "not a folder").unwrap();
    assert!(matches!(
        Settings::stored(&root),
        Err(ReadStateError::Io(_))
    ));
}

#[test]
fn invalid_choices_do_not_fall_back_to_the_service_of_the_build() {
    let (root, file) = root("invalid");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for field in [
        r#""services":"""#,
        r#""service":"https://invalid.example""#,
        r#""service":null"#,
        r#""relay":null"#,
        r#""relay":{"address":"bad","user":"alex","password":"secret"}"#,
        r#""relay":{"address":"turn:relay.example","user":"alex","password":"","extra":true}"#,
    ] {
        let contents = format!(r#"{{"version":1,"local_network":false,{field}}}"#);
        std::fs::write(&file, contents).unwrap();
        assert!(matches!(
            Settings::stored(&root),
            Err(ReadStateError::Damaged)
        ));
        // Saving the empty form after this warning must keep the service off in later builds.
        Settings::default().store(&root).unwrap();
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept["service"], "");
    }
    std::fs::write(&file, r#"{"version":0,"local_network":true}"#).unwrap();
    assert!(matches!(
        Settings::stored(&root),
        Err(ReadStateError::Damaged)
    ));
    std::fs::write(&file, r#"{"version":2,"additional":true}"#).unwrap();
    assert!(matches!(
        Settings::stored(&root),
        Err(ReadStateError::Newer)
    ));
}

#[test]
fn clearing_a_local_service_stays_an_opt_out_even_in_a_build_without_one() {
    let (root, file) = root("clear");
    let local = Settings {
        service: Some(ServiceAddress::parse("ws://127.0.0.1:8080").unwrap()),
        ..Settings::default()
    };
    local.store(&root).unwrap();
    assert_eq!(Settings::stored(&root).unwrap(), local);
    // A later build may name a service. Keep the choice also when saving other settings.
    for local_network in [false, true] {
        let cleared = Settings {
            local_network,
            ..Settings::default()
        };
        cleared.store(&root).unwrap();
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept["service"], "");
        assert_eq!(Settings::stored(&root).unwrap(), cleared);
    }
}
