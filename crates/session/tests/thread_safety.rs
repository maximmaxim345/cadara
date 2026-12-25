//! The app reports why a session does not go on from other threads too.

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn what_the_app_keeps_and_reports_is_send_and_sync() {
    assert_send_sync::<session::Settings>();
    assert_send_sync::<session::Request>();
    assert_send_sync::<session::Participant>();
    assert_send_sync::<session::ReadStateError>();
    assert_send_sync::<session::NotLetIn>();
}
