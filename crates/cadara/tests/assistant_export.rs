//! Exercise file handoff at the live delivery boundary with real model exports.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/assistants/authority.rs"]
pub mod authority;
#[path = "../src/assistants/chooser.rs"]
mod chooser;
#[path = "assistant_export/chooser.rs"]
mod chooser_tests;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use authority::{Authority, Completion, Dispatch, Open, Target};
use desktop_mcp::policy::{Call, Error, Role};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use project::{Change, ChangeBuilder, DocumentId, ModuleRegistry, Project};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

struct Window {
    auth: Authority,
    reg: ModuleRegistry,
    project: Project,
    cache: Arc<ModelCache>,
    part: Uuid,
    drawing: Uuid,
    dir: PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        // Windows keeps a directory in use while a grant holds its handle.
        self.auth.clear();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

impl Window {
    fn new() -> Self {
        let reg = modules::registry();
        let project =
            Project::from_bytes(include_bytes!("data/assistant-drawing/box"), &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let drawing = view
            .documents()
            .find(|doc| {
                view.open_data_by_id::<DrawingModule>(doc.primary())
                    .is_some()
            })
            .unwrap()
            .id
            .uuid();
        let part = view
            .documents()
            .find(|doc| doc.id.uuid() != drawing)
            .unwrap()
            .id
            .uuid();
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        Self {
            auth: Authority::default(),
            reg,
            project,
            cache: Arc::new(ModelCache::new(modules::kinds())),
            part,
            drawing,
            dir,
        }
    }

    fn connect(&mut self) -> Uuid {
        let channel = Uuid::new_v4();
        self.approve(channel);
        channel
    }

    fn two_boxes(&mut self) -> Uuid {
        let view = self.project.create_view(&self.reg).unwrap();
        let source = view
            .open_document(DocumentId::from_uuid(self.part))
            .unwrap()
            .primary();
        let mut changes = ChangeBuilder::from(&view);
        let doc = view.create_document::<AssemblyModule>(&mut changes, "/Pair".try_into().unwrap());
        let (assembly, data) = (doc.id.uuid(), doc.primary);
        for (id, x) in [(1, 0.), (2, 200.)] {
            changes.push(Change::new_transaction::<AssemblyModule>(
                data,
                AssemblyTransaction::AddInstance(common::instance(id, source, x)),
            ));
        }
        self.project.apply_changes(changes, &self.reg).unwrap();
        assembly
    }

    fn approve(&mut self, channel: Uuid) {
        self.auth.connect(channel, channel.to_string());
        let target = Target::new(
            self.dir.clone(),
            "Sample".into(),
            &self.project,
            &self.cache,
            &self.project.create_view(&self.reg).unwrap(),
        )
        .unwrap();
        self.auth
            .approve(
                channel,
                &target,
                Role::View,
                Open {
                    project: &mut self.project,
                    cache: &self.cache,
                    reg: &self.reg,
                },
                || true,
            )
            .unwrap();
    }

    fn begin(&mut self, channel: Uuid, name: &str, mut args: Value) -> Result<Dispatch, Error> {
        args["grant"] = json!(self.auth.get(channel).unwrap().id);
        self.auth.begin(
            channel,
            &self.project,
            &self.cache,
            &self.reg,
            Call::parse(name, args)?,
        )
    }

    fn run(&mut self, channel: Uuid, name: &str, args: Value) -> Completion {
        let Dispatch::Run(work) = self.begin(channel, name, args).unwrap() else {
            panic!("expected worker")
        };
        work.spawn(
            Arc::new(ModelCache::new(modules::kinds())),
            Default::default(),
            design::execute,
        )
        .unwrap()
        .recv()
        .unwrap()
    }

    fn pause_sync(&mut self, id: Uuid, handle: Uuid) -> (Sender<()>, Receiver<Completion>) {
        let Dispatch::Run(work) = self
            .begin(id, "export_file", json!({"handle":handle}))
            .unwrap()
        else {
            panic!()
        };
        let (started, waiting) = channel();
        let (resume, paused) = channel();
        let worker = work
            .spawn_with_sync(
                Arc::new(ModelCache::new(modules::kinds())),
                Default::default(),
                design::execute,
                move |file| {
                    started.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(30)).unwrap();
                    file.sync_all()
                },
            )
            .unwrap();
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        (resume, worker)
    }

