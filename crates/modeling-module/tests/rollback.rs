use modeling_module::operation::shell::Shell;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::Rollback;
use uuid::Uuid;

fn steps(ids: &[u128]) -> Vec<Step> {
    ids.iter()
        .map(|id| Step {
            id: Uuid::from_u128(*id),
            name: id.to_string(),
            operation: ModelingOperation::Shell(Shell::default()),
        })
        .collect()
}

#[test]
fn undoing_a_reorder_keeps_the_moved_step_built() {
    // Step 2 was dragged above 3 while the bar sat right after it.
    let reordered = steps(&[1, 2, 3, 4]);
    let undone = steps(&[1, 3, 2, 4]);
    let bar = Rollback::After(Uuid::from_u128(3)).carried_over(&reordered, &undone);
    assert_eq!(bar, Rollback::After(Uuid::from_u128(2)));
}

#[test]
fn undoing_a_create_moves_the_bar_off_the_removed_step() {
    let created = steps(&[1, 2, 3]);
    let undone = steps(&[1, 3]);
    let bar = Rollback::After(Uuid::from_u128(2)).carried_over(&created, &undone);
    assert_eq!(bar, Rollback::After(Uuid::from_u128(1)));
}
