use super::{point3, WalkState};
use crate::operation::datum::{
    angled_frame, line_point_frame, line_running, midway_frame, points_frame, running,
    tangent_frame, DatumKind, DatumPlane, POINTS,
};
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::point::PointRef;
use crate::operation::sketch::{ResolvedFrame, SketchPlane};
use crate::step_error::{AxisError, DatumError, PointError, ProfileError, WalkError};
use crate::topo::name::TopoRef;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

/// A datum plane as built.
struct Built {
    frame: ResolvedFrame,
    /// Points it is drawn out to, see [`crate::built_model::BuiltModel::datum_reach`].
    reach: Vec<Point3<f64>>,
}

impl From<ResolvedFrame> for Built {
    fn from(frame: ResolvedFrame) -> Self {
        Self {
            frame,
            reach: Vec::new(),
        }
    }
}

/// Why a datum step gives no plane, with the failed sketch it reads if that is why.
struct Failure {
    error: WalkError,
    without: Option<(Uuid, ProfileError)>,
}

impl<E: Into<WalkError>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self {
            error: error.into(),
            without: None,
        }
    }
}

impl WalkState<'_> {
    pub(super) fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        match self.build_datum(datum) {
            Ok(Some(Built { frame, reach })) => {
                self.datum_frames.insert(step_id, frame);
                if !reach.is_empty() {
                    self.datum_reach.insert(step_id, reach);
                }
            }
            // Built once its fields are picked.
            Ok(None) => {}
            Err(Failure {
                without: Some((sketch, missing)),
                ..
            }) if self.errors.iter().any(|e| e.step == sketch) => {
                self.fail_without(step_id, sketch, missing);
            }
            Err(Failure { error, .. }) => self.fail(step_id, error),
        }
    }

    fn build_datum(&self, datum: &DatumPlane) -> Result<Option<Built>, Failure> {
        let base = || self.resolve_sketch_plane(&datum.base);
        Ok(match &datum.kind {
            DatumKind::Offset => {
                let base = base()?;
                let below = match &datum.base {
                    SketchPlane::Datum(id) => self.datum_reach.get(id),
                    _ => None,
                };
                let moved = |at: &Point3<f64>| at + base.normal * datum.offset;
                Some(Built {
                    reach: below.map_or_else(Vec::new, |below| below.iter().map(moved).collect()),
                    frame: base.offset(datum.offset),
                })
            }
            DatumKind::Angle { axis, angle } => {
                let base = base()?;
                let Some(axis) = axis else { return Ok(None) };
                let (origin, direction) = self.datum_line(axis, DatumError::Axis)?;
                let frame = angled_frame(&base, origin, direction, *angle)
                    .ok_or(DatumError::AxisAcrossBase)?;
                Some(frame.into())
            }
            DatumKind::Midway { second } => {
                let base = base()?;
                let Some(second) = second else {
                    return Ok(None);
                };
                let second = self
                    .resolve_sketch_plane(second)
                    .map_err(DatumError::SecondPlane)?;
                Some(midway_frame(&base, &second).into())
            }
            DatumKind::Points { points, flip } => {
                if points.len() < POINTS {
                    return Ok(None);
                }
                let mut at = [Point3::origin(); POINTS];
                for (at, point) in at.iter_mut().zip(points) {
                    *at = self.datum_point(point)?;
                }
                Some(Built {
                    frame: points_frame(at, *flip)?,
                    reach: at.to_vec(),
                })
            }
            DatumKind::LineAndPoint { line, point, along } => {
                let (Some(line), Some(point)) = (line, point) else {
                    return Ok(None);
                };
                let (origin, direction) = self.datum_line(line, DatumError::Line)?;
                let point = self.datum_point(point)?;
                let direction = line_running(direction, line, *along);
                let frame =
                    line_point_frame(origin, direction, point).ok_or(DatumError::PointOnLine)?;
                let mut reach = vec![point, frame.origin];
                reach.extend(self.line_ends(&line.reference).into_iter().flatten());
                Some(Built { frame, reach })
            }
            DatumKind::Tangent {
                face,
                angle,
                flip,
                along,
            } => {
                let base = base()?;
                let Some(face) = face else { return Ok(None) };
                Some(self.tangent(&base, face, *angle, *flip, *along)?)
            }
        })
    }

    fn tangent(
        &self,
        base: &ResolvedFrame,
        face: &TopoRef,
        angle: f64,
        flip: bool,
        along: Option<[f64; 3]>,
    ) -> Result<Built, DatumError> {
        let face = self
            .names
            .resolve_single(face)
            .and_then(Shape::as_face)
            .ok_or(DatumError::MissingCylinder)?;
        let (span, radius) = face
            .cylinder_span()
            .zip(face.cylinder_radius())
            .ok_or(DatumError::NotCylinder)?;
        let ends = [Point3::from(span.start), Point3::from(span.end)];
        let direction = running(crate::snap::upward(ends[1] - ends[0]), along);
        let frame = tangent_frame(base, ends[0], direction, radius, angle, flip)
            .ok_or(DatumError::BaseAcrossCylinder)?;
        let reach = ends.map(|end| end + frame.normal * radius).to_vec();
        Ok(Built { frame, reach })
    }

    /// A point on `axis` and the way it runs.
    fn datum_line(
        &self,
        axis: &Axis,
        wrap: impl FnOnce(AxisError) -> DatumError,
    ) -> Result<(Point3<f64>, Vector3<f64>), Failure> {
        let line = self.resolve_axis(axis).map_err(|error| Failure {
            error: wrap(error).into(),
            without: match axis.reference {
                AxisRef::SketchLine { sketch, .. } if error == AxisError::MissingSketch => {
                    Some((sketch, ProfileError::Axis(error)))
                }
                _ => None,
            },
        })?;
        let (x, y, z) = line.direction().get_components();
        Ok((point3(&line.location()), Vector3::new(x, y, z)))
    }

    /// Both ends of a straight edge or sketch line, `None` for an axis without ends.
    fn line_ends(&self, line: &AxisRef) -> Option<[Point3<f64>; 2]> {
        match line {
            AxisRef::Edge(reference) => {
                let edge = self.names.resolve_single(reference)?.as_edge()?;
                let (a, b) = edge.is_line().then(|| edge.endpoints())??;
                Some([point3(&a.point()), point3(&b.point())])
            }
            AxisRef::SketchLine { sketch, entity } => {
                let output = self.sketch_outputs.get(sketch)?;
                let (a, b) = output.lines.get(entity)?;
                Some([a, b].map(|p| point3(&output.frame.lift(*p))))
            }
            _ => None,
        }
    }

    fn datum_point(&self, point: &PointRef) -> Result<Point3<f64>, Failure> {
        self.resolve_point(point).map_err(|error| Failure {
            error: DatumError::Point(error).into(),
            without: match point {
                PointRef::SketchPoint { sketch, .. } if error == PointError::MissingSketch => {
                    Some((*sketch, ProfileError::Point(error)))
                }
                _ => None,
            },
        })
    }
}
