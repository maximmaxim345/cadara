//! The numbers a loft shows on its sections while its dialog is open, in the order it runs through them.

use crate::{Message, PartWorkspace, ViewCx};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl PartWorkspace {
    /// The number of each picked section of the open loft with where it shows in the window.
    pub(crate) fn section_numbers(cx: &ViewCx<'_>) -> Vec<(usize, iced::Point)> {
        let Some(loft) = Self::drafted_loft(cx) else {
            return Vec::new();
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let (Some(state), Some(model)) = (state, Self::shown_model(cx)) else {
            return Vec::new();
        };
        let bounds = cx.viewport.bounds();
        let steps = Self::steps(cx);
        let spot = |sketch: &Uuid| {
            let (_, frame) = model.sketch_frames.iter().find(|(id, _)| id == sketch)?;
            let on_sketch = if let Some(point) = loft.point_of(*sketch) {
                crate::selection::sketch_of(&steps, *sketch)?
                    .points
                    .iter()
                    .find(|(id, _)| *id == point)?
                    .1
                    .pos
            } else {
                let mut profiles = state.view.sketch_profiles.iter();
                let shown = profiles.find(|shown| shown.step_id == *sketch)?;
                let mut regions = shown.profile.regions.iter();
                regions.find(|region| region.text.is_none())?.probe
            };
            let at = frame.lift(on_sketch);
            state
                .view
                .camera
                .world_to_screen([at.x(), at.y(), at.z()], bounds)
                .filter(|at| bounds.contains(*at))
        };
        (1..)
            .zip(&loft.sections)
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
