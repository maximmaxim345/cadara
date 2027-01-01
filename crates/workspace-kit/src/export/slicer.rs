//! Handing a printed file to the user's slicer.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a program that can't open the file has to say so, short enough for a quick print to
/// end in its dialog.
const FAILS_WITHIN: Duration = Duration::from_millis(300);
/// The same for the command that finds the system's program first.
const SYSTEM_FAILS_WITHIN: Duration = Duration::from_secs(3);

/// Why no slicer has the file.
#[derive(Debug, thiserror::Error)]
pub enum SlicerError {
    #[error(
        "No program for 3MF files was found. A slicer gets the parts ready for your 3D printer. \
         Install one, then choose it under Slicer."
    )]
    Unknown,
    /// Like [`Self::Unknown`], found out by opening the file.
    #[error(
        "No program for 3MF files was found. A slicer gets the parts ready for your 3D printer. \
         Install one, then choose it under Slicer. The file is {}.", .file.display()
    )]
    Nobody { file: PathBuf },
    #[error("{program} could not be started: {source}. The file is {}.", .file.display())]
    Start {
        program: String,
        file: PathBuf,
        source: std::io::Error,
    },
    #[error("{program} ended at once with an error. The file is {}.", .file.display())]
    Ended { program: String, file: PathBuf },
}

/// What the system has for 3MF files.
#[derive(Debug, Clone)]
enum System {
    /// Whatever the desktop is set to.
    Asked,
    /// Nothing or this program, under the debug driver and in tests, which never start a real one.
    #[cfg(debug_driver)]
    StandIn(Option<PathBuf>),
}

#[cfg(debug_driver)]
static STAND_IN: std::sync::Mutex<System> = std::sync::Mutex::new(System::Asked);

/// Has `program` stand in for the one the system opens 3MF files with from now on.
///
/// # Panics
/// Never, since nothing panics while it holds the lock.
#[cfg(debug_driver)]
pub fn stand_in(program: Option<PathBuf>) {
    *STAND_IN
        .lock()
        .expect("nothing panics while holding the lock") = System::StandIn(program);
}

#[cfg_attr(not(debug_driver), allow(clippy::missing_const_for_fn))]
fn on_system() -> System {
    #[cfg(debug_driver)]
    return STAND_IN
        .lock()
        .expect("nothing panics while holding the lock")
        .clone();
    #[cfg(not(debug_driver))]
    System::Asked
}

/// The name of the program at `path`, as the dialog shows it.
#[must_use]
pub fn name(path: &Path) -> String {
    let name = path.file_stem().or_else(|| path.file_name());
    name.map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Asks the user for a program, `None` when they close the picker.
#[must_use]
pub fn choose() -> Option<PathBuf> {
    let picker = rfd::FileDialog::new().set_title("Choose your slicer");
    #[cfg(target_os = "macos")]
    let picker = picker.set_directory("/Applications");
    #[cfg(target_os = "windows")]
    let picker = picker.add_filter("Programs", &["exe"]);
    picker.pick_file()
}

/// What the system opens a 3MF file with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opener {
    /// A slicer, as soon as the file is opened.
    Slicer,
    /// Only this desktop file says it takes 3MF files, and the file would open in something else.
    Named(String),
    /// Only an archive program or a browser, which would open the zip file a 3MF is.
    Archive,
    /// No program it knows of, so opening the file has to tell.
    Nobody,
}

/// What the system opens a 3MF file with, by the desktop files it names. `opens` are the ones
/// for the file itself, `named` the ones for the other names of its type. An empty one is no
/// answer.
#[must_use]
pub fn opener(opens: &[&str], named: &[&str]) -> Opener {
    if opens.iter().any(|program| is_slicer(program)) {
        return Opener::Slicer;
    }
    if let Some(program) = named.iter().find(|program| is_slicer(program)) {
        return Opener::Named((*program).into());
    }
    if opens.iter().chain(named).any(|program| !program.is_empty()) {
        return Opener::Archive;
    }
    Opener::Nobody
}

