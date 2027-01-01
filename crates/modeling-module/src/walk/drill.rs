use super::cylinder::{line_at, tip_height, CylinderSeat, Reach, SeatReach};
use super::extrude::{cut_at, Meeting};
use super::sound_cut::{Cut, Proof, Taken};
use super::{
    body_is_empty, kernel_direction, kernel_point, overlaps, pocket, point3, touches, CutError,
    WalkState,
};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::{
    held_beside, held_center, Drill, EdgeLine, Hole, HoleChange, HoleKind, HoleTip, SketchPoints,
};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchPlane};
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::{ModelingTransaction, Step, StepWarning};
use crate::step_error::{HoleError, ListPick, StepNote};
use crate::topo::name::{hole_section, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector2, Vector3};
use occara::geom;
use occara::shape::{AddableToWire, Compound, Edge, Face, Line, OperationError, Shape, Wire};
use sketch_solver::math;
use std::f64::consts::PI;
use uuid::Uuid;

/// How close the centers of the arcs of one circle lie, in millimeters.
const SAME_CENTER: f64 = 1e-6;

impl WalkState<'_> {
    #[allow(clippy::too_many_lines)]
    pub(super) fn drill_hole(&mut self, step: Uuid, hole: &Hole, drill: Drill) {
        if !hole.is_placed() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, HoleError::NoBody);
            return;
        }
        let Placed {
            frame,
            centers,
            points,
            feet,
            lost,
            strayed,
            seat,
        } = match self.hole_centers(hole) {
            Ok(placed) => placed,
            Err(e) => {
                self.lose_picks(step, hole, e);
                self.fail_hole(step, hole, e);
                return;
            }
        };
        self.warn_of_lost_centers(step, hole, lost, strayed);
        let (lined_up, astray) = self.lined_up(hole, &frame);
        if astray {
            self.warn_of_lost_edge(step, hole);
        }
        let hole = lined_up.as_ref();
        if !points.is_empty() {
            self.hole_points.insert(step, points);
        }
        let direction = self.drill_direction(hole, drill, &frame);
        let seated = seat
            .map(|seat| self.reach_of(hole, &seat, direction).map(|r| (seat, r)))
            .transpose();
        let start = seated.as_ref().map_or(0.0, |seated| {
            seated.map_or(0.0, |(_, reach)| reach.own.start)
        });
        let place = (&frame, centers.as_slice(), start);
        let bores = match self.bores(step, hole, place, direction) {
            Ok(bores) => bores,
            Err(e) => return self.fail(step, e),
        };
        if let Some(first) = centers.first() {
            let top = seated
                .as_ref()
                .map_or(0.0, |seated| seated.map_or(0.0, |(_, reach)| reach.own.top));
            self.preview_hole(step, hole, &frame, (*first, top), direction, &feet);
            if let Some(seat) = &seat {
                self.preview_seat(step, seat);
            }
        }
        let seated = match seated {
            Ok(seated) => seated,
            Err(e) => {
                self.fail(step, e);
                return;
            }
        };
        let reach = seated.map_or_else(Reach::default, |(_, reach)| reach.own);
        if let Err(e) = check_sizes(hole, &bores, reach.top) {
            self.fail(step, e);
            return;
        }
        let misfit = hole
            .thread
            .as_ref()
            .and_then(|thread| thread.misfit(hole.diameter()));
        self.warnings.extend(misfit.map(|message| StepWarning {
            step,
            message,
            accept: vec![],
            pick_again: None,
            only_here: false,
        }));
        let stops_short = reach.stop.is_some()
            && seat.zip(bores.first()).is_some_and(|(seat, bore)| {
                self.reaches_past(hole, drill.tip, &seat, direction, bore.length)
            });
        let bores = Bores {
            hole,
            tip: drill.tip,
            frame: &frame,
            centers: &centers,
            each: &bores,
            direction,
            reach,
        };
        let recess_outside = hole.drills_both_ways() && hole.recess_depth() > 0.0 && {
            let one_way = Hole {
                drill: Some(Drill {
                    both_ways: false,
                    ..drill
                }),
                ..hole.clone()
            };
            !self.drills_material(step, &one_way, drill, &frame, &centers, seat)
        };
        let body = self.body.clone();
        let before = self.volume_of(&body);
        let volume = match self.cut_bores(step, &bores, seated) {
            Ok(volume) => volume,
            Err(CutError::RemovesAll) => return self.fail(step, HoleError::RemovesBody),
            Err(CutError::Kernel) => return self.fail(step, HoleError::Kernel),
        };
        if stops_short {
            self.notes.push(StepNote::new(
                step,
                "The hole ends in the hollow. Pick All to drill the other side too.",
            ));
        }
        let body = self.body.clone();
        if before - self.volume_of(&body) > volume * 1e-6 {
            if recess_outside {
                self.warn_of_recess_outside(step, hole);
            }
            return;
        }
        self.warn_of_no_cut(step, hole, drill, &frame, &centers, seat);
    }

    /// Cuts `bores` out of the body and gives the volume of their tool.
    /// On a cylinder the cut has to prove itself, and another seam of the tool is tried when it doesn't.
    fn cut_bores(
        &mut self,
        step: Uuid,
        bores: &Bores<'_>,
        seated: Option<(CylinderSeat, SeatReach)>,
    ) -> Result<f64, CutError> {
        let Some((seat, reach)) = seated else {
            let Some((tool, names)) = bores.tool(step, None)? else {
                return Ok(0.0);
            };
            let volume = self.volume_of(&tool);
            self.subtract_tool(step, tool, names, bores.direction)?;
            return Ok(volume);
        };
        let proof = Proof {
            lines: bores.lines(),
            near: bores.widest() * NEAR,
        };
        for seam in seat.seams() {
            let Ok((cuts, names)) = self.seat_cuts(step, bores, (&seat, reach), seam) else {
                continue;
            };
            match self.subtract_proven(step, &cuts, names, &proof) {
                Err(CutError::Kernel) => {}
                Err(e) => return Err(e),
                Ok(()) => {
                    return Ok(cuts
                        .iter()
                        .flat_map(|cut| &cut.tools)
                        .map(|tool| self.volume_of(tool))
                        .fold(0.0, f64::max))
                }
            }
        }
        Err(CutError::Kernel)
    }

    /// What `bores` cut at a seat with the names of their tools: the whole tool out of the solids its
    /// round face bounds, and what lies of it past that face out of the others it reaches.
    fn seat_cuts(
        &self,
        step: Uuid,
        bores: &Bores<'_>,
        (place, reach): (&CylinderSeat, SeatReach),
        seam: Vector3<f64>,
    ) -> Result<(Vec<Cut>, NameRegistry), OperationError> {
        let (own, others) = self.bounded_and_others(bores.hole);
        let lines = bores.lines();
        let mut cuts = Vec::new();
        let mut names = NameRegistry::default();
        if let Some((tool, tool_names)) = bores.tool(step, Some(seam))? {
            names = tool_names;
            cuts.push(Cut {
                solids: own,
                tools: vec![tool],
                taken: bores.taken(&lines).map_or(Taken::Tools, Taken::Spans),
            });
        }
        let (start, own) = (reach.beside, bores.each);
        #[allow(clippy::float_cmp, reason = "a start that did not change is the same")]
        let again = if own.iter().all(|bore| bore.landed.is_none()) || start == reach.own.start {
            None
        } else {
            // The solid of a bore that ends on a curved face begins where the bore does.
            let place = (bores.frame, bores.centers, start);
            let again = self.bores(step, bores.hole, place, bores.direction);
            Some(again.map_err(|_| OperationError::Invalid)?)
        };
        let beside = Bores {
            each: again.as_deref().unwrap_or(own),
            reach: Reach { start, ..reach.own },
            ..*bores
        };
        let Some((tool, mut tool_names)) = beside.tool(step, Some(seam))? else {
            return Ok((cuts, names));
        };
        let reached: Vec<Shape> = others
            .into_iter()
            .filter(|solid| overlaps(solid, &tool))
            .collect();
        if !reached.is_empty() {
            let before = place.before_face(beside.widest(), reach.inward, seam)?;
            let op = tool.subtract_op(&before);
            let past = op.shape()?;
            tool_names.apply_history(&op, &past);
            names.absorb(tool_names);
            let from = |line: &Line| {
                let aside = (Point3::from(line.point) - place.point()).dot(&bores.frame.y_axis);
                place.past_from(aside, reach.inward)
            };
            let taken = beside.taken(&lines).map_or(Taken::Tools, |taken| {
                let past = lines.iter().zip(taken).map(|(line, spans)| {
                    let from = from(line);
                    let past = spans.into_iter().map(|[start, end]| [start.max(from), end]);
                    past.filter(|[start, end]| end > start).collect()
                });
                Taken::Spans(past.collect())
            });
            cuts.push(Cut {
                solids: reached,
                tools: vec![past],
                taken,
            });
        }
        Ok((cuts, names))
    }

    /// Warns that `hole`, which drills both ways, widens on the side of its plane without material.
    fn warn_of_recess_outside(&mut self, step: Uuid, hole: &Hole) {
        let message = if matches!(hole.kind, HoleKind::Counterbore { .. }) {
            "The counterbore is outside the part. Press Flip to put it on the other side."
        } else {
            "The countersink is outside the part. Press Flip to put it on the other side."
        };
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: vec![],
            pick_again: None,
            only_here: false,
        });
    }

    /// Warns that `hole` removed nothing, and says to flip it when it drills material the other way.
    fn warn_of_no_cut(
        &mut self,
        step: Uuid,
        hole: &Hole,
        drill: Drill,
        frame: &ResolvedFrame,
        centers: &[Point2D],
        seat: Option<CylinderSeat>,
    ) {
        let flipped = Drill {
            flipped: !drill.flipped,
            ..drill
        };
        let through_all = Hole {
            extent: ExtrudeExtent::ThroughAll,
            ..hole.clone()
        };
        let message = if self.drills_material(step, hole, flipped, frame, centers, seat) {
            "This hole removes nothing. Press Flip to drill the other way."
        } else if hole.extent.ends_on_face_or_datum()
            && self.drills_material(step, &through_all, drill, frame, centers, seat)
        {
            "This hole ends before it reaches any material. Pick an end face behind the material, or pick All."
        } else {
            "This hole removes nothing, since there is no material where it drills."
        };
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: vec![],
            pick_again: None,
            only_here: false,
        });
    }

    /// Warns that `step` lost `lost` of its sketch points or, with `strayed`, the round edge `hole` follows,
    /// naming a suppressed step that edge lies on.
    fn warn_of_lost_centers(
        &mut self,
        step: Uuid,
        hole: &Hole,
        lost: Vec<Uuid>,
        strayed: Option<HoleError>,
    ) {
        if !lost.is_empty() {
            let message = if lost.len() == 1 {
                "1 hole lost its sketch point.".to_string()
            } else {
                format!("{} holes lost their sketch points.", lost.len())
            };
            for point in lost {
                self.lose(step, ListPick::SketchItem(point));
            }
            self.warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: Some(HoleError::MissingPoint.into()),
                only_here: false,
            });
        }
        let Some(error) = strayed else {
            return;
        };
        let suppressed = hole
            .followed()
            .and_then(|round| self.suppressed_under(&round.name))
            .filter(|_| error != HoleError::NotRound);
        let (message, accept) = suppressed.map_or_else(
            || {
                let let_go = ModelingTransaction::Edit {
                    step_id: step,
                    change: ModelingChange::Hole(HoleChange::SetConcentric(None)),
                };
                (error.to_string(), vec![let_go])
            },
            |name| {
                let message = format!(
                    "The round edge the hole follows is on {name}, which is suppressed, so the hole stays where it was placed."
                );
                (message, vec![])
            },
        );
        self.warnings.push(StepWarning {
            step,
            message,
            accept,
            pick_again: Some(error.into()),
            only_here: false,
        });
    }

    /// Warns that the edge the pocket `hole` lines up with is gone, naming a suppressed step it lies on.
    fn warn_of_lost_edge(&mut self, step: Uuid, hole: &Hole) {
        let suppressed = hole
            .lined_up()
            .and_then(|edge| self.suppressed_under(&edge.name));
        let mut as_placed = hole.along.clone();
        if let Some(along) = &mut as_placed {
            along.edge = None;
        }
        let let_go = suppressed.is_none().then_some(ModelingTransaction::Edit {
            step_id: step,
            change: ModelingChange::Hole(HoleChange::SetAlong(as_placed)),
        });
        let message = suppressed.map_or_else(
            || HoleError::MissingAlong.to_string(),
            |name| {
                format!(
                    "The edge the pocket lines up with is on {name}, which is suppressed, so the pocket keeps the direction it was placed in."
                )
            },
        );
        self.warnings.push(StepWarning {
            step,
            message,
            accept: let_go.into_iter().collect(),
            pick_again: Some(HoleError::MissingAlong.into()),
            only_here: false,
        });
    }

    /// The name of a suppressed step that `name` or one of its parents comes from.
    fn suppressed_under(&self, name: &TopoName) -> Option<String> {
        let mut steps = name.names().map(|name| name.step);
        let step = steps.find(|step| self.suppressed.contains(step))?;
        Some(self.called.step(step))
    }

    /// Whether `hole` drilled with `drill` at `centers` would reach a body.
    fn drills_material(
        &self,
        step: Uuid,
        hole: &Hole,
        drill: Drill,
        frame: &ResolvedFrame,
        centers: &[Point2D],
        seat: Option<CylinderSeat>,
    ) -> bool {
        let direction = self.drill_direction(hole, drill, frame);
        let Ok(seated) = seat
            .map(|seat| self.reach_of(hole, &seat, direction).map(|r| (seat, r)))
            .transpose()
        else {
            return false;
        };
        let reach = seated.map_or_else(Reach::default, |(_, reach)| reach.own);
        let place = (frame, centers, reach.start);
        let Ok(bores) = self.bores(step, hole, place, direction) else {
            return false;
        };
        if check_sizes(hole, &bores, reach.top).is_err() {
            return false;
        }
        let bores = Bores {
            hole,
            tip: drill.tip,
            frame,
            centers,
            each: &bores,
            direction,
            reach,
        };
        let cuts = match seated {
            Some((seat, reach)) => self
                .seat_cuts(step, &bores, (&seat, reach), seat.seams()[0])
                .map(|(cuts, _)| cuts),
            None => bores.tool(step, None).map(|tool| {
                let tools = tool.map(|(tool, _)| tool).into_iter().collect();
                let solids = self.body.solids();
                let taken = Taken::Tools;
                vec![Cut {
                    solids,
                    tools,
                    taken,
                }]
            }),
        };
        cuts.is_ok_and(|cuts| {
            cuts.iter().any(|cut| {
                cut.solids
                    .iter()
                    .any(|solid| cut.tools.iter().any(|tool| overlaps(solid, tool)))
            })
        })
    }

    /// The way `drill` drills `hole` from the plane of `frame`.
    fn drill_direction(&self, hole: &Hole, drill: Drill, frame: &ResolvedFrame) -> Vector3<f64> {
        way(drill, frame, self.face_turned(hole, frame))
    }

    /// Whether the face `hole` sits on, directly or through its sketch, faces against `frame`.
    fn face_turned(&self, hole: &Hole, frame: &ResolvedFrame) -> bool {
        self.plane_under(hole)
            .is_some_and(|plane| plane_turned(&self.names, plane, frame))
    }

    /// The plane `hole` sits on, directly or through its sketch.
    pub(super) fn plane_under<'h>(&'h self, hole: &'h Hole) -> Option<&'h SketchPlane> {
        hole.points.as_ref().map_or(Some(&hole.plane), |points| {
            let output = self.sketch_outputs.get(&points.sketch)?;
            Some(&output.sketch.plane)
        })
    }

    /// Notes the picks of `hole` that `error` misses.
    fn lose_picks(&mut self, step: Uuid, hole: &Hole, error: HoleError) {
        match (error, &hole.points) {
            (HoleError::MissingEdge, _) => self.lose_references(step, hole),
            (HoleError::MissingPoint, Some(points)) => {
                for point in &points.points {
                    self.lose(step, ListPick::SketchItem(*point));
                }
            }
            _ => {}
        }
    }

    /// Notes the reference edges of `hole` that are gone.
    fn lose_references(&mut self, step: Uuid, hole: &Hole) {
        let Ok(frame) = self.resolve_sketch_plane(&hole.plane) else {
            return;
        };
        for reference in &hole.references {
            if edge_line(&self.names, &reference.edge, &frame) == Err(HoleError::MissingEdge) {
                self.lose(step, ListPick::Subshape(Box::new(reference.edge.clone())));
            }
        }
    }

    /// The plane and the centers of `hole` in it that are left, with the foot on each reference edge of its first center.
    fn hole_centers(&self, hole: &Hole) -> Result<Placed, HoleError> {
        if let Some(points) = &hole.points {
            let output = self
                .sketch_outputs
                .get(&points.sketch)
                .ok_or(HoleError::MissingSketch)?;
            let left: Vec<(Uuid, Point2D)> = points.left_in(&output.sketch).collect();
            let is_left = |id: &Uuid| left.iter().any(|(point, _)| point == id);
            let lost: Vec<Uuid> = (points.points.iter().copied())
                .filter(|id| !is_left(id))
                .collect();
            let (points, centers): (Vec<Uuid>, Vec<Point2D>) = left.into_iter().unzip();
            if centers.is_empty() {
                return Err(HoleError::MissingPoint);
            }
            return Ok(Placed {
                frame: output.frame.clone(),
                lost,
                centers,
                points,
                feet: Vec::new(),
                strayed: None,
                seat: None,
            });
        }
        if let Some(placed) = hole.on_cylinder() {
            let seat = CylinderSeat::resolve(&self.names, placed)?;
            return Ok(Placed {
                frame: seat.frame(),
                centers: vec![Point2D::new(0.0, 0.0)],
                points: Vec::new(),
                feet: Vec::new(),
                lost: Vec::new(),
                strayed: None,
                seat: Some(seat),
            });
        }
        let frame = self.resolve_sketch_plane(&hole.plane)?;
        let mut centers = hole.centers.clone();
        let followed = followed_center(&self.names, hole, &frame, self.steps);
        if let (Ok(Some(center)), Some(first)) = (&followed, centers.first_mut()) {
            *first = *center;
        }
        let feet = if let Some(first) = centers.first_mut() {
            let lines = hole
                .references
                .iter()
                .map(|reference| edge_line(&self.names, &reference.edge, &frame))
                .collect::<Result<Vec<_>, _>>()?;
            *first = settled_center(&self.names, &self.body, hole, &frame, *first, &lines)?;
            lines.iter().map(|line| line.foot(*first)).collect()
        } else {
            Vec::new()
        };
        self.check_found_face(hole, &frame, &centers)?;
        Ok(Placed {
            frame,
            centers,
            points: Vec::new(),
            feet,
            lost: Vec::new(),
            strayed: followed.err(),
            seat: None,
        })
    }

    /// The bore each of `centers` in the plane of `frame` drills along `direction`, the tip left out.
    /// The solid of one that ends on a curved face begins `start` along it.
    fn bores(
        &self,
        step: Uuid,
        hole: &Hole,
        (frame, centers, start): (&ResolvedFrame, &[Point2D], f64),
        direction: Vector3<f64>,
    ) -> Result<Vec<Bore>, HoleError> {
        let straight = |length: f64| vec![Bore::straight(length); centers.len()];
        let (on, normal, (behind, parallel)) = match &hole.extent {
            ExtrudeExtent::Blind { depth } => return Ok(straight(*depth)),
            ExtrudeExtent::ThroughAll => {
                let reach = self.body_reach(frame).ok_or(HoleError::Kernel)?;
                let mut bores = straight(reach);
                if hole.drills_both_ways() {
                    for bore in &mut bores {
                        bore.behind = reach;
                    }
                }
                return Ok(bores);
            }
            ExtrudeExtent::UpToFace(reference) => {
                let face = self
                    .end_face(reference)
                    .map_err(|_| HoleError::MissingEndFace)?;
                let Some((on, normal)) = face.plane() else {
                    if face.is_in_pieces() {
                        return Err(HoleError::MissingEndFace);
                    }
                    let reach = self.body_reach(frame).ok_or(HoleError::Kernel)?;
                    let end = face.shape();
                    return (0..)
                        .zip(centers)
                        .map(|(index, center)| {
                            let top = point3(&frame.lift(*center)) + direction * start;
                            let mouth = if hole.is_pocket() {
                                pocket::outline(hole, frame, *center)
                            } else {
                                disc(top, direction, hole.diameter() / 2.0)
                            }
                            .ok_or(HoleError::Kernel)?;
                            let walls = |prism: &Shape| {
                                if hole.is_pocket() {
                                    let of = (step, index, hole, prism);
                                    pocket::wall_names(of, frame, *center, direction)
                                } else {
                                    round_wall_names(step, index, prism)
                                }
                            };
                            let bore =
                                self.bore_to(step, index, &mouth, walls, direction * reach, &end)?;
                            Ok(Bore {
                                length: start + bore.length,
                                ..bore
                            })
                        })
                        .collect();
                };
                let errors = (HoleError::EndFaceBehind, HoleError::EndFaceParallel);
                (on, normal, errors)
            }
            ExtrudeExtent::UpToDatum(id) => {
                let datum = self
                    .datum_frames
                    .get(id)
                    .ok_or(HoleError::MissingEndDatum)?;
                let errors = (HoleError::EndPlaneBehind, HoleError::EndPlaneParallel);
                (datum.origin, datum.normal, errors)
            }
            ExtrudeExtent::Symmetric { .. }
            | ExtrudeExtent::TwoSides { .. }
            | ExtrudeExtent::UpToNext
            | ExtrudeExtent::UpToNextBackward => return Err(HoleError::DrillExtent),
        };
        let toward = direction.dot(&normal);
        if toward.abs() < 1e-9 {
            return Err(parallel);
        }
        centers
            .iter()
            .map(|center| {
                let length = (on - point3(&frame.lift(*center))).dot(&normal) / toward;
                if length > 1e-9 {
                    Ok(Bore::straight(length))
                } else {
                    Err(behind)
                }
            })
            .collect()
    }

    /// The bore from its `mouth` along `reach` up to the curved face `end`, and to the faces that one
    /// runs smoothly into where its border crosses the bore. One that has drilled through nothing by
    /// then goes on to where it meets them again. `walls` names the sides of its prism.
    fn bore_to(
        &self,
        step: Uuid,
        center: u32,
        mouth: &Face,
        walls: impl Fn(&Shape) -> NameRegistry,
        reach: Vector3<f64>,
        end: &Shape,
    ) -> Result<Bore, HoleError> {
        let section = hole_section::BORE;
        let floor = TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::HoleFloor { center, section },
            parents: vec![],
        };
        let extruded =
            |reach: Vector3<f64>| mouth.extrude_op(&geom::Vector::new(reach.x, reach.y, reach.z));
        let op = extruded(reach);
        let prism = op.shape().map_err(|_| HoleError::Kernel)?;
        let walls = walls(&prism);
        let up_to = |end: &Shape| match cut_at(&op, walls.clone(), end, Some(&self.body), &floor) {
            Ok(Meeting::Lands(landed)) => Ok(Some(landed)),
            Ok(Meeting::Partly | Meeting::Not) => Ok(None),
            Err(_) => Err(HoleError::Kernel),
        };
        let landed = match up_to(end)? {
            None => match self.joined_smoothly(end, &prism) {
                Some(joined) => up_to(&joined)?,
                None => None,
            },
            landed => landed,
        };
        let Some((solid, names)) = landed else {
            return Err(if shares_area(end, &prism) {
                HoleError::MissesEndFace
            } else if extruded(-reach)
                .shape()
                .is_ok_and(|behind| shares_area(end, &behind))
            {
                HoleError::EndFaceBehind
            } else {
                HoleError::NeverMeetsEndFace
            });
        };
        let mouth = Shape::from_face(mouth);
        let length = solid
            .faces()
            .map(|face| Shape::from_face(&face))
            .filter(|face| {
                names
                    .name_of(face)
                    .is_some_and(|name| name.untwined() == floor)
            })
            .filter_map(|face| Some(mouth.distance(&face)?.value))
            .reduce(f64::min)
            .ok_or(HoleError::Kernel)?;
        Ok(Bore {
            length,
            behind: 0.0,
            landed: Some((solid, names)),
        })
    }

    /// The body's face `end` with the faces it runs smoothly into inside `prism`, `None` when it
    /// runs into none there.
    fn joined_smoothly(&self, end: &Shape, prism: &Shape) -> Option<Shape> {
        let mut borders: Vec<Shape> = self
            .body
            .smooth_edges()
            .into_iter()
            .filter(|edge| touches(prism, edge))
            .collect();
        let faces: Vec<Shape> = self.body.faces().map(|f| Shape::from_face(&f)).collect();
        let borders_on = |face: &Shape, edge: &Shape| {
            face.edges().any(|own| Shape::from_edge(&own).is_same(edge))
        };
        let mut joined = vec![end.clone()];
        while let Some(crossed) = borders
            .iter()
            .position(|edge| joined.iter().any(|face| borders_on(face, edge)))
        {
            let edge = borders.swap_remove(crossed);
            for face in &faces {
                if borders_on(face, &edge) && !joined.iter().any(|j| j.is_same(face)) {
                    joined.push(face.clone());
                }
            }
        }
        if joined.len() == 1 {
            return None;
        }
        let mut all = Compound::builder();
        for face in &joined {
            all.add(face);
        }
        Some(all.build())
    }

    /// Records the handles of the previewed hole, on the hole at `center`, whose recess counts
    /// from `recess` along `direction`.
    fn preview_hole(
        &mut self,
        step: Uuid,
        hole: &Hole,
        frame: &ResolvedFrame,
        (center, recess): (Point2D, f64),
        direction: Vector3<f64>,
        feet: &[Point2D],
    ) {
        if self.preview_step != Some(step) {
            return;
        }
        let top = point3(&frame.lift(center));
        let coordinates = |p: Point3<f64>| [p.x, p.y, p.z];
        let vector = |v: Vector3<f64>| [v.x, v.y, v.z];
        let across = |at: Point3<f64>| HandleAnchor::Arrow {
            origin: coordinates(at),
            direction: vector(Self::width_direction(hole, frame)),
        };
        let down = |from: Point3<f64>| HandleAnchor::Arrow {
            origin: coordinates(from),
            direction: vector(direction),
        };
        let mouth = top + direction * recess;
        let shoulder = (hole.recess_depth() + recess).max(0.0);
        self.preview.handle = Some(across(top + direction * shoulder));
        let mut handles = vec![(Number::HoleDepth, down(top))];
        match hole.kind {
            HoleKind::Simple { .. } => {}
            HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {
                handles.extend(Self::pocket_handles(hole, frame, center));
            }
            HoleKind::Counterbore { .. } => {
                handles.push((Number::CounterboreDiameter, across(mouth)));
                handles.push((Number::CounterboreDepth, down(mouth)));
            }
            HoleKind::Countersink { .. } => {
                handles.push((Number::CountersinkDiameter, across(mouth)));
            }
        }
        for (number, foot) in [Number::FromEdge1, Number::FromEdge2].into_iter().zip(feet) {
            let foot_at = point3(&frame.lift(*foot));
            if let Some(toward) = (top - foot_at).try_normalize(1e-9) {
                handles.push((
                    number,
                    HandleAnchor::Arrow {
                        origin: coordinates(foot_at),
                        direction: vector(toward),
                    },
                ));
            }
        }
        self.preview.number_handles = handles;
    }

    /// Adds the handles of the numbers that hold the previewed hole at `seat`.
    fn preview_seat(&mut self, step: Uuid, seat: &CylinderSeat) {
        if self.preview_step != Some(step) {
            return;
        }
        self.preview.number_handles.extend([
            (
                Number::FromEnd,
                HandleAnchor::Arrow {
                    origin: seat.end_point().into(),
                    direction: seat.into.into(),
                },
            ),
            (
                Number::Around,
                HandleAnchor::Arc {
                    origin: seat.center.into(),
                    axis: seat.axis.into(),
                    from: (seat.center + seat.zero * seat.radius).into(),
                    both_ways: false,
                    range: [-360.0, 360.0],
                },
            ),
        ]);
    }
}

