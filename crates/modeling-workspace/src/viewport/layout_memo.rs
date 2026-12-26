//! The last layouts of a sketch's dimension values, kept until what they were made from changes.

use std::sync::{Arc, Mutex, PoisonError};

use modeling_module::inputs::HeldFiles;
use modeling_module::operation::sketch::{Point2D, Sketch};
use uuid::Uuid;

use super::dimension_layout::{layout, Placed};

/// The layouts a [`LayoutMemo`] keeps, more than one as values without a clear spot can take turns on the spots there are.
const KEPT: usize = 4;

/// The last layouts of the active sketch's values, which the view's update, its overlay and the value pills share.
///
/// What it keeps never changes a result, so any two are equal, and clones share it.
#[derive(Debug, Clone, Default)]
pub struct LayoutMemo(Arc<Mutex<Vec<Kept>>>);

impl PartialEq for LayoutMemo {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// What [`layout`] places values from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub sketch: &'a Sketch,
    pub preview: &'a [(Uuid, Point2D)],
    pub radii: &'a [(Uuid, f64)],
    pub world_per_px: f64,
    pub widths: &'a [(Uuid, f64)],
    pub pill_height_px: f64,
    pub dragged: Option<(Uuid, Point2D)>,
    pub covered: &'a [(Point2D, Point2D)],
    /// The spots the values keep while those stay clear.
    pub spots: &'a [(Uuid, usize)],
    /// The font files of the texts of `sketch`.
    pub files: &'a HeldFiles,
}

#[derive(Debug)]
struct Kept {
    sketch: Sketch,
    preview: Vec<(Uuid, Point2D)>,
    radii: Vec<(Uuid, f64)>,
    world_per_px: f64,
    widths: Vec<(Uuid, f64)>,
    pill_height_px: f64,
    dragged: Option<(Uuid, Point2D)>,
    covered: Vec<(Point2D, Point2D)>,
    spots: Vec<(Uuid, usize)>,
    files: HeldFiles,
    placed: Vec<Placed>,
}

impl Kept {
    #[allow(clippy::float_cmp)]
    fn is_of(&self, inputs: &Inputs<'_>) -> bool {
        self.world_per_px == inputs.world_per_px
            && self.pill_height_px == inputs.pill_height_px
            && self.dragged == inputs.dragged
            && self.covered == inputs.covered
            && self.preview == inputs.preview
            && self.radii == inputs.radii
            && self.spots == inputs.spots
            && self.widths == inputs.widths
            && self.files == *inputs.files
            && self.sketch == *inputs.sketch
    }
}

impl LayoutMemo {
    /// The [`layout`] of `inputs`, made again only when it is none of the last ones.
    #[must_use]
    pub fn layout(&self, inputs: Inputs<'_>) -> Vec<Placed> {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = last.iter().position(|kept| kept.is_of(&inputs)) {
            last[at..].rotate_left(1);
            return last[last.len() - 1].placed.clone();
        }
        let placed = layout(
            inputs.sketch,
            inputs.preview,
            inputs.radii,
            inputs.world_per_px,
            inputs.widths,
            inputs.pill_height_px,
            inputs.dragged,
            inputs.covered,
            inputs.spots,
            inputs.files,
        );
        if last.len() == KEPT {
            last.remove(0);
        }
        last.push(Kept {
            sketch: inputs.sketch.clone(),
            preview: inputs.preview.to_vec(),
            radii: inputs.radii.to_vec(),
            world_per_px: inputs.world_per_px,
            widths: inputs.widths.to_vec(),
            pill_height_px: inputs.pill_height_px,
            dragged: inputs.dragged,
            covered: inputs.covered.to_vec(),
            spots: inputs.spots.to_vec(),
            files: inputs.files.clone(),
            placed: placed.clone(),
        });
        drop(last);
        placed
    }
}
