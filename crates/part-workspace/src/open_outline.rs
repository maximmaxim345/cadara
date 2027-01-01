//! What the dialogs say about a sketch whose curves enclose nothing, and the rings on its loose ends.

use crate::selection::PickField;
use crate::suggestions::Suggest;
use crate::toolbar::words;
use crate::{Message, PartWorkspace, ViewCx};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::outbox::OpenOutline;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};

impl PartWorkspace {
    /// The open outline the open dialog tells about: the drafted sketch's once its user stopped
    /// drawing and nothing builds from it yet, or while a step other than a Sweep waits for its
    /// first profile and no shown sketch has one, the newest one's.
    pub(crate) fn open_outline(&self, cx: &ViewCx<'_>) -> Option<OpenOutline> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let outlines = &state.outbox.outlines;
        if outlines.open.is_empty() {
            return None;
        }
        let session = Self::session(cx);
        let unused = |outline: &&OpenOutline| !Self::sketch_used(cx, outline.sketch);
        if let Some(active) = session.active_sketch {
            let resting = session.active_tool == SketchTool::Select
                && self.plane_pick.is_none()
                && self.bar_shown(cx);
            return outlines
                .open
                .iter()
                .find(|outline| outline.sketch == active && outline.meant_closed)
                .filter(|outline| resting && unused(outline))
                .cloned();
        }
        let sweeps = matches!(Self::draft(cx)?.item.operation, ModelingOperation::Sweep(_));
        if sweeps || !self.lacks_shape(cx) {
            return None;
        }
        outlines.open.iter().rfind(unused).cloned()
    }

    /// Whether the open step waits for its first profile while the shown sketches enclose nothing.
    fn lacks_shape(&self, cx: &ViewCx<'_>) -> bool {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return false;
        };
        let outlines = &state.outbox.outlines;
        Self::draft(cx).is_some_and(|draft| {
            !outlines.closed
                && !outlines.open.is_empty()
                && self.missing_field(&draft.item.operation) == Some(PickField::Profiles)
        })
    }

    /// The newest unused sketch while the open step waits for its first profile and every shown
    /// sketch it can build on is empty.
    fn empty_sketch(&self, cx: &ViewCx<'_>) -> Option<Step> {
        let draft = Self::draft(cx)?;
        if self.missing_field(&draft.item.operation) != Some(PickField::Profiles) {
            return None;
        }
        let tool = Self::tool(cx);
        let hidden = Self::session(cx).hidden_steps(tool.steps());
        let built: Vec<&Step> = (tool.built_steps().iter())
            .filter(|step| !step.suppressed)
            .collect();
        let used = |id| (built.iter()).any(|step| step.operation.referenced_steps().contains(&id));
        let mut newest = None;
        for step in &built {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                continue;
            };
            if hidden.contains(&step.id) {
                continue;
            }
            if !(sketch.entities.is_empty() && sketch.points.is_empty()) {
                return None;
            }
            if !used(step.id) {
                newest = Some(*step);
            }
        }
        newest.cloned()
    }

    /// What the Sketch dialog says about its open outline. A path is open on purpose, so it names no mistake.
    pub(crate) fn open_sketch_note(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        self.open_outline(cx)
            .map(|_| "Open outline. Join the marked ends to extrude it.")
    }

    /// What the bar says of a fully defined sketch with an open outline, as "Fully defined" there
    /// reads like the sketch is done.
    pub(crate) fn open_outline_detail(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let (_, sketch) = Self::active_sketch(cx)?;
        let defined = (
            SolveStatus::Converged,
            Some(ConstraintState::FullyConstrained),
        );
        (self.open_outline(cx).is_some() && self.definition(&sketch) == defined)
            .then_some("Open outline, join the marked ends")
    }

    /// The line of a dialog that waits for a closed shape while the shown sketches have none.
    pub(crate) fn no_profile_line(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> Option<icara::StatusLine<'static, Message>> {
        if matches!(step.operation, ModelingOperation::Sketch(_)) {
            return None;
        }
        // Its path is open on purpose, so the open sketch is no mistake to mend.
        if matches!(step.operation, ModelingOperation::Sweep(_)) {
            let text =
                "The profile needs a closed shape. Draw one in another sketch, or pick Round.";
            return self.lacks_shape(cx).then(|| icara::StatusLine::info(text));
        }
        let edit = |sketch: &Step| {
            icara::pill_button(
                format!("Edit {}", sketch.name),
                Some(Message::Suggest(Suggest::EditSketch(sketch.id))),
            )
        };
        let Some(outline) = self.open_outline(cx) else {
            let sketch = self.empty_sketch(cx)?;
            let text = words::tools_empty_sketch(&sketch.name);
            return Some(icara::StatusLine::info(text).below(edit(&sketch)));
        };
        let sketch = Self::step(cx, outline.sketch)?;
        let verb = match step.operation {
            ModelingOperation::Extrude(_) => "extrude",
            ModelingOperation::Revolve(_) => "revolve",
            _ => "use",
        };
        let mend = if outline.meant_closed {
            "Join the ends marked in the view."
        } else {
            "Draw a closed shape in it."
        };
        let message = format!("{} has no closed shape to {verb}. {mend}", sketch.name);
        Some(icara::StatusLine::info(message).below(edit(&sketch)))
    }

    /// Tells the view whose loose ends to ring.
    pub(crate) fn sync_open_outline(&self, cx: &ViewCx<'_>) {
        let ringed = self
            .open_outline(cx)
            .filter(|outline| outline.meant_closed)
            .map(|outline| outline.sketch);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.ringed_outline = ringed;
            });
    }
}
