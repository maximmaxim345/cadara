use modeling_workspace::viewport::layout_memo::LayoutMemo;
use modeling_workspace::viewport::outbox::Outbox;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::sketch_regions::ShownRegions;
use modeling_workspace::viewport::state::{Inbox, ModelingViewportState, Tools, ViewState};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ModelingViewportState>();
    assert_send_sync::<Shared<ViewState>>();
    assert_send_sync::<Shared<Tools>>();
    assert_send_sync::<Shared<Inbox>>();
    assert_send_sync::<Outbox>();
    assert_send_sync::<LayoutMemo>();
    assert_send_sync::<ShownRegions>();
}
