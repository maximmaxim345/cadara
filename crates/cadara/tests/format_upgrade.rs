//! The baselines, `.cadara` exports of format version 1, open and save as format version 2
//! with every old entry as written and the same view (`docs/specs/saved-format.md` section 14).
//! The size of each file before and after is printed, for the record of the format change
//! (`cargo nextest run -p cadara --test format_upgrade --no-capture`).

use serde_json::Value;
use std::path::PathBuf;
use storage::files::{deserialize_project, serialize_project, unarchive_project};

/// The baselines older builds wrote, in format version 1.
fn baselines() -> Vec<(String, Vec<u8>)> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/baselines");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .expect("the baselines are listed")
        .map(|entry| entry.expect("the baselines are listed").path())
        .filter(|file| file.extension().is_some_and(|e| e == "cadara"))
        .map(|file| {
            let bytes = std::fs::read(&file).expect("the baseline is readable");
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let log = unarchive_project(&bytes)
                .expect("the baseline unarchives")
                .project_file;
            (name, log)
        })
        .filter(|(_, log)| log.get(6..8) == Some(&[1, 0][..]))
        .collect();
    files.sort();
    files
}

fn body(bytes: &[u8]) -> Value {
    serde_json::from_slice(&project::format::decode(bytes).expect("the file decodes"))
        .expect("the body is JSON")
}

/// A rename of the first document, an entry every kind of project can take.
fn rename(project: &mut project::Project, reg: &project::ModuleRegistry, n: usize) {
    let view = project.create_view(reg).expect("the project replays");
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| d.id);
    let mut cb = project::ChangeBuilder::from(&view);
    documents[0].rename(&mut cb, &format!("Renamed {n}"));
    project.apply_changes(cb, reg).expect("the rename applies");
}

/// After its first entry of version 2 the whole log of `upgraded` replays by the rules of
/// version 2, and it shows what `old`, the same entry written as version 1, shows on the old
/// path: the view now and at clocks across the old entries, and the history of every old entry.
fn assert_replays_alike(
    name: &str,
    upgraded: &project::Project,
    old: &project::Project,
    reg: &project::ModuleRegistry,
) {
    let main = project::BranchId::main();
    // The old entries, before the session start and the rename both wrote.
    let n = old.log().len() - 2;
    let mut clocks: Vec<u64> = (0..=4)
        .map(|i| old.log()[i * (n - 1) / 4].key().lamport)
        .collect();
    clocks.push(u64::MAX);
    for clock in clocks {
        let view = |p: &project::Project| {
            serde_json::to_value(p.create_view_at(reg, main, clock).unwrap()).unwrap()
        };
        assert_eq!(view(upgraded), view(old), "{name} at {clock}");
    }
    let described = |p: &project::Project| {
        let history = p.history(reg).unwrap();
        history.entries()[..n]
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        described(upgraded),
        described(old),
        "{name}: the history of the old entries"
    );
}

