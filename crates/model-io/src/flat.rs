//! A flat face or a sketch as closed outlines in its own plane, for a file that cuts or draws it.

texts::area!(words, "export");

mod sheet;
pub mod unfold;

use crate::dxf::{self, Layer, LayerColor, LineType, NotFinite};
use crate::path2::{angle, apart, chained, Curve2, Path2, CURVE_TOLERANCE, JOIN, LEVEL};
use modeling_module::free_curve::{flattened, Chain, Cubic};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::sketch::{PlaneFrame, ResolvedFrame, Sketch, SketchEntity};
use modeling_module::operation::sketch_text::PlacedSide;
use modeling_module::oval::OvalPart;
use modeling_module::snap::FaceNormal;
use nalgebra::Point3;
use occara::shape::{Face, Shape};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Layer of the outlines to cut through.
const CUT: &str = "CUT";

/// Layer of the openings that keep material behind them.
const POCKET: &str = "POCKET";

/// Layers of the lines to bend a sheet at, towards the viewer and away.
const BEND_UP: &str = "BEND_UP";
const BEND_DOWN: &str = "BEND_DOWN";

/// What the lines of a [`Flat`] don't show about the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlatNote {
    /// The outline is the one of the other side, which is larger, as under a chamfered rim.
    OtherSide,
    /// The part goes on past the outline between its two sides, as in a bend.
    GoesOn,
    /// Openings of the file that are only partly open down to the other side, as with a bar in
    /// them.
    Blocked(usize),
    /// Openings with material behind them.
    Pockets(usize),
    /// Pockets with more depths than one, given by their rim only.
    Stepped(usize),
    /// Pockets of the other side, left out.
    OtherPockets(usize),
    /// Openings wider in some place, like a countersink, given at their narrowest.
    Narrowed(usize),
    /// Openings that meet the other side elsewhere, like a slanted hole, given as on the face.
    Slanted(usize),
    /// Bosses and walls on the face, left out.
    Raised(usize),
    /// Holes through those down to the other side, left out.
    RaisedHoles(usize),
    /// Other holes that go through the part, left out.
    Missing(usize),
    /// The other side has more than one level or none, and what is on it is left out.
    OtherSideNotFlat,
    /// Paths of a sketch that don't close.
    Open(usize),
    /// No flat side lies behind the face, so its openings may not go through.
    UnknownDepth,
    /// The kernel failed to look through the part somewhere, so anything may be missing.
    Unchecked,
}

impl FlatNote {
    /// Whether the file may cut the part wrong or lacks a cut.
    #[must_use]
    pub const fn warns(self) -> bool {
        match self {
            Self::GoesOn
            | Self::Blocked(_)
            | Self::Slanted(_)
            | Self::RaisedHoles(_)
            | Self::Missing(_)
            | Self::Open(_)
            | Self::UnknownDepth
            | Self::Unchecked => true,
            Self::OtherSide
            | Self::Pockets(_)
            | Self::Stepped(_)
            | Self::OtherPockets(_)
            | Self::Narrowed(_)
            | Self::Raised(_)
            | Self::OtherSideNotFlat => false,
        }
    }
}

/// Closed outlines of a face or the curves of a sketch, seen from outside and in millimeters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Flat {
    /// Of a face the outline, then every opening that goes through.
    pub cut: Vec<Path2>,
    /// Outlines of the openings with material behind them and of what stands in them.
    pub pockets: Vec<Path2>,
    pub notes: Vec<FlatNote>,
}

/// Why a face has no [`Flat`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlatError {
    #[error("The face is not flat.")]
    Curved,
    #[error("{}", words::export_bad_edge())]
    Edge,
    #[error("The outline of the face has a gap.")]
    Open,
}

impl Flat {
    /// Every path, cut ones first.
    pub fn paths(&self) -> impl Iterator<Item = &Path2> {
        self.cut.iter().chain(&self.pockets)
    }

    /// The DXF file of it, its pockets on a layer of their own when it has some.
    ///
    /// # Errors
    /// Returns [`NotFinite`] when a number of a curve is not finite.
    pub fn dxf(&self) -> Result<String, NotFinite> {
        dxf::write(&self.layers())
    }

