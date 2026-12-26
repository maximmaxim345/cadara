use super::{
    body_is_empty, compound_of, kernel_point, scaled_vector, solid_volume, Check, WalkState,
};
use crate::built_model::HandleAnchor;
use crate::operation::open_chain::{OpenChain, Span};
use crate::operation::rib::{Rib, RibSide};
use crate::operation::sketch::{Point2D, ResolvedFrame};
use crate::step_error::{ProfileError, RibError, StepNote};
use crate::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::geom::Point;
use occara::shape::{AddableToWire, Edge, Face, PointState, Shape, ShapeHistory, Wire};
use std::f64::consts::TAU;
use uuid::Uuid;

/// What a face of a band stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wall {
    Curve(Uuid),
    /// Where the chain's start or end runs on.
    Tail(CapSide),
    /// The circle around the body, which only a rib the body doesn't close reaches.
    Far,
}

/// The chain of a rib with its ends run on to a circle around the body.
struct Band<'a> {
    frame: &'a ResolvedFrame,
    chain: OpenChain,
    /// Where the chain's start and end run on to.
    tails: [Point2D; 2],
    /// Where the two tails cross and stop, before they reach the circle.
    crossing: Option<Point2D>,
    center: Point2D,
    radius: f64,
    body: Vec<Shape>,
}

/// What a band without the body leaves along the chain.
struct Pieces {
    closed: Vec<Shape>,
    /// What lies along the ends past the body, apart from the chain.
    behind: Vec<Shape>,
    /// How many pieces the body doesn't close.
    open: usize,
    /// Whether an open piece reaches the crossing of the tails.
    crossed: bool,
    /// Whether a tail reaches the circle without meeting the body.
    end_past_body: bool,
    names: NameRegistry,
}

impl WalkState<'_> {
    pub(super) fn apply_rib(&mut self, step: Uuid, rib: &Rib) {
        // A rib without a curve yet builds nothing.
        if rib.curve.is_empty() {
            return;
        }
        let Some(output) = self.sketch_outputs.get(&rib.curve.sketch) else {
            self.fail_without(step, rib.curve.sketch, ProfileError::MissingRibCurve);
            return;
        };
        let sketch = &output.sketch;
        if rib.curve.curves.iter().any(|c| sketch.entity(*c).is_none()) {
            self.fail(step, ProfileError::MissingRibCurve);
            return;
        }
        let chain = match OpenChain::of(sketch, &rib.curve.curves) {
            Ok(chain) => chain,
            Err(error) => {
                self.fail(step, RibError::from(error));
                return;
            }
        };
        if self.preview_step == Some(step) {
            let normal = output.frame.normal
                * match rib.side {
                    RibSide::Both => 0.5,
                    RibSide::One => 1.0,
                    RibSide::Other => -1.0,
                };
            let middle = output.frame.lift(chain.at(0.5).0);
            self.preview.handle = Some(HandleAnchor::Arrow {
                origin: [middle.x(), middle.y(), middle.z()],
                direction: [normal.x, normal.y, normal.z],
            });
        }
        if body_is_empty(&self.body) {
            self.fail(step, RibError::NoBody);
            return;
        }
        let built = Band::around(&output.frame, chain, &self.body)
            .ok_or(RibError::Kernel)
            .and_then(|band| {
                let meets_itself = |tails: &[_]| {
                    crate::profile::path_meets_itself(sketch, &rib.curve.curves, tails)
                };
                if meets_itself(&[]) {
                    Err(RibError::MeetsItself)
                } else if meets_itself(&band.tail_lines()) {
                    Err(RibError::EndMeetsCurve)
                } else {
                    band.rib(step, rib)
                }
            });
        let Pieces {
            closed,
            open,
            mut names,
            ..
        } = match built {
            Ok(pieces) => pieces,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let tool = match closed.as_slice() {
            [only] => only.clone(),
            several => compound_of(several),
        };
        names.retain_in(&tool);
        let check = solid_volume(&self.volumes, &tool)
            .zip(samples(&tool))
            .map(|(volume, samples)| Check { volume, samples });
        if check.is_none() || self.fuse_into_body(step, tool, names, check).is_err() {
            self.fail(step, RibError::Kernel);
            return;
        }
        if open > 0 {
            self.notes.push(StepNote {
                step,
                message: "Part of the curve has no body behind it, so the rib leaves it out."
                    .into(),
            });
        }
    }
}