#[test]
fn every_baseline_opens_and_saves_as_version_2_with_its_entries_and_view_unchanged() {
    let reg = modules::registry();
    let files = baselines();
    assert!(!files.is_empty(), "the folder holds baselines");
    let mut table = vec![format!(
        "{:<20} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "baseline",
        "v1 raw",
        "v1 file",
        "v2 raw",
        "v2 file",
        "+1 raw",
        "+1 file",
        "+101 raw",
        "+101 file",
        "v1 +101 raw",
        "v1 +101 file"
    )];
    for (name, log) in files {
        assert_eq!(
            &log[..8],
            b"CADARA\x01\x00",
            "{name} is of format version 1"
        );
        let project = deserialize_project(&log, &reg).expect("the baseline loads");
        assert!(
            project.load_reports().is_empty(),
            "{name}: {:?}",
            project.load_reports()
        );
        let before = serde_json::to_value(project.create_view(&reg).unwrap()).unwrap();
        let saved = serialize_project(&project, &reg).expect("the baseline saves");
        assert_eq!(&saved[..8], b"CADARA\x02\x00", "{name} saves as version 2");
        let (old, new) = (body(&log), body(&saved));
        assert_eq!(new["uuid"], old["uuid"]);
        assert!(
            old.get("branch").is_some(),
            "{name} of version 1 saved its open branch"
        );
        assert!(new.get("branch").is_none(), "{name} saves no open branch");
        let mut reopened = deserialize_project(&saved, &reg).expect("the saved file loads");
        // Loading fills in the module fields added since, so the entries compare as loaded.
        assert_eq!(
            serde_json::to_value(reopened.log()).unwrap(),
            serde_json::to_value(project.log()).unwrap(),
            "{name} keeps every entry"
        );
        assert_eq!(
            new["log"].as_array().unwrap().len(),
            old["log"].as_array().unwrap().len()
        );
        let after = serde_json::to_value(reopened.create_view(&reg).unwrap()).unwrap();
        assert_eq!(after, before, "{name} shows the same after the upgrade");

        // The same entries as version 1 wrote them, without `seen`, `root` or `name`.
        let mut as_before = deserialize_project(&log, &reg).unwrap();
        as_before.write_as_version_1(true);
        rename(&mut reopened, &reg, 0);
        rename(&mut as_before, &reg, 0);
        assert_replays_alike(&name, &reopened, &as_before, &reg);
        let first = serialize_project(&reopened, &reg).unwrap();
        let first_body = body(&first);
        let written =
            &first_body["log"].as_array().unwrap()[old["log"].as_array().unwrap().len()..];
        assert_eq!(
            written[0]["payload"]["NewSession"]["root"], old["uuid"],
            "{name}: the first entry of version 2 records the root"
        );
        for n in 1..=100 {
            rename(&mut reopened, &reg, n);
        }
        let hundred = serialize_project(&reopened, &reg).unwrap();
        for n in 1..=100 {
            rename(&mut as_before, &reg, n);
        }
        let hundred_before = serialize_project(&as_before, &reg).unwrap();
        let raw = |bytes: &[u8]| project::format::decode(bytes).unwrap().len();
        table.push(format!(
            "{name:<20} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
            raw(&log),
            log.len(),
            raw(&saved),
            saved.len(),
            raw(&first),
            first.len(),
            raw(&hundred),
            hundred.len(),
            raw(&hundred_before),
            hundred_before.len()
        ));
    }
    println!("{}", table.join("\n"));
}

/// Opening a file of format version 1 writes nothing, and the first change keeps that file byte
/// equal as the copy builds before version 2 open.
#[test]
fn the_first_change_to_a_version_1_file_keeps_it_as_the_copy() {
    let reg = modules::registry();
    let (_, log) = baselines().swap_remove(0);
    let root = std::env::temp_dir().join(format!("cadara-upgrade-{}", uuid::Uuid::new_v4()));
    let path = root.join("Project");
    std::fs::create_dir_all(&path).unwrap();
    let stored = storage::layout::log_path(&path);
    std::fs::write(&stored, &log).unwrap();

    let loaded = project::Project::load(&log, &reg).unwrap();
    assert!(loaded.upgraded, "version 1 loads as upgraded");
    let mut project = loaded.project;
    let mut autosave = storage::files::Autosave::opened(
        path.clone(),
        &project,
        cadara_lib::workspaces::shell_drafts,
        &log,
        true,
    );
    let view = std::sync::Arc::new(project.create_view(&reg).unwrap());
    autosave.flush(&project, &view, &reg).unwrap();
    assert!(
        std::fs::read(&stored).unwrap() == log,
        "opening writes nothing"
    );
    assert!(!path.join("backups").exists());

    rename(&mut project, &reg, 1);
    let view = std::sync::Arc::new(project.create_view(&reg).unwrap());
    autosave.flush(&project, &view, &reg).unwrap();
    assert_eq!(&std::fs::read(&stored).unwrap()[..8], b"CADARA\x02\x00");
    let copies: Vec<_> = std::fs::read_dir(path.join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        std::fs::read(&copies[0]).unwrap() == log,
        "the copy is the old file"
    );
    std::fs::remove_dir_all(&root).unwrap();
}
