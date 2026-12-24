//! What a whole session leaves in the log. Alone in its file, since a program has one logger.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, Table};
use project::Access;
use serde_json::Value;
use session::{GuestSession, HostSession};
use std::path::Path;
use std::sync::Mutex;

static LOG: Mutex<String> = Mutex::new(String::new());

struct Everything;

impl log::Log for Everything {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}\n", record.target(), record.args());
        LOG.lock().unwrap().push_str(&line);
    }

    fn flush(&self) {}
}

/// Every text in `value`, but not what is no secret.
fn texts(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if text.len() > 3 => found.push(text.clone()),
        Value::Array(values) => values.iter().for_each(|value| texts(value, found)),
        Value::Object(fields) => {
            let secret = fields.iter().filter(|(key, _)| {
                !["host", "name", "project", "service", "over"].contains(&key.as_str())
            });
            secret.for_each(|(_, value)| texts(value, found));
        }
        _ => {}
    }
}

fn state(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn no_secret_reaches_the_log() {
    log::set_logger(&Everything).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let mut table = Table::joined("secrets", Access::Edit);
    let code = table.code();
    let (host_state, join_state) = (
        storage::layout::host_state_path(&table.robin.folder),
        storage::layout::join_state_path(&table.alex.folder),
    );
    // A restart of both, a lost connection and a file that does not read.
    let resumed = HostSession::resume(&mut table.robin.device, &table.robin.folder, name("Robin"));
    table.host = resumed.unwrap().unwrap();
    let me = table.alex.me.clone();
    let resumed = GuestSession::resume(&table.alex.folder, me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    table.robin.draw("/Box");
    table.until_alike();
    log::error!("{:?} {:?}", table.guest.stage(), table.host.participants());
    log::error!("{:?} {:?}", table.host_news, table.guest_news);

    let mut secrets = vec![code.text(), code.text().replace(' ', "")];
    texts(&state(&host_state), &mut secrets);
    texts(&state(&join_state), &mut secrets);
    assert!(secrets.len() > 6, "{}", secrets.len());

    let mut damaged = state(&join_state);
    damaged["pass"]["more"] = "a-secret-of-a-later-build".into();
    damaged["host"] = 1.into();
    secrets.push("a-secret-of-a-later-build".into());
    std::fs::write(&join_state, damaged.to_string()).unwrap();
    let error = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
    log::error!("{:?}", error.err().unwrap());

    // The id of a participant opens nothing.
    let id = table.host.participants()[0].id.uuid().to_string();
    secrets.retain(|secret| *secret != id);
    let log = LOG.lock().unwrap();
    assert!(log.contains("connection") || log.len() > 1000);
    for secret in &secrets {
        let line = log.lines().find(|line| line.contains(secret.as_str()));
        assert_eq!(line, None, "{secret} is in the log");
    }
}
