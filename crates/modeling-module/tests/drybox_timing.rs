use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::session_data::{Rollback, ShownDraft, ShownSession, Splice};
use modeling_module::ModelingModule;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Longest an edit may take, checked only while `CADARA_TEST_TIME_LIMITS` is set.
const LIMIT: Duration = Duration::from_secs(10);

type Edit = (&'static str, fn(&mut Extrude));

fn part(bytes: &[u8]) -> PersistentData {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::from_bytes(bytes, &reg).expect("the test file loads");
    let view = project.create_view(&reg).expect("the test file replays");
    let data = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the test file holds a part");
    data.persistent.clone()
}

/// Edits of Extrude 4, which cuts through the chamfered tube.
#[test]
fn drybox_extrude_edits_preview_in_time() {
    let pd = part(include_bytes!("data/drybox.log"));
    let original = pd
        .steps()
        .iter()
        .find(|s| s.name == "Extrude 4")
        .expect("Drybox has Extrude 4");
    let ModelingOperation::Extrude(extrude) = &original.operation else {
        panic!("Extrude 4 is an extrude");
    };
    let edits: [Edit; 4] = [
        ("Subtract", |e| e.pick_mode(ExtrudeMode::Subtract)),
        ("Flip", Extrude::flip),
        ("All", |e| e.set_extent(ExtrudeExtent::ThroughAll)),
        ("All Subtract", |e| {
            e.set_extent(ExtrudeExtent::ThroughAll);
            e.pick_mode(ExtrudeMode::Subtract);
        }),
    ];
    let hidden = BTreeSet::new();
    for (label, edit) in edits {
        let mut extrude = extrude.clone();
        edit(&mut extrude);
        let changed = Step {
            operation: ModelingOperation::Extrude(extrude),
            ..original.clone()
        };
        let start = Instant::now();
        let built = pd.build_shown(
            ShownSession {
                draft: Some(ShownDraft {
                    step: &changed,
                    splice: Splice::Replace,
                    preview: true,
                }),
                rollback: Rollback::End,
                hidden_parts: &hidden,
                handle_drag: false,
            },
            &modeling_module::inputs::NoProject,
        );
        let elapsed = start.elapsed();
        if std::env::var_os("CADARA_TEST_TIME_LIMITS").is_some() {
            assert!(elapsed < LIMIT, "{label} took {elapsed:?}");
        }
        assert!(built.errors.is_empty(), "{label}: {:?}", built.errors);
    }
}