/// Whether part of `face` lies in `solid`, more than along a line.
fn shares_area(face: &Shape, solid: &Shape) -> bool {
    face.intersect_op(solid)
        .shape()
        .ok()
        .and_then(|common| common.area())
        .is_some_and(|area| area > 1e-9)
}

/// Where a hole drills: its plane, its centers, the sketch points they lie on, the feet of its
/// reference edges, the sketch points that are gone, why it lost the round edge it follows and the
/// place on a cylinder it has.
struct Placed {
    frame: ResolvedFrame,
    centers: Vec<Point2D>,
    points: Vec<Uuid>,
    feet: Vec<Point2D>,
    lost: Vec<Uuid>,
    strayed: Option<HoleError>,
    seat: Option<CylinderSeat>,
}

/// The bore of one hole, without its tip.
#[derive(Clone)]
struct Bore {
    /// How far it drills before its end, to the nearest point of a curved one.
    length: f64,
    /// How far it drills the other way too, as far as `length` or not at all.
    behind: f64,
    /// Its solid with its face names when it ends on a curved face.
    landed: Option<(Shape, NameRegistry)>,
}

impl Bore {
    /// A bore that ends flat after `length`.
    const fn straight(length: f64) -> Self {
        Self {
            length,
            behind: 0.0,
            landed: None,
        }
    }
}