    fn layers(&self) -> Vec<Layer<'_>> {
        let mut layers = vec![Layer {
            name: CUT,
            color: LayerColor::Plain,
            line: LineType::Full,
            paths: &self.cut,
        }];
        if !self.pockets.is_empty() {
            layers.push(Layer {
                name: POCKET,
                color: LayerColor::Blue,
                line: LineType::Full,
                paths: &self.pockets,
            });
        }
        layers
    }

    /// Curves that are neither lines nor arcs.
    #[must_use]
    pub fn sampled(&self) -> usize {
        self.paths()
            .flat_map(|path| &path.curves)
            .filter(|curve| matches!(curve, Curve2::Polyline(_)))
            .count()
    }

    /// `face` of `shape` as a sheet lying in `frame`, as [`face_frame`] gives it.
    ///
    /// The flat faces behind it say which openings go through, and at which size.
    ///
    /// # Errors
    /// Returns [`FlatError`] when the face is curved or the kernel can't read its edges.
    pub fn of_face(shape: &Shape, face: &Face, frame: &ResolvedFrame) -> Result<Self, FlatError> {
        let own = Shape::from_face(face);
        let solid = shape
            .solids()
            .into_iter()
            .find(|solid| solid.faces().any(|f| Shape::from_face(&f).is_same(&own)))
            .unwrap_or_else(|| shape.clone());
        sheet::Sheet::read(
            &solid,
            std::slice::from_ref(face),
            frame,
            sheet::Exact::FACE,
        )?
        .flat()
    }

    /// The curves of `sketch` in its own coordinates without construction geometry, one of each
    /// that several entities draw, joined where they meet.
    #[must_use]
    pub fn of_sketch(sketch: &Sketch, inputs: &dyn ProjectInputs) -> Self {
        let mut curves: Vec<Curve2> = Vec::new();
        for (id, entity) in &sketch.entities {
            if sketch.construction.contains(id) {
                continue;
            }
            for curve in sketch_curves(sketch, *id, entity, inputs) {
                if !curves.iter().any(|other| other.draws(&curve)) {
                    curves.push(curve);
                }
            }
        }
        let cut: Vec<Path2> = chained(curves.into_iter().map(|curve| (curve, ())).collect(), JOIN)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let open = cut.iter().filter(|path| !path.closed()).count();
        Self {
            notes: (open > 0)
                .then_some(FlatNote::Open(open))
                .into_iter()
                .collect(),
            cut,
            pockets: Vec::new(),
        }
    }
}

/// The frame a [`Flat`] of the planar `face` lies in, `None` for a curved face.
///
/// It is seen from outside, with up where the part's is. Its origin is the part's, moved straight
/// onto the face, so an edit elsewhere never moves it.
#[must_use]
pub fn face_frame(face: &Face) -> Option<ResolvedFrame> {
    let at = face.surface().as_plane()?.location();
    let normal = FaceNormal::Outward.of(face)?;
    Some(ResolvedFrame::on_plane(
        Point3::new(at.x(), at.y(), at.z()),
        normal,
        &PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]),
    ))
}

/// What `entity` draws, for a text every side of its letters.
fn sketch_curves(
    sketch: &Sketch,
    id: Uuid,
    entity: &SketchEntity,
    inputs: &dyn ProjectInputs,
) -> Vec<Curve2> {
    if !matches!(entity, SketchEntity::Text(_)) {
        return sketch_curve(sketch, entity).into_iter().collect();
    }
    let side = |(_, side): &(Uuid, PlacedSide)| match side {
        PlacedSide::Line(from, to) => {
            let ends = [[from.x, from.y], [to.x, to.y]];
            (apart(ends[0], ends[1]) > LEVEL).then_some(Curve2::Line(ends))
        }
        PlacedSide::Curve(pieces) => polyline(pieces),
    };
    let letters = sketch.placed_text(id, inputs).map(|text| text.letters);
    letters
        .iter()
        .flatten()
        .flat_map(|letter| letter.areas.iter().flatten().flatten())
        .filter_map(side)
        .collect()
}

fn polyline(pieces: &[Cubic]) -> Option<Curve2> {
    let points = flattened(pieces, CURVE_TOLERANCE);
    (points.len() > 1).then(|| Curve2::Polyline(points.into_iter().map(|p| [p.x, p.y]).collect()))
}

fn sketch_curve(sketch: &Sketch, entity: &SketchEntity) -> Option<Curve2> {
    let at = |id| sketch.point_position(id).map(|p| [p.x, p.y]);
    match entity {
        SketchEntity::Line { start, end } => {
            let ends = [at(*start)?, at(*end)?];
            (apart(ends[0], ends[1]) > LEVEL).then_some(Curve2::Line(ends))
        }
        SketchEntity::Circle { center, radius } => (*radius > LEVEL).then_some(Curve2::Arc {
            center: at(*center)?,
            radius: *radius,
            start: 0.0,
            sweep: TAU,
        }),
        SketchEntity::Arc { center, start, end } => {
            let (center, from, to) = (at(*center)?, at(*start)?, at(*end)?);
            let radius = apart(center, from);
            let start = angle(center, from);
            let sweep = (angle(center, to) - start).rem_euclid(TAU);
            (radius > LEVEL && sweep > 1e-9).then_some(Curve2::Arc {
                center,
                radius,
                start,
                sweep,
            })
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
            polyline(Chain::of(sketch, entity)?.pieces())
        }
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            let part = OvalPart::of(sketch, entity)?;
            let [a, b] = part.oval.radii();
            // Between two points it bulges at most as far as the circle around it does.
            let turn = 2.0 * (1.0 - CURVE_TOLERANCE / a.max(b)).clamp(0.0, 1.0).acos();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = (TAU / turn).ceil() as usize;
            // The same points for an ellipse drawn from the other end of its axis.
            let points = part.points(count.next_multiple_of(4));
            Some(Curve2::Polyline(
                points.into_iter().map(|p| [p.x, p.y]).collect(),
            ))
        }
        // A projected point. Projected edges are plain curves in the sketch of a built model.
        SketchEntity::Projected { .. } | SketchEntity::Text(_) => None,
    }
}
