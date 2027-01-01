//! An export lives inside one grant. Only the window knows the destination.
//! While a worker builds bytes, the person can still revoke this exact request.
use super::{preflight, Authority, Error, Grant, ModelCache, ModuleRegistry, Project, Tool, Uuid};
use cap_std::fs::{Dir, OpenOptions};
use desktop_mcp::policy::{text, ExportFormat};
use occara::step::ReadWatch;
use project::{DocumentId, ModuleId};
use same_file::Handle;
use serde_json::{json, Value};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};
use texts::untranslated;

const LIFETIME: Duration = Duration::from_secs(300);

pub struct Export {
    pub handle: Uuid,
    pub name: String,
    pub format: ExportFormat,
    document: Uuid,
    revision: Uuid,
    started: Instant,
    destination: Option<Destination>,
    running: bool,
}

impl Export {
    pub fn destination(&self) -> Option<&Path> {
        self.destination.as_ref().map(|d| d.path.as_path())
    }

    pub const fn extension(&self) -> &'static str {
        match self.format {
            ExportFormat::Step => "step",
            ExportFormat::Pdf => "pdf",
            ExportFormat::Stl => "stl",
            ExportFormat::ThreeMf => "3mf",
            ExportFormat::Obj => "obj",
        }
    }

    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= LIFETIME
    }
}

impl Authority {
    fn export_grant(&mut self, channel: Uuid, handle: Uuid) -> Option<&mut Grant> {
        let approval = self.connection_mut(channel)?.grant.as_mut()?;
        let has = |g: &&mut Grant| g.export.as_ref().is_some_and(|e| e.handle == handle);
        approval.branches.iter_mut().find(has)
    }

    /// The one export this connection asks for, on whichever branch.
    pub fn export(&self, channel: Uuid) -> Option<(&Grant, &Export)> {
        let mut branches = self.approval(channel)?.branches.iter();
        branches.find_map(|g| Some((g, g.export.as_ref()?)))
    }

    pub fn dismiss_export(&mut self, channel: Uuid, handle: Uuid) {
        if let Some(grant) = self.export_grant(channel, handle) {
            grant.export = None;
        }
    }

    /// The caller checks the live channel and open instance after the picker closes.
    pub fn approve_export(
        &mut self,
        channel: Uuid,
        handle: Uuid,
        path: &Path,
    ) -> Result<(), Error> {
        let grant = self.export_grant(channel, handle).ok_or(Error::Stale)?;
        let export = grant
            .export
            .as_mut()
            .filter(|e| {
                e.handle == handle
                    && e.destination.is_none()
                    && !e.expired(Instant::now())
                    && Some(e.revision) == grant.read
            })
            .ok_or(Error::Stale)?;
        // Path::extension ignores a trailing separator or "/.". The chosen
        // path must end at the file name that delivery will link.
        let extension = path.extension().ok_or(Error::Invalid)?;
        if !path.is_absolute()
            || !extension.eq_ignore_ascii_case(export.extension())
            || !path
                .as_os_str()
                .as_encoded_bytes()
                .ends_with(extension.as_encoded_bytes())
            || !matches!(path.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
        {
            return Err(Error::Invalid);
        }
        let parent = path.parent().ok_or(Error::Invalid)?;
        let dir = Dir::open_ambient_dir(parent, cap_std::ambient_authority())
            .map_err(|_| Error::Failed)?;
        export.destination = Some(Destination {
            path: path.to_owned(),
            folder: Arc::new(Folder {
                dir,
                pending: OnceLock::new(),
                reader: OnceLock::new(),
            }),
        });
        Ok(())
    }
}

impl Grant {
    pub fn expire_export(&mut self, now: Instant) {
        if self.export.as_ref().is_some_and(|e| e.expired(now)) {
            self.export = None;
        }
    }

