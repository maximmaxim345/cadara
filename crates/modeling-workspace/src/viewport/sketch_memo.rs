//! A value drawn from the sketches and the view state, kept until they change.

use std::sync::Arc;

use super::{sketch_overlay::SketchDrawData, state::ModelingViewportState};

/// A value built from the sketches, the view state and the bounds of the view, built again only
/// when one of them changes.
#[derive(Debug, Default)]
pub struct SketchMemo<V> {
    inputs: Option<(Arc<SketchDrawData>, ModelingViewportState, iced::Rectangle)>,
    value: V,
}

impl<V> SketchMemo<V> {
    /// Builds the value of these inputs with `build`, unless they equal the inputs of the last
    /// build.
    ///
    /// `build` takes no captures, so the key holds everything it is given.
    pub fn update<C>(
        &mut self,
        context: C,
        sketch: &Arc<SketchDrawData>,
        state: &ModelingViewportState,
        bounds: iced::Rectangle,
        build: fn(C, &SketchDrawData, &ModelingViewportState, iced::Rectangle) -> V,
    ) {
        let kept = self.inputs.as_ref().is_some_and(|(s, st, b)| {
            (Arc::ptr_eq(s, sketch) || s == sketch) && st == state && *b == bounds
        });
        if !kept {
            self.value = build(context, sketch, state, bounds);
            self.inputs = Some((Arc::clone(sketch), state.clone(), bounds));
        }
    }

    /// The value of the last [`SketchMemo::update`], or the default before the first.
    #[must_use]
    pub const fn value(&self) -> &V {
        &self.value
    }
}

impl<V: Default> SketchMemo<V> {
    /// Drops the value and the inputs it was built from, among them the model the view state
    /// holds.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
