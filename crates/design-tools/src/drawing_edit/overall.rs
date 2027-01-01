//! Establish both extremes from the solid, independent of how finely the
//! view draws curves. The saved dimension still needs real, visible edges.
use super::{dimensions::Projection, input, input::Extent, Error};
use drawing_module::{Area, ItemRef, Seen};
use modeling_module::topo::name::GeometryKey;
use std::collections::HashSet;
use texts::untranslated;

// Model millimeters, independent of paper scale and display precision.
pub(super) const TOLERANCE: f64 = 1e-6;

impl Projection {
    /// Prefer a straight edge that spans the model. On a stepped or chamfered
    /// part the distance between two opposite edges can give the same span.
    pub(super) fn overall(
        &self,
        extent: Extent,
        at: Option<[f64; 2]>,
    ) -> Result<(Vec<ItemRef>, f64), Error> {
        let looking = &self.looking;
        // A cut can take the ends of the model away.
        let is_square = matches!(looking.seen, Seen::Along { .. });
        if !is_square || !self.model.errors.is_empty() || !looking.apart.is_empty() {
            return Err(Error::Design(
                untranslated("Choose a complete, orthographic view of the assembled model.")
                    .to_owned(),
            ));
        }
        let axis = match extent {
            Extent::Width => 0,
            Extent::Height => 1,
        };
        let other = 1 - axis;
        // Orthographic frames are signed permutations of the model axes.
        let (min, max) = self.model.shape.exact_box().ok_or(Error::Stale)?;
        let a = looking.frame.project(min)[axis] - looking.middle[axis];
        let b = looking.frame.project(max)[axis] - looking.middle[axis];
        let (low, high) = (a.min(b), a.max(b));
        let span = high - low;
        if !span.is_finite() || span <= TOLERANCE {
            return Err(input(untranslated("The model has no size in this direction of the view, so there is nothing to dimension.")));
        }
        let near = |x: f64, y: f64| (x - y).abs() <= TOLERANCE;
        let mut across = None;
        let mut ends = [None, None];
        let visible = self.references(false)?;
        let mut unique = HashSet::new();
        for item in &visible {
            if !matches!(item.on.fingerprint.geometry, GeometryKey::Line { .. }) {
                continue;
            }
            // As with explicit picks, distinct sources with identical
            // evidence cannot be distinguished on the next rebuild.
            if !unique.insert(item) {
                return Err(Error::Stale);
            }
            let Some(flats) = looking.items(&self.model, std::slice::from_ref(item)) else {
                continue;
            };
            let edge = Area::of(
                flats[0]
                    .outline()
                    .into_iter()
                    .flatten()
                    .map(|p| p.map(|x| x / looking.factor)),
            )
            .ok_or(Error::Stale)?;
            let length = edge.size()[other];
            if near(edge.low[axis], low) && near(edge.high[axis], high) && length <= TOLERANCE {
                // With no explicit placement favor below for width and right for height.
                let middle = edge.middle()[other];
                let distance = at.map_or(if axis == 0 { middle } else { -middle }, |p| {
                    (p[other] / looking.factor - middle).abs()
                });
                if across.as_ref().is_none_or(|(best, _)| distance < *best) {
                    across = Some((distance, item));
                }
            } else if length > TOLERANCE {
                for (end, limit) in ends.iter_mut().zip([low, high]) {
                    if near(edge.low[axis], limit)
                        && near(edge.high[axis], limit)
                        && end.as_ref().is_none_or(|(best, _)| length > *best)
                    {
                        *end = Some((length, item));
                        break;
                    }
                }
            }
        }
        if let Some((_, edge)) = across {
            return Ok((vec![edge.clone()], span));
        }
        if let [Some((_, from)), Some((_, to))] = ends {
            return Ok((vec![from.clone(), to.clone()], span));
        }
        Err(Error::Design(untranslated(
            "No visible straight edge or pair of opposite edges measures this full span. Use drawing_items to pick a feature."
        ).to_owned()))
    }
}
