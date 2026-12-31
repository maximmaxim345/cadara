mod common;
use common::*;
use project::*;

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ModuleRegistry>();

    assert_send_sync::<UserId>();
    assert_send_sync::<DataId>();
    assert_send_sync::<DocumentId>();

    assert_send_sync::<Project>();
    assert_send_sync::<ProjectView>();
    assert_send_sync::<DocumentView<'_>>();
    assert_send_sync::<DataView<'_, MinimalTestModule>>();

    assert_send_sync::<CacheValidator>();
    assert_send_sync::<AccessRecorder>();
    assert_send_sync::<TrackedProjectView>();
    assert_send_sync::<TrackedDocumentView<'_>>();
    assert_send_sync::<TrackedDataView<'_, MinimalTestModule>>();

    assert_send_sync::<MergeError>();
    assert_send_sync::<GrowingLog>();
    assert_send_sync::<LogEntry>();
    assert_send_sync::<LogPayload>();
    assert_send_sync::<Change>();
    assert_send_sync::<BranchId>();
    assert_send_sync::<History>();
    assert_send_sync::<HistoryError>();
    assert_send_sync::<SessionId>();
    assert_send_sync::<LocalSessions>();
    assert_send_sync::<CheckpointId>();

    assert_send_sync::<Follower>();
    assert_send_sync::<News>();
    assert_send_sync::<CaughtUp>();
    assert_send_sync::<NotCaughtUp>();

    assert_send_sync::<AttachmentId>();
    assert_send_sync::<Attachment>();

    assert_send_sync::<Admission>();
    assert_send_sync::<Participant>();
    assert_send_sync::<ParticipantId>();
    assert_send_sync::<SessionKey>();
    assert_send_sync::<Grant>();
    assert_send_sync::<Denial>();
    assert_send_sync::<Verdict>();
    assert_send_sync::<AdmitError>();
    assert_send_sync::<Judged>();
    assert_send_sync::<RefusedWork>();
    assert_send_sync::<OutdatedCopy>();

    assert_send_sync::<TakenDocuments>();
    assert_send_sync::<TakeDocumentsError>();
    assert_send_sync::<PlannedCopy>();
    assert_send_sync::<PlanDocumentsError>();
}