impl<'a> Band<'a> {
    /// `None` when the body can't be measured.
    fn around(frame: &'a ResolvedFrame, chain: OpenChain, body: &Shape) -> Option<Self> {
        let ends = [chain.at(0.0), chain.at(1.0)];
        let center = Point2D::new(
            f64::midpoint(ends[0].0.x, ends[1].0.x),
            f64::midpoint(ends[0].0.y, ends[1].0.y),
        );
        let (min, max) = body.enclosing_box()?;
        let corners = (0..8u8).map(|corner| {
            let at = |axis: usize| {
                if corner & (1 << axis) == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            };
            center.distance(frame.project(Point3::new(at(0), at(1), at(2))))
        });
        let along = chain.curves().iter().map(|(_, span)| match *span {
            Span::Line { from, to } => center.distance(from).max(center.distance(to)),
            Span::Arc {
                center: middle,
                radius,
                ..
            } => center.distance(middle) + radius,
        });
        let radius = corners.chain(along).fold(0.0, f64::max).mul_add(1.5, 1.0);
        let rays = [
            (ends[0].0, (-ends[0].1 .0, -ends[0].1 .1)),
            (ends[1].0, ends[1].1),
        ];
        let crossing = crossing(rays, radius)
            .filter(|crossing| crossing.distance(center) < radius * (1.0 - 1e-6));
        let tails = rays.map(|(from, (x, y))| {
            crossing.unwrap_or_else(|| {
                let (dx, dy) = (from.x - center.x, from.y - center.y);
                let half = dx.mul_add(x, dy * y);
                let beyond = radius.mul_add(-radius, dx.mul_add(dx, dy * dy));
                let reach = half.mul_add(half, -beyond).sqrt() - half;
                Point2D::new(x.mul_add(reach, from.x), y.mul_add(reach, from.y))
            })
        });
        Some(Self {
            frame,
            chain,
            tails,
            crossing,
            center,
            radius,
            body: body.solids(),
        })
    }

    /// The point of the plane at `p`, `offset` along the plane's normal.
    fn lift(&self, p: Point2D, offset: f64) -> Point {
        let p = self.frame.lift(p);
        kernel_point(&(Point3::new(p.x(), p.y(), p.z()) + self.frame.normal * offset))
    }

    /// The straight lines the chain's start and end run on along.
    fn tail_lines(&self) -> [(Point2D, Point2D); 2] {
        [
            (self.chain.at(0.0).0, self.tails[0]),
            (self.chain.at(1.0).0, self.tails[1]),
        ]
    }

    /// The pieces that make `rib`, at least one, or why the body doesn't close it.
    fn rib(&self, step: Uuid, rib: &Rib) -> Result<Pieces, RibError> {
        let pieces = self
            .pieces(step, rib.flipped, rib.range())
            .ok_or(RibError::Kernel)?;
        let (low, high) = rib.range();
        let thin = rib.thickness * 0.01;
        let too_thick = [(0.0, thin), (-thin, 0.0)].into_iter().any(|range| {
            let behind = low <= range.0
                && range.1 <= high
                && self.runs_behind_body(&pieces.closed, f64::midpoint(range.0, range.1));
            if pieces.open == 0 && !behind {
                return false;
            }
            let Some(slice) = self.pieces(step, rib.flipped, range) else {
                return false;
            };
            let closes = pieces.open > 0 && slice.open == 0 && !slice.closed.is_empty();
            // Wider than the body, a rib runs around it and joins what the slice leaves behind it.
            let around = || slice.behind.iter().any(|b| lies_in(b, &pieces.closed));
            closes || behind && around()
        });
        if too_thick {
            return Err(RibError::TooThick);
        }
        if !pieces.closed.is_empty() {
            return Ok(pieces);
        }
        let other_side = self
            .pieces(step, !rib.flipped, rib.range())
            .is_some_and(|other| !other.closed.is_empty());
        Err(if other_side {
            RibError::OtherSide
        } else if pieces.open == 0 {
            RibError::InsideBody
        } else if pieces.crossed {
            RibError::EndsCross
        } else if pieces.end_past_body {
            RibError::EndPastBody
        } else {
            RibError::Open
        })
    }

