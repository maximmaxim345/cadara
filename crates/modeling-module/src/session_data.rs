use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The active sketch-editing tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchTool {
    #[default]
    Select,
    Line,
    Rectangle,
    Circle,
    Arc,
    Trim,
    Extend,
}

/// Per-session editing context, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    /// Sketch step currently being edited, `None` in model mode.
    pub active_sketch: Option<Uuid>,
    pub active_tool: SketchTool,
    /// Sketches whose curves are hidden in the 3D view.
    pub hidden_sketches: BTreeSet<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
    ToggleSketchVisibility(Uuid),
}

impl DataSection for SessionData {
    type Args = SessionChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SessionChange::EnterSketch(id) => self.active_sketch = Some(id),
            SessionChange::LeaveSketch => {
                self.active_sketch = None;
                self.active_tool = SketchTool::Select;
            }
            SessionChange::SetTool(tool) => self.active_tool = tool,
            SessionChange::ToggleSketchVisibility(id) => {
                if !self.hidden_sketches.remove(&id) {
                    self.hidden_sketches.insert(id);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            SessionChange::EnterSketch(_) => "Enter sketch",
            SessionChange::LeaveSketch => "Leave sketch",
            SessionChange::SetTool(_) => "Set tool",
            SessionChange::ToggleSketchVisibility(_) => "Toggle sketch visibility",
        }
        .into()
    }
}
