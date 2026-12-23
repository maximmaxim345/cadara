use merge_review::{Builds, Item, Review};
use project::MergeProposal;

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn a_review_can_be_made_on_another_thread() {
    assert_send_sync::<Review>();
    assert_send_sync::<Item>();
    assert_send_sync::<Builds>();
    assert_send_sync::<MergeProposal>();
}
