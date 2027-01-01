//! The whole tools of cuts, for copies of a cut where the body is shaped differently than at the original.
//!
//! A pattern copies what a cut removed. That ends at the wall it was cut through, so where the wall
//! lies further out a copy of it would leave the wall standing over the hole.

use super::pattern::{copied_names, Placement};
use super::preview::nearest_on;
use super::{body_is_empty, compound_of, overlaps, CutError, WalkState};
use crate::operation::ModelingOperation;
use crate::step_error::PatternError;
use crate::topo::registry::{NameRegistry, ShapeMap};
use nalgebra::{Matrix3, Vector3};
use occara::geom::{Point, Transformation};
use occara::shape::{Line, PointState, Shape, ShapeHistory, Vertex};
use uuid::Uuid;

/// How far a face has to face the way a tool cuts for the tool to open it at an end and not at its side.
const FACING: f64 = 0.1;

/// With more tools than this each opening counts for all of them, since looking into each takes too long.
const MOST_LOOKED_INTO: usize = 16;

/// How far beside an opening the body is looked at, in mm.
const BESIDE: f64 = 1e-3;

/// How many points are looked at for all copies of a pattern together, as far as each copy has a few.
const MOST_POINTS: usize = 4096;
const FEW_POINTS: usize = 8;

/// How many tools a pattern keeps for a pattern of itself.
pub(super) const MOST_KEPT: usize = 1000;

/// What a step cut out of the body with, whole and not only what of it met the body.
#[derive(Clone)]
pub(super) struct CutTools {
    pub(super) step: Uuid,
    pub(super) shapes: Vec<Shape>,
    /// The way each shape cuts straight ahead, `None` for one that turns.
    pub(super) along: Vec<Option<Vector3<f64>>>,
    pub(super) names: NameRegistry,
}

impl CutTools {
    /// The copies of `tools` a pattern `step` makes as its instances `placed`, `None` when the kernel can't move one.
    pub(super) fn copied(step: Uuid, tools: &[Self], placed: &[&Placement]) -> Option<Self> {
        let mut all = Self {
            step,
            shapes: Vec::new(),
            along: Vec::new(),
            names: NameRegistry::default(),
        };
        for Placement {
            index,
            transformation,
            ..
        } in placed
        {
            let place = placement(transformation)?;
            let turned = |way: &Vector3<f64>| {
                Vector3::from(place((*way).into())) - Vector3::from(place([0.0; 3]))
            };
            for tools in tools {
                let along = tools.along.iter().map(|way| way.as_ref().map(turned));
                all.along.extend(along);
                // All at once, since each merge of names goes through all of them again.
                let together = compound_of(&tools.shapes);
                let op = together.transform_op(transformation);
                op.shape().ok()?;
                for tool in &tools.shapes {
                    all.shapes.push(op.modified(tool).into_iter().next()?);
                }
                let names = copied_names(step, *index, &together, &op, &tools.names);
                all.names.merge(names);
            }
        }
        Some(all)
    }
}

/// The straight ones of `tools` with the way each cuts.
fn straight(tools: &[CutTools]) -> Vec<(&Shape, Vector3<f64>)> {
    tools
        .iter()
        .flat_map(|tools| tools.shapes.iter().zip(&tools.along))
        .filter_map(|(tool, way)| way.map(|way| (tool, way)))
        .collect()
}

/// About `count` points spread over the faces of `tool`, with the outward normal at each.
fn points_of(tool: &Shape, count: usize) -> Option<Vec<([f64; 3], [f64; 3])>> {
    /// How fine the walls of a tool are looked at, as a share of its smallest side.
    const FINE: f64 = 2e-3;
    let (low, high) = tool.enclosing_box()?;
    let smallest = (0..3).map(|i| high[i] - low[i]).fold(f64::MAX, f64::min);
    let faces: Vec<Shape> = tool.faces().map(|face| Shape::from_face(&face)).collect();
    let share = (count / faces.len().max(1)).clamp(2, 128);
    let mut points = Vec::new();
    for face in &faces {
        points.extend(points_on(face, share, smallest * FINE)?);
    }
    Some(points)
}

