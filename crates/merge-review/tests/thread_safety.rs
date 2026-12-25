use merge_review::{Item, Review, Session};
use project::MergeProposal;

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn a_review_can_be_made_on_another_thread() {
    assert_send_sync::<Review>();
    assert_send_sync::<Item>();
    assert_send_sync::<Session>();
    assert_send_sync::<MergeProposal>();
}