/// Names the round wall of the `prism` a hole at `center` drills.
fn round_wall_names(step: Uuid, center: u32, prism: &Shape) -> NameRegistry {
    let section = hole_section::BORE;
    let mut names = NameRegistry::default();
    for wall in prism.faces() {
        if wall.surface().as_plane().is_none() {
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::HoleWall { center, section },
                    parents: vec![],
                },
                Shape::from_face(&wall),
            );
        }
    }
    names
}

/// A round face of `radius` around `center`, across `axis`.
fn disc(center: Point3<f64>, axis: Vector3<f64>, radius: f64) -> Option<Face> {
    let axis = kernel_direction(&axis).ok()?;
    let rim = Edge::circle(&kernel_point(&center), &axis, radius).ok()?;
    Face::from_wires(&Wire::new(&[&rim as &dyn AddableToWire]).ok()?, &[]).ok()
}

/// Checks the sizes of `hole`, whose holes drill `bores` and whose recess counts
/// from `top`.
fn check_sizes(hole: &Hole, bores: &[Bore], top: f64) -> Result<(), HoleError> {
    if let ExtrudeExtent::Blind { depth } = hole.extent {
        if depth <= 1e-12 {
            return Err(HoleError::Depth);
        }
    }
    let shortest = (hole.extent != ExtrudeExtent::ThroughAll).then(|| {
        bores
            .iter()
            .map(|bore| bore.length)
            .fold(f64::INFINITY, f64::min)
    });
    let too_deep = shortest.is_some_and(|shortest| hole.recess_depth() + top >= shortest);
    match hole.kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } => {}
        HoleKind::DShaft { diameter, flat, .. } => {
            if flat <= 1e-9 || flat >= diameter - 1e-9 {
                return Err(HoleError::FlatOutside);
            }
        }
        HoleKind::Counterbore {
            diameter,
            bore_diameter,
            ..
        } => {
            if bore_diameter <= diameter {
                return Err(HoleError::BoreTooNarrow);
            }
            if too_deep {
                return Err(HoleError::BoreTooDeep);
            }
        }
        HoleKind::Countersink {
            diameter,
            sink_diameter,
            ..
        } => {
            if sink_diameter <= diameter {
                return Err(HoleError::SinkTooNarrow);
            }
            if too_deep {
                return Err(HoleError::SinkTooDeep);
            }
        }
    }
    Ok(())
}