    pub(super) fn export_request(
        &mut self,
        tool: &Tool,
        host: &Project,
        reg: &ModuleRegistry,
    ) -> Result<Option<Value>, Error> {
        self.expire_export(Instant::now());
        match *tool {
            Tool::RequestExport {
                document,
                revision,
                format,
            } => {
                if self.read != Some(revision) {
                    return Err(Error::Stale);
                }
                if let Some(e) = &self.export {
                    if e.document != document || e.format != format || e.running {
                        return Err(Error::Busy);
                    }
                } else {
                    let view = host
                        .create_view_at(reg, self.target.branch, u64::MAX)
                        .map_err(|_| Error::Failed)?;
                    let doc = view
                        .open_document(DocumentId::from_uuid(document))
                        .ok_or_else(|| {
                            Error::input(untranslated(
                                "This branch has no document of this ID. List them with documents.",
                            ))
                        })?;
                    let kind = doc.kind().ok_or(Error::Invalid)?;
                    let valid = match format {
                        ExportFormat::Step
                        | ExportFormat::Stl
                        | ExportFormat::ThreeMf
                        | ExportFormat::Obj => {
                            kind == ModuleId::from_module::<modeling_module::ModelingModule>()
                                || kind
                                    == ModuleId::from_module::<assembly_module::AssemblyModule>()
                        }
                        ExportFormat::Pdf => {
                            kind == ModuleId::from_module::<drawing_module::DrawingModule>()
                        }
                    };
                    if !valid {
                        return Err(Error::input(untranslated("The document does not export to this format. A Drawing gives pdf, and a Part or an Assembly step, stl, 3mf or obj.")));
                    }
                    self.export = Some(Export {
                        handle: Uuid::new_v4(),
                        name: text(
                            doc.path()
                                .map_or_else(
                                    || doc.name(),
                                    |p| p.as_str().trim_start_matches('/').into(),
                                )
                                .as_ref(),
                        )
                        .replace(['\n', '\t'], " "),
                        format,
                        document,
                        revision,
                        started: Instant::now(),
                        destination: None,
                        running: false,
                    });
                }
            }
            Tool::ExportFile { handle } => {
                let export = self
                    .export
                    .as_ref()
                    .filter(|e| e.handle == handle)
                    .ok_or(Error::Stale)?;
                if export.running {
                    return Err(Error::Busy);
                }
                if export.destination.is_some() {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }
        let e = self.export.as_ref().ok_or(Error::Stale)?;
        Ok(Some(
            json!({"grant":self.id,"revision":e.revision,"result":{
                "state":if e.destination.is_some() {"approved"} else {"pending"},
                "handle":e.handle,"format":e.format,"document":e.document
            }}),
        ))
    }

    pub(super) fn start_export(&mut self, tool: &Tool) -> Result<Option<Stage>, Error> {
        let Tool::ExportFile { handle } = tool else {
            return Ok(None);
        };
        let e = self
            .export
            .as_mut()
            .filter(|e| {
                e.handle == *handle
                    && !e.running
                    && e.destination.is_some()
                    && self.read == Some(e.revision)
                    && !e.expired(Instant::now())
            })
            .ok_or(Error::Stale)?;
        e.running = true;
        let folder = &e.destination.as_ref().ok_or(Error::Denied)?.folder;
        Ok(Some(Stage {
            document: e.document,
            format: e.format,
            folder: Arc::downgrade(folder),
            started: e.started,
        }))
    }

    pub(super) fn deliver_export(
        &mut self,
        handle: Uuid,
        staged: Result<Arc<Staged>, Error>,
        live: impl Fn() -> bool,
    ) -> Result<Value, Error> {
        let export = self
            .export
            .take_if(|e| e.handle == handle && e.running)
            .ok_or(Error::Stale)?;
        let staged = staged?;
        let destination = export.destination.as_ref().ok_or(Error::Denied)?;
        let mut response = json!({"grant":self.id,"revision":export.revision,"result":{
            "state":"exported","document":export.document,"format":export.format,"bytes":staged.size
        }});
        if !staged.lacking.is_empty() {
            response["result"]["warnings"] = json!(staged.lacking);
        }
        preflight(&response)?;
        let parent = destination.path.parent().ok_or(Error::Denied)?;
        let name = destination.path.file_name().ok_or(Error::Denied)?;
        let opened = destination
            .folder
            .dir
            .try_clone()
            .map_err(|_| Error::Failed)?;
        let pinned = Handle::from_file(opened.into_std_file()).map_err(|_| Error::Failed)?;
        let current = Dir::open_ambient_dir(parent, cap_std::ambient_authority())
            .map_err(|_| Error::Denied)?;
        if Handle::from_file(current.into_std_file()).map_err(|_| Error::Denied)? != pinned
            || !staged.target.ptr_eq(&Arc::downgrade(&destination.folder))
            || !staged.still_ours()
            || !staged
                .file
                .metadata()
                .is_ok_and(|m| m.len() == staged.size as u64)
            || !live()
        {
            return Err(Error::Denied);
        }
        if self.read != Some(export.revision) || export.expired(Instant::now()) {
            return Err(Error::Stale);
        }
        // Linking never replaces an existing entry, even a dangling symlink.
        staged
            .dir
            .hard_link(&staged.temp, &staged.dir, name)
            .map_err(|_| Error::Failed)?;
        Ok(response)
    }
}

struct Destination {
    path: PathBuf,
    folder: Arc<Folder>,
}

struct Folder {
    dir: Dir,
    pending: OnceLock<Weak<Staged>>,
    reader: OnceLock<Arc<ReadWatch>>,
}

// Stop and window close unlink the name even if sync is still blocked
// when the application's bounded shutdown wait expires.
impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.get() {
            reader.stop();
        }
        if let Some(staged) = self.pending.get().and_then(Weak::upgrade) {
            staged.cleanup();
        }
    }
}

pub(super) struct Stage {
    document: Uuid,
    format: ExportFormat,
    // The worker borrows the folder only while registering the temporary
    // file. Only the grant keeps it live while writing and syncing.
    folder: Weak<Folder>,
    started: Instant,
}

pub(super) struct Staged {
    dir: Dir,
    target: Weak<Folder>,
    temp: String,
    size: usize,
    /// What the file lacks or may have wrong, a line each.
    lacking: Vec<String>,
    file: cap_std::fs::File,
    _unfinished: workspace_kit::export::Unfinished,
}

impl Staged {
    // A folder shared with other writers can also lose the staging name.
    // Never publish or remove another file that has taken its place.
    fn still_ours(&self) -> bool {
        let same = || -> std::io::Result<bool> {
            if !self.dir.symlink_metadata(&self.temp)?.is_file() {
                return Ok(false);
            }
            let original = Handle::from_file(self.file.try_clone()?.into_std())?;
            let named = Handle::from_file(self.dir.open(&self.temp)?.into_std())?;
            Ok(original == named)
        };
        same().unwrap_or(false)
    }