/// Whether one of the straight `tools` stuck out sideways past what they `removed`, as a notch drawn over the rim of
/// a plate does. A copy of such a tool cuts wider than the original did. `true` when the kernel can't tell.
fn stuck_out(tools: &[CutTools], removed: &Shape) -> bool {
    let straight = straight(tools);
    // For each point a line straight along the cut and one along the wall there.
    let lines = || {
        let most = (MOST_POINTS / straight.len().max(1)).max(FEW_POINTS);
        let mut lines = Vec::new();
        for (tool, way) in &straight {
            let points = points_of(tool, most)?;
            let upright = |normal: &[f64; 3]| Vector3::from(*normal).dot(way).abs();
            // The ends of a tapered tool are wider or narrower than what it cut in between.
            let tapered = points
                .iter()
                .any(|(_, normal)| (1e-3..=0.999).contains(&upright(normal)));
            for (at, normal) in points {
                let is_end = upright(&normal) > 0.999;
                if is_end && tapered {
                    continue;
                }
                let normal = Vector3::from(normal);
                let on_wall = if is_end {
                    *way
                } else {
                    way - normal * normal.dot(way)
                };
                let point = (Vector3::from(at) - normal * BESIDE).into();
                lines.extend([*way, on_wall.normalize()].map(|direction| Line {
                    point,
                    direction: direction.into(),
                }));
            }
        }
        Some(lines)
    };
    lines()
        .and_then(|lines| removed.spans_along(&lines, 1e-7))
        .is_none_or(|spans| {
            // The slanted line through the tip of a drill misses a wall in front of the tip.
            spans.chunks(2).any(|both| both.iter().all(Vec::is_empty))
        })
}

/// For each copy at the `placements`, whether the straight `tools` come out of the `body` wherever they came out of the
/// one `before` the cut, `None` when the kernel can't tell. A copy that ends in the body cuts no deeper than what
/// the original removed, as a hole to a depth does in front of a post.
fn come_out(
    tools: &[CutTools],
    before: &Shape,
    body: &Shape,
    placements: &[Placement],
) -> Option<Vec<bool>> {
    let straight = straight(tools);
    let most = MOST_POINTS / (straight.len() * placements.len()).max(1);
    let mut ends = Vec::new();
    for (tool, way) in &straight {
        for (at, normal) in points_of(tool, most.min(64))? {
            let normal = Vector3::from(normal);
            if normal.dot(way).abs() > FACING {
                ends.push((Vector3::from(at) + normal * BESIDE).into());
            }
        }
    }
    let states = before.classify_points(&ends, 1e-7)?;
    let mut states = states.iter();
    ends.retain(|_| states.next() == Some(&PointState::Outside));
    if ends.is_empty() {
        return Some(vec![true; placements.len()]);
    }
    let inside = within(body, &Openings::copied(&ends, placements)?)?;
    let copies = inside.chunks(ends.len());
    Some(copies.map(|inside| !inside.contains(&true)).collect())
}

/// Up to `count` points spread over `face`, off its boundary, with the outward normal at each, from a mesh that lies
/// within `fine` of it.
pub(super) fn points_on(
    face: &Shape,
    count: usize,
    fine: f64,
) -> Option<Vec<([f64; 3], [f64; 3])>> {
    /// The share of a point the corner of the triangle it lies near has, and each of the other two.
    const NEAR: f64 = 0.8;
    const OTHER: f64 = 0.1;
    // Meshing writes into the shape.
    let copy = face.deep_copy().ok()?;
    let mesh = copy.mesh_mapped(fine).ok()?;
    let (corners, face) = (mesh.vertices(), face.as_face()?);
    let (triangles, _) = mesh.indices().as_chunks::<3>();
    // The triangles of a round face often share a corner, so the points take turns between all three.
    let places = triangles.len() * 3;
    let step = places.div_ceil(count).max(1);
    let step = step + usize::from(step.is_multiple_of(3));
    let points = (0..places).step_by(step).filter_map(|place| {
        let triangle = &triangles[place / 3];
        let inner: [f64; 3] = std::array::from_fn(|i| {
            let along = triangle.iter().enumerate();
            along
                .map(|(at, &corner)| {
                    let share = if at == place % 3 { NEAR } else { OTHER };
                    corners[corner][i] * share
                })
                .sum()
        });
        let at = nearest_on(&face, inner)?;
        let normal = face.normal_at(&Point::new(at[0], at[1], at[2]))?;
        Some((at, normal.get_components().into()))
    });
    Some(points.collect())
}

