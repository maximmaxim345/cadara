//! Which projects an assistant gets in the window, and what the window tells it when it refuses.
#![cfg(all(not(target_arch = "wasm32"), debug_assertions))]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use desktop_mcp::transport::Client;
use project::Access;
use serde_json::{json, Value};
use session_shells::{dumped, rename_project, Joining};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use uuid::Uuid;

/// Where the windows of this test listen, away from the one of the user.
struct Endpoint(PathBuf);

impl Endpoint {
    fn new() -> Self {
        let dir = PathBuf::from(format!("/tmp/cadara-test-{}", Uuid::new_v4()));
        std::env::set_var("CADARA_MCP_DIR", &dir);
        Self(dir)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An assistant with a connection to the window.
struct Assistant {
    runtime: Runtime,
    client: Client,
}

impl Assistant {
    fn connect(shell: &mut ShellHarness, endpoint: &Endpoint) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let dir = endpoint.0.clone();
        let client = answered(
            shell,
            &runtime,
            async move { Client::connect_in(&dir).await },
        );
        let assistant = Self {
            runtime,
            client: client.unwrap(),
        };
        // Its first call asks for access.
        assert_eq!(assistant.status(shell)["approved"], false);
        assert!(shell.shows_text(assistant.client.label()));
        assistant
    }

    /// What the window answers, `None` when it ended the connection.
    fn call(&self, shell: &mut ShellHarness, name: &str, arguments: Value) -> Option<Value> {
        let client = self.client.clone();
        let call = json!({"name": name, "arguments": arguments});
        answered(
            shell,
            &self.runtime,
            async move { client.request(call).await },
        )
        .ok()
    }

    fn status(&self, shell: &mut ShellHarness) -> Value {
        self.call(shell, "status", json!({})).unwrap()["result"].clone()
    }

    fn documents(&self, shell: &mut ShellHarness, grant: &Value) -> Option<Value> {
        self.call(shell, "documents", json!({"grant": grant}))
    }
}

/// Runs the window until `work` is done.
fn answered<T: Send + 'static>(
    shell: &mut ShellHarness,
    runtime: &Runtime,
    work: impl std::future::Future<Output = T> + Send + 'static,
) -> T {
    let work = runtime.spawn(work);
    let end = Instant::now() + Duration::from_secs(60);
    while !work.is_finished() {
        assert!(Instant::now() < end, "the window never answers");
        shell.poll_assistants();
        std::thread::sleep(Duration::from_millis(1));
    }
    runtime.block_on(work).unwrap()
}

/// The projects a connection that waits for one can get. The card names a single one in its
/// question.
fn offered(shell: &ShellHarness) -> Vec<String> {
    let texts = shell.texts().into_iter();
    texts
        .filter_map(|text| {
            let asked = text.strip_prefix("What may it do in ");
            let project = asked.and_then(|asked| asked.strip_suffix('?'));
            let project = project.unwrap_or(&text);
            let listed = project.starts_with("Personal / ") && project.ends_with(" · Main");
            listed.then(|| project.to_owned())
        })
        .collect()
}

/// Has the window take connections and show who asks for access at once.
fn listen(shell: &mut ShellHarness) {
    shell.settle_requests_for(Duration::ZERO);
    shell.msg("assistants");
    shell.msg("assistants:on");
    shell.msg("settings:close");
}

/// Lets in who asks, only to look.
fn let_look(shell: &mut ShellHarness) {
    shell.click_text("Look");
    shell.click_text("Let it in");
}

const CABINET: &str = "Personal / Cabinet · Main";
const NOTHING: &str = "Open a local project first. Guest projects cannot be shared.";

#[test]
fn an_assistant_only_gets_a_project_this_person_owns() {
    let endpoint = Endpoint::new();
    let mut both = Joining::new("shell-assistant-projects");
    both.shell.msg("newproject:Personal");
    rename_project(&mut both.shell, "Cabinet");
    both.shell.msg("newdoc");
    // They may even edit the project they join.
    both.admit("Workshop", Access::Edit);
    both.until("the project", |shell, _, _| {
        dumped(shell, "arrived=true") == 1 && shell.shows_text("Plate")
    });
    both.shell.msg("opendoc:0");
    let (cabinet, workshop) = (both.folder("Cabinet"), both.folder("Workshop"));
    let shell = &mut both.shell;
    assert_eq!(dumped(shell, "access Edit"), 1);

    // Both are open, and only their own is offered.
    listen(shell);
    let first = Assistant::connect(shell, &endpoint);
    assert_eq!(offered(shell), [CABINET]);
    let_look(shell);
    let status = first.status(shell);
    assert_eq!(status["project_name"], "Cabinet");
    assert_eq!(status["role"], "view");
    let grant = status["grant"].clone();
    let documents = first.documents(shell, &grant).unwrap();
    assert_eq!(documents["result"]["grant"], grant, "{documents}");

    // Closed, its access is gone, and the copy of Robin's is not there instead.
    shell.msg("closetab:1");
    assert!(first.documents(shell, &grant).is_none());
    let second = Assistant::connect(shell, &endpoint);
    assert_eq!(offered(shell), Vec::<String>::new());
    assert!(shell.shows_text(NOTHING));

    // Open again, the same project needs a new approval.
    let shown = (0..2).any(|n| {
        shell.msg(&format!("openproject:{n}"));
        offered(shell) == [CABINET]
    });
    assert!(shown, "{:?}", shell.texts());
    assert!(first.documents(shell, &grant).is_none());
    assert_eq!(second.status(shell)["approved"], false);
    let refused = second.documents(shell, &grant).unwrap();
    assert_eq!(refused["code"], "denied", "{refused}");
    let_look(shell);
    let again = second.status(shell)["grant"].clone();
    assert_ne!(again, grant);
    assert!(second.documents(shell, &again).unwrap()["result"].is_object());

    // Another window made it the copy of a guest, which its folder says.
    let joined = storage::layout::join_state_path;
    std::fs::copy(joined(&workshop), joined(&cabinet)).unwrap();
    assert!(second.documents(shell, &again).is_none());
    let third = Assistant::connect(shell, &endpoint);
    if offered(shell) == [CABINET] {
        let_look(shell);
    }
    assert_eq!(third.status(shell)["approved"], false);
}

