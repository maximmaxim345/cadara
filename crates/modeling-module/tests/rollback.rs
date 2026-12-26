use modeling_module::operation::shell::Shell;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::{Rollback, SessionData};
use uuid::Uuid;

fn steps(ids: &[u128]) -> Vec<Step> {
    ids.iter()
        .map(|id| Step {
            id: Uuid::from_u128(*id),
            name: id.to_string(),
            operation: ModelingOperation::Shell(Shell::default()),
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            joins_touching: true,
            piece_marks: vec![],
        })
        .collect()
}

fn after(id: u128) -> SessionData {
    SessionData {
        rollback: Rollback::After(Uuid::from_u128(id)),
        ..SessionData::default()
    }
}

#[test]
fn undoing_a_reorder_keeps_the_moved_step_built() {
    // Step 2 was dragged above 3 while the bar sat right after it.
    let reordered = steps(&[1, 2, 3, 4]);
    let undone = steps(&[1, 3, 2, 4]);
    let (bar, _) = after(3).carried_over(&reordered, &undone);
    assert_eq!(bar, Rollback::After(Uuid::from_u128(2)));
}

#[test]
fn undoing_a_create_moves_the_bar_off_the_removed_step() {
    let created = steps(&[1, 2, 3]);
    let undone = steps(&[1, 3]);
    let (bar, _) = after(2).carried_over(&created, &undone);
    assert_eq!(bar, Rollback::After(Uuid::from_u128(1)));
}

#[test]
fn undoing_a_delete_restores_the_step_rolled_back() {
    let (bar, removed) = after(2).carried_over(&steps(&[1, 2, 3]), &steps(&[1, 2]));
    let deleted = SessionData {
        rollback: bar,
        removed_rolled_back: removed,
        ..SessionData::default()
    };
    let (bar, _) = deleted.carried_over(&steps(&[1, 2]), &steps(&[1, 2, 3]));
    assert_eq!(bar, Rollback::After(Uuid::from_u128(2)));
}