/// Where `transformation` moves points to, `None` when the kernel can't move one.
fn placement(transformation: &Transformation) -> Option<impl Fn([f64; 3]) -> [f64; 3] + Copy> {
    let moved = |x, y, z| {
        let vertex = Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)));
        let moved = vertex.transform_op(transformation).shape().ok()?;
        let at: [f64; 3] = moved.as_vertex()?.get_coordinates().into();
        Some(Vector3::from(at))
    };
    let origin = moved(0.0, 0.0, 0.0)?;
    let along = Matrix3::from_columns(&[
        moved(1.0, 0.0, 0.0)? - origin,
        moved(0.0, 1.0, 0.0)? - origin,
        moved(0.0, 0.0, 1.0)? - origin,
    ]);
    Some(move |at: [f64; 3]| (origin + along * Vector3::from(at)).into())
}

/// How much of the openings of a copy the body covers, `Partly` only where an end of a straight tool stays covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cover {
    Open,
    Partly,
    Whole,
}

/// Points just outside the openings a cut made in the body, and whether an end of a straight tool made each.
/// A copy of a notch in the rim of a plate is covered at its side alone, and stays as narrow as the notch.
#[derive(Default)]
pub(super) struct Openings {
    outside: Vec<[f64; 3]>,
    /// The points on the other side of the wall that was there.
    inside: Vec<[f64; 3]>,
    at_end: Vec<bool>,
    /// Whether a later step closed an opening, which a whole tool would open again at the copies.
    pub(super) closed_later: bool,
}

impl Openings {
    /// The openings of what `tools` and other features `removed` from `before`, which left `after`, for so many `copies`.
    /// Those that later steps closed in the body `now` count no longer, as the copies end there like the original.
    fn new(
        removed: &Shape,
        (before, after, now): (&Shape, &Shape, &Shape),
        tools: &[&CutTools],
        copies: usize,
    ) -> Option<Self> {
        let left = ShapeMap::of([((), after.clone())]);
        // The walls of the cut are faces of the body now.
        let (walls, faces): (Vec<Shape>, Vec<Shape>) = removed
            .faces()
            .map(|face| Shape::from_face(&face))
            .partition(|face| left.get(face).is_some());
        if faces.is_empty() {
            return None;
        }
        let share = (MOST_POINTS / (copies.max(1) * faces.len())).clamp(3, 16);
        let (mut outside, mut inside, mut normals) = (Vec::new(), Vec::new(), Vec::new());
        for face in &faces {
            let (low, high) = face.enclosing_box()?;
            let size = (Vector3::from(high) - Vector3::from(low)).norm();
            for (at, normal) in points_on(face, share, size * 0.02)? {
                let beside = |side: f64| std::array::from_fn(|i| normal[i].mul_add(side, at[i]));
                outside.push(beside(BESIDE));
                inside.push(beside(-BESIDE));
                normals.push(Vector3::from(normal));
            }
        }
        let states = |shape: &Shape, points: &[[f64; 3]]| shape.classify_points(points, 1e-7);
        let mut at_end = vec![false; normals.len()];
        let all = || {
            let tools = tools.iter();
            tools.flat_map(|tools| tools.shapes.iter().zip(&tools.along))
        };
        let looked_into = all().count() <= MOST_LOOKED_INTO;
        for (tool, way) in all() {
            let Some(way) = way else { continue };
            let within = looked_into.then(|| states(tool, &inside)).flatten();
            for (i, normal) in normals.iter().enumerate() {
                let reached = within
                    .as_ref()
                    .is_none_or(|states| states[i] != PointState::Outside);
                at_end[i] |= reached && normal.dot(way).abs() > FACING;
            }
        }
        let (out, within) = (states(before, &outside)?, states(before, &inside)?);
        let left = states(after, &outside)?;
        let mut open: Vec<usize> = (0..outside.len())
            .filter(|&i| {
                out[i] == PointState::Outside
                    && within[i] == PointState::Inside
                    && left[i] == PointState::Outside
            })
            .collect();
        let points: Vec<[f64; 3]> = open.iter().map(|&i| outside[i]).collect();
        let mut closed = closed(now, &points, &walls)?.into_iter();
        open.retain(|_| closed.next() == Some(false));
        let most = (MOST_POINTS / copies.max(1)).max(FEW_POINTS);
        let mut found = Self {
            closed_later: open.len() < points.len(),
            ..Self::default()
        };
        for &i in open.iter().step_by(open.len().div_ceil(most).max(1)) {
            found.outside.push(outside[i]);
            found.inside.push(inside[i]);
            found.at_end.push(at_end[i]);
        }
        Some(found)
    }