/// The window answers with fixed words. What it knows of the connection stays there.
#[test]
fn a_refusal_names_no_grant_handle_or_chosen_file() {
    let endpoint = Endpoint::new();
    let mut shell = plain_shell();
    let folder = shell.projects_dir().join("Personal").join("Box");
    std::fs::create_dir_all(&folder).unwrap();
    let project = include_bytes!("data/assistant-drawing/box");
    std::fs::write(storage::layout::log_path(&folder), project).unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    let shell = &mut shell;
    listen(shell);
    let assistant = Assistant::connect(shell, &endpoint);
    let label = assistant.client.label().to_owned();
    assert_eq!(offered(shell), ["Personal / Box · Main"]);
    for answer in ["Edit", "Continue", "Allow direct edits"] {
        shell.click_text(answer);
    }
    let status = assistant.status(shell);
    assert_eq!(status["role"], "main");
    let grant = status["grant"].clone();

    let documents = assistant.documents(shell, &grant).unwrap()["result"].clone();
    let items = documents["result"]["items"].as_array().unwrap();
    let part = items.iter().find(|item| item["kind"] == "Part").unwrap();
    let request = json!({"grant": grant, "revision": documents["revision"],
        "document": part["document"], "format": "step"});
    let asked = assistant.call(shell, "request_export", request.clone());
    let handle = asked.unwrap()["result"]["result"]["handle"].clone();
    let export = json!({"grant": grant, "handle": handle});
    let waits = assistant
        .call(shell, "export_file", export.clone())
        .unwrap();
    assert_eq!(waits["result"]["result"]["state"], "pending", "{waits}");
    let chosen = shell.projects_dir().join("Quarry-chosen.step");
    let path = chosen.to_str().unwrap();
    shell.msg("assistants");
    shell.msg(&format!("assistants:export={label}={path}"));
    // The person sees where it goes.
    assert!(shell.texts().iter().any(|text| text.contains(path)));

    let other = json!(Uuid::new_v4());
    let with = |mut call: Value, field: &str, value: &Value| {
        call[field] = value.clone();
        call
    };
    // Somebody else puts a file there, so the delivery fails.
    std::fs::write(&chosen, "older").unwrap();
    let calls = [
        ("documents", json!({"grant": other})),
        ("documents", json!({"grant": handle})),
        ("export_file", with(export.clone(), "handle", &other)),
        ("export_file", with(export.clone(), "grant", &other)),
        ("export_file", with(export.clone(), "path", &json!(path))),
        (
            "request_export",
            with(request.clone(), "format", &json!("stl")),
        ),
        (
            "request_export",
            with(request.clone(), "destination", &json!(path)),
        ),
        ("export_file", export.clone()),
        ("export_file", export.clone()),
        (
            "inspect",
            json!({"grant": grant, "document": handle, "section": "steps"}),
        ),
        (path, export),
    ];
    let mut codes = std::collections::BTreeSet::new();
    for (name, arguments) in calls {
        let reply = assistant.call(shell, name, arguments).unwrap();
        assert!(reply["error"].is_string(), "{name}: {reply}");
        codes.insert(reply["code"].as_str().unwrap().to_owned());
        let said = reply.to_string();
        let hidden = [&grant, &handle].map(|id| id.as_str().unwrap());
        for hidden in hidden.into_iter().chain(["Quarry", path]) {
            assert!(!said.contains(hidden), "{name}: {hidden} in {said}");
        }
    }
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    let all = ["busy", "denied", "design", "failed", "invalid", "stale"];
    assert_eq!(codes, all);
    assert_eq!(std::fs::read(&chosen).unwrap(), b"older");
}

fn plain_shell() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/no-example");
    ShellHarness::with_projects(&projects)
}
