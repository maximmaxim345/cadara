use modeling_module::operation::sketch::SketchConstraint;
use modeling_workspace::viewport::outbox::{Outbox, ViewRequest};
use uuid::Uuid;

fn waiting(outbox: &Outbox) -> Vec<ViewRequest> {
    outbox.iter().cloned().collect()
}

#[test]
fn replace_keeps_only_the_newest_of_its_kind() {
    let older = vec![SketchConstraint::Horizontal { line: Uuid::nil() }];
    let newer = vec![SketchConstraint::Vertical { line: Uuid::nil() }];
    let mut outbox = Outbox::default();
    outbox.replace(ViewRequest::Constraints(older));
    outbox.push(ViewRequest::ToolDone);
    outbox.replace(ViewRequest::Constraints(newer.clone()));
    assert_eq!(
        waiting(&outbox),
        [ViewRequest::ToolDone, ViewRequest::Constraints(newer)]
    );
}

#[test]
fn withdraw_removes_its_kind_and_leaves_others() {
    let mut outbox = Outbox::default();
    outbox.push(ViewRequest::ToolDone);
    outbox.push(ViewRequest::SketchClick);
    outbox.push(ViewRequest::ToolDone);
    assert!(outbox.withdraw(|request| matches!(request, ViewRequest::ToolDone)));
    assert_eq!(waiting(&outbox), [ViewRequest::SketchClick]);
    assert!(!outbox.withdraw(|request| matches!(request, ViewRequest::ToolDone)));
}
