use super::extrude::{cut_at, Meeting};
use super::{
    body_is_empty, kernel_direction, kernel_point, overlaps, point3, touches, CutError, WalkState,
};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::{
    held_center, Drill, EdgeLine, Hole, HoleChange, HoleKind, HoleTip, SketchPoints,
};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchPlane};
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::{ModelingTransaction, Step, StepWarning};
use crate::step_error::{HoleError, ListPick};
use crate::topo::name::{hole_section, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector2, Vector3};
use occara::geom;
use occara::shape::{AddableToWire, Compound, Edge, Face, OperationError, Shape, Wire};
use uuid::Uuid;

impl WalkState<'_> {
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
        } = match self.hole_centers(hole) {
            Ok(placed) => placed,
            Err(e) => {
                self.lose_picks(step, hole, e);
                self.fail_hole(step, hole, e);
                return;
            }
        };
        self.warn_of_lost_centers(step, hole, lost, strayed);
        if !points.is_empty() {
            self.hole_points.insert(step, points);
        }
        let direction = self.drill_direction(hole, drill, &frame);
        let bores = match self.bores(step, hole, &frame, &centers, direction) {
            Ok(bores) => bores,
            Err(e) => {
                self.fail(step, e);
                return;
            }
        };
        if let Some(first) = centers.first() {
            self.preview_hole(step, hole, &frame, *first, direction, &feet);
        }
        if let Err(e) = check_sizes(hole, &bores) {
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
        }));
        let Ok(tool_and_names) =
            hole_tool(step, hole, drill.tip, &frame, &centers, &bores, direction)
        else {
            self.fail(step, HoleError::Kernel);
            return;
        };
        let Some((tool, names)) = tool_and_names else {
            return;
        };
        let body = self.body.clone();
        let before = self.volume_of(&body);
        match self.subtract_from_body(step, std::slice::from_ref(&tool), names, None) {
            Ok(()) => {}
            Err(CutError::RemovesAll) => return self.fail(step, HoleError::RemovesBody),
            Err(CutError::Kernel) => return self.fail(step, HoleError::Kernel),
        }
        let body = self.body.clone();
        if before - self.volume_of(&body) > self.volume_of(&tool) * 1e-6 {
            return;
        }
        let flipped = Drill {
            flipped: !drill.flipped,
            ..drill
        };
        let through_all = Hole {
            extent: ExtrudeExtent::ThroughAll,
            ..hole.clone()
        };
        let message = if self.drills_material(step, hole, flipped, &frame, &centers) {
            "This hole removes nothing. Press Flip to drill the other way."
        } else if hole.extent.ends_on_face_or_datum()
            && self.drills_material(step, &through_all, drill, &frame, &centers)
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
        });
    }

    /// The name of a suppressed step that `name` or one of its parents comes from.
    fn suppressed_under(&self, name: &TopoName) -> Option<&String> {
        self.suppressed.get(&name.step).or_else(|| {
            name.parents
                .iter()
                .find_map(|parent| self.suppressed_under(parent))
        })
    }

    /// Whether `hole` drilled with `drill` at `centers` would reach a body.
    fn drills_material(
        &self,
        step: Uuid,
        hole: &Hole,
        drill: Drill,
        frame: &ResolvedFrame,
        centers: &[Point2D],
    ) -> bool {
        let direction = self.drill_direction(hole, drill, frame);
        let Ok(bores) = self.bores(step, hole, frame, centers, direction) else {
            return false;
        };
        if check_sizes(hole, &bores).is_err() {
            return false;
        }
        let Ok(Some((tool, _))) =
            hole_tool(step, hole, drill.tip, frame, centers, &bores, direction)
        else {
            return false;
        };
        self.body
            .solids()
            .iter()
            .any(|solid| overlaps(solid, &tool))
    }

    /// The way `drill` drills `hole` from the plane of `frame`.
    fn drill_direction(&self, hole: &Hole, drill: Drill, frame: &ResolvedFrame) -> Vector3<f64> {
        let normal = if drill.oriented && self.face_turned(hole, frame) {
            -frame.normal
        } else {
            frame.normal
        };
        if drill.flipped {
            normal
        } else {
            -normal
        }
    }

    /// Whether the face `hole` sits on, directly or through its sketch, faces against `frame`.
    fn face_turned(&self, hole: &Hole, frame: &ResolvedFrame) -> bool {
        let plane = match &hole.points {
            Some(points) => match self.sketch_outputs.get(&points.sketch) {
                Some(output) => &output.sketch.plane,
                None => return false,
            },
            None => &hole.plane,
        };
        plane_turned(&self.names, plane, frame)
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
            let mut centers: Vec<Point2D> = Vec::new();
            let mut left: Vec<Uuid> = Vec::new();
            let mut lost: Vec<Uuid> = Vec::new();
            for id in &points.points {
                match output.sketch.points.iter().find(|(point, _)| point == id) {
                    Some((_, p)) => {
                        left.push(*id);
                        centers.push(p.pos);
                    }
                    None => lost.push(*id),
                }
            }
            if centers.is_empty() {
                return Err(HoleError::MissingPoint);
            }
            return Ok(Placed {
                frame: output.frame.clone(),
                lost,
                centers,
                points: left,
                feet: Vec::new(),
                strayed: None,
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
            *first = held_center(*first, &hole.references, &lines)?;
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
        })
    }

    /// The bore each of `centers` drills along `direction`, the tip left out.
    fn bores(
        &self,
        step: Uuid,
        hole: &Hole,
        frame: &ResolvedFrame,
        centers: &[Point2D],
        direction: Vector3<f64>,
    ) -> Result<Vec<Bore>, HoleError> {
        let straight = |length: f64| vec![Bore::straight(length); centers.len()];
        let (on, normal, (behind, parallel)) = match &hole.extent {
            ExtrudeExtent::Blind { depth } => return Ok(straight(*depth)),
            ExtrudeExtent::ThroughAll => {
                let reach = self.body_reach(frame).ok_or(HoleError::Kernel)?;
                return Ok(straight(reach));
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
                            let top = point3(&frame.lift(*center));
                            let radius = hole.diameter() / 2.0;
                            self.bore_to(step, index, (top, radius), direction * reach, &end)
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

    /// The bore of `radius` from `top` along `reach` up to the curved face `end`, and to the faces
    /// that one runs smoothly into where its border crosses the bore. One that has drilled through
    /// nothing by then goes on to where it meets them again.
    fn bore_to(
        &self,
        step: Uuid,
        center: u32,
        (top, radius): (Point3<f64>, f64),
        reach: Vector3<f64>,
        end: &Shape,
    ) -> Result<Bore, HoleError> {
        let name = |tag: NameTag| TopoName {
            step,
            kind: SubshapeKind::Face,
            tag,
            parents: vec![],
        };
        let section = hole_section::BORE;
        let floor = name(NameTag::HoleFloor { center, section });
        let mouth = disc(top, reach, radius).ok_or(HoleError::Kernel)?;
        let extruded =
            |reach: Vector3<f64>| mouth.extrude_op(&geom::Vector::new(reach.x, reach.y, reach.z));
        let op = extruded(reach);
        let prism = op.shape().map_err(|_| HoleError::Kernel)?;
        let mut walls = NameRegistry::default();
        for wall in prism.faces() {
            if wall.surface().as_plane().is_none() {
                let wall = Shape::from_face(&wall);
                walls.insert(name(NameTag::HoleWall { center, section }), wall);
            }
        }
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
        let mouth = Shape::from_face(&mouth);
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

    /// Records the handles of the previewed hole, on the hole at `center`.
    fn preview_hole(
        &mut self,
        step: Uuid,
        hole: &Hole,
        frame: &ResolvedFrame,
        center: Point2D,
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
            direction: vector(frame.x_axis * 0.5),
        };
        let down = HandleAnchor::Arrow {
            origin: coordinates(top),
            direction: vector(direction),
        };
        let shoulder = hole.recess_depth().max(0.0);
        self.preview.handle = Some(across(top + direction * shoulder));
        let mut handles = vec![(Number::HoleDepth, down)];
        match hole.kind {
            HoleKind::Simple { .. } => {}
            HoleKind::Counterbore { .. } => {
                handles.push((Number::CounterboreDiameter, across(top)));
                handles.push((Number::CounterboreDepth, down));
            }
            HoleKind::Countersink { .. } => {
                handles.push((Number::CountersinkDiameter, across(top)));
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
/// reference edges, the sketch points that are gone and why it lost the round edge it follows.
struct Placed {
    frame: ResolvedFrame,
    centers: Vec<Point2D>,
    points: Vec<Uuid>,
    feet: Vec<Point2D>,
    lost: Vec<Uuid>,
    strayed: Option<HoleError>,
}

/// The bore of one hole, without its tip.
#[derive(Clone)]
struct Bore {
    /// How far it drills before its end, to the nearest point of a curved one.
    length: f64,
    /// Its solid with its face names when it ends on a curved face.
    landed: Option<(Shape, NameRegistry)>,
}

impl Bore {
    /// A bore that ends flat after `length`.
    const fn straight(length: f64) -> Self {
        Self {
            length,
            landed: None,
        }
    }
}

/// A round face of `radius` around `center`, across `axis`.
fn disc(center: Point3<f64>, axis: Vector3<f64>, radius: f64) -> Option<Face> {
    let axis = kernel_direction(&axis).ok()?;
    let rim = Edge::circle(&kernel_point(&center), &axis, radius).ok()?;
    Face::from_wires(&Wire::new(&[&rim as &dyn AddableToWire]).ok()?, &[]).ok()
}

/// Checks the sizes of `hole`, whose holes drill `bores`.
fn check_sizes(hole: &Hole, bores: &[Bore]) -> Result<(), HoleError> {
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
    let too_deep = shortest.is_some_and(|shortest| hole.recess_depth() >= shortest);
    match hole.kind {
        HoleKind::Simple { .. } => {}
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

/// The fused solid of every hole of `hole`, the one at each of `centers` drilling its bore, with its face names.
fn hole_tool(
    step: Uuid,
    hole: &Hole,
    tip: HoleTip,
    frame: &ResolvedFrame,
    centers: &[Point2D],
    bores: &[Bore],
    direction: Vector3<f64>,
) -> Result<Option<(Shape, NameRegistry)>, OperationError> {
    let mut names = NameRegistry::default();
    let mut tool: Option<Shape> = None;
    for ((index, center), bore) in (0..).zip(centers).zip(bores) {
        let top = point3(&frame.lift(*center));
        for (section, solid) in tool_sections(top, direction, hole, tip, bore.length)? {
            let (solid, solid_names) = match &bore.landed {
                Some(landed) if section == hole_section::BORE => landed.clone(),
                _ => {
                    let names = section_names(step, index, section, &solid, top, direction);
                    (solid, names)
                }
            };
            tool = Some(match tool {
                None => {
                    names.merge(solid_names);
                    solid
                }
                Some(acc) => {
                    let op = acc.fuse_op(&solid);
                    let fused = op.shape()?;
                    names.merge(solid_names);
                    names.apply_history(&op, &fused);
                    fused
                }
            });
        }
    }
    Ok(tool.map(|tool| (tool, names)))
}

/// Names the round walls of one section of the hole at `center` and its flat faces below `top`.
fn section_names(
    step: Uuid,
    center: u32,
    section: u8,
    solid: &Shape,
    top: Point3<f64>,
    direction: Vector3<f64>,
) -> NameRegistry {
    let mut names = NameRegistry::default();
    for face in solid.faces() {
        let tag = if face.surface().as_plane().is_none() {
            NameTag::HoleWall { center, section }
        } else if face
            .centroid()
            .is_some_and(|c| (point3(&c) - top).dot(&direction) > 1e-9)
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

/// Solid sections of one hole drilled from `top` along `direction`, the bore first.
fn tool_sections(
    top: Point3<f64>,
    direction: Vector3<f64>,
    hole: &Hole,
    tip: HoleTip,
    length: f64,
) -> Result<Vec<(u8, Shape)>, OperationError> {
    let axis = kernel_direction(&direction).expect("a resolved frame's normal is a unit vector");
    let axis_at =
        |along: f64| geom::PlaneAxis::new(&kernel_point(&(top + direction * along)), &axis);
    let radius = hole.diameter() / 2.0;
    let mut sections = vec![(
        hole_section::BORE,
        Shape::cylinder(&axis_at(0.0), radius, length)?,
    )];
    if let (ExtrudeExtent::Blind { .. }, HoleTip::Angle { angle }) = (&hole.extent, tip) {
        let height = radius / (angle / 2.0).tan();
        if height > 1e-9 {
            sections.push((
                hole_section::TIP,
                Shape::cone(&axis_at(length), radius, 0.0, height)?,
            ));
        }
    }
    match hole.kind {
        HoleKind::Simple { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => {
            sections.push((
                hole_section::COUNTER,
                Shape::cylinder(&axis_at(0.0), bore_diameter / 2.0, bore_depth)?,
            ));
        }
        HoleKind::Countersink {
            sink_diameter,
            angle,
            ..
        } => {
            let depth = hole.recess_depth().min(length);
            if depth > 1e-9 {
                let narrow = (angle / 2.0).tan().mul_add(-depth, sink_diameter / 2.0);
                sections.push((
                    hole_section::COUNTER,
                    Shape::cone(&axis_at(0.0), sink_diameter / 2.0, narrow, depth)?,
                ));
            }
        }
    }
    Ok(sections)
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
    if matches!(
        name.tag,
        NameTag::HoleWall { .. } | NameTag::HoleFloor { .. }
    ) {
        let step = steps.iter().find(|step| step.id == name.step)?;
        return match &step.operation {
            ModelingOperation::Hole(hole) => hole.points.as_ref(),
            _ => None,
        };
    }
    name.parents
        .iter()
        .find_map(|parent| drilled_points(parent, steps))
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

/// Where the axis of the round `edge` meets the plane of `frame`.
///
/// # Errors
///
/// It is gone, not round or its axis runs along the plane.
fn round_center(
    names: &NameRegistry,
    edge: &TopoRef,
    frame: &ResolvedFrame,
) -> Result<Point2D, HoleError> {
    let axis = names
        .resolve_nearest(edge)
        .ok_or(HoleError::MissingRound)?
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
