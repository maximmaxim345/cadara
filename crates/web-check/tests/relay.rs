//! Relay credentials through IndexedDB cleanup, the settings box and a new tab.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use project::ProjectSource;
use session::{Device, GuestSession, HostSession, Name, Person, Relay, ServiceAddress, Settings};
use storage::{fs, layout};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn script(body: &str) {
    let promise: js_sys::Promise = js_sys::eval(&format!("(async () => {{ {body} }})()"))
        .unwrap()
        .into();
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

#[wasm_bindgen_test]
async fn relay_passwords_stay_in_the_tab_that_entered_them() {
    wasm_libc::init();
    let root = layout::projects_root();
    let path = layout::connection_path(&root);
    let key = serde_json::to_string(&path).unwrap();
    let store = fs::platform();
    store.load().await;
    store.create_dir_all(&layout::library_dir(&root)).unwrap();
    let project_file = root.join("kept");
    store.write_atomic(&project_file, b"still here").unwrap();
    // An older build stays open while another tab cleans the setting. Force
    // the first cleanup to abort after the request succeeds.
    script(&format!(r#"
        window.old = await new Promise((resolve, reject) => {{
            const request = indexedDB.open('cadara', 2);
            request.onsuccess = () => resolve(request.result);
            request.onerror = reject;
        }});
        old.onversionchange = () => {{ old.close(); throw new Error('forced upgrade'); }};
        window.legacy = async (address, password = 'fictional-old') => {{
            const tx = old.transaction('files', 'readwrite');
            const relay = {{address,user:'alex',password}};
            const settings = {{version:1,service:'',local_network:false,relay}};
            const bytes = new TextEncoder().encode(JSON.stringify(settings));
            tx.objectStore('files').put({{bytes,modified:1}}, {key});
            await new Promise((resolve, reject) => {{ tx.oncomplete = resolve; tx.onabort = reject; }});
        }};
        await legacy('turn:relay.example');
        const put = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function(...args) {{
            const request = put.apply(this, args);
            if (args[1] === {key}) {{
                IDBObjectStore.prototype.put = put;
                this.transaction.abort();
            }}
            return request;
        }};
    "#)).await;
    let failed = WebShell::start().await;
    assert!(failed.connection_settings().needs_relay_password());
    assert!(store.poll_writes().is_none());
    assert!(store.read(&path).is_err());
    assert_eq!(store.read(&project_file).unwrap(), b"still here");
    store.write_atomic(&project_file, b"changed").unwrap();
    assert_eq!(store.read_stored(project_file).await.unwrap(), b"changed");

    let mut shell = WebShell::start().await;
    let saved = shell.connection_settings();
    assert!(saved.needs_relay_password());
    assert_eq!(saved.service, None);
    assert!(!saved.local_network);
    let relay = saved.relay.as_ref().unwrap();
    assert_eq!(relay.address(), "turn:relay.example");
    assert_eq!(relay.user(), "alex");
    assert!(relay.password().is_empty());
    assert!(Relay::new("turn::fictional@relay.example", "", "").is_err());
    let check = async || {
        let bytes = store.read_stored(path.clone()).await.unwrap();
        assert_eq!(store.read(&path).unwrap(), bytes);
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(!text.contains("fictional"));
        let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(file["service"], "");
        assert!(file["relay"].get("password").is_none());
        assert_eq!(file["relay"]["password_required"], true);
    };
    check().await;
    let before = store.read_stored(path.clone()).await.unwrap();
    script(&format!(
        r"
        window.rewrites = 0;
        const put = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function(...args) {{
            if (args[1] === {key}) rewrites++;
            return put.apply(this, args);
        }};
    "
    ))
    .await;
    shell.save_relay(None, "").await;
    assert!(shell.connection_settings().needs_relay_password());
    shell.save_relay(None, "fictional-new").await;
    assert_eq!(store.read_stored(path.clone()).await.unwrap(), before);
    script("if (rewrites) throw new Error('password reentry wrote the settings');").await;
    let active = shell.connection_settings();
    assert!(!active.needs_relay_password());
    assert!(active.relay.as_ref().unwrap().password() == "fictional-new");
    assert!(!format!("{active:?}").contains("fictional"));
    check().await;
    sessions_wait_for_the_password(saved, active.clone()).await;

    let mut tab = fs::OtherTab::new();
    fs::swap_tab(&mut tab);
    store.load().await;
    let mut reloaded = Settings::stored(&root).unwrap();
    assert!(reloaded.needs_relay_password());
    assert!(reloaded.relay.as_ref().unwrap().password().is_empty());
    assert!(reloaded.store(&root).await.unwrap());
    check().await;
    reloaded.relay = None;
    assert!(reloaded.store(&root).await.unwrap());
    assert!(!Settings::stored(&root).unwrap().needs_relay_password());
    reloaded.relay = Some(Relay::new("turn:open.example", "", "").unwrap());
    assert!(reloaded.store(&root).await.unwrap());
    assert_eq!(Settings::stored(&root).unwrap(), reloaded);
    fs::swap_tab(&mut tab);
    assert_eq!(shell.connection_settings(), active);

    // An older tab writes credentials back. The next Save must clean it
    // without replacing the new choice or sending the password to either relay.
    script("await legacy('turn::fictional@relay.example', '');").await;
    shell.save_relay(None, "fictional-stale").await;
    assert!(shell.connection_settings().needs_relay_password());
    let bytes = store.read_stored(path.clone()).await.unwrap();
    assert!(!std::str::from_utf8(&bytes).unwrap().contains("fictional"));
    for _ in 0..2 {
        let mut restarted = WebShell::start().await;
        let blocked = restarted.connection_settings();
        assert_eq!(blocked.service, None);
        assert!(blocked.needs_relay_password());
        let downgrade = Settings {
            relay: Some(Relay::new("turn:fixed.example", "", "").unwrap()),
            ..blocked
        };
        assert!(downgrade.store(&root).await.is_err());
        restarted.save_relay(None, "fictional-unrepaired").await;
        assert!(restarted.connection_settings().needs_relay_password());
        assert_eq!(store.read_stored(path.clone()).await.unwrap(), bytes);
    }
    let mut repaired = WebShell::start().await;
    repaired
        .save_relay(Some("turn:fixed.example"), "fictional-repaired")
        .await;
    assert!(!repaired.connection_settings().needs_relay_password());
    script("await legacy('bad address'); old.close();").await;
    let mut restarted = WebShell::start().await;
    assert!(restarted.connection_settings().needs_relay_password());
    restarted.save_relay(Some(""), "").await;
    assert!(restarted.connection_settings().relay.is_none());
    assert!(WebShell::start()
        .await
        .connection_settings()
        .relay
        .is_none());

    // A tab needing the password still has an enabled service. Disable it in
    // a second tab before the first submits, without changing the relay.
    let mut settings = active;
    settings.service = Some(ServiceAddress::parse("wss://previous.example").unwrap());
    assert!(settings.store(&root).await.unwrap());
    let mut first = WebShell::start().await;
    assert!(first.connection_settings().needs_relay_password());
    fs::swap_tab(&mut tab);
    store.load().await;
    settings.service = None;
    assert!(settings.store(&root).await.unwrap());
    let disabled = store.read_stored(path.clone()).await.unwrap();
    fs::swap_tab(&mut tab);
    first.save_relay(None, "fictional-stale").await;
    assert!(first.connection_settings().needs_relay_password());
    assert_eq!(first.connection_settings().service, None);
    assert_eq!(store.read_stored(path.clone()).await.unwrap(), disabled);
    assert_eq!(WebShell::start().await.connection_settings().service, None);
}

#[wasm_bindgen_test]
async fn password_input_forgets_the_value_and_selection_on_blur_and_cancel() {
    wasm_libc::init();
    let dismiss = WebShell::password_keyboard("fictional-keyboard");
    script(
        r"
        window.input = document.activeElement;
        if (input.type !== 'password' || !input.value || !input.selectionEnd)
            throw new Error('not editing a selected password');
        document.dispatchEvent(new Event('touchend'));
        if (input !== document.activeElement || !input.value || !input.selectionEnd)
            throw new Error('touch refocus dropped the password');
        input.blur();
        if (input.value || input.selectionStart || input.selectionEnd)
            throw new Error('password retained on blur');
    ",
    )
    .await;
    dismiss();
    let cancel = WebShell::password_keyboard("fictional-cancel");
    script("window.input = document.activeElement; if (!input.value) throw new Error('no input');")
        .await;
    cancel();
    script(
        r"
        if (input.value || input.selectionStart || input.selectionEnd)
            throw new Error('password retained on cancel');
    ",
    )
    .await;
}

#[wasm_bindgen_test]
async fn fixing_the_relay_does_not_send_an_invitation_code_again() {
    wasm_libc::init();
    let settings = Settings {
        service: Some(ServiceAddress::parse("wss://host.example").unwrap()),
        relay: Some(Relay::new("turn:relay.example", "alex", "fictional").unwrap()),
        local_network: false,
    };
    let mut device = Device::new(
        std::sync::Arc::new(|| {}),
        layout::projects_root(),
        settings.clone(),
    )
    .unwrap();
    let person = Person {
        name: Name::try_from("Alex".to_owned()).unwrap(),
        user: project::Project::new().uuid(),
    };
    let code = session::Code::parse("BCDF-GHJK").unwrap();
    let mut guest = GuestSession::join(&device, code, person, &project::ModuleRegistry::new());
    // Hold the first request open until a failed Save pauses connections.
    script(
        r"
        window.originalSocket = window.WebSocket;
        window.attempts = 0;
        window.closedAttempts = 0;
        window.WebSocket = class {
            constructor() { attempts++; }
            close() { closedAttempts++; }
        };
    ",
    )
    .await;
    guest.pump(&device, None);
    device.settings.relay = Some(Relay::invalid());
    guest.pump(&device, None);
    device.settings = settings;
    guest.pump(&device, None);
    script(
        r"
        window.WebSocket = window.originalSocket;
        if (attempts !== 1 || closedAttempts !== 1)
            throw new Error('an interrupted code must be dropped and never retried');
    ",
    )
    .await;
    assert!(matches!(guest.stage(), session::Stage::NotJoined(_)));
    assert!(!guest.can_connect());
}

/// A host confirms its right to use the project before opening a socket.
async fn pump_until_stored(host: &mut HostSession) {
    for _ in 0..500 {
        fs::store().poll_writes().transpose().unwrap();
        host.pump(None).unwrap();
        if !fs::store().busy() {
            return;
        }
        script("await new Promise(resolve => setTimeout(resolve, 10));").await;
    }
    panic!("host storage is still busy after five seconds");
}

/// Count attempts without contacting a signaling service. A guest with its own address
/// must wait too. Both start as soon as the tab has the password.
async fn sessions_wait_for_the_password(mut saved: Settings, mut active: Settings) {
    script(
        r"
        window.originalSocket = window.WebSocket;
        window.attempts = [];
        window.WebSocket = class {
            constructor(url) { attempts.push(url); }
            close() {}
        };
    ",
    )
    .await;
    let root = layout::projects_root();
    let project = project::Project::new();
    let registry = project::ModuleRegistry::new();
    let folder =
        storage::files::create_project_folder(&root.join("Relay test"), &project, &registry)
            .unwrap();
    let address = ServiceAddress::parse("wss://host.example").unwrap();
    saved.service = Some(address.clone());
    active.service = Some(address);
    let mut device = Device::new(std::sync::Arc::new(|| {}), root, saved).unwrap();
    let person = Person {
        name: Name::try_from("Alex".to_owned()).unwrap(),
        user: project.uuid(),
    };
    let mut host = HostSession::start(&mut device, &folder, person.clone(), &project).unwrap();
    let joined = serde_json::json!({
        "version": 1, "project": project.uuid(), "host": "Robin",
        "service": "wss://guest.example", "pass": joining::Pass::random()
    });
    fs::store()
        .write_atomic(
            &layout::join_state_path(&folder),
            &serde_json::to_vec(&joined).unwrap(),
        )
        .unwrap();
    let mut guest = GuestSession::resume(&folder, person, &registry)
        .unwrap()
        .unwrap();
    pump_until_stored(&mut host).await;
    guest.pump(&device, None);
    script("if (attempts.length) throw new Error('connected while paused');").await;
    device.settings = active;
    host.listen(&mut device);
    pump_until_stored(&mut host).await;
    guest.pump(&device, None);
    // A previous admission, unlike an invitation code, allows automatic retries.
    let relay = device.settings.relay.replace(Relay::invalid());
    guest.pump(&device, None);
    script("if (attempts.length !== 2) throw new Error('expected one attempt per device');").await;
    device.settings.relay = relay;
    guest.pump(&device, None);
    script(
        r"
        window.WebSocket = window.originalSocket;
        if (!attempts.includes('wss://host.example/') ||
            attempts.filter(url => url === 'wss://guest.example/').length !== 2)
            throw new Error('connections did not resume');
    ",
    )
    .await;
}

#[wasm_bindgen_test]
async fn save_repairs_only_the_damaged_record_this_tab_saw() {
    wasm_libc::init();
    let root = layout::projects_root();
    let path = layout::connection_path(&root);
    let key = serde_json::to_string(&path).unwrap();
    let store = fs::platform();
    store.load().await;
    script(&format!(r#"
        const db = await new Promise((resolve, reject) => {{
            const request = indexedDB.open('cadara', 2);
            request.onsuccess = () => resolve(request.result);
            request.onerror = reject;
        }});
        window.damage = async modified => {{
            const tx = db.transaction('files', 'readwrite');
            const files = tx.objectStore('files');
            if (modified === undefined) files.delete({key});
            else files.put({{modified}}, {key});
            await new Promise((resolve, reject) => {{ tx.oncomplete = resolve; tx.onabort = reject; }});
        }};
        await damage(1);
    "#)).await;
    let mut stale = WebShell::start().await;
    assert!(stale.connection_settings().needs_relay_password());
    assert!(store.read(&path).is_err());
    script("await damage(2);").await;
    stale.save_relay(Some(""), "").await;
    assert!(stale.connection_settings().needs_relay_password());
    assert!(store.read_stored(path.clone()).await.is_err());

    let mut deleted = WebShell::start().await;
    script("await damage();").await;
    deleted.save_passwordless_relay("turn:stale.example").await;
    assert!(deleted.connection_settings().needs_relay_password());
    assert!(store.read_stored(path.clone()).await.is_err());

    script("await damage(3);").await;
    let mut waiting = WebShell::start().await;
    let mut tab = fs::OtherTab::new();
    fs::swap_tab(&mut tab);
    let mut repair = WebShell::start().await;
    assert!(repair.connection_settings().needs_relay_password());
    repair
        .save_relay(Some("turn:fixed.example"), "fictional")
        .await;
    assert!(!repair.connection_settings().needs_relay_password());
    let saved = store.read_stored(path.clone()).await.unwrap();
    assert_eq!(store.read(&path).unwrap(), saved);
    assert!(!std::str::from_utf8(&saved).unwrap().contains("fictional"));
    fs::swap_tab(&mut tab);
    waiting.save_passwordless_relay("turn:stale.example").await;
    assert!(waiting.connection_settings().needs_relay_password());
    assert_eq!(store.read_stored(path).await.unwrap(), saved);
    let reloaded = WebShell::start().await.connection_settings();
    assert!(reloaded.needs_relay_password());
    assert_eq!(reloaded.relay.unwrap().address(), "turn:fixed.example");

    script("await damage(4);").await;
    let mut cleared = WebShell::start().await;
    assert!(cleared.connection_settings().needs_relay_password());
    cleared.save_relay(Some(""), "").await;
    assert!(cleared.connection_settings().relay.is_none());
    assert!(WebShell::start()
        .await
        .connection_settings()
        .relay
        .is_none());
}

#[wasm_bindgen_test]
async fn a_returning_guest_waits_for_one_committed_passwordless_replacement() {
    wasm_libc::init();
    let root = layout::projects_root();
    let path = layout::connection_path(&root);
    let key = serde_json::to_string(&path).unwrap();
    let mut setup = WebShell::start().await;
    setup
        .save_relay(Some("turn:protected.example"), "fictional")
        .await;
    let mut shell = WebShell::start().await;
    assert!(shell.connection_settings().needs_relay_password());
    shell.new_part();
    script(&format!(r#"
        const original = window.WebSocket;
        const put = IDBObjectStore.prototype.put;
        window.writes = [];
        window.attempts = [];
        window.committed = false;
        window.WebSocket = class {{
            constructor(url) {{ attempts.push([url, committed]); throw new Error('offline'); }}
        }};
        IDBObjectStore.prototype.put = function(...args) {{
            if (args[1] === {key}) {{
                writes.push(JSON.parse(new TextDecoder().decode(args[0].bytes)));
                // A separate listener can run after the Save future resumes.
                // Observe the event at the point that releases the app itself.
                const complete = this.transaction.oncomplete;
                this.transaction.oncomplete = function(event) {{
                    committed = true;
                    complete.call(this, event);
                }};
            }}
            return put.apply(this, args);
        }};
        window.restore = () => {{ window.WebSocket = original; IDBObjectStore.prototype.put = put; }};
    "#)).await;
    shell.resume_guest(|folder, project| {
        let joined = serde_json::json!({
            "version": 1, "project": project.uuid(), "host": "Robin",
            "service": "wss://returning.example", "pass": joining::Pass::random()
        });
        fs::store()
            .write_atomic(
                &layout::join_state_path(folder),
                &serde_json::to_vec(&joined).unwrap(),
            )
            .unwrap();
    });
    shell.save_relay(Some("turn:open.example"), "").await;
    assert!(shell.connection_settings().needs_relay_password());
    script("if (attempts.length || writes.length) throw new Error('blank password accepted');")
        .await;
    shell.save_passwordless_relay("turn:open.example").await;
    script(r"
        restore();
        if (writes.length !== 1 || writes[0].relay?.address !== 'turn:open.example' ||
            writes[0].relay.password_required !== false)
            throw new Error('expected one passwordless replacement');
        if (!attempts.length || attempts.some(([url, done]) => !done || url !== 'wss://returning.example/'))
            throw new Error('guest must resume only after commit: ' + JSON.stringify(attempts));
    ").await;
    let active = shell.connection_settings();
    assert_eq!(
        active.relay.as_ref().unwrap().address(),
        "turn:open.example"
    );
    assert!(!active.needs_relay_password());
    assert_eq!(WebShell::start().await.connection_settings(), active);
}
