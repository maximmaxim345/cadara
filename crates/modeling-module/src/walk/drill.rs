use super::{
    body_is_empty, kernel_direction, kernel_point, overlaps, pocket, point3, CutError,
    WalkState,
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
use crate::step_error::HoleError;
use crate::topo::name::{hole_section, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector2, Vector3};
use occara::geom;
use occara::shape::{OperationError, Shape};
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
            feet,
            lost,
            strayed,
        } = match self.hole_centers(hole) {
            Ok(placed) => placed,
            Err(e) => {
                self.fail(step, e);
                return;
            }
        };
        self.warn_of_lost_centers(step, hole, lost, strayed);
        let (lined_up, astray) = self.lined_up(hole, &frame);
        if astray {
            self.warn_of_lost_edge(step, hole);
        }
        let hole = lined_up.as_ref();
        let direction = self.drill_direction(hole, drill, &frame);
        let lengths = match self.hole_lengths(hole, &frame, &centers, direction) {
            Ok(lengths) => lengths,
            Err(e) => {
                self.fail(step, e);
                return;
            }
        };
        if let Some(first) = centers.first() {
            self.preview_hole(step, hole, &frame, *first, direction, &feet);
        }
        if let Err(e) = check_sizes(hole, &lengths) {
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
            accept: None,
            pick_again: None,
        }));
        let bores = Bores {
            hole,
            tip: drill.tip,
            frame: &frame,
            centers: &centers,
            lengths: &lengths,
            direction,
        };
        let Ok(tool_and_names) = bores.tool(step) else {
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
        if before - self.volume_of(&body) > tool.volume() * 1e-6 {
            return;
        }
        self.warn_of_no_cut(step, hole, drill, &frame, &centers);
    }

    /// Warns that `hole` removed nothing, and says to flip it when it drills material the other way.
    fn warn_of_no_cut(
        &mut self,
        step: Uuid,
        hole: &Hole,
        drill: Drill,
        frame: &ResolvedFrame,
        centers: &[Point2D],
    ) {
        let flipped = Drill {
            flipped: !drill.flipped,
            ..drill
        };
        let message = if self.drills_material(step, hole, flipped, frame, centers) {
            "This hole removes nothing. Press Flip to drill the other way."
        } else {
            "This hole removes nothing, since there is no material where it drills."
        };
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: None,
            pick_again: None,
        });
    }

    /// Warns that `step` lost `lost` of its sketch points or, with `strayed`, the round edge `hole` follows,
    /// naming a suppressed step that edge lies on.
    fn warn_of_lost_centers(
        &mut self,
        step: Uuid,
        hole: &Hole,
        lost: usize,
        strayed: Option<HoleError>,
    ) {
        if lost > 0 {
            let message = if lost == 1 {
                "1 hole lost its sketch point.".to_string()
            } else {
                format!("{lost} holes lost their sketch points.")
            };
            self.warnings.push(StepWarning {
                step,
                message,
                accept: None,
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
                (error.to_string(), Some(let_go))
            },
            |name| {
                let message = format!(
                    "The round edge the hole follows is on {name}, which is suppressed, so the hole stays where it was placed."
                );
                (message, None)
            },
        );
        self.warnings.push(StepWarning {
            step,
            message,
            accept,
            pick_again: Some(error.into()),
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
            accept: let_go,
            pick_again: Some(HoleError::MissingAlong.into()),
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
        let Ok(lengths) = self.hole_lengths(hole, frame, centers, direction) else {
            return false;
        };
        if check_sizes(hole, &lengths).is_err() {
            return false;
        }
        let bores = Bores {
            hole,
            tip: drill.tip,
            frame,
            centers,
            lengths: &lengths,
            direction,
        };
        let Ok(Some((tool, _))) = bores.tool(step) else {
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

    /// The plane and the centers of `hole` in it that are left, with the foot on each reference edge of its first center.
    fn hole_centers(&self, hole: &Hole) -> Result<Placed, HoleError> {
        if let Some(points) = &hole.points {
            let output = self
                .sketch_outputs
                .get(&points.sketch)
                .ok_or(HoleError::MissingSketch)?;
            let centers: Vec<Point2D> = points
                .points
                .iter()
                .filter_map(|id| {
                    output
                        .sketch
                        .points
                        .iter()
                        .find(|(point, _)| point == id)
                        .map(|(_, p)| p.pos)
                })
                .collect();
            if centers.is_empty() {
                return Err(HoleError::MissingPoint);
            }
            return Ok(Placed {
                frame: output.frame.clone(),
                lost: points.points.len() - centers.len(),
                centers,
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
        Ok(Placed {
            frame,
            centers,
            feet,
            lost: 0,
            strayed: followed.err(),
        })
    }

    /// How far each of `centers` drills along `direction` before its hole ends, the tip left out.
    fn hole_lengths(
        &self,
        hole: &Hole,
        frame: &ResolvedFrame,
        centers: &[Point2D],
        direction: Vector3<f64>,
    ) -> Result<Vec<f64>, HoleError> {
        let (on, normal, (behind, parallel)) = match &hole.extent {
            ExtrudeExtent::Blind { depth } => return Ok(vec![*depth; centers.len()]),
            ExtrudeExtent::ThroughAll => {
                let reach = self.body_reach(frame).ok_or(HoleError::Kernel)?;
                return Ok(vec![reach; centers.len()]);
            }
            ExtrudeExtent::UpToFace(reference) => {
                let face = self
                    .names
                    .resolve_single(reference)
                    .and_then(Shape::as_face)
                    .ok_or(HoleError::MissingEndFace)?;
                let plane = face.surface().as_plane().ok_or(HoleError::CurvedEndFace)?;
                let (x, y, z) = plane.axis().get_components();
                let errors = (HoleError::EndFaceBehind, HoleError::EndFaceParallel);
                (point3(&plane.location()), Vector3::new(x, y, z), errors)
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
            | ExtrudeExtent::UpToNext => return Err(HoleError::DrillExtent),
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
                    Ok(length)
                } else {
                    Err(behind)
                }
            })
            .collect()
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
            direction: vector(Self::width_direction(hole, frame)),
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
            HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {
                handles.extend(Self::pocket_handles(hole, frame, center));
            }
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

/// Where a hole drills: its plane, its centers, the feet of its reference edges, how many sketch
/// points are gone and why it lost the round edge it follows.
struct Placed {
    frame: ResolvedFrame,
    centers: Vec<Point2D>,
    feet: Vec<Point2D>,
    lost: usize,
    strayed: Option<HoleError>,
}

/// Checks the sizes of `hole`, whose holes drill `lengths` before they end.
fn check_sizes(hole: &Hole, lengths: &[f64]) -> Result<(), HoleError> {
    if let ExtrudeExtent::Blind { depth } = hole.extent {
        if depth <= 1e-12 {
            return Err(HoleError::Depth);
        }
    }
    let shortest = (hole.extent != ExtrudeExtent::ThroughAll)
        .then(|| lengths.iter().copied().fold(f64::INFINITY, f64::min));
    let too_deep = shortest.is_some_and(|shortest| hole.recess_depth() >= shortest);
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

/// Everything the tool of a hole step is made from.
struct Bores<'a> {
    hole: &'a Hole,
    tip: HoleTip,
    frame: &'a ResolvedFrame,
    centers: &'a [Point2D],
    /// How far the hole at each of `centers` drills.
    lengths: &'a [f64],
    direction: Vector3<f64>,
}

impl Bores<'_> {
    /// The fused solid of every hole with its face names.
    fn tool(&self, step: Uuid) -> Result<Option<(Shape, NameRegistry)>, OperationError> {
        let mut names = NameRegistry::default();
        let mut tool: Option<Shape> = None;
        for ((index, center), &length) in (0..).zip(self.centers).zip(self.lengths) {
            for (solid, solid_names) in self.solids(step, index, *center, length)? {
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

    /// The solids of the hole at `center` that drills `length`, each with its face names.
    fn solids(
        &self,
        step: Uuid,
        index: u32,
        center: Point2D,
        length: f64,
    ) -> Result<Vec<(Shape, NameRegistry)>, OperationError> {
        let (hole, frame, direction) = (self.hole, self.frame, self.direction);
        if hole.is_pocket() {
            let solid = pocket::solid(hole, frame, center, direction, length)?;
            let names = pocket::names(step, index, hole, &solid, frame, center, direction);
            return Ok(vec![(solid, names)]);
        }
        let top = point3(&frame.lift(center));
        tool_sections(hole, self.tip, length)
            .into_iter()
            .map(|section| {
                let solid = section.solid(top, direction)?;
                let names = section_names(step, index, section.name, &solid, top, direction);
                Ok((solid, names))
            })
            .collect()
    }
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

    fn solid(&self, top: Point3<f64>, direction: Vector3<f64>) -> Result<Shape, OperationError> {
        let axis =
            kernel_direction(&direction).expect("a resolved frame's normal is a unit vector");
        let at = geom::PlaneAxis::new(&kernel_point(&(top + direction * self.from)), &axis);
        #[allow(clippy::float_cmp)]
        if self.wide == self.narrow {
            Shape::cylinder(&at, self.wide, self.height)
        } else {
            Shape::cone(&at, self.wide, self.narrow, self.height)
        }
    }
}

/// The sections of one hole that drills `length`, the bore first.
fn tool_sections(hole: &Hole, tip: HoleTip, length: f64) -> Vec<Section> {
    let radius = hole.diameter() / 2.0;
    let mut sections = vec![Section::cylinder(hole_section::BORE, 0.0, length, radius)];
    if let (ExtrudeExtent::Blind { .. }, HoleTip::Angle { angle }) = (&hole.extent, tip) {
        let height = radius / (angle / 2.0).tan();
        if height > 1e-9 {
            sections.push(Section {
                name: hole_section::TIP,
                from: length,
                height,
                wide: radius,
                narrow: 0.0,
            });
        }
    }
    match hole.kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => sections.push(Section::cylinder(
            hole_section::COUNTER,
            0.0,
            bore_depth,
            bore_diameter / 2.0,
        )),
        HoleKind::Countersink {
            sink_diameter,
            angle,
            ..
        } => {
            let depth = hole.recess_depth().min(length);
            if depth > 1e-9 {
                sections.push(Section {
                    name: hole_section::COUNTER,
                    from: 0.0,
                    height: depth,
                    wide: sink_diameter / 2.0,
                    narrow: (angle / 2.0).tan().mul_add(-depth, sink_diameter / 2.0),
                });
            }
        }
    }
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
        .resolve_single(edge)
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
    let face = names.resolve_single(face)?.as_face()?;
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
        .resolve_single(edge)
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