    /// Whether an end that has met the body runs on behind it along one of `solids`, `offset` along
    /// the plane's normal. Also when the kernel can't tell.
    fn runs_behind_body(&self, solids: &[Shape], offset: f64) -> bool {
        self.tail_lines().into_iter().any(|(end, far)| {
            let (end, far) = (self.lift(end, offset), self.lift(far, offset));
            let Ok(line) = Edge::line(&end, &far) else {
                return true;
            };
            let Ok(outside) = Shape::from_edge(&line).subtract_all_op(&self.body).shape() else {
                return true;
            };
            let behind = outside.edges().any(|piece| {
                let points = piece.sample(3);
                let Some([from, middle, to]) = points.as_deref().and_then(<[_]>::first_chunk)
                else {
                    return true;
                };
                let at_end = |p: &Point| apart(p, &end) < 1e-6;
                !at_end(from)
                    && !at_end(to)
                    && solids.iter().any(|solid| {
                        solid
                            .classify_points(&[[middle.x(), middle.y(), middle.z()]], 1e-6)
                            .is_none_or(|states| states != [PointState::Outside])
                    })
            });
            behind
        })
    }

    /// The band from `low` to `high` along the plane's normal on one side of the chain, without the
    /// body, `None` when the kernel can't make it.
    fn pieces(&self, step: Uuid, right: bool, (low, high): (f64, f64)) -> Option<Pieces> {
        let (face, walls) = self.outline(right, low)?;
        let prism = face.extrude_op(&scaled_vector(&self.frame.normal_dir(), high - low));
        let cut = prism.shape().ok()?.subtract_all_op(&self.body);
        let left = cut.shape().ok()?;
        let traced = |sub: &Shape| {
            let modified = cut.modified(sub);
            if !modified.is_empty() {
                modified
            } else if cut.is_deleted(sub) {
                Vec::new()
            } else {
                vec![sub.clone()]
            }
        };
        let mut standing: Vec<(Wall, Shape)> = Vec::new();
        let mut end_past_body = false;
        for edge in Shape::from_face(&face).edges() {
            let wall = wall_of(&edge, &walls)?;
            for side in prism.generated(&Shape::from_edge(&edge)) {
                if side.as_face().is_none() {
                    continue;
                }
                let kept = traced(&side);
                end_past_body |= matches!(wall, Wall::Tail(_))
                    && self.crossing.is_none()
                    && kept.iter().any(|face| face.is_same(&side));
                standing.extend(kept.into_iter().map(|face| (wall, face)));
            }
        }

        let mut names = NameRegistry::default();
        let mut name = |tag, face: &Shape| {
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag,
                    parents: vec![],
                },
                face.clone(),
            );
        };
        // A tail that runs on straight merges with its curve's face, which keeps the name registered first.
        for (wall, face) in &standing {
            if let Wall::Curve(entity) = *wall {
                name(NameTag::RibEdge { entity }, face);
            }
        }
        for (wall, face) in &standing {
            if let Wall::Tail(side) = *wall {
                name(NameTag::RibEnd { side }, face);
            }
        }
        for (flank, side) in [
            (prism.first_shape(), CapSide::Start),
            (prism.last_shape(), CapSide::End),
        ] {
            for face in flank.iter().flat_map(&traced) {
                name(NameTag::RibFlank { side }, &face);
            }
        }

        let mut pieces = Pieces {
            closed: Vec::new(),
            behind: Vec::new(),
            open: 0,
            crossed: false,
            end_past_body,
            names,
        };
        for solid in left.solids() {
            let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
            let has = |wanted: fn(&Wall) -> bool| {
                standing
                    .iter()
                    .filter(|(wall, _)| wanted(wall))
                    .any(|(_, face)| faces.iter().any(|f| f.is_same(face)))
            };
            if solid.volume() <= 1e-9 {
                continue;
            }
            if !has(|wall| matches!(wall, Wall::Curve(_))) {
                if has(|wall| matches!(wall, Wall::Tail(_))) {
                    pieces.behind.push(solid);
                }
                continue;
            }
            let crossed = self.crossing.is_some_and(|crossing| {
                solid.vertices().any(|vertex| {
                    let p = vertex.point();
                    let at = self.frame.project(Point3::new(p.x(), p.y(), p.z()));
                    at.distance(crossing) < 1e-6
                })
            });
            if crossed || has(|wall| *wall == Wall::Far) {
                pieces.open += 1;
                pieces.crossed |= crossed;
            } else {
                pieces.closed.push(solid);
            }
        }
        Some(pieces)
    }

    /// The face between the chain, its tails and the circle on one side of the chain, `low` along
    /// the plane's normal, and the wall each of its edges makes.
    fn outline(&self, right: bool, low: f64) -> Option<(Face, Vec<(Wall, Edge)>)> {
        let lift = |p: Point2D| self.lift(p, low);
        let line = |from: Point2D, to: Point2D| Edge::line(&lift(from), &lift(to)).ok();
        let [start, end] = self.tail_lines();
        let mut walls = vec![(Wall::Tail(CapSide::Start), line(start.1, start.0)?)];
        for (entity, span) in self.chain.curves() {
            let edge = match *span {
                Span::Line { from, to } => line(from, to)?,
                Span::Arc { .. } => {
                    let [from, middle, to] = [0.0, 0.5, 1.0].map(|share| lift(span.at(share)));
                    Edge::arc_of_circle(&from, &middle, &to).ok()?
                }
            };
            walls.push((Wall::Curve(*entity), edge));
        }
        walls.push((Wall::Tail(CapSide::End), line(end.0, end.1)?));
        let Some(crossing) = self.crossing else {
            let angle = |p: Point2D| (p.y - self.center.y).atan2(p.x - self.center.x);
            let (from, to) = (angle(self.tails[1]), angle(self.tails[0]));
            let ahead = (to - from).rem_euclid(TAU);
            let far = Span::Arc {
                center: self.center,
                radius: self.radius,
                from,
                sweep: if right { ahead - TAU } else { ahead },
            };
            let edge = Edge::arc_of_circle(
                &lift(self.tails[1]),
                &lift(far.at(0.5)),
                &lift(self.tails[0]),
            )
            .ok()?;
            walls.push((Wall::Far, edge));
            return Some((Face::from_wires(&wire(&walls)?, &[]).ok()?, walls));
        };
        let looped = wire(&walls)?;
        if right == (self.enclosed_area(crossing) < 0.0) {
            return Some((Face::from_wires(&looped, &[]).ok()?, walls));
        }
        let far = Edge::circle(&lift(self.center), &self.frame.normal_dir(), self.radius).ok()?;
        walls.push((Wall::Far, far));
        let outer = wire(&walls[walls.len() - 1..])?;
        Some((Face::from_wires(&outer, &[&looped]).ok()?, walls))
    }

    /// The area the chain and its tails enclose up to their `crossing`, positive when it lies left of the chain.
    fn enclosed_area(&self, crossing: Point2D) -> f64 {
        let points: Vec<Point2D> = self
            .chain
            .curves()
            .iter()
            .flat_map(|(_, span)| (0..32u8).map(|i| span.at(f64::from(i) / 32.0)))
            .chain([self.chain.at(1.0).0, crossing])
            .collect();
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.x.mul_add(b.y, -(b.x * a.y)))
            .sum::<f64>()
            / 2.0
    }
}

