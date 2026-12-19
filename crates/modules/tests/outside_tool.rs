//! The outside tool of `common/outside_tool.rs` with no UI crate in this crate's dependencies
//! and dev-dependencies (`ci/check-layers.sh`): its copy keeps the attachment, the history and
//! the picks of the archive it opened.

#[path = "common/outside_tool.rs"]
mod outside_tool;

use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName};
use outside_tool::{
    archive, bracket, built, chamfered_edge, edited_copy, log, open, tool_change, volume, CHAMFER,
    DEEPENED, EXTRUDE,
};

#[test]
fn an_archive_edited_and_saved_as_a_copy_keeps_its_attachment_history_and_picks() {
    let (project, part) = bracket();
    let source = archive(&project);
    let copy = open(&edited_copy(&source, part));

    assert_eq!(copy.attachment_ids(), project.attachment_ids());
    assert!(copy.missing_attachments().is_empty());
    let (before, after) = (log(&project), log(&copy));
    assert_eq!(
        after[..before.len()],
        before[..],
        "the log keeps every entry"
    );
    assert_eq!(
        after.len(),
        before.len() + 2,
        "a new session and its change"
    );
    assert!(matches!(
        tool_change(&copy),
        ModelingTransaction::Edit {
            step_id: EXTRUDE,
            ..
        }
    ));

    let model = built(&copy, part);
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let round = TopoName {
        step: CHAMFER,
        kind: SubshapeKind::Face,
        tag: NameTag::ChamferFace,
        parents: vec![chamfered_edge(&copy, part).name],
    };
    let faces = model.names.resolve(&round);
    assert_eq!(
        faces.len(),
        1,
        "the chamfer makes one face of the edge it names"
    );
    let middle = faces[0].fingerprint.centroid;
    assert!((middle[2] - (DEEPENED - 1.0)).abs() < 1e-6, "{middle:?}");
    let deepened: f64 = model.bodies.iter().map(|b| b.shape.volume()).sum();
    assert!(
        (deepened - volume(DEEPENED)).abs() < 1e-6,
        "volume {deepened}"
    );
}