    fn finish(&mut self, channel: Uuid, done: Completion) -> Result<Value, Error> {
        self.auth.finish(
            channel,
            &mut self.project,
            &self.cache,
            &self.reg,
            done,
            || true,
        )
    }

    fn request(&mut self, channel: Uuid, document: Uuid, format: &str) -> Uuid {
        let done = self.run(channel, "documents", json!({}));
        let revision = self.finish(channel, done).unwrap()["revision"].clone();
        let args = json!({"revision":revision,"document":document,"format":format});
        let Dispatch::Retry(reply) = self.begin(channel, "request_export", args).unwrap() else {
            panic!()
        };
        assert_eq!(reply["result"]["state"], "pending");
        assert_eq!(reply["result"]["format"], format);
        assert_eq!(reply["result"]["document"], json!(document));
        serde_json::from_value(reply["result"]["handle"].clone()).unwrap()
    }
}

#[test]
fn view_grant_needs_separate_approval_for_each_file() {
    let mut w = Window::new();
    let a = w.connect();
    let b = w.connect();
    for (doc, ext) in [(w.part, "step"), (w.drawing, "pdf")] {
        let handle = w.request(a, doc, ext);
        let args = json!({"handle":handle});
        let path = w.dir.join(format!("private.{ext}"));
        let Dispatch::Retry(pending) = w.begin(a, "export_file", args.clone()).unwrap() else {
            panic!()
        };
        assert_eq!(pending["result"]["state"], "pending");
        assert!(w.auth.approve_export(b, handle, &path).is_err());
        assert!(w
            .auth
            .approve_export(a, handle, &path.with_extension("cadara"))
            .is_err());
        w.auth.approve_export(a, handle, &path).unwrap();
        assert!(w.auth.approve_export(a, handle, &path).is_err());
        assert!(w.begin(b, "export_file", args.clone()).is_err());
        let done = w.run(a, "export_file", args.clone());
        assert!(!path.exists());
        assert!(w.begin(a, "export_file", args.clone()).is_err());
        let reply = w.finish(a, done).unwrap();
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(
            reply["result"],
            json!({"state":"exported","bytes":bytes.len(),"document":doc,"format":ext})
        );
        assert!(!reply.to_string().contains("private"));
        if ext == "step" {
            occara::step::read(&bytes).unwrap();
        } else {
            assert!(bytes.starts_with(b"%PDF-"));
            assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
        }
        assert!(w.begin(a, "export_file", args).is_err());
    }
}

#[test]
fn existing_files_win_even_after_approval() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let path = w.dir.join("existing.step");
    std::fs::write(&path, b"existing").unwrap();
    assert!(w.auth.approve_export(channel, handle, &path).is_err());
    std::fs::remove_file(&path).unwrap();
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    std::fs::write(&path, b"another writer").unwrap();
    assert!(w.finish(channel, done).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"another writer");
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 1);
}