/// How far off a wall of a hole may be, as a share of its widest radius.
const NEAR: f64 = 5e-3;

/// Everything the tool of a hole step is made from.
struct Bores<'a> {
    hole: &'a Hole,
    tip: HoleTip,
    frame: &'a ResolvedFrame,
    centers: &'a [Point2D],
    /// What the hole at each of `centers` drills.
    each: &'a [Bore],
    direction: Vector3<f64>,
    reach: Reach,
}

impl Bores<'_> {
    /// The fused solid of every hole with its face names, the seam of its walls toward `seam` or, without one,
    /// where the kernel puts it.
    fn tool(
        &self,
        step: Uuid,
        seam: Option<Vector3<f64>>,
    ) -> Result<Option<(Shape, NameRegistry)>, OperationError> {
        let mut names = NameRegistry::default();
        let mut tool: Option<Shape> = None;
        for ((index, center), bore) in (0..).zip(self.centers).zip(self.each) {
            let solids = self.solids(step, index, *center, bore, seam)?;
            for (section, (solid, solid_names)) in solids.into_iter().enumerate() {
                // Holes saved without a drill leave the walls of bores that overlap without a name,
                // and a later step that picked one there finds it only so.
                let nameless = bore.behind > 0.0 && section == 0 && !self.hole.is_pocket();
                tool = Some(match tool {
                    None => {
                        names.merge(solid_names);
                        solid
                    }
                    Some(acc) => {
                        let op = acc.fuse_op(&solid);
                        let fused = op.shape()?;
                        names.merge(solid_names);
                        if !nameless {
                            names.apply_history(&op, &fused);
                        }
                        fused
                    }
                });
            }
        }
        Ok(tool.map(|tool| (tool, names)))
    }

    /// The solid with its face names of `bore` when it ends on a curved face, before a hollow stops it.
    fn landed<'b>(&self, bore: &'b Bore) -> Option<&'b (Shape, NameRegistry)> {
        let stop = self.reach.stop.unwrap_or(f64::INFINITY);
        bore.landed.as_ref().filter(|_| bore.length <= stop)
    }

    /// The solids of the hole at `center` that drills `bore`, each with its face names.
    fn solids(
        &self,
        step: Uuid,
        index: u32,
        center: Point2D,
        bore: &Bore,
        seam: Option<Vector3<f64>>,
    ) -> Result<Vec<(Shape, NameRegistry)>, OperationError> {
        let (hole, frame, direction) = (self.hole, self.frame, self.direction);
        let landed = self.landed(bore);
        if hole.is_pocket() {
            if let Some(landed) = landed {
                return Ok(vec![landed.clone()]);
            }
            let from = ResolvedFrame {
                origin: frame.origin - direction * bore.behind,
                ..frame.clone()
            };
            let length = bore.behind + bore.length;
            let solid = pocket::solid(hole, &from, center, direction, length)?;
            let names = pocket::names(step, index, hole, &solid, &from, center, direction);
            return Ok(vec![(solid, names)]);
        }
        let top = point3(&frame.lift(center));
        let mouth = top + direction * self.reach.start;
        tool_sections(hole, self.tip, bore, self.reach)
            .into_iter()
            .map(|section| {
                if let Some(landed) = landed.filter(|_| section.name == hole_section::BORE) {
                    return Ok(landed.clone());
                }
                // Along the normal as holes saved without a drill have it, so that the pieces a body
                // leaves of a wall keep their numbers.
                let along = if bore.behind > 0.0 && section.name == hole_section::BORE {
                    frame.normal
                } else {
                    direction
                };
                let solid = section.solid(top, along, seam)?;
                let names = section_names(step, index, section.name, &solid, mouth, direction);
                Ok((solid, names))
            })
            .collect()
    }

    /// The radius at the widest place of the tool.
    fn widest(&self) -> f64 {
        self.each
            .iter()
            .flat_map(|bore| tool_sections(self.hole, self.tip, bore, self.reach))
            .map(|section| section.wide)
            .fold(0.0, f64::max)
    }

    /// Lines along every hole: through its bore and what widens it, close to its walls inside and
    /// outside, all off the planes its walls and those of the body are likely to share.
    fn lines(&self) -> Vec<Line> {
        let bore = self.hole.diameter() / 2.0;
        let (widest, recess) = (self.widest(), self.hole.widest() / 2.0);
        // Shares of the ring between bore and recess, never on a wall however narrow it is.
        let between = |share: f64| (recess - bore).mul_add(share, bore);
        let mut rings = vec![(bore * 0.7, 0.2), (widest * 1.05, 0.65)];
        if recess > bore {
            rings.extend([
                (between(0.5).min(bore * 1.05), 0.9),
                (between(0.7), 0.35),
                (between(0.95), 1.1),
            ]);
        }
        let sides = if recess > bore {
            between(0.95)
        } else {
            bore * 0.95
        };
        let mut asides = vec![(bore * 0.05, 0.5)];
        for (aside, turn) in rings {
            asides.extend([0.0, 0.5, 1.0, 1.5_f64].map(|by| (aside, by.mul_add(PI, turn))));
        }
        // Where the hole meets a round face lowest.
        asides.extend([0.5, 1.5].map(|by| (sides, by * PI)));
        self.centers
            .iter()
            .flat_map(|center| {
                let top = point3(&self.frame.lift(*center));
                asides.iter().map(move |(aside, turn)| {
                    let (sin, cos) = math::sin_cos(*turn);
                    let off = self.frame.x_axis * cos + self.frame.y_axis * sin;
                    line_at(top + off * *aside, self.direction)
                })
            })
            .collect()
    }

    /// What the holes take of each of `lines` along them, `None` when one ends on a curved face.
    fn taken(&self, lines: &[Line]) -> Option<Vec<Vec<[f64; 2]>>> {
        if self.each.iter().any(|bore| self.landed(bore).is_some()) {
            return None;
        }
        let sections: Vec<(Point3<f64>, Vec<Section>)> = self
            .centers
            .iter()
            .zip(self.each)
            .map(|(center, bore)| {
                let top = point3(&self.frame.lift(*center));
                (top, tool_sections(self.hole, self.tip, bore, self.reach))
            })
            .collect();
        let taken = lines.iter().map(|line| {
            let at = Point3::from(line.point);
            sections
                .iter()
                .flat_map(|(top, sections)| {
                    let aside = (at - top).norm();
                    sections.iter().filter_map(move |s| s.span(aside))
                })
                .collect()
        });
        Some(taken.collect())
    }
}