    /// The points of the copies at the `placements`, `None` when the kernel can't move one.
    fn copied(points: &[[f64; 3]], placements: &[Placement]) -> Option<Vec<[f64; 3]>> {
        let placed = placements.iter().map(|to| placement(&to.transformation));
        let placed: Vec<_> = placed.collect::<Option<_>>()?;
        let copies = placed.iter();
        Some(
            copies
                .flat_map(|placed| points.iter().map(|at| placed(*at)))
                .collect(),
        )
    }

    /// Which points of the copies at the `placements` the `body` covers, and the solids that do. A body that rests on
    /// the one that opens there doesn't, as the copy never meant to cut it.
    pub(super) fn covered(
        &self,
        body: &Shape,
        placements: &[Placement],
    ) -> Option<(Vec<bool>, Vec<Shape>)> {
        if self.outside.is_empty() || body_is_empty(body) {
            return None;
        }
        let outside = Self::copied(&self.outside, placements)?;
        let covered = within(body, &outside)?;
        let solids = body.solids();
        if solids.len() < 2 || !covered.contains(&true) {
            return Some((covered, solids));
        }
        let inside = Self::copied(&self.inside, placements)?;
        let mut same = vec![false; covered.len()];
        let mut covering = Vec::new();
        for solid in solids {
            let Some((low, high)) = solid.enclosing_box() else {
                continue;
            };
            let near: Vec<usize> = (0..outside.len())
                .filter(|&i| covered[i])
                .filter(|&i| (0..3).all(|k| (low[k]..=high[k]).contains(&outside[i][k])))
                .collect();
            let of = |points: &[[f64; 3]]| {
                within(&solid, &near.iter().map(|&i| points[i]).collect::<Vec<_>>())
            };
            let mut covers = false;
            for ((i, out), inside) in near.iter().zip(of(&outside)?).zip(of(&inside)?) {
                same[*i] |= out && inside;
                covers |= out && inside;
            }
            if covers {
                covering.push(solid);
            }
        }
        Some((same, covering))
    }

    /// Which of the `covered` points of the copies are still in the `body`.
    pub(super) fn left_covered(
        &self,
        covered: &[bool],
        body: &Shape,
        placements: &[Placement],
    ) -> Option<Vec<bool>> {
        let all = Self::copied(&self.outside, placements)?;
        let points = all.iter().zip(covered);
        let points: Vec<_> = points.filter_map(|(at, was)| was.then_some(*at)).collect();
        let mut now = within(body, &points)?.into_iter();
        let left = covered.iter().map(|was| *was && now.next() == Some(true));
        Some(left.collect())
    }

    /// How much of the openings of each copy lies `covered`.
    pub(super) fn covers(&self, covered: &[bool]) -> Vec<Cover> {
        covered
            .chunks(self.outside.len().max(1))
            .map(|covered| {
                let mut points = covered.iter().zip(&self.at_end);
                if covered.iter().all(|covered| *covered) {
                    Cover::Whole
                } else if points.any(|(covered, end)| *covered && *end) {
                    Cover::Partly
                } else {
                    Cover::Open
                }
            })
            .collect()
    }
}