#[test]
fn delivery_rechecks_revocation_expiry_project_instance_revision_and_liveness() {
    for case in ["revoke", "stop", "expire", "reopen", "edit", "disconnect"] {
        let mut w = Window::new();
        let channel = w.connect();
        let handle = w.request(channel, w.part, "step");
        let path = w.dir.join("new.step");
        w.auth.approve_export(channel, handle, &path).unwrap();
        let done = w.run(channel, "export_file", json!({"handle":handle}));
        match case {
            "revoke" => w.auth.dismiss_export(channel, handle),
            "stop" => w.auth.stop(channel),
            "expire" => w.auth.retain(|_, g| {
                g.unwrap()
                    .expire_export(std::time::Instant::now() + std::time::Duration::from_secs(301));
                true
            }),
            "reopen" => w.cache = Arc::new(ModelCache::new(modules::kinds())),
            "edit" => {
                let view = w.project.create_view(&w.reg).unwrap();
                let mut cb = project::ChangeBuilder::from(&view);
                let _ =
                    view.create_document::<DrawingModule>(&mut cb, "/Later".try_into().unwrap());
                w.project.apply_changes(cb, &w.reg).unwrap();
            }
            "disconnect" => (),
            _ => unreachable!(),
        }
        let live = || case != "disconnect" || std::fs::read_dir(&w.dir).unwrap().next().is_none();
        let result = w
            .auth
            .finish(channel, &mut w.project, &w.cache, &w.reg, done, live);
        assert!(result.is_err(), "{case}");
        assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0, "{case}");
    }
}

