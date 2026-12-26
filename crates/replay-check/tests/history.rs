//! The history of each baseline project of `crates/cadara/tests/data/baselines` describes
//! its entries as recorded natively in `data/history/<name>.txt`, and shows for each document
//! the timeline recorded in `data/timelines/<name>.txt`, on every platform and on the web.
//!
//! A line of `history` is an entry in log order: its position, the time since the first
//! entry by the entry's own clock, the user, the label, the documents holding what it
//! changed, whether it is undone, and the position an Undo or a Redo reached. A line of
//! `timelines` is a mark: its position and time, the user, a filled dot for a direct change,
//! a hollow one for a component's and a diamond for a merge that brought neither, the label,
//! the documents of a component's change (`inline` for data beside the document's primary
//! data), whether it is undone, and the merge that brought it from another branch. A native
//! run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test history`) writes the records
//! and then fails, so a recording run never passes.

use project::{EntryKind, History, ModuleRegistry, Project, ProjectView, Relation};
use std::fmt::Write;
use std::io::Read;
use std::time::UNIX_EPOCH;
use wasm_bindgen_test::wasm_bindgen_test;

fn load(archive: &[u8], reg: &ModuleRegistry) -> Project {
    wasm_libc::init();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    Project::from_bytes(&log, reg).expect("the baseline loads")
}

fn millis(time: std::time::SystemTime) -> u64 {
    u64::try_from(
        time.duration_since(UNIX_EPOCH)
            .expect("after 1970")
            .as_millis(),
    )
    .expect("fits")
}

/// Each entry, one per line.
fn entries(history: &History, view: &ProjectView) -> String {
    let start = history.entries().first().map_or(0, |e| millis(e.time));
    let mut out = String::new();
    for (position, entry) in history.entries().iter().enumerate() {
        let since = millis(entry.time).saturating_sub(start) / 1000;
        let user = if entry.user == Some(project::UserId::local()) {
            "local"
        } else {
            "other"
        };
        let mut names: Vec<String> = entry
            .documents
            .iter()
            .map(|d| {
                view.open_document(*d)
                    .map_or_else(|| "deleted".to_owned(), |d| d.name().into_owned())
            })
            .collect();
        names.sort();
        let documents = if names.is_empty() {
            String::new()
        } else {
            format!("  [{}]", names.join(", "))
        };
        let undone = match entry.kind {
            EntryKind::Edit { undone: true, .. } | EntryKind::Merge { undone: true, .. } => {
                "  (undone)"
            }
            _ => "",
        };
        let reached = match entry.kind {
            EntryKind::Undo { target: Some(t) } | EntryKind::Redo { target: Some(t) } => {
                format!("  reaches {t}")
            }
            _ => String::new(),
        };
        writeln!(
            out,
            "{position:>4}  +{:>3}:{:02}:{:02}  {user}  {}{documents}{undone}{reached}",
            since / 3600,
            since / 60 % 60,
            since % 60,
            entry.label,
        )
        .expect("writes to a string");
    }
    out
}

/// Each document's marks, one per line.
fn timelines(history: &History, view: &ProjectView) -> String {
    let start = history.entries().first().map_or(0, |e| millis(e.time));
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.name().into_owned(), d.id));
    let kind = |module| {
        if module == project::ModuleId::from_module::<assembly_module::AssemblyModule>() {
            "Assembly"
        } else if module == project::ModuleId::from_module::<drawing_module::DrawingModule>() {
            "Drawing"
        } else {
            "Part"
        }
    };
    let mut out = String::new();
    for document in documents {
        let kind = view.module_of(document.primary()).map_or("Part", kind);
        writeln!(out, "{} ({kind})", document.name()).expect("writes to a string");
        for mark in history.marks(document.primary()) {
            let entry = history.entry(mark.position).expect("marks are positions");
            let since = millis(entry.time).saturating_sub(start) / 1000;
            let dot = match mark.relation {
                Relation::Direct => '●',
                Relation::Component => '○',
                Relation::Other => '◇',
            };
            let undone = match entry.kind {
                EntryKind::Edit { undone: true, .. } | EntryKind::Merge { undone: true, .. } => {
                    "  (undone)"
                }
                _ => "",
            };
            let user = if entry.user == Some(project::UserId::local()) {
                "local"
            } else {
                "other"
            };
            let names: Vec<String> = entry
                .documents
                .iter()
                .filter_map(|d| match view.open_document(*d) {
                    _ if *d == document.id => Some("inline".to_owned()),
                    found => found.map(|d| d.name().into_owned()),
                })
                .collect();
            let source = if names.is_empty() || mark.relation == Relation::Direct {
                String::new()
            } else {
                format!("  [{}]", names.join(", "))
            };
            let via = mark.via.map_or_else(String::new, |m| format!("  via {m}"));
            writeln!(
                out,
                "  {:>4}  +{:>3}:{:02}:{:02}  {user}  {dot} {}{source}{undone}{via}",
                mark.position,
                since / 3600,
                since / 60 % 60,
                since % 60,
                entry.label,
            )
            .expect("writes to a string");
        }
    }
    out
}

