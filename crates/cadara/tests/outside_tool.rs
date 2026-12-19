//! The copy the outside tool of `crates/modules/tests/common/outside_tool.rs` saves of a project
//! the app exported opens in the app with its attachment, its history and its picks.
#![cfg(debug_driver)]

#[path = "../../modules/tests/common/outside_tool.rs"]
mod outside_tool;

use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::ui::files::{archive_project, serialize_project};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::{NameTag, SubshapeKind};
use modeling_module::ModelingModule;
use outside_tool::{
    bracket, chamfered_edge, edited_copy, log, open, volume, CHAMFER, DEEPENED, EXTRUDE,
};

/// The name and compression of each file in the `.cadara` archive `archive`, by name.
fn entries(archive: &[u8]) -> Vec<(String, zip::CompressionMethod)> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
    let mut entries: Vec<_> = (0..zip.len())
        .map(|i| {
            let file = zip.by_index(i).unwrap();
            (file.name().unwrap().into_owned(), file.compression())
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

#[test]
fn a_copy_an_outside_tool_saved_opens_in_the_app_with_its_history_and_picks() {
    let (project, part) = bracket();
    let exported = archive_project(
        &serialize_project(&project, &modules::registry()).unwrap(),
        project.attachments().map(|(id, bytes)| (id, &bytes[..])),
    )
    .unwrap();
    let copy = edited_copy(&exported, part);
    assert_eq!(
        entries(&copy),
        entries(&exported),
        "the copy keeps every file the app writes"
    );
    let mut tab = WorkspaceHarness::import(&copy, part);

    assert_eq!(tab.project().attachment_ids(), project.attachment_ids());
    assert!(tab.project().missing_attachments().is_empty());
    let saved = log(&open(&copy));
    assert_eq!(log(tab.project()), saved);
    assert_eq!(saved[..log(&project).len()], log(&project)[..]);
    assert_eq!(
        saved.len(),
        log(&project).len() + 2,
        "a new session and its change"
    );
    let data = tab.view().open_data_by_id::<ModelingModule>(part).unwrap();
    let extrude = data
        .persistent
        .steps()
        .iter()
        .find(|s| s.id == EXTRUDE)
        .unwrap();
    let ModelingOperation::Extrude(extrude) = &extrude.operation else {
        panic!("the third step is an extrude");
    };
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: DEEPENED });
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(tab.view(), part)
        .unwrap();
    let built: f64 = model.bodies.iter().map(|b| b.shape.volume()).sum();
    assert!((built - volume(DEEPENED)).abs() < 1e-6, "volume {built}");
    let errors: Vec<String> = tab
        .dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump step:") && line.contains(" error: "))
        .collect();
    assert_eq!(errors, Vec::<String>::new());

    // From the front the chamfer only lies under this point once the extrusion is deepened, and
    // the point is a millimeter from each of its rims.
    tab.msg("view:front");
    tab.msg("fit");
    tab.click_world([55.0, 1.0, DEEPENED - 1.0]);
    let state = tab.view_state();
    let picks: Vec<_> = state.view.selected.iter().collect();
    let [pick] = picks[..] else {
        panic!("one pick, not {picks:?}");
    };
    assert_eq!(
        (pick.kind, pick.name.step, &pick.name.tag),
        (SubshapeKind::Face, CHAMFER, &NameTag::ChamferFace)
    );
    assert_eq!(
        pick.name.parents,
        [chamfered_edge(tab.project(), part).name]
    );
}