/// Whether the desktop file `program` is of no archive program, browser or file manager.
fn is_slicer(program: &str) -> bool {
    /// Last parts of the names of programs that open any zip file.
    const NO_SLICERS: [&str; 11] = [
        "ark",
        "file-roller",
        "fileroller",
        "engrampa",
        "xarchiver",
        "peazip",
        "nautilus",
        "firefox",
        "chromium",
        "google-chrome",
        "brave-browser",
    ];
    let program = program.to_lowercase();
    let program = program.trim_end_matches(".desktop");
    let last = program.rsplit('.').next().unwrap_or_default();
    !program.is_empty() && !NO_SLICERS.contains(&last)
}

/// What opens a file unless the user chose a `slicer`, asked before one is made.
///
/// # Errors
/// Returns [`SlicerError::Unknown`] when something else than a slicer would open it.
pub fn known(slicer: Option<&Path>) -> Result<Opener, SlicerError> {
    if slicer.is_some() {
        return Ok(Opener::Slicer);
    }
    let found = match on_system() {
        // Nobody in the sandbox knows the programs. The desktop does and asks the user.
        System::Asked if storage::sandbox::flatpak() => Opener::Slicer,
        System::Asked => ask_system(),
        #[cfg(debug_driver)]
        System::StandIn(Some(_)) => Opener::Slicer,
        #[cfg(debug_driver)]
        System::StandIn(None) => Opener::Nobody,
    };
    if found == Opener::Archive {
        return Err(SlicerError::Unknown);
    }
    Ok(found)
}

/// Opens `file` in `slicer`, else in what the system has, the `opener`, and says in which.
/// `started` is called once a program has the file, which may still turn out to fail.
///
/// # Errors
/// Returns [`SlicerError`] when the program does not start or fails right away.
pub fn open(
    file: &Path,
    slicer: Option<&Path>,
    opener: &Opener,
    started: impl FnOnce(),
) -> Result<String, SlicerError> {
    let yours = || "your slicer".to_owned();
    let (command, program, fails_within) = match (slicer, on_system()) {
        (Some(slicer), _) => (program(slicer, file), name(slicer), FAILS_WITHIN),
        (None, System::Asked) => (system(file, opener), yours(), SYSTEM_FAILS_WITHIN),
        #[cfg(debug_driver)]
        (None, System::StandIn(Some(stand_in))) => {
            (program(&stand_in, file), yours(), SYSTEM_FAILS_WITHIN)
        }
        #[cfg(debug_driver)]
        (None, System::StandIn(None)) => return Err(SlicerError::Nobody { file: file.into() }),
    };
    let by_system = slicer.is_none();
    match run(command, &program, file, by_system, fails_within, started) {
        Err(_) if by_system && *opener == Opener::Nobody => {
            Err(SlicerError::Nobody { file: file.into() })
        }
        ended => ended.map(|()| program),
    }
}

/// The command that opens `file` in the program at `path`.
fn program(path: &Path, file: &Path) -> Command {
    // An application on macOS is a folder only the system can start.
    if cfg!(target_os = "macos") && path.extension().is_some_and(|e| e == "app") {
        let mut command = Command::new("open");
        command.arg("-a").arg(path).arg(file);
        return command;
    }
    let mut command = Command::new(path);
    command.arg(file);
    command
}

/// The command that opens `file` in the program the system has for it, the `opener`.
#[cfg_attr(
    target_os = "windows",
    expect(unused_variables, reason = "it is not asked")
)]
fn system(file: &Path, opener: &Opener) -> Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("explorer");
        // It splits what is not quoted at a comma, and no file name holds a quote.
        command.raw_arg(format!("\"{}\"", file.display()));
        command
    }
    #[cfg(not(target_os = "windows"))]
    {
        let named = match opener {
            Opener::Named(program) => desktop_file(program),
            _ => None,
        };
        if let Some(program) = named {
            let mut command = Command::new("gio");
            command.arg("launch").arg(program).arg(file);
            return command;
        }
        let mut command = Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        });
        if *opener == Opener::Nobody {
            // It would try browsers next, which only download the file again.
            command.env("BROWSER", "false");
        }
        command.arg(file);
        command
    }
}