fn check(name: &str, archive: &[u8], recorded: &str, timeline: &str) {
    let reg = modules::registry();
    let project = load(archive, &reg);
    let history = project.history(&reg).expect("the baseline replays");
    let view = project.create_view(&reg).expect("the baseline replays");
    for (position, entry) in history.entries().iter().enumerate() {
        if let EntryKind::Edit { changes, .. } | EntryKind::UserState { changes } = &entry.kind {
            assert!(
                !entry.label.is_empty() && changes.iter().all(|c| !c.label.is_empty()),
                "{name}: entry {position} has a label for every change"
            );
        }
        assert_eq!(history.position_of(entry.key), Some(position));
        let end = history.position_at(entry.time).map_or(0, |p| p + 1);
        let entries = history.entries();
        assert!(
            end > position || entries[..=position].iter().any(|e| e.time > entry.time),
            "{name}: the state at the time of entry {position} holds it or an entry made later"
        );
        assert!(entries[..end].iter().all(|e| e.time <= entry.time));
    }
    let now = entries(&history, &view);
    let marks = timelines(&history, &view);
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        for (dir, text) in [("history", &now), ("timelines", &marks)] {
            let path = format!("{}/tests/data/{dir}/{name}.txt", env!("CARGO_MANIFEST_DIR"));
            std::fs::write(path, text).expect("the record is writable");
        }
        panic!("Wrote {name}.txt, run again without CADARA_RECORD to check it.");
    }
    assert_eq!(
        now, recorded,
        "{name} describes its history differently than recorded"
    );
    assert_eq!(
        marks, timeline,
        "{name} shows its timelines differently than recorded"
    );
}

macro_rules! baselines {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[wasm_bindgen_test(unsupported = test)]
            fn $test() {
                check(
                    $name,
                    include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../cadara/tests/data/baselines/",
                        $name,
                        ".cadara"
                    )),
                    include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/tests/data/history/",
                        $name,
                        ".txt"
                    )),
                    include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/tests/data/timelines/",
                        $name,
                        ".txt"
                    )),
                );
            }
        )*

        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn every_baseline_has_a_history_record() {
            let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../cadara/tests/data/baselines");
            let mut missing: Vec<String> = std::fs::read_dir(dir)
                .expect("the baselines are listed")
                .map(|entry| entry.expect("the baselines are listed").path())
                .filter(|file| file.extension().is_some_and(|e| e == "cadara"))
                .filter_map(|file| Some(file.file_stem()?.to_str()?.to_owned()))
                .filter(|name| ![$($name),*].contains(&name.as_str()))
                .collect();
            missing.sort();
            assert!(missing.is_empty(), "Add {missing:?} to `baselines!`.");
        }
    };
}

baselines! {
    align: "align",
    ball_arms: "ball-arms",
    body_materials: "body-materials",
    closed_loft: "closed-loft",
    coil: "coil",
    comments: "comments",
    combine_gap: "combine-gap",
    datum_axes: "datum-axes",
    draft: "draft",
    taper: "taper",
    datum_planes: "datum-planes",
    delete_face: "delete-face",
    copies_of_copies: "copies-of-copies",
    drybox: "Drybox",
    drybox_1: "Drybox-1",
    door_on_two_hinges: "door-on-two-hinges",
    drawing: "drawing",
    example: "example",
    example_desk_lamp: "example-desk-lamp",
    exploded_views: "exploded-views",
    flat_loft: "flat-loft",
    four_bar: "four-bar",
    hole_pockets: "hole-pockets",
    gears: "gears",
    four_bar_together: "four-bar-together",
    flexible_door: "flexible-door",
    holes: "holes",
    joint_conflict: "joint-conflict",
    lid: "lid",
    move_face: "move-face",
    materials: "materials",
    named_views: "named-views",
    offset_face: "offset-face",
    thicken: "thicken",
    merged_peers: "merged-peers",
    lid_snap: "lid-snap",
    pin_in_hole: "pin-in-hole",
    ball_in_socket: "ball-in-socket",
    polygons: "polygons",
    round_holes: "round-holes",
    settled_angle: "settled-angle",
    settled_copies: "settled-copies",
    settled_sketch: "settled-sketch",
    shared_copy_ids: "shared-copy-ids",
    sketch_fillets: "sketch-fillets",
    sketch_offset: "sketch-offset",
    sketch_offset_curves: "sketch-offset-curves",
    slider_crank: "slider-crank",
    step_assembly: "step-assembly",
    step_assembly_replaced: "step-assembly-replaced",
    step_import: "step-import",
    step_import_mirrored: "step-import-mirrored",
    step_replaced: "step-replaced",
    sweep_chain: "sweep-chain",
    tangent_loft: "tangent-loft",
    tester_a: "tester-a",
    tester_b: "tester-b",
    tester_b_limits: "tester-b-limits",
    rib: "rib",
    contour_flange: "contour-flange",
    flange: "flange",
    convert_to_sheet: "convert-to-sheet",
    thread: "thread",
    text_on_curves: "text-on-curves",
}