    fn cleanup(&self) {
        if self.still_ours() {
            let _ = self.dir.remove_file(&self.temp);
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl Stage {
    pub(super) fn run(
        self,
        project: &Project,
        cache: &ModelCache,
        sync: impl FnOnce(&cap_std::fs::File) -> std::io::Result<()>,
    ) -> Result<Arc<Staged>, Error> {
        let active = || self.folder.strong_count() != 0 && self.started.elapsed() < LIFETIME;
        if !active() {
            return Err(Error::Cancelled);
        }
        // A STEP transfer may have to wait behind a read. Let the worker
        // keep only the cancellation signal, never the chosen folder.
        let step_watch = || {
            if self.started.elapsed() >= LIFETIME {
                return None;
            }
            let folder = self.folder.upgrade()?;
            Some(Arc::clone(folder.reader.get_or_init(Arc::default)))
        };
        let bytes = super::super::design::export::build(
            project,
            cache,
            self.document,
            self.format,
            step_watch,
        )?;
        let lacking = super::super::design::export::lacking(project, cache, self.document)?;
        if !active() {
            return Err(Error::Cancelled);
        }
        // Register before upgrading. After Stop either the worker has been
        // counted already or the grant is gone and no file can be created.
        let unfinished = workspace_kit::export::unfinished();
        let folder = self.folder.upgrade().ok_or(Error::Cancelled)?;
        let dir = folder.dir.try_clone().map_err(|_| Error::Failed)?;
        let temp = format!(".{}.tmp", Uuid::new_v4());
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = dir.open_with(&temp, &options).map_err(|_| Error::Failed)?;
        let staged = Arc::new(Staged {
            file,
            dir,
            temp,
            target: self.folder,
            size: bytes.len(),
            lacking,
            _unfinished: unfinished,
        });
        folder
            .pending
            .set(Arc::downgrade(&staged))
            .map_err(|_| Error::Denied)?;
        drop(folder);
        for chunk in bytes.chunks(256 * 1024) {
            if staged.target.strong_count() == 0 || self.started.elapsed() >= LIFETIME {
                return Err(Error::Cancelled);
            }
            (&staged.file).write_all(chunk).map_err(|_| Error::Failed)?;
        }
        sync(&staged.file).map_err(|_| Error::Failed)?;
        Ok(staged)
    }
}
