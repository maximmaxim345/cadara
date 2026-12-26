//! How long a Combine tries to grow a tool by its Gap.

use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::step_error::{CombineError, WalkError};
use modeling_module::ModelingModule;
use module::DataSection;
use std::time::{Duration, Instant};
use storage::files::{deserialize_project, unarchive_project};
use uuid::Uuid;

/// The kernel grew the lid of this jar for 8 minutes before it failed. A gap of 1 mm closes its inner roundings, and
/// taking those out first ends at the limit on how often the kernel asks. The rest is room for a busy
/// computer with a debug build, on which the clock may end it first.
#[test]
fn a_lid_whose_roundings_close_is_given_up_on_in_time() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/baselines/tester-a.cadara"
    ))
    .expect("the baseline is readable");
    let archive = unarchive_project(&bytes).expect("the baseline unarchives");
    let reg = modules::registry();
    let project = deserialize_project(&archive.project_file, &reg).expect("the baseline loads");
    let view = project.create_view(&reg).expect("the baseline replays");
    let data = view
        .documents()
        .find(|d| d.name() == "Jar")
        .and_then(|d| d.data().first().copied())
        .expect("the document is in the baseline");
    let mut pd = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the data is a part")
        .persistent
        .clone();
    let before = pd.build_with(&view);
    let [jar, lid] = &before.bodies[..] else {
        panic!("the jar has a lid");
    };
    let step = Uuid::from_u128(1);
    pd.apply(ModelingTransaction::Create(Create {
        id: step,
        before: None,
        folder: None,
        name: "Combine 1".to_string(),
        operation: ModelingOperation::Combine(Combine {
            target: Some(jar.id.clone()),
            tools: vec![lid.id.clone()],
            mode: CombineMode::Cut,
            keep_tools: true,
            gap: 1.0,
        }),
        part_number: None,
        joins_touching: true,
    }));
    let started = Instant::now();
    let built = pd.build_with(&view);
    let taken = started.elapsed();
    assert!(taken < Duration::from_secs(180), "{taken:?}");
    let error = built.errors.iter().find(|e| e.step == step);
    assert!(
        matches!(
            error.map(|e| &e.error),
            Some(WalkError::Combine(
                CombineError::GapTooLarge { .. }
                    | CombineError::GapKernel { .. }
                    | CombineError::GapUntried { .. }
                    | CombineError::GapClock { .. }
            ))
        ),
        "{error:?}"
    );
}
