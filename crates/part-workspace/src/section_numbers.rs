//! The numbers a closed loft shows on its sections, in the order the ring runs through them.

use crate::{Message, PartWorkspace, ViewCx};
use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::state::ModelingViewportState;

impl PartWorkspace {
    /// The number of each picked section of the open closed loft with where it shows in the window.
    pub(crate) fn section_numbers(cx: &ViewCx<'_>) -> Vec<(usize, iced::Point)> {
        let sections = match Self::draft(cx).map(|draft| &draft.item.operation) {
            Some(ModelingOperation::Loft(loft)) if loft.closed => &loft.sections,
            _ => return Vec::new(),
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let (Some(state), Some(model)) = (state, Self::shown_model(cx)) else {
            return Vec::new();
        };
        let bounds = cx.viewport.bounds();
        let spot = |sketch| {
            let (_, _, profile) = state
                .view
                .sketch_profiles
                .iter()
                .find(|(id, ..)| id == sketch)?;
            let (_, frame) = model.sketch_frames.iter().find(|(id, _)| id == sketch)?;
            let at = frame.lift(profile.regions.first()?.probe);
            state
                .view
                .camera
                .world_to_screen([at.x(), at.y(), at.z()], bounds)
                .filter(|at| bounds.contains(*at))
        };
        (1..)
            .zip(sections)
            .filter_map(|(number, sketch)| Some((number, spot(sketch)?)))
            .collect()
    }

    pub(crate) fn section_number_marks<'a>(cx: &ViewCx<'a>) -> Vec<iced::Element<'a, Message>> {
        Self::section_numbers(cx)
            .into_iter()
            .map(|(number, at)| Self::dot_at(at, iced::widget::text(number).size(12)))
            .collect()
    }
}