/// Names the round walls of one section of the hole at `center` and its flat faces below `mouth`.
fn section_names(
    step: Uuid,
    center: u32,
    section: u8,
    solid: &Shape,
    mouth: Point3<f64>,
    direction: Vector3<f64>,
) -> NameRegistry {
    let mut names = NameRegistry::default();
    for face in solid.faces() {
        let tag = if face.surface().as_plane().is_none() {
            NameTag::HoleWall { center, section }
        } else if face
            .centroid()
            .is_some_and(|c| (point3(&c) - mouth).dot(&direction) > 1e-9)
        {
            NameTag::HoleFloor { center, section }
        } else {
            continue;
        };
        names.insert(
            TopoName {
                step,
                kind: SubshapeKind::Face,
                tag,
                parents: vec![],
            },
            Shape::from_face(&face),
        );
    }
    names
}

/// A cylinder or cone of a hole's tool, along its drilling direction from the point it is placed on.
#[derive(Debug, Clone, Copy)]
struct Section {
    name: u8,
    from: f64,
    height: f64,
    /// The radius at `from`.
    wide: f64,
    /// The radius at the other end, `wide` for a cylinder.
    narrow: f64,
}

impl Section {
    const fn cylinder(name: u8, from: f64, to: f64, radius: f64) -> Self {
        Self {
            name,
            from,
            height: to - from,
            wide: radius,
            narrow: radius,
        }
    }

