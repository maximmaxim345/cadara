//! The Assembly's suggestion bar.

use crate::assembly::{AssemblyWorkspace, Message, ViewCx};
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::SuggestionBar;

impl AssemblyWorkspace {
    /// The selection's name and the actions it suggests, no bar while a dialog, the Insert picker or Measure is open.
    pub(crate) fn suggestion_bar(&self, cx: &ViewCx<'_>) -> Option<SuggestionBar<Message>> {
        if !self.bar_shown(cx) {
            return None;
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let label = Self::selected_instance(cx).map_or_else(
            || "Nothing selected".to_owned(),
            |id| Self::instance_name(cx, id),
        );
        Some(SuggestionBar {
            label,
            detail: None,
            suggestions: Vec::new(),
            done: None,
            picks: Vec::new(),
            busy: state.dragging || state.part_drag.is_some() || state.manipulator_drag.is_some(),
        })
    }

    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.picker.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
    }
}
