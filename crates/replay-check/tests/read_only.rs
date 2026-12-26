//! A read only copy of each baseline project at every entry of its log, as History opens it
//! (`Project::read_only_at`), equals a replay of the log up to that entry from the start,
//! natively and on the web, whether the copies are made from the start to the tip, back again or
//! in jumps, so each starts from snapshots that copies at other points left.

use annotations::AnnotationsModule;
use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use modeling_module::ModelingModule;
use module::Module;
use project::{BranchId, Project, ProjectView, UserId, UserStateAt};
use render_setup::RenderSetupModule;
use std::collections::BTreeMap;
use std::io::Read;
use wasm_bindgen_test::wasm_bindgen_test;

/// The persistent and user data of every data of module `M` in `view`, by id.
fn data_of<M: Module>(
    view: &ProjectView,
) -> BTreeMap<project::DataId, (&M::PersistentData, &M::PersistentUserData)> {
    view.open_data_by_type::<M>()
        .map(|data| (data.id, (data.persistent, data.persistent_user)))
        .collect()
}

/// Whether `a` and `b` hold the same folders, documents and data.
fn same(a: &ProjectView, b: &ProjectView) -> bool {
    let documents = |view: &ProjectView| -> BTreeMap<_, _> {
        view.documents()
            .map(|d| (d.id, (d.path().cloned(), d.primary(), d.data().to_vec())))
            .collect()
    };
    let only_known_modules = |view: &ProjectView| {
        view.documents().all(|d| {
            d.data().iter().all(|id| {
                view.open_data_by_id::<ModelingModule>(*id).is_some()
                    || view.open_data_by_id::<AssemblyModule>(*id).is_some()
                    || view.open_data_by_id::<DrawingModule>(*id).is_some()
                    || view.open_data_by_id::<RenderSetupModule>(*id).is_some()
                    || view.open_data_by_id::<AnnotationsModule>(*id).is_some()
            })
        })
    };
    assert!(
        only_known_modules(a) && only_known_modules(b),
        "every data is a part, an assembly, a drawing, a render setup or comments"
    );
    a.folders() == b.folders()
        && documents(a) == documents(b)
        && data_of::<ModelingModule>(a) == data_of::<ModelingModule>(b)
        && data_of::<AssemblyModule>(a) == data_of::<AssemblyModule>(b)
        && data_of::<DrawingModule>(a) == data_of::<DrawingModule>(b)
        && data_of::<RenderSetupModule>(a) == data_of::<RenderSetupModule>(b)
        && data_of::<AnnotationsModule>(a) == data_of::<AnnotationsModule>(b)
}

fn check(name: &str, archive: &[u8]) {
    wasm_libc::init();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    let reg = modules::registry();
    let project = Project::from_bytes(&log, &reg).expect("the baseline loads");
    let history = project.history(&reg).expect("the baseline replays");
    let entries = history.entries();
    let count = entries.len();
    let stride = (7..).find(|s| gcd(*s, count) == 1).expect("a stride");
    let orders: [(&str, Vec<usize>); 3] = [
        ("from the start", (0..count).collect()),
        ("from the tip", (0..count).rev().collect()),
        (
            "in jumps",
            (0..count).map(|i| (i * stride) % count).collect(),
        ),
    ];
    let branch = BranchId::main();
    for (order, positions) in orders {
        for position in positions {
            let key = entries[position].key;
            // A clock names one point only when no other entry has it.
            if entries
                .iter()
                .filter(|e| e.key.lamport == key.lamport)
                .count()
                > 1
            {
                continue;
            }
            let copy = project
                .read_only_at(&reg, Some(key), UserStateAt::Point)
                .expect("the baseline replays")
                .create_view(&reg)
                .expect("the baseline replays");
            let full = project
                .fork_replica(UserId::local())
                .create_view_at(&reg, branch, key.lamport)
                .expect("the baseline replays");
            assert!(
                same(&copy, &full),
                "{name}: the copy at entry {position} made {order} differs from a replay from the start"
            );
        }
    }
    let present = project
        .read_only_at(&reg, None, UserStateAt::Present)
        .expect("the baseline replays")
        .create_view(&reg)
        .expect("the baseline replays");
    let full = project
        .fork_replica(UserId::local())
        .create_view(&reg)
        .expect("the baseline replays");
    assert!(
        same(&present, &full),
        "{name}: the present copy differs from the project"
    );
}

const fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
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
                );
            }
        )*

        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn every_baseline_is_checked() {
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