/// Where two rays from the chain's ends meet, `None` when they don't within twice `reach`.
fn crossing(
    [(p, (px, py)), (q, (qx, qy))]: [(Point2D, (f64, f64)); 2],
    reach: f64,
) -> Option<Point2D> {
    let (x, y) = (q.x - p.x, q.y - p.y);
    let turn = px.mul_add(qy, -(py * qx));
    if turn.abs() < 1e-9 {
        // Two ends on one line that point at each other meet halfway.
        let along = x.mul_add(px, y * py);
        let off_line = x.mul_add(py, -(y * px)).abs();
        let facing = px.mul_add(qx, py * qy) < 0.0 && along > 0.0 && off_line < 1e-6;
        return facing.then(|| Point2D::new(f64::midpoint(p.x, q.x), f64::midpoint(p.y, q.y)));
    }
    let along = x.mul_add(qy, -(y * qx)) / turn;
    let back = x.mul_add(py, -(y * px)) / turn;
    let ahead = 1e-9..2.0 * reach;
    (ahead.contains(&along) && ahead.contains(&back))
        .then(|| Point2D::new(px.mul_add(along, p.x), py.mul_add(along, p.y)))
}

fn wire(walls: &[(Wall, Edge)]) -> Option<Wire> {
    let edges: Vec<&dyn AddableToWire> = walls
        .iter()
        .map(|(_, edge)| edge as &dyn AddableToWire)
        .collect();
    Wire::new(&edges).ok()
}

