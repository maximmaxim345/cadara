use cadara_lib::ui::tree::{reorder_down_target, reorder_up_target};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use uuid::Uuid;

fn steps(n: u128) -> Vec<Step> {
    (0..n)
        .map(|i| Step {
            id: Uuid::from_u128(i + 1),
            name: format!("s{i}"),
            operation: ModelingOperation::Sketch(Sketch::default()),
        })
        .collect()
}

#[test]
fn up_from_middle_targets_previous() {
    let steps = steps(3);
    assert_eq!(reorder_up_target(&steps, 1), Some(Some(Uuid::from_u128(1))));
}

#[test]
fn down_to_end_appends() {
    let steps = steps(3);
    assert_eq!(reorder_down_target(&steps, 1), Some(None));
}

#[test]
fn up_from_top_is_noop() {
    let steps = steps(3);
    assert_eq!(reorder_up_target(&steps, 0), None);
    assert_eq!(reorder_down_target(&steps, 2), None);
}
