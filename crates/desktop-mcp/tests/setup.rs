#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::setup::Launch;
use std::path::Path;

#[test]
fn the_helper_lies_beside_the_app() {
    let launch = Launch::of(Path::new("/opt/hinagata-0.2.0/hinagata"), None);
    assert_eq!(
        Path::new(&launch.command),
        Path::new("/opt/hinagata-0.2.0/hinagata-mcp")
    );
    assert!(launch.arguments.is_empty());
    let launch = Launch::of(Path::new("/apps/hinagata.exe"), None);
    assert_eq!(
        Path::new(&launch.command),
        Path::new("/apps/hinagata-mcp.exe")
    );
}

#[test]
fn an_app_macos_runs_from_a_passing_folder_names_the_installed_one() {
    let exe = "/private/var/folders/a/T/AppTranslocation/B/d/Hinagata.app/Contents/MacOS/hinagata";
    assert_eq!(
        Path::new(&Launch::of(Path::new(exe), None).command),
        Path::new("/Applications/Hinagata.app/Contents/MacOS/hinagata-mcp")
    );
}

#[test]
fn a_flatpak_is_started_from_outside_its_sandbox() {
    let info = "[Application]\nname=app.hinagata.Hinagata\nruntime=runtime/a/b/c\n\n\
                [Instance]\nname=other\n";
    let launch = Launch::of(Path::new("/app/bin/hinagata"), Some(info));
    assert_eq!(launch.command, "flatpak");
    assert_eq!(
        launch.arguments,
        ["run", "--command=hinagata-mcp", "app.hinagata.Hinagata"]
    );
}

#[test]
fn a_sandbox_without_an_app_falls_back_to_the_path() {
    let info = "[Runtime]\nname=org.example.Runtime\n";
    let launch = Launch::of(Path::new("/app/bin/hinagata"), Some(info));
    assert_eq!(
        Path::new(&launch.command),
        Path::new("/app/bin/hinagata-mcp")
    );
}

#[test]
fn a_settings_file_takes_any_path() {
    let launch = Launch {
        command: r#"C:\My "tools"\hinagata-mcp.exe"#.into(),
        arguments: vec!["run".into()],
    };
    let settings: serde_json::Value = serde_json::from_str(&launch.settings()).unwrap();
    let server = &settings["mcpServers"]["hinagata"];
    assert_eq!(server["command"], launch.command);
    assert_eq!(server["args"][0], "run");
}