/// Starts `command`, the system's when `by_system`, and leaves it running, failing when it ends
/// with an error soon.
fn run(
    mut command: Command,
    program: &str,
    file: &Path,
    by_system: bool,
    fails_within: Duration,
    started: impl FnOnce(),
) -> Result<(), SlicerError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Ctrl+C in a terminal CADara runs in leaves the slicer open.
        command.process_group(0);
    }
    let failed = |source| SlicerError::Start {
        program: program.into(),
        file: file.into(),
        source,
    };
    let mut child = command.spawn().map_err(failed)?;
    started();
    let since = Instant::now();
    loop {
        match child.try_wait().map_err(failed)? {
            Some(status) if has_file(status.success(), by_system, std::env::consts::OS) => {
                return Ok(());
            }
            Some(_) => {
                return Err(SlicerError::Ended {
                    program: program.into(),
                    file: file.into(),
                })
            }
            None if since.elapsed() > fails_within => break,
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    // Without someone to wait for it a program that ended stays listed as long as CADara runs.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Whether a program that ended soon, with `success` or an error, has the file on the system
/// `os`. Explorer, which hands it to the system's program on Windows, always ends with an error.
#[must_use]
pub fn has_file(success: bool, by_system: bool, os: &str) -> bool {
    success || by_system && os == "windows"
}

/// Asks the desktop for its program. Only Linux can be asked, elsewhere opening fails or asks.
fn ask_system() -> Opener {
    /// The type of a 3MF file, as desktops name it by its ending.
    const KIND: &str = "model/3mf";
    /// Names slicers know it by: the ones of `PrusaSlicer`, Cura and `OrcaSlicer`, and of the
    /// 3MF Consortium.
    const NAMES: [&str; 2] = [
        "application/vnd.ms-3mfdocument",
        "application/vnd.ms-package.3dmanufacturing-3dmodel+xml",
    ];
    if !cfg!(target_os = "linux") {
        return Opener::Slicer;
    }
    let ask = |program: &str, args: &[&str]| {
        let asked = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let answer = asked.map_or_default(|asked| asked.stdout);
        // GNOME puts it into a sentence, before lines with the other programs.
        let line = answer.split(|byte| *byte == b'\n').next();
        let line = String::from_utf8_lossy(line.unwrap_or_default()).into_owned();
        let mut words = line.split_whitespace();
        let found = words.find(|word| word.ends_with(".desktop"));
        found.unwrap_or_default().to_owned()
    };
    let default = |kind| ask("xdg-mime", &["query", "default", kind]);
    // GNOME opens it in a program for zip files where `xdg-mime` names none.
    let opens = [default(KIND), ask("gio", &["mime", KIND])];
    let named = NAMES.map(default);
    opener(
        &opens.each_ref().map(String::as_str),
        &named.each_ref().map(String::as_str),
    )
}

/// The path of the desktop file `name`, the user's before the system's.
#[cfg(not(target_os = "windows"))]
fn desktop_file(name: &str) -> Option<PathBuf> {
    let set = |variable| std::env::var_os(variable).filter(|value| !value.is_empty());
    let user = set("XDG_DATA_HOME").map(PathBuf::from).or_else(|| {
        let home = set("HOME")?;
        Some(PathBuf::from(home).join(".local/share"))
    });
    let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let folders = user.into_iter().chain(std::env::split_paths(&system));
    let mut files = folders.map(|folder| folder.join("applications").join(name));
    files.find(|file| file.is_file())
}
