//! The visible and hidden lines of solids seen from a direction.
//!
//! The lines come from the triangles of the solids, which every built part already holds: the
//! model edges and the outlines of curved faces are laid onto the sheet, cut where a nearer
//! triangle hides them, freed of doubles and written as lines, arcs, ellipses and polylines.
//! [`Work`] does it in slices, so a caller can stop between two of them.
//!
//! ```
//! use occara::geom::{Direction as Axis, Point};
//! use occara::shape::Shape;
//! use view_lines::{view_lines, Curve2, Direction, Solid};
//!
//! let foot = Point::origin().plane_axis_with(&Axis::z());
//! let rod = Shape::cylinder(&foot, 5.0, 20.0)?;
//! let lines = view_lines(&Solid::read_all(&rod)?, Direction::Top.frame());
//! assert!(matches!(lines[0].curve, Curve2::Arc { radius: 5.0, .. }));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "grid cells and curve parameters go between indices and lengths"
)]
#![allow(
    clippy::suboptimal_flops,
    reason = "wasm has no instruction for `mul_add` and calls a slow function instead"
)]

mod axes;
mod candidates;
mod curve;
mod cut;
mod doubles;
mod edges;
mod frame;
mod grid;
mod join;
mod math;
mod outlines;
mod section;
mod sides;
mod solid;
mod vector;
mod work;

pub use curve::Curve2;
pub use frame::{Direction, Frame, Placed};
#[doc(hidden)]
pub use join::joined;
pub use section::{Hatch, Section};
pub use solid::Solid;
pub use work::Work;

use serde::{Deserialize, Serialize};

/// How far, in millimeters, the triangles are asked to lie from their faces at most. They don't
/// always, so every face and edge carries what was measured on it.
pub const DEFLECTION: f64 = 0.01;

/// What a line is, in the order a line on top of another wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LineKind {
    Edge,
    /// Where a curved face turns away from the viewer.
    Outline,
    /// An edge between tangent faces.
    Smooth,
    /// The way a part took from where it stands, which hides nothing.
    Trail,
    /// The axis of a hole or a round body seen from the side, as long as its faces. Nothing hides it.
    Axis,
    /// Fills a face of a cut.
    Hatch,
}

/// What a line shows.
///
/// An edge or a face by its place in `Shape::edges` or `Shape::faces` of its solid, not of the
/// shape [`Solid::read_all`] took the solid out of, or a trail by its place among those of
/// [`Work::with_trails`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Item {
    Edge(u32),
    Face(u32),
    Trail(u32),
    /// The outline of a cut along a face, by the place of the face as in [`Self::Face`].
    Cut(u32),
    /// The hatching of a cut.
    Hatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    /// The place of the solid among those the view was made of, a shape read with
    /// [`Solid::read_all`] giving one for each of its solids. [`u32::MAX`] for a trail, which
    /// belongs to none.
    pub solid: u32,
    pub item: Item,
}

/// A stretch of one edge or of the outline of one face. A rim made of two edges is two lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewLine {
    pub curve: Curve2,
    pub kind: LineKind,
    pub hidden: bool,
    pub from: Source,
}

/// Which lines a view has. One that is off doesn't cover another either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    /// Whether it has edges between tangent faces, as [`LineKind::Smooth`]. Where the outline of a
    /// solid runs along one, that shows either way.
    pub smooth: bool,
    pub hidden: bool,
    /// Whether it has the axes of what is round all the way and lies along the sheet, as
    /// [`LineKind::Axis`].
    pub axes: bool,
}

impl Default for Options {
    /// Every line of the solids themselves.
    fn default() -> Self {
        Self {
            smooth: true,
            hidden: true,
            axes: false,
        }
    }
}

/// All lines of `solids` seen in `frame` where they were read, worked out in one go.
#[must_use]
pub fn view_lines(solids: &[Solid], frame: Frame) -> Vec<ViewLine> {
    lines_of(Work::new(
        solids.iter().map(Placed::from),
        frame,
        Options::default(),
    ))
}

/// The lines of [`view_lines`] once `section` cut the solids open.
#[must_use]
pub fn section_lines(solids: &[Solid], frame: Frame, section: Section) -> Vec<ViewLine> {
    let work = Work::new(solids.iter().map(Placed::from), frame, Options::default());
    lines_of(work.cut_open(section))
}

fn lines_of(mut work: Work<'_>) -> Vec<ViewLine> {
    loop {
        if let Some(lines) = work.advance(|| false) {
            return lines;
        }
    }
}
