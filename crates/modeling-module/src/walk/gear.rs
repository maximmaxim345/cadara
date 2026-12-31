use super::{point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::gear_rack::RackTooth;
use crate::gear_ring::RingTooth;
use crate::gear_tooth::{GearTooth, OutlineCurve};
use crate::operation::gear::{BuiltGear, Gear, GearCenter, GearType};
use crate::operation::sketch::{Plane, PlaneFrame, Point2D, ResolvedFrame};
use crate::snap::{face_center, upward, FaceNormal};
use crate::step_error::{GearError, ProfileError, ProfileFeature, StepNote};
use crate::topo::name::{CapSide, GearFace, GearSide, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, ShapeHistory, Wire};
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
        if gear.teeth > Gear::MOST_BUILT_TEETH {
            self.fail(step, GearError::TooManyTeeth);
            return;
        }
        if gear.kind == GearType::Ring && gear.teeth < RingTooth::FEWEST {
            self.fail(step, GearError::FewTeeth);
            return;
        }
        let teeth = Teeth::of(gear);
        let tip = teeth.tip_width();
        if tip < LEAST_TIP * gear.module {
            self.fail(step, GearError::NoTip);
            return;
        }
        let Some(part) = gear_solid(step, gear, &teeth, &frame) else {
            self.fail(step, GearError::Kernel);
            return;
        };
        if gear.kind == GearType::Outside && gear.teeth < EVEN_TEETH {
            self.note(step, "Below 12 teeth a gear runs less evenly.".into());
        }
        if tip < PRINTED_TIP {
            let message = format!(
                "The teeth are {tip:.2} mm wide at the tip. A 0.4 mm nozzle needs 0.8 mm for two lines."
            );
            self.note(step, message);
        }
        let samples = teeth.samples(gear, &frame, 384);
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
        self.notes.push(StepNote::new(step, message));
    }

    /// The center of a gear, the way its first tooth points at no turn, and the way it grows.
    fn gear_frame(&self, center: &GearCenter) -> Result<ResolvedFrame, GearError> {
        match center {
            GearCenter::Origin => Ok(ResolvedFrame::world(Plane::XY)),
            GearCenter::Face(reference) => {
                let face = self
                    .names
                    .resolve_nearest(reference)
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
            .resolve_nearest(reference)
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

/// The teeth of a gear, worked out from its numbers.
enum Teeth {
    Outside(GearTooth),
    Ring(RingTooth),
    Rack(RackTooth),
}

/// Edges in the order they join.
fn wire(edges: &[Edge]) -> Option<Wire> {
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges).ok()
}

impl Teeth {
    fn of(gear: &Gear) -> Self {
        match gear.kind {
            GearType::Outside => Self::Outside(gear.tooth()),
            GearType::Ring => Self::Ring(gear.ring_tooth()),
            GearType::Rack => Self::Rack(gear.rack_tooth()),
        }
    }

    fn tip_width(&self) -> f64 {
        match self {
            Self::Outside(tooth) => tooth.tip_width(),
            Self::Ring(tooth) => tooth.tip_width(),
            Self::Rack(tooth) => tooth.tip_width(),
        }
    }

    /// The flat face the gear is extruded from, `None` when the kernel can't build it.
    fn face(&self, gear: &Gear, frame: &ResolvedFrame) -> Option<Face> {
        let curves: Vec<OutlineCurve> = match self {
            Self::Outside(tooth) => tooth.outline(gear.turn).into_iter().flatten().collect(),
            Self::Ring(tooth) => tooth.outline(gear.turn).into_iter().flatten().collect(),
            Self::Rack(tooth) => tooth.outline(gear.back, gear.turn),
        };
        let at = |[x, y]: [f64; 2]| frame.lift(Point2D::new(x, y));
        let edges = curves
            .iter()
            .map(|curve| match curve {
                OutlineCurve::Spline(pieces) => {
                    let pieces: Vec<_> = pieces
                        .iter()
                        .map(|(points, span)| (points.map(at), *span))
                        .collect();
                    Edge::spline(&pieces).ok()
                }
                OutlineCurve::Arc([from, through, to]) => {
                    Edge::arc_of_circle(&at(*from), &at(*through), &at(*to)).ok()
                }
                OutlineCurve::Line([from, to]) => Edge::line(&at(*from), &at(*to)).ok(),
            })
            .collect::<Option<Vec<Edge>>>()?;
        let teeth = wire(&edges)?;
        let Self::Ring(_) = self else {
            return teeth.face().ok();
        };
        let normal = Direction::new(frame.normal.x, frame.normal.y, frame.normal.z).ok()?;
        let outside = Edge::circle_from(&at([0.0, 0.0]), &normal, &at([gear.size() / 2.0, 0.0]))?;
        Face::from_wires(&wire(&[outside])?, &[&teeth]).ok()
    }

    /// The face the outline's edge with its middle `at` leaves.
    fn named(&self, gear: &Gear, [x, y]: [f64; 2]) -> NameTag {
        let count = f64::from(gear.teeth);
        let around = || (math::atan2(y, x) - gear.turn) / TAU * count;
        let radius = math::hypot(x, y);
        let pitch_radius = gear.module * count / 2.0;
        // How many teeth to the left of the first one, and how far out of the pitch circle or line.
        let (along, height) = match self {
            Self::Outside(_) => (around(), radius - pitch_radius),
            Self::Ring(tooth) => {
                if radius > f64::midpoint(tooth.root_radius(), gear.size() / 2.0) {
                    return NameTag::GearBack {
                        side: GearSide::Back,
                    };
                }
                (-around(), pitch_radius - radius)
            }
            Self::Rack(tooth) => {
                let (sin, cos) = math::sin_cos(gear.turn);
                let (x, y) = (
                    math::mul_add(x, cos, y * sin),
                    math::mul_add(y, cos, -(x * sin)),
                );
                let end = tooth.length() / 2.0;
                let side = if y < math::mul_add(gear.back, -0.75, tooth.root()) {
                    Some(GearSide::Back)
                } else if x > math::mul_add(gear.module, -1e-6, end) {
                    Some(GearSide::First)
                } else if x < math::mul_add(gear.module, 1e-6, -end) {
                    Some(GearSide::Last)
                } else {
                    None
                };
                if let Some(side) = side {
                    return NameTag::GearBack { side };
                }
                ((end - x) / tooth.pitch() - 0.5, y)
            }
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let numbered = |tooth: f64| match self {
            Self::Rack(_) => tooth.round() as u32,
            _ => tooth.rem_euclid(count).round() as u32 % gear.teeth,
        };
        if height < -gear.module {
            return NameTag::GearTooth {
                tooth: numbered((along + 0.5).round()),
                face: GearFace::Gap,
            };
        }
        let nearest = along.round();
        // In quarters of a pitch: the middle of a tip lies near 0, that of a side near 1.
        let off = (along - nearest) * 4.0;
        let face = if off.abs() < 1e-3 {
            GearFace::Tip
        } else if off < 0.0 {
            GearFace::Right
        } else {
            GearFace::Left
        };
        NameTag::GearTooth {
            tooth: numbered(nearest),
            face,
        }
    }

    /// Up to `count` points spread evenly through the gear, each with the same weight in its volume.
    fn samples(&self, gear: &Gear, frame: &ResolvedFrame, count: u32) -> Vec<([f64; 3], f64)> {
        // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
        const STEPS: [f64; 3] = [
            0.819_172_513_396_164_4,
            0.671_043_606_703_789,
            0.549_700_477_901_970_1,
        ];
        let pitch = TAU / f64::from(gear.teeth);
        // How far an angle lies from the middle of the nearest tooth.
        let off = |angle: f64| math::mul_add((angle / pitch).round(), -pitch, angle).abs();
        (1..=count)
            .filter_map(|n| {
                let [a, b, up] = STEPS.map(|step| math::mul_add(f64::from(n), step, 0.5).fract());
                let round = |radius: f64, half: f64| {
                    let angle = a * TAU;
                    let (sin, cos) = math::sin_cos(angle + gear.turn);
                    (off(angle) < half).then_some([radius * cos, radius * sin])
                };
                let at = match self {
                    Self::Outside(tooth) => {
                        let radius = b.sqrt() * tooth.tip_radius();
                        round(radius, tooth.half_angle(radius))
                    }
                    Self::Ring(tooth) => {
                        let (inner, outer) = (tooth.tip_radius(), gear.size() / 2.0);
                        let (inner, outer) = (inner * inner, outer * outer);
                        let radius = math::mul_add(outer - inner, b, inner).sqrt();
                        let half = if radius < tooth.root_radius() {
                            tooth.half_angle(radius)
                        } else {
                            pitch
                        };
                        round(radius, half)
                    }
                    Self::Rack(tooth) => {
                        let low = tooth.root() - gear.back;
                        let x = (a - 0.5) * tooth.length();
                        let y = math::mul_add(tooth.tip() - low, b, low);
                        let along = (tooth.length() / 2.0 - x) / tooth.pitch() - 0.5;
                        let off = (along - along.round()).abs() * tooth.pitch();
                        let inside = y <= tooth.root() || off < tooth.half_width(y);
                        let (sin, cos) = math::sin_cos(gear.turn);
                        inside.then(|| {
                            [
                                math::mul_add(x, cos, -(y * sin)),
                                math::mul_add(x, sin, y * cos),
                            ]
                        })
                    }
                };
                let [x, y] = at?;
                let at = frame.offset(up * gear.width).lift(Point2D::new(x, y));
                Some(([at.x(), at.y(), at.z()], 1.0))
            })
            .collect()
    }
}

/// The gear as a solid with its named faces, `None` when the kernel can't build it.
fn gear_solid(
    step: Uuid,
    gear: &Gear,
    teeth: &Teeth,
    frame: &ResolvedFrame,
) -> Option<(Shape, NameRegistry)> {
    let face = teeth.face(gear, frame)?;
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
        let tag = teeth.named(gear, [middle.x, middle.y]);
        for side in op.generated(&Shape::from_edge(&edge)) {
            names.insert(name(tag.clone()), side);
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
