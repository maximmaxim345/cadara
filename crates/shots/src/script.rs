use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A debug driver script: command files to send one after another.
///
/// Lines starting with `#` are comments and blank lines end a command file,
/// so each block of lines reaches the app as one file. `{out}` in a line
/// stands for the folder the run writes into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub blocks: Vec<Vec<String>>,
}

impl Script {
    /// The script in `text`, with `{out}` replaced by `out`.
    #[must_use]
    #[allow(clippy::literal_string_with_formatting_args)]
    pub fn parse(text: &str, out: &Path) -> Self {
        let out = out.to_string_lossy();
        let mut blocks = Vec::new();
        let mut block = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            if line.is_empty() {
                if !block.is_empty() {
                    blocks.push(std::mem::take(&mut block));
                }
                continue;
            }
            block.push(line.replace("{out}", &out));
        }
        if !block.is_empty() {
            blocks.push(block);
        }
        Self { blocks }
    }
}

/// The files the lines of a block write: shots and timing reports.
#[must_use]
pub fn outputs(block: &[String]) -> Vec<PathBuf> {
    block
        .iter()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            match (words.next(), words.next(), words.next()) {
                (Some("shot"), Some(path), _) | (Some("timing"), Some("stop"), Some(path)) => {
                    Some(PathBuf::from(path))
                }
                _ => None,
            }
        })
        .collect()
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("Could not start the app {0}: {1}.")]
    Start(PathBuf, std::io::Error),
    #[error("Could not prepare {0}: {1}.")]
    Prepare(PathBuf, std::io::Error),
    #[error("The app exited before the script ended, see {0}.")]
    Exited(PathBuf),
    #[error("The app did not take command file {block} within {seconds} s, see {log}.")]
    NotTaken {
        block: usize,
        seconds: u64,
        log: PathBuf,
    },
    #[error("The app did not write {0} within {1} s.")]
    NotWritten(PathBuf, u64),
    #[error("{0} exists but no run of `shots` made it, so it is left alone.")]
    Foreign(PathBuf),
    #[error("Could not copy the projects folder {0}: {1}.")]
    Projects(PathBuf, std::io::Error),
}

/// How long the app may take to read a command file, to write a file a block asks for and to quit.
const TAKE: Duration = Duration::from_secs(120);
const WRITE: Duration = Duration::from_secs(60);
const QUIT: Duration = Duration::from_secs(30);

/// The file that marks a folder `driver` as made by [`run`].
const MARK: &str = "made-by-shots-run";

/// Runs `script` in the app `app`, writing into `out`.
///
/// The app runs with the debug driver on a command file in `out/driver`,
/// the projects folder `out/driver/projects`, a copy of `projects` or else
/// empty, and a hidden window, and logs into `out/app.log`. Each block
/// waits until the app took the block before it and wrote the shots and
/// timing reports it names. Once it ran the last block the app quits like
/// its close button, saving its projects.
///
/// # Errors
/// Fails when `out/driver` exists but no run made it, the app cannot start,
/// exits early or does not take a command file or write a file a block
/// names in time.
pub fn run(
    app: &Path,
    script: &Script,
    out: &Path,
    projects_from: Option<&Path>,
) -> Result<(), RunError> {
    let driver = out.join("driver");
    let projects = driver.join("projects");
    let prepare = |e| RunError::Prepare(driver.clone(), e);
    if driver.exists() {
        if !driver.join(MARK).exists() {
            return Err(RunError::Foreign(driver));
        }
        std::fs::remove_dir_all(&driver).map_err(prepare)?;
    }
    std::fs::create_dir_all(&driver).map_err(prepare)?;
    std::fs::write(driver.join(MARK), "").map_err(prepare)?;
    match projects_from {
        Some(from) => {
            copy_folder(from, &projects).map_err(|e| RunError::Projects(from.into(), e))?;
        }
        None => std::fs::create_dir_all(&projects).map_err(prepare)?,
    }
    let commands = driver.join("cmds");
    let log = out.join("app.log");
    let log_file = std::fs::File::create(&log).map_err(|e| RunError::Prepare(log.clone(), e))?;
    let err_file = log_file
        .try_clone()
        .map_err(|e| RunError::Prepare(log.clone(), e))?;
    let mut command = Command::new(app);
    command
        .env("CADARA_DEBUG_DRIVER", &commands)
        .env("CADARA_PROJECTS_DIR", &projects)
        .env("CADARA_BACKGROUND", "1")
        .stdin(Stdio::null())
        .stdout(log_file)
        .stderr(err_file);
    if std::env::var_os("RUST_LOG").is_none() {
        command.env("RUST_LOG", "error");
    }
    let child = command
        .spawn()
        .map_err(|e| RunError::Start(app.into(), e))?;
    let mut child = Running(child);
    // The app reads a command file once the lines before have run, so this one runs last.
    let closing = vec!["msg quit".to_string()];
    for (index, block) in script.blocks.iter().chain([&closing]).enumerate() {
        let written = outputs(block);
        for path in &written {
            let _ = std::fs::remove_file(path);
        }
        let staged = driver.join("cmds.tmp");
        std::fs::write(&staged, block.join("\n") + "\n").map_err(prepare)?;
        std::fs::rename(&staged, &commands).map_err(prepare)?;
        let started = Instant::now();
        while commands.exists() {
            if child.exited() {
                return Err(RunError::Exited(log));
            }
            if started.elapsed() > TAKE {
                return Err(RunError::NotTaken {
                    block: index + 1,
                    seconds: TAKE.as_secs(),
                    log,
                });
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for path in &written {
            let started = Instant::now();
            while !complete(path) {
                if child.exited() {
                    return Err(RunError::Exited(log));
                }
                if started.elapsed() > WRITE {
                    return Err(RunError::NotWritten(path.clone(), WRITE.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let started = Instant::now();
    while !child.exited() && started.elapsed() < QUIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The folder of a projects folder that holds the document thumbnails the app draws.
const THUMBNAILS: [&str; 2] = [".library", "thumbnails"];

/// Copies the projects folder `from` to `to`, without its thumbnails, which each run draws anew.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if from.ends_with(THUMBNAILS[0]) && entry.file_name() == THUMBNAILS[1] {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Whether the file at `path` is whole: a shot that reads, or a report that is not empty.
fn complete(path: &Path) -> bool {
    let is_shot = matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("png" | "raw")
    );
    if is_shot {
        crate::Shot::read(path).is_ok()
    } else {
        std::fs::metadata(path).is_ok_and(|m| m.len() > 0)
    }
}

/// The app, stopped when the run ends.
struct Running(Child);

impl Running {
    fn exited(&mut self) -> bool {
        self.0.try_wait().ok().flatten().is_some()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