    /// The part of the section on a line along the hole `aside` of its middle.
    fn span(&self, aside: f64) -> Option<[f64; 2]> {
        let height = if aside <= self.narrow {
            self.height
        } else if aside < self.wide {
            self.height * (self.wide - aside) / (self.wide - self.narrow)
        } else {
            return None;
        };
        Some([self.from, self.from + height])
    }

    fn solid(
        &self,
        top: Point3<f64>,
        direction: Vector3<f64>,
        seam: Option<Vector3<f64>>,
    ) -> Result<Shape, OperationError> {
        let axis =
            kernel_direction(&direction).expect("a resolved frame's normal is a unit vector");
        let base = kernel_point(&(top + direction * self.from));
        let across = seam.and_then(|seam| kernel_direction(&seam).ok());
        let at = across
            .and_then(|across| geom::PlaneAxis::with_x(&base, &axis, &across).ok())
            .unwrap_or_else(|| geom::PlaneAxis::new(&base, &axis));
        #[allow(clippy::float_cmp)]
        if self.wide == self.narrow {
            Shape::cylinder(&at, self.wide, self.height)
        } else {
            Shape::cone(&at, self.wide, self.narrow, self.height)
        }
    }
}

/// The sections of one hole that drills `bore` over its `reach`, the bore first, without those
/// that end before the hole starts.
fn tool_sections(hole: &Hole, tip: HoleTip, bore: &Bore, reach: Reach) -> Vec<Section> {
    let length = bore.length;
    let Reach {
        start,
        top,
        flares,
        stop,
    } = reach;
    let radius = hole.diameter() / 2.0;
    let stop = stop.unwrap_or(f64::INFINITY);
    let mut sections = vec![Section::cylinder(
        hole_section::BORE,
        start - bore.behind,
        length.min(stop),
        radius,
    )];
    let height = tip_height(hole, tip);
    if height > 1e-9 && stop - length > 1e-9 {
        let cut = height.min(stop - length);
        let skipped = (start - length).max(0.0);
        sections.push(Section {
            name: hole_section::TIP,
            from: length + skipped,
            height: cut - skipped,
            wide: radius * (1.0 - skipped / height),
            narrow: radius * (1.0 - cut / height),
        });
    }
    match hole.kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => sections.push(Section::cylinder(
            hole_section::COUNTER,
            start,
            (top + bore_depth).min(stop),
            bore_diameter / 2.0,
        )),
        HoleKind::Countersink {
            sink_diameter,
            angle,
            ..
        } => {
            let slope = (angle / 2.0).tan();
            let from = if flares { start } else { start.max(top) };
            let to = (top + hole.recess_depth()).min(length).min(stop);
            let sink = sink_diameter / 2.0;
            if to - from > 1e-9 {
                sections.push(Section {
                    name: hole_section::COUNTER,
                    from,
                    height: to - from,
                    wide: slope.mul_add(top - from, sink),
                    narrow: slope.mul_add(top - to, sink),
                });
            }
            if from > start {
                sections.push(Section::cylinder(hole_section::COUNTER, start, from, sink));
            }
        }
    }
    sections.retain(|section| section.height > 0.0);
    sections
}

