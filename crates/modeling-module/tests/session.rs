use modeling_module::session_data::{SessionChange, SessionData, SketchTool};
use module::DataSection;
use uuid::Uuid;

#[test]
fn session_changes_apply() {
    let mut session = SessionData::default();
    assert_eq!(session.active_sketch, None);
    assert_eq!(session.active_tool, SketchTool::Select);

    let sketch = Uuid::from_u128(7);
    session.apply(SessionChange::EnterSketch(sketch));
    assert_eq!(session.active_sketch, Some(sketch));

    session.apply(SessionChange::SetTool(SketchTool::Circle));
    assert_eq!(session.active_tool, SketchTool::Circle);

    session.apply(SessionChange::LeaveSketch);
    assert_eq!(session.active_sketch, None);
    assert_eq!(
        session.active_tool,
        SketchTool::Select,
        "leaving a sketch resets the tool"
    );
}