/// Which of the points `outside` the openings of a cut the solids of `body` cover that hold the `walls` it left. A
/// body that only rests on the one that was cut closes nothing.
fn closed(body: &Shape, outside: &[[f64; 3]], walls: &[Shape]) -> Option<Vec<bool>> {
    if body_is_empty(body) {
        return Some(vec![false; outside.len()]);
    }
    let covered = within(body, outside)?;
    let solids = body.solids();
    if solids.len() < 2 || !covered.contains(&true) {
        return Some(covered);
    }
    let mut behind = Vec::new();
    for wall in walls {
        let (low, high) = wall.enclosing_box()?;
        let size = (Vector3::from(high) - Vector3::from(low)).norm();
        for (at, normal) in points_on(wall, 2, size * 0.02)? {
            behind.push((Vector3::from(at) + Vector3::from(normal) * BESIDE).into());
        }
    }
    let mut closed = vec![false; outside.len()];
    for solid in &solids {
        if within(solid, &behind)?.contains(&true) {
            for (closed, covers) in closed.iter_mut().zip(within(solid, outside)?) {
                *closed |= covers;
            }
        }
    }
    Some(closed)
}

/// Which of `points` lie inside `body`.
fn within(body: &Shape, points: &[[f64; 3]]) -> Option<Vec<bool>> {
    // Looking into the body takes long, and the openings of a cut through a plate all lie beside its box.
    let (low, high) = body.enclosing_box()?;
    let in_box = |at: &[f64; 3]| (0..3).all(|i| (low[i]..=high[i]).contains(&at[i]));
    let near: Vec<[f64; 3]> = points.iter().copied().filter(in_box).collect();
    if near.is_empty() {
        return Some(vec![false; points.len()]);
    }
    let mut states = body.classify_points(&near, 1e-7)?.into_iter();
    let inside = points
        .iter()
        .map(|at| in_box(at) && states.next() == Some(PointState::Inside));
    Some(inside.collect())
}

/// How many shells the solids of `body` have, one more for each closed hollow.
pub(super) fn shells(body: &Shape) -> usize {
    let solids = body.solids();
    solids.iter().map(|solid| solid.children().len()).sum()
}