/// The straight `edge` as a line across the plane of `frame`.
///
/// # Errors
///
/// The edge is gone, curved or runs straight into the plane.
pub fn edge_line(
    names: &NameRegistry,
    edge: &TopoRef,
    frame: &ResolvedFrame,
) -> Result<EdgeLine, HoleError> {
    let edge = names
        .resolve_nearest(edge)
        .and_then(Shape::as_edge)
        .ok_or(HoleError::MissingEdge)?;
    if !edge.is_line() {
        return Err(HoleError::CurvedEdge);
    }
    let (start, end) = edge.endpoints().ok_or(HoleError::MissingEdge)?;
    let flat = |p: geom::Point| {
        let p = frame.project(point3(&p));
        Vector2::new(p.x, p.y)
    };
    let on = flat(start.point());
    let along = (flat(end.point()) - on)
        .try_normalize(1e-9)
        .ok_or(HoleError::EdgeIntoFace)?;
    Ok(EdgeLine { on, along })
}

/// Where the first center of `hole`, placed `at` in the plane of `frame`, drills into `body`: held by its reference edges,
/// the straight `lines`, on the side of each that `at` lies on.
///
/// Where an edge has since moved past `at` and the hole meets nothing of the body there, it drills on the sides it had
/// when the edges were picked, as long as it meets the body there.
///
/// # Errors
///
/// Two parallel edges hold no single center.
pub fn settled_center(
    names: &NameRegistry,
    body: &Shape,
    hole: &Hole,
    frame: &ResolvedFrame,
    at: Point2D,
    lines: &[EdgeLine],
) -> Result<Point2D, HoleError> {
    let center = held_center(at, &hole.references, lines)?;
    // Where `at` lay beside each edge when it was picked, seen from where the edge is now.
    let placed: Vec<Point2D> = (hole.references.iter().zip(lines))
        .map(|(reference, line)| {
            let was = frame.project(reference.edge.fingerprint.centroid.into());
            Point2D::new(at.x + line.on.x - was.x, at.y + line.on.y - was.y)
        })
        .collect();
    let passed = |(line, placed): (&EdgeLine, &Point2D)| line.is_left(at) != line.is_left(*placed);
    if !lines.iter().zip(&placed).any(passed) || meets_body(names, body, hole, frame, center) {
        return Ok(center);
    }
    let before = held_beside(at, &hole.references, lines, &placed)?;
    Ok(if meets_body(names, body, hole, frame, before) {
        before
    } else {
        center
    })
}