fn apart(a: &Point, b: &Point) -> f64 {
    (a.x() - b.x()).hypot(a.y() - b.y()).hypot(a.z() - b.z())
}

/// The wall whose edge lies where `edge` does, which the kernel copied into a face.
fn wall_of(edge: &Edge, walls: &[(Wall, Edge)]) -> Option<Wall> {
    let middle = |edge: &Edge| edge.sample(3)?.into_iter().nth(1);
    let at = middle(edge)?;
    walls
        .iter()
        .filter_map(|(wall, edge)| Some((*wall, apart(&middle(edge)?, &at))))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(wall, _)| wall)
}

/// Whether `piece`, which lies in one of `solids` or apart from all, lies in one.
fn lies_in(piece: &Shape, solids: &[Shape]) -> bool {
    let Some(&(point, _)) = samples(piece).as_deref().and_then(<[_]>::first) else {
        return false;
    };
    solids.iter().any(|solid| {
        solid
            .classify_points(&[point], 1e-7)
            .is_some_and(|states| states == [PointState::Inside])
    })
}

/// Points spread through `tool` with the same weight each, `None` when the kernel finds none in it.
fn samples(tool: &Shape) -> Option<Vec<([f64; 3], f64)>> {
    const WANTED: usize = 64;
    // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
    const STEPS: [f64; 3] = [
        0.819_172_513_396_164_4,
        0.671_043_606_703_789,
        0.549_700_477_901_970_1,
    ];
    let (min, max) = tool.enclosing_box()?;
    let mut inside: Vec<([f64; 3], f64)> = Vec::new();
    for batch in 0..32u32 {
        let points: Vec<[f64; 3]> = (1..=256u32)
            .map(|n| {
                std::array::from_fn(|axis| {
                    let share = f64::from(batch * 256 + n).mul_add(STEPS[axis], 0.5).fract();
                    (max[axis] - min[axis]).mul_add(share, min[axis])
                })
            })
            .collect();
        let states = tool.classify_points(&points, 1e-7)?;
        inside.extend(
            points
                .into_iter()
                .zip(states)
                .filter(|(_, state)| *state == PointState::Inside)
                .map(|(point, _)| (point, 1.0)),
        );
        if inside.len() >= WANTED {
            break;
        }
    }
    (!inside.is_empty()).then_some(inside)
}
