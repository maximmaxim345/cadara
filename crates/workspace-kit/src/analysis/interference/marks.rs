//! The places of gaps and contacts over the view.

use super::rows::Found;
use super::same_pair;
use crate::analysis::{Analysis, AnalysisMessage};
use modeling_module::expression::Units;
use modeling_workspace::viewport::state::ModelingViewportState;

/// Length on the screen from which a gap draws as a line between its ends.
const LINE_FROM: f32 = 24.0;

impl Analysis {
    /// A ring at every gap the open Interference panel lists, and the name of the outlined pair's place.
    #[must_use]
    pub fn interference_overlay<'a>(
        &self,
        viewport: &viewport::Viewport,
        units: Units,
    ) -> Option<iced::Element<'a, AnalysisMessage>> {
        let tool = self
            .interference
            .as_ref()
            .filter(|tool| tool.held.is_none())?;
        let state = viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = viewport.bounds();
        let on_screen = |at: [f64; 3]| state.view.camera.world_to_screen(at, bounds);
        let mut rings = Vec::new();
        let mut line = None;
        let mut label = None;
        for row in tool.listed() {
            let outlined = tool.outlined().is_some_and(|p| same_pair(p, &row.parts));
            let (ends, name) = match row.found {
                Found::Gap(gap) => (gap.ends, row.found.value(units)),
                Found::Touching(at) if outlined => ([at, at], "Touching".into()),
                _ => continue,
            };
            let [Some(from), Some(to)] = ends.map(on_screen) else {
                continue;
            };
            let place = iced::Point::new(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
            if outlined && from.distance(to) >= LINE_FROM {
                line = Some(icara::dimension_line(from, to));
            } else {
                rings.push((place, outlined));
            }
            if outlined {
                label = Some(
                    iced::widget::container(icara::tip(name)).padding(iced::Padding {
                        top: (place.y + 12.0).max(0.0),
                        left: (place.x + 12.0).max(0.0),
                        right: 0.0,
                        bottom: 0.0,
                    }),
                );
            }
        }
        if rings.is_empty() && line.is_none() {
            return None;
        }
        // The outlined pair's ring lies over the others.
        rings.sort_by_key(|(_, outlined)| *outlined);
        let mut layers = iced::widget::stack![icara::ring_marks(rings)];
        if let Some(line) = line {
            layers = layers.push(line);
        }
        if let Some(label) = label {
            layers = layers.push(label);
        }
        Some(layers.into())
    }
}
