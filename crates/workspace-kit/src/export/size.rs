//! Refuses an export whose triangles take more memory than there is, before any of them is made.

use super::dialog::quality_name;
use super::{ExportError, Progress};
use crate::words;
use model_io::mesh_export::{Refinement, Triangles};
use occara::step::Product;

/// About the most gigabytes the largest faces of a body may take, which are meshed at the same time. With
/// the finished triangles an export stays below about two.
const MOST_GIGABYTES: f64 = 1.3;
/// The most triangles of one file, which make it up to a gigabyte large.
const MOST_IN_FILE: f64 = 1e7;

/// An export with more triangles than it can make.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooMany {
    quality: Refinement,
    planned: Planned,
    /// The next lower quality that can be made.
    lower: Option<(Refinement, Planned)>,
}

/// What a product takes at one quality.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Planned {
    /// About how many triangles it takes, `None` when their number does not tell or is a guess.
    triangles: Option<f64>,
    fits: bool,
    bodies: usize,
}

impl std::fmt::Display for TooMany {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let quality = quality_name(self.quality);
        let refused = self.planned.triangles.map_or_else(
            || words::kit_export_too_fine(quality),
            |triangles| words::kit_export_too_many(quality, millions(triangles)),
        );
        let instead = match self.lower {
            Some((lower, planned)) => planned.triangles.map_or_else(
                || words::kit_export_lower_quality(quality_name(lower)),
                |triangles| words::kit_export_lower(quality_name(lower), millions(triangles)),
            ),
            None if self.planned.bodies > 1 => words::kit_export_fewer().to_owned(),
            None => words::kit_export_step().to_owned(),
        };
        write!(f, "{refused} {instead}")
    }
}

fn millions(triangles: f64) -> String {
    let millions = triangles / 1e6;
    if millions < 10.0 {
        format!("{:.1}", millions.max(0.1))
    } else {
        format!("{millions:.0}")
    }
}

/// Fails with [`ExportError::TooMany`] when `product` takes too many triangles at `quality`.
pub(super) fn check(
    product: &Product,
    quality: Refinement,
    progress: &Progress,
) -> Result<(), ExportError> {
    let whole = planned(product, quality, progress)?;
    if whole.fits {
        return Ok(());
    }
    let mut lower = None;
    for next in [Refinement::Medium, Refinement::Low] {
        if next.deflection() > quality.deflection() && lower.is_none() {
            let planned = planned(product, next, progress)?;
            lower = planned.fits.then_some((next, planned));
        }
    }
    Err(ExportError::TooMany(TooMany {
        quality,
        planned: whole,
        lower,
    }))
}

/// About how many triangles the solids of `product` take together and whether they can be made.
fn planned(
    product: &Product,
    quality: Refinement,
    progress: &Progress,
) -> Result<Planned, ExportError> {
    let (mut all, mut guessed) = (0.0, 0.0);
    let mut gigabytes: f64 = 0.0;
    let mut bodies = 0;
    for (_, _, shape, _) in product.parts() {
        progress.go_on()?;
        let body = Triangles::planned(shape, quality)?;
        let count = body.map_or(f64::INFINITY, |body| body.all);
        all += count;
        guessed += if body.is_some_and(|body| body.guessed) {
            count
        } else {
            0.0
        };
        gigabytes = gigabytes.max(body.map_or(0.0, |body| body.gigabytes));
        bodies += 1;
    }
    let fits = all <= MOST_IN_FILE && gigabytes <= MOST_GIGABYTES;
    // Few triangles that still do not fit are not what takes the memory, the outline of a strip is.
    let telling = all.is_finite() && guessed <= all / 2.0 && (fits || all > 1e6);
    Ok(Planned {
        triangles: telling.then_some(all),
        fits,
        bodies,
    })
}