#[test]
fn no_path_overwrite_archive_or_retargeting_on_the_wire() {
    let grant = Uuid::new_v4();
    let mut request =
        json!({"grant":grant,"document":Uuid::new_v4(),"format":"step","revision":Uuid::new_v4()});
    let delivery = json!({"grant":grant,"handle":Uuid::new_v4()});
    for (name, args) in [("request_export", &request), ("export_file", &delivery)] {
        assert!(Call::parse(name, args.clone()).is_ok());
        for key in [
            "path",
            "file",
            "destination",
            "overwrite",
            "branch",
            "project",
            "request_id",
        ] {
            let mut changed = args.clone();
            changed[key] = json!("private");
            assert_eq!(Call::parse(name, changed), Err(Error::Invalid));
        }
    }
    for key in ["format", "document", "revision"] {
        let mut changed = delivery.clone();
        changed[key] = request[key].clone();
        assert_eq!(Call::parse("export_file", changed), Err(Error::Invalid));
    }
    for kind in ["cadara", "zip", "stl", "project"] {
        request["format"] = json!(kind);
        assert_eq!(
            Call::parse("request_export", request.clone()),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn cancel_or_stop_while_the_worker_is_staging_cleans_both_formats() {
    for stop in [false, true] {
        for fmt in ["step", "pdf"] {
            let mut w = Window::new();
            let id = w.connect();
            let doc = if fmt == "step" { w.part } else { w.drawing };
            let handle = w.request(id, doc, fmt);
            let path = w.dir.join(format!("pending.{fmt}"));
            w.auth.approve_export(id, handle, &path).unwrap();
            let (resume, worker) = w.pause_sync(id, handle);
            assert!(!path.exists());
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 1);
            if stop {
                w.auth.stop(id);
            } else {
                w.auth.dismiss_export(id, handle);
            }
            resume.send(()).unwrap();
            let done = worker.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(w.finish(id, done).is_err());
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
        }
    }
}

#[cfg(unix)]
#[test]
fn replacing_the_folder_cannot_move_delivery_or_cleanup() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let dir = w.dir.join("chosen");
    let old = w.dir.join("old");
    std::fs::create_dir(&dir).unwrap();
    w.auth
        .approve_export(channel, handle, &dir.join("part.step"))
        .unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let name = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    std::fs::rename(&dir, &old).unwrap();
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join(&name), b"another writer").unwrap();
    assert!(w.finish(channel, done).is_err());
    assert_eq!(std::fs::read_dir(&old).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"another writer");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn approval_observing_an_edit_cannot_refresh_a_partly_delivered_render() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mut w = Window::new();
    let ipc = PathBuf::from(format!("/tmp/cadara-export-{}", Uuid::new_v4()));
    let mut listener = desktop_mcp::transport::Listener::start_in(&ipc).unwrap();
    let mut socket = UnixStream::connect(ipc.join("window.sock")).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    socket.write_all(b"CADARA/1\n").unwrap();
    assert!(listener.poll().is_empty());
    socket.read_exact(&mut [0; 10]).unwrap();
    socket.write_all(b"{\"name\":\"render\"}\n").unwrap();
    let id = listener.poll()[0].channel.id;
    w.approve(id);
    let handle = w.request(id, w.part, "step");
    w.auth.respond(
        &mut listener,
        id,
        json!({"result":{"image_png":"x".repeat(1024*1024)}}),
    );
    assert!(listener.sending(id));
    let view = w.project.create_view(&w.reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<DrawingModule>(&mut cb, "/Later".try_into().unwrap());
    w.project.apply_changes(cb, &w.reg).unwrap();
    w.auth.check(id, &w.project, &w.cache, &w.reg).unwrap();
    assert!(w
        .auth
        .approve_export(id, handle, &w.dir.join("model.step"))
        .is_err());
    w.auth.guard_replies(&mut listener, |auth, id| {
        auth.check(id, &w.project, &w.cache, &w.reg)
    });
    assert!(!listener.is_live(id));
    let mut partial = Vec::new();
    socket.read_to_end(&mut partial).unwrap();
    assert!(!partial.is_empty() && !partial.ends_with(b"\n"));
    drop(listener);
    std::fs::remove_dir_all(ipc).unwrap();
}

#[test]
fn branch_switch_does_not_make_another_document_exportable() {
    let mut w = Window::new();
    let channel = w.connect();
    let other = project::BranchId::new();
    w.project.create_branch(other, "Private", &w.reg).unwrap();
    w.project.switch_branch(other);
    let view = w.project.create_view(&w.reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let private = view
        .create_document::<DrawingModule>(&mut cb, "/Private".try_into().unwrap())
        .id
        .uuid();
    w.project.apply_changes(cb, &w.reg).unwrap();
    let done = w.run(channel, "documents", json!({}));
    let revision = w.finish(channel, done).unwrap()["revision"].clone();
    for (doc, fmt, rev) in [
        (private, "pdf", revision.clone()),
        (w.part, "pdf", revision.clone()),
        (w.drawing, "step", revision),
        (w.part, "step", json!(Uuid::new_v4())),
    ] {
        assert!(w
            .begin(
                channel,
                "request_export",
                json!({"document":doc,"format":fmt,"revision":rev})
            )
            .is_err());
    }
    let handle = w.request(channel, w.part, "step");
    let path = w.dir.join("original.step");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let mut other_project = Project::new();
    assert!(w
        .auth
        .finish(channel, &mut other_project, &w.cache, &w.reg, done, || true)
        .is_err());
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn replacing_the_temporary_file_does_not_publish_or_remove_the_substitute() {
    let mut w = Window::new();
    let channel = w.connect();
    let handle = w.request(channel, w.part, "step");
    let path = w.dir.join("approved.step");
    w.auth.approve_export(channel, handle, &path).unwrap();
    let done = w.run(channel, "export_file", json!({"handle":handle}));
    let temp = std::fs::read_dir(&w.dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::remove_file(&temp).unwrap();
    std::fs::write(&temp, b"substitute").unwrap();
    assert!(w.finish(channel, done).is_err());
    assert!(!path.exists());
    assert_eq!(std::fs::read(temp).unwrap(), b"substitute");
}

#[test]
fn quitting_during_sync_removes_the_temporary_file_before_kernel_exit() {
    const CHILD: &str = "CADARA_TEST_EXPORT_QUIT_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut w = Window::new();
        let id = w.connect();
        let handle = w.request(id, w.drawing, "pdf");
        let path = PathBuf::from(dir).join("quit.pdf");
        w.auth.approve_export(id, handle, &path).unwrap();
        let (_resume, worker) = w.pause_sync(id, handle);
        w.auth.workers.push((id, worker));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        // As in close_window: discard the grants and receivers, then end
        // the process even if the kernel thread is still stuck in sync.
        println!("sync paused");
        w.auth.clear();
        drop(w);
        workspace_kit::background::exit();
        panic!("the paused worker is still running");
    }
    let w = Window::new();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--nocapture",
            "quitting_during_sync_removes_the_temporary_file_before_kernel_exit",
        ])
        .env(CHILD, &w.dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("sync paused"));
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
}