/// Whether `hole` at `center` in the plane of `frame` drills into `body` or has drilled there already.
fn meets_body(
    names: &NameRegistry,
    body: &Shape,
    hole: &Hole,
    frame: &ResolvedFrame,
    center: Point2D,
) -> bool {
    let (Some(drill), Some((low, high))) = (hole.drill, body.enclosing_box()) else {
        return true;
    };
    let way = way(drill, frame, plane_turned(names, &hole.plane, frame));
    let top = point3(&frame.lift(center));
    let length = if let ExtrudeExtent::Blind { depth } = hole.extent {
        depth + tip_height(hole, drill.tip)
    } else {
        // To the far side of the body.
        let far = |i: usize| if way[i] > 0.0 { high[i] } else { low[i] };
        (Point3::new(far(0), far(1), far(2)) - top).dot(&way)
    };
    if length <= 0.0 {
        return false;
    }
    let Ok(axis) = Edge::line(&kernel_point(&top), &kernel_point(&(top + way * length))) else {
        return true;
    };
    // The corners of a hexagon reach further than its flats.
    let radius = if hole.is_pocket() {
        hole.widest() / 3.0f64.sqrt()
    } else {
        hole.widest() / 2.0
    };
    let axis = Shape::from_edge(&axis);
    // Solid by solid, as the kernel finds what lies inside a solid but not inside a compound of them.
    body.solids().iter().any(|solid| {
        let gap = solid.distance(&axis);
        gap.is_none_or(|gap| gap.value < radius + 1e-5)
    })
}

/// The way `drill` drills from the plane of `frame`, on a face `turned` against it or not.
fn way(drill: Drill, frame: &ResolvedFrame, turned: bool) -> Vector3<f64> {
    if (drill.oriented && turned) == drill.flipped {
        -frame.normal
    } else {
        frame.normal
    }
}

/// Whether the face `plane` lies on faces against `frame`.
pub fn plane_turned(names: &NameRegistry, plane: &SketchPlane, frame: &ResolvedFrame) -> bool {
    let SketchPlane::Face { reference, .. } = plane.base() else {
        return false;
    };
    outward(names, reference, &frame.origin).is_some_and(|normal| normal.dot(&frame.normal) < 0.0)
}

/// The direction out of the material at `at` on `face`.
pub fn outward(names: &NameRegistry, face: &TopoRef, at: &Point3<f64>) -> Option<Vector3<f64>> {
    let face = names.resolve_nearest(face)?.as_face()?;
    let (x, y, z) = face.normal_at(&kernel_point(at))?.get_components();
    Some(Vector3::new(x, y, z))
}

/// The sketch points of the hole among `steps` that `name` or one of its parents is a wall or floor of.
pub fn drilled_points<'s>(name: &TopoName, steps: &'s [Step]) -> Option<&'s SketchPoints> {
    let mut left = vec![name];
    while let Some(name) = left.pop() {
        if !matches!(
            name.tag,
            NameTag::HoleWall { .. } | NameTag::HoleFloor { .. }
        ) {
            left.extend(name.parents.iter().rev());
            continue;
        }
        let step = steps.iter().find(|step| step.id == name.step);
        if let Some(ModelingOperation::Hole(hole)) = step.map(|step| &step.operation) {
            if hole.points.is_some() {
                return hole.points.as_ref();
            }
        }
    }
    None
}

/// Where the round edge `hole` follows puts its center in the plane of `frame`, `None` when it follows none.
///
/// # Errors
///
/// The edge is gone, not round, or on a hole of `steps` at sketch points.
pub fn followed_center(
    names: &NameRegistry,
    hole: &Hole,
    frame: &ResolvedFrame,
    steps: &[Step],
) -> Result<Option<Point2D>, HoleError> {
    hole.followed_among(steps)?
        .map(|round| round_center(names, round, frame))
        .transpose()
}

/// Where the axis of the round `edge`, whole or cut into arcs, meets the plane of `frame`.
///
/// # Errors
///
/// It is gone, not round or its axis runs along the plane.
fn round_center(
    names: &NameRegistry,
    edge: &TopoRef,
    frame: &ResolvedFrame,
) -> Result<Point2D, HoleError> {
    let mut pieces = names.resolve_all(edge);
    if pieces.is_empty() {
        let live = names.resolve_or_twins(&edge.name);
        pieces.extend(live.iter().map(|live| &live.shape));
    }
    let mut centers = pieces.iter().map(|piece| axis_foot(piece, frame));
    let first = centers.next().ok_or(HoleError::MissingRound)??;
    let one_circle = |center| matches!(center, Ok(c) if first.distance(c) < SAME_CENTER);
    if centers.all(one_circle) || matches!(edge.selector, RefSelector::Near(_)) {
        Ok(first)
    } else {
        Err(HoleError::MissingRound)
    }
}

/// Where the axis of the round edge `piece` meets the plane of `frame`.
fn axis_foot(piece: &Shape, frame: &ResolvedFrame) -> Result<Point2D, HoleError> {
    let axis = piece
        .as_edge()
        .and_then(|edge| edge.circle_axis())
        .ok_or(HoleError::NotRound)?;
    let (x, y, z) = axis.direction().get_components();
    let (on, along) = (point3(&axis.location()), Vector3::new(x, y, z));
    let toward = along.dot(&frame.normal);
    if toward.abs() < 1e-9 {
        return Err(HoleError::NotRound);
    }
    let reach = (frame.origin - on).dot(&frame.normal) / toward;
    Ok(frame.project(on + along * reach))
}
