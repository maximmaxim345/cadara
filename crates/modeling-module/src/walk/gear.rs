use super::{point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::gear_tooth::{GearTooth, OutlineCurve};
use crate::operation::gear::{BuiltGear, Gear, GearCenter};
use crate::operation::sketch::{Plane, PlaneFrame, Point2D, ResolvedFrame};
use crate::snap::{face_center, upward, FaceNormal};
use crate::step_error::{GearError, ProfileError, ProfileFeature, StepNote};
use crate::topo::name::{CapSide, GearFace, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{TrimmedCurve, Vector};
use occara::shape::{AddableToWire, Edge, Shape, ShapeHistory, Wire};
use sketch_solver::math;
use std::f64::consts::TAU;
use uuid::Uuid;

/// The narrowest tip a tooth may end in, in modules. Thinner ones leave nothing to cut or print.
const LEAST_TIP: f64 = 0.1;
/// Below this many teeth fewer than one pair of teeth touches at times.
const EVEN_TEETH: u32 = 12;
/// Two lines of a 0.4 mm nozzle.
const PRINTED_TIP: f64 = 0.8;

/// The frame of a gear at `center` that grows along `normal`, with the X of a sketch on that plane.
///
/// Every saved gear points its first tooth by it. The hint is fixed, so a pick never turns a gear.
fn frame_across(center: Point3<f64>, normal: Vector3<f64>) -> ResolvedFrame {
    let hint = PlaneFrame::new(center.into(), [1.0, 0.0, 0.0]);
    ResolvedFrame::on_plane(center, normal, &hint)
}

impl WalkState<'_> {
    pub(super) fn apply_gear(&mut self, step: Uuid, gear: &Gear) {
        let frame = match &gear.center {
            GearCenter::Point { sketch, .. } if !self.sketch_outputs.contains_key(sketch) => {
                let missing = ProfileError::MissingSketch(ProfileFeature::Gear);
                self.fail_without(step, *sketch, missing);
                return;
            }
            center => match self.gear_frame(center) {
                Ok(frame) => frame,
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            },
        };
        if self.preview_step == Some(step) {
            let at = |p: Point3<f64>| [p.x, p.y, p.z];
            self.preview.handle = Some(HandleAnchor::Arrow {
                origin: at(frame.origin),
                direction: [frame.normal.x, frame.normal.y, frame.normal.z],
            });
        }
        let tooth = gear.tooth();
        if tooth.tip_width() < LEAST_TIP * gear.module {
            self.fail(step, GearError::NoTip);
            return;
        }
        let Some(part) = gear_solid(step, gear, &tooth, &frame) else {
            self.fail(step, GearError::Kernel);
            return;
        };
        if gear.teeth < EVEN_TEETH {
            self.note(step, "Below 12 teeth a gear runs less evenly.".into());
        }
        if tooth.tip_width() < PRINTED_TIP {
            let message = format!(
                "The teeth are {:.2} mm wide at the tip. A 0.4 mm nozzle needs 0.8 mm for two lines.",
                tooth.tip_width()
            );
            self.note(step, message);
        }
        let samples = samples(gear, &tooth, &frame, 384);
        self.gears.push(BuiltGear {
            step,
            gear: gear.clone(),
            frame,
        });
        self.merge_feature_tool(
            step,
            vec![part],
            gear.mode(),
            ProfileFeature::Gear,
            None,
            Some(samples),
        );
    }

    fn note(&mut self, step: Uuid, message: String) {
        self.notes.push(StepNote { step, message });
    }

    /// The center of a gear, the way its first tooth points at no turn, and the way it grows.
    fn gear_frame(&self, center: &GearCenter) -> Result<ResolvedFrame, GearError> {
        match center {
            GearCenter::Origin => Ok(ResolvedFrame::world(Plane::XY)),
            GearCenter::Face(reference) => {
                let face = self
                    .names
                    .resolve_single(reference)
                    .and_then(Shape::as_face)
                    .ok_or(GearError::MissingFace)?;
                let normal = FaceNormal::Outward.of(&face).ok_or(GearError::CurvedFace)?;
                let origin = face_center(&face).ok_or(GearError::MissingFace)?;
                Ok(frame_across(origin, normal))
            }
            GearCenter::Edge(reference) => self.edge_frame(reference),
            GearCenter::Point { sketch, point } => {
                let output = self
                    .sketch_outputs
                    .get(sketch)
                    .ok_or(GearError::MissingPoint)?;
                let at = output
                    .sketch
                    .point_position(*point)
                    .ok_or(GearError::MissingPoint)?;
                Ok(ResolvedFrame {
                    origin: point3(&output.frame.lift(at)),
                    ..output.frame.clone()
                })
            }
        }
    }

    /// The frame on a circular edge, out of the flat face the edge bounds, else to the part's upper side.
    fn edge_frame(&self, reference: &TopoRef) -> Result<ResolvedFrame, GearError> {
        let edge = self
            .names
            .resolve_single(reference)
            .and_then(Shape::as_edge)
            .ok_or(GearError::MissingEdge)?;
        let axis = edge.circle_axis().ok_or(GearError::StraightEdge)?;
        let (x, y, z) = axis.direction().get_components();
        let axis_direction = Vector3::new(x, y, z);
        let own = Shape::from_edge(&edge);
        let normal = self
            .body
            .faces()
            .filter(|face| face.edges().any(|e| Shape::from_edge(&e).is_same(&own)))
            .filter_map(|face| FaceNormal::Outward.of(&face))
            .find(|normal| normal.dot(&axis_direction).abs() > 1.0 - 1e-9)
            .unwrap_or_else(|| upward(axis_direction));
        Ok(frame_across(point3(&axis.location()), normal))
    }
}

/// The gear as a solid with its named faces, `None` when the kernel can't build it.
fn gear_solid(
    step: Uuid,
    gear: &Gear,
    tooth: &GearTooth,
    frame: &ResolvedFrame,
) -> Option<(Shape, NameRegistry)> {
    let at = |[x, y]: [f64; 2]| frame.lift(Point2D::new(x, y));
    let edges = tooth
        .outline(gear.turn)
        .iter()
        .flatten()
        .map(|curve| match curve {
            OutlineCurve::Spline(pieces) => {
                let pieces: Vec<_> = pieces
                    .iter()
                    .map(|(points, span)| (points.map(at), *span))
                    .collect();
                Edge::spline(&pieces).ok()
            }
            OutlineCurve::Arc([from, through, to]) => {
                let arc = TrimmedCurve::arc_of_circle(&at(*from), &at(*through), &at(*to));
                Edge::try_from(arc.ok()?).ok()
            }
        })
        .collect::<Option<Vec<Edge>>>()?;
    let wire: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    let face = Wire::new(&wire).ok()?.face().ok()?;
    let grow = frame.normal * gear.width;
    let op = face.extrude_op(&Vector::new(grow.x, grow.y, grow.z));
    let solid = op.shape().ok()?;
    let name = |tag| TopoName {
        step,
        kind: SubshapeKind::Face,
        tag,
        parents: vec![],
    };
    let mut names = NameRegistry::default();
    // The face's own edges, since the wire copies the ones it joins.
    for edge in face.edges() {
        let middle = frame.project(point3(edge.sample(3)?.get(1)?));
        let (tooth, face) = named_side(gear, tooth, [middle.x, middle.y]);
        for side in op.generated(&Shape::from_edge(&edge)) {
            names.insert(name(NameTag::GearTooth { tooth, face }), side);
        }
    }
    for (cap, side) in [
        (op.first_shape(), CapSide::Start),
        (op.last_shape(), CapSide::End),
    ] {
        names.insert(name(NameTag::GearEnd { side }), cap?);
    }
    Some((solid, names))
}

/// The tooth and its side the outline's edge with its middle `at` belongs to.
fn named_side(gear: &Gear, tooth: &GearTooth, [x, y]: [f64; 2]) -> (u32, GearFace) {
    let teeth = f64::from(gear.teeth);
    let pitches = (math::atan2(y, x) - gear.turn) / TAU * teeth;
    let radius = math::hypot(x, y);
    let middle = f64::midpoint(tooth.root_radius(), tooth.tip_radius());
    let nearest = pitches.round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let numbered = |tooth: f64| tooth.rem_euclid(teeth).round() as u32 % gear.teeth;
    // In quarters of a pitch from the middle of the nearest tooth: a tip lies near 0, a gap near 2 either way.
    let off = (pitches - nearest) * 4.0;
    if radius < middle && off.abs() > 1.5 {
        return (numbered((pitches + 0.5).round()), GearFace::Gap);
    }
    let face = if off.abs() < 1e-3 {
        GearFace::Tip
    } else if off < 0.0 {
        GearFace::Right
    } else {
        GearFace::Left
    };
    (numbered(nearest), face)
}

/// Up to `count` points spread evenly through the gear, each with the same weight in its volume.
fn samples(
    gear: &Gear,
    tooth: &GearTooth,
    frame: &ResolvedFrame,
    count: u32,
) -> Vec<([f64; 3], f64)> {
    // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
    const STEPS: [f64; 3] = [
        0.819_172_513_396_164_4,
        0.671_043_606_703_789,
        0.549_700_477_901_970_1,
    ];
    let pitch = TAU / f64::from(gear.teeth);
    (1..=count)
        .filter_map(|n| {
            let [round, out, up] = STEPS.map(|step| math::mul_add(f64::from(n), step, 0.5).fract());
            let (angle, radius) = (round * TAU, out.sqrt() * tooth.tip_radius());
            let off = math::mul_add((angle / pitch).round(), -pitch, angle);
            if off.abs() >= tooth.half_angle(radius) {
                return None;
            }
            let (sin, cos) = math::sin_cos(angle + gear.turn);
            let at = Point2D::new(radius * cos, radius * sin);
            let at = frame.offset(up * gear.width).lift(at);
            Some(([at.x(), at.y(), at.z()], 1.0))
        })
        .collect()
}
