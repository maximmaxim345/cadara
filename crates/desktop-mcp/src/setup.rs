//! What a person enters in the settings of their assistant to start the helper of this app.

use serde_json::json;
use std::path::Path;

/// Name of the helper, beside the app in every package.
const HELPER: &str = "hinagata-mcp";
/// Flatpak puts it into every sandbox, where no app can change it.
const FLATPAK_INFO: &str = "/.flatpak-info";

/// The command that starts the helper, and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub command: String,
    pub arguments: Vec<String>,
}

impl Launch {
    /// For the running app, `None` when the system doesn't tell where it lies.
    #[must_use]
    pub fn here() -> Option<Self> {
        let flatpak = std::fs::read_to_string(FLATPAK_INFO).ok();
        Some(Self::of(&std::env::current_exe().ok()?, flatpak.as_deref()))
    }

    /// For the app at `exe`, or for the one Flatpak describes in `flatpak`, the content of
    /// `/.flatpak-info`. An assistant outside the sandbox can't start a path inside it.
    #[must_use]
    pub fn of(exe: &Path, flatpak: Option<&str>) -> Self {
        if let Some(id) = flatpak.and_then(app_id) {
            return Self {
                command: "flatpak".to_owned(),
                arguments: vec!["run".into(), format!("--command={HELPER}"), id.into()],
            };
        }
        // macOS runs an app that was never moved out of its download from a folder that is gone
        // when the app quits.
        let translocated = exe
            .components()
            .any(|part| part.as_os_str() == texts::untranslated("AppTranslocation"));
        let exe = if translocated {
            Path::new("/Applications/Hinagata.app/Contents/MacOS/hinagata")
        } else {
            exe
        };
        let mut helper = exe.with_file_name(HELPER);
        if let Some(extension) = exe.extension() {
            helper.set_extension(extension);
        }
        Self {
            command: helper.display().to_string(),
            arguments: Vec::new(),
        }
    }

    /// The same as many assistant apps have it in a settings file.
    #[must_use]
    pub fn settings(&self) -> String {
        let server = json!({"command": self.command, "args": self.arguments});
        format!("{:#}", json!({"mcpServers": {"hinagata": server}}))
    }
}

/// The id of the app in the group `[Application]` of a `/.flatpak-info`.
fn app_id(info: &str) -> Option<&str> {
    info.lines()
        .skip_while(|line| *line != "[Application]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("name="))
}
