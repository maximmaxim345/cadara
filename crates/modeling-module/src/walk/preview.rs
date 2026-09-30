use super::WalkState;
use occara::shape::Shape;
use uuid::Uuid;

impl WalkState<'_> {
    /// Keeps `tool` out of the body when `step` is the previewed draft, returning whether it did.
    pub(super) fn preview_adds(&mut self, step: Uuid, tool: &Shape) -> bool {
        if self.preview_step != Some(step) {
            return false;
        }
        self.preview.added.push(tool.clone());
        true
    }

    /// Records the material `tool` cuts out of the body when `step` is the previewed draft.
    pub(super) fn preview_cuts(&mut self, step: Uuid, tool: &Shape) {
        if self.preview_step != Some(step) {
            return;
        }
        if let Ok(cut) = self.body.intersect_op(tool).shape() {
            self.preview.removed.push(cut);
        }
    }
}