impl WalkState<'_> {
    /// Cuts `tool` with its `names` `along` a direction out of the body and keeps it for the patterns of `step`.
    pub(super) fn subtract_tool(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
        along: Vector3<f64>,
    ) -> Result<(), CutError> {
        let shapes = vec![tool];
        self.subtract_from_body(step, &shapes, names.clone(), None)?;
        self.cut_tools.push(CutTools {
            step,
            shapes,
            along: vec![Some(along)],
            names,
        });
        Ok(())
    }

    /// The tools that made every change of the steps from `first` to `last` of the snapshots, `None` when
    /// a change came from anything but a plain cut.
    pub(super) fn tools_between(&self, first: usize, last: usize) -> Option<Vec<CutTools>> {
        let mut found = Vec::new();
        for at in first..=last {
            let (step, body) = &self.snapshots[at];
            let same = at.checked_sub(1).map_or_else(
                || body_is_empty(body),
                |before| self.snapshots[before].1.is_same(body),
            );
            if !same {
                let tools = self.cut_tools.iter().find(|tools| tools.step == *step);
                found.push(tools?.clone());
            }
        }
        Some(found)
    }

    /// The openings of what the steps from `first` to `last` of the snapshots `removed`, for so many `copies`.
    pub(super) fn openings(
        &self,
        removed: &Shape,
        (first, last): (usize, usize),
        copies: usize,
    ) -> Openings {
        let before = first.checked_sub(1).map(|before| &self.snapshots[before].1);
        let found = before
            .filter(|_| !body_is_empty(removed))
            .and_then(|before| {
                let steps = &self.snapshots[first..=last];
                let tools = self.cut_tools.iter();
                let tools: Vec<&CutTools> = tools
                    .filter(|tools| steps.iter().any(|(step, _)| *step == tools.step))
                    .collect();
                let bodies = (before, &self.snapshots[last].1, &self.body);
                Openings::new(removed, bodies, &tools, copies)
            });
        found.unwrap_or_default()
    }

    /// The way the extrude `step` cuts, `None` for another step or one that extrudes faces.
    pub(super) fn extrudes_along(&self, step: Uuid) -> Option<Vector3<f64>> {
        let step = self.steps.iter().find(|other| other.id == step)?;
        let ModelingOperation::Extrude(extrude) = &step.operation else {
            return None;
        };
        let sketch = self.sketch_outputs.get(&extrude.sketch_id)?;
        extrude.faces.is_empty().then_some(sketch.frame.normal)
    }

    /// Which of the copies at the `placements` of what the `tools` of the steps from the snapshot `first` on `removed`
    /// cut with the whole tools, given how much of each the solids `covering` it cover.
    pub(super) fn take_whole_tools(
        &self,
        (tools, removed): (&[CutTools], &Shape),
        first: usize,
        (covered, covering): (&[Cover], &[Shape]),
        placements: &[Placement],
    ) -> Vec<bool> {
        let closed = |cover: &Cover| *cover != Cover::Open;
        let none = || vec![false; placements.len()];
        let before = first.checked_sub(1).map(|before| &self.snapshots[before].1);
        let Some(before) = before.filter(|_| covered.iter().any(closed)) else {
            return none();
        };
        if stuck_out(tools, removed) {
            return none();
        }
        come_out(tools, before, &compound_of(covering), placements).map_or_else(none, |out| {
            let copies = out.iter().zip(covered);
            copies.map(|(out, cover)| *out && closed(cover)).collect()
        })
    }

    /// Cuts the whole `tools` as the instances `placed` out of the `covering` solids of the body, and what they
    /// `removed` at the original out of the others.
    pub(super) fn cut_whole_copies(
        &mut self,
        step: Uuid,
        (tools, removed): (&[CutTools], &Shape),
        placed: &[&Placement],
        covering: &[Shape],
    ) -> Result<(), PatternError> {
        let covers = |solid: &Shape| covering.iter().any(|other| other.is_same(solid));
        let CutTools { shapes, names, .. } =
            CutTools::copied(step, tools, placed).ok_or(PatternError::Transform)?;
        let mut others = self.body.solids();
        others.retain(|solid| !covers(solid));
        self.subtract_from_solids(step, &shapes, names, None, covers)
            .map_err(|_| PatternError::Boolean)?;
        if others.is_empty() {
            return Ok(());
        }
        let (mut copies, mut names) = (Vec::new(), NameRegistry::default());
        for Placement {
            index,
            transformation,
            ..
        } in placed
        {
            let op = removed.transform_op(transformation);
            copies.push(op.shape().map_err(|_| PatternError::Transform)?);
            names.merge(copied_names(step, *index, removed, &op, &self.names));
        }
        others.retain(|solid| copies.iter().any(|copy| overlaps(solid, copy)));
        if others.is_empty() {
            return Ok(());
        }
        let reached = |solid: &Shape| others.iter().any(|other| other.is_same(solid));
        self.subtract_from_solids(step, &copies, names, None, reached)
            .map_err(|_| PatternError::Boolean)
    }

    /// Warns about the copies at the `placements` whose `openings` were `covered` and still are.
    pub(super) fn warn_covered(
        &mut self,
        step: Uuid,
        openings: &Openings,
        covered: &[bool],
        placements: &[Placement],
    ) {
        if !covered.contains(&true) {
            return;
        }
        let left = openings.left_covered(covered, &self.body, placements);
        let covered = openings.covers(&left.unwrap_or_default());
        let instances: Vec<String> = (placements.iter())
            .zip(covered)
            .filter(|(_, cover)| *cover != Cover::Open)
            .map(|(copy, _)| copy.number.to_string())
            .collect();
        if !instances.is_empty() {
            let verb = if instances.len() > 1 { "stay" } else { "stays" };
            self.warn_instances(
                step,
                &instances,
                &format!(
                    "{verb} covered in places, as the body reaches further out there than at the original"
                ),
                false,
            );
        }
    }
}
