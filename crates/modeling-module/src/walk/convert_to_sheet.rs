use super::edge_feature::resolve_edges;
use super::flange::{numbered, vector, SIDES};
use super::prism::prism;
use super::{compound_of, kernel_point, point3, Check, WalkState};
use crate::built_model::BuiltModel;
use crate::operation::convert_to_sheet::ConvertToSheet;
use crate::snap::FaceNormal;
use crate::step_error::{BendRefusal, ConvertError, PickedEdge, StepWarning};
use crate::topo::name::{BendSide, NameTag, ReliefWall, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use layout::Layout;
use nalgebra::{Point3, Vector3};
use occara::geom::Direction;
use occara::shape::{Edge, Face, PointState, Shape};
use sketch_solver::math;
use uuid::Uuid;
use walls::{inner_point, WallEdge, Walls};

mod layout;
mod walls;

/// Lengths up to this much apart count as equal, in mm.
const SAME: f64 = 1e-5;
/// Shortest bend made, in mm.
const LEAST: f64 = 0.1;
/// The least sine of the angle between two edges of a wall that meet, about 3 degrees.
const TURNED: f64 = 0.05;
/// How far the cuts pass the walls, in mm, so what the kernel rounds off their faces isn't left there.
const SPARE: f64 = 1e-2;

/// The walls behind a face of a built model, for the dialog.
pub struct HollowSheet<'a> {
    model: &'a BuiltModel,
    walls: Walls,
}

impl<'a> HollowSheet<'a> {
    pub fn of(model: &'a BuiltModel, face: &TopoRef) -> Option<Self> {
        let face = model.names.resolve_nearest(face)?.as_face()?;
        let solid = solid_of(&model.shape.solids(), &face)?.1;
        let walls = Walls::of(&solid, &face, &model.names).ok()?;
        Some(Self { model, walls })
    }

    pub const fn thickness(&self) -> f64 {
        self.walls.thickness
    }

    /// The edges to bend so that every wall hangs on one bend, outwards from the face, and lies free of the others
    /// once flat. `sizes` gives the inside radius and the gap.
    pub fn proposed(&self, sizes: &ConvertToSheet) -> Vec<TopoRef> {
        let layout = Layout::new(&self.walls, sizes.bend_radius, sizes.gap);
        let bends = self.walls.proposed(&self.model.names, &layout);
        bends
            .into_iter()
            .filter_map(|edge| self.stored(edge))
            .collect()
    }

    /// The line that stands for the edge at the place `edge` in the step, whichever of its lines was clicked, as the
    /// bend is named after it.
    fn stored(&self, edge: usize) -> Option<TopoRef> {
        let edge = Shape::from_edge(self.walls.edges[edge].sharp.first()?);
        self.model.names.reference(&edge, &self.model.shape)
    }

    /// The edges to bend after a click turned the edges `before` into `picked`, and whether it held one where no
    /// two walls meet. An edge added takes the place of the one its walls hung on, a bent one picked again is ripped
    /// unless others came with it.
    pub fn settled(&self, before: &[TopoRef], picked: &[TopoRef]) -> (Vec<TopoRef>, bool) {
        let place = |pick: &TopoRef| {
            let edge = self.model.names.resolve_single(pick)?.as_edge()?;
            self.walls.edge_at(&edge)
        };
        let kept = before.iter().filter(|edge| picked.contains(edge));
        let mut bends: Vec<(TopoRef, Option<usize>)> =
            kept.map(|edge| (edge.clone(), place(edge))).collect();
        let mut missed = false;
        let new = picked.iter().filter(|edge| !before.contains(edge));
        let new: Vec<(&TopoRef, Option<usize>)> = new.map(|edge| (edge, place(edge))).collect();
        for (pick, edge) in &new {
            let Some(edge) = *edge else {
                missed = true;
                continue;
            };
            if let Some(at) = bends.iter().position(|(_, bent)| *bent == Some(edge)) {
                // Those of a face, which come together, only add.
                if new.len() == 1 {
                    bends.remove(at);
                }
                continue;
            }
            let bent: Vec<usize> = bends.iter().filter_map(|(_, bent)| *bent).collect();
            let [from, to] = self.walls.edges[edge].walls;
            let way = self.walls.way(&bent, from, to);
            let ripped = |spared: &[(&TopoRef, Option<usize>)]| {
                bends.iter().rposition(|(_, bent)| {
                    let is_spared = spared.iter().any(|(_, new)| new == bent);
                    bent.is_some_and(|bent| way.contains(&bent)) && !is_spared
                })
            };
            let ripped = ripped(&new).or_else(|| ripped(&[]));
            let line = self.stored(edge).unwrap_or_else(|| (*pick).clone());
            let added = (line, Some(edge));
            match ripped {
                Some(at) => bends[at] = added,
                None => bends.push(added),
            }
        }
        (bends.into_iter().map(|(edge, _)| edge).collect(), missed)
    }
}

/// The solid of `solids` that `face` bounds, with its place.
fn solid_of(solids: &[Shape], face: &Face) -> Option<(usize, Shape)> {
    let face = Shape::from_face(face);
    let mut own = solids.iter().enumerate();
    own.find(|(_, solid)| {
        let mut faces = solid.faces();
        faces.any(|other| Shape::from_face(&other).is_same(&face))
    })
    .map(|(index, solid)| (index, solid.clone()))
}

impl WalkState<'_> {
    pub(super) fn apply_convert_to_sheet(&mut self, step: Uuid, convert: &ConvertToSheet) {
        // Without a face it is still being set up, which is no error.
        let Some(face) = &convert.face else {
            return;
        };
        let Some(face) = self.names.resolve_nearest(face).and_then(Shape::as_face) else {
            self.fail(step, ConvertError::MissingFace);
            return;
        };
        let (edges, picks, unresolved) = resolve_edges(&self.names, &convert.bends);
        if unresolved {
            self.report_lost_edges(
                step,
                &convert.bends,
                &picks,
                None,
                ConvertError::MissingEdge.into(),
            );
            if edges.is_empty() {
                return;
            }
        }
        let picked: Vec<(usize, Edge)> = picks.into_iter().flatten().zip(edges).collect();
        // A step that fails after its cuts leaves the body as it was.
        let before = (
            self.body.clone(),
            self.names.clone(),
            self.preview.clone(),
            self.preview_model.clone(),
        );
        if let Err(error) = self.convert_body(step, convert, &face, &picked) {
            (self.body, self.names, self.preview, self.preview_model) = before;
            self.fail(step, error);
        }
    }

    fn convert_body(
        &mut self,
        step: Uuid,
        convert: &ConvertToSheet,
        face: &Face,
        picked: &[(usize, Edge)],
    ) -> Result<(), ConvertError> {
        let solids = self.body.solids();
        let (_, hollow) = solid_of(&solids, face).ok_or(ConvertError::MissingFace)?;
        let walls = Walls::of(&hollow, face, &self.names)?;
        let bends = bends_of(&walls, picked, |pick| parent(step, convert, pick))?;
        let sheet = Sheet {
            step,
            convert,
            walls: &walls,
            bends: &bends,
            names: self.names.clone(),
        };
        sheet.check_room()?;

        // The cuts that part the walls and trim them show as one.
        let shown = self.preview_step.take();
        let plates = self.part_walls(&sheet, &hollow, &solids);
        self.preview_step = shown;
        let plates = plates?;
        if shown == Some(step) {
            let cuts = 0..walls.edges.len();
            let cuts = cuts.filter_map(|edge| sheet.corner(edge, sheet.setback(edge)));
            self.preview_cuts(step, &hollow, &cuts.collect::<Vec<_>>());
        }

        let Made {
            joins,
            reliefs,
            corners,
            open,
        } = sheet.joins(&plates)?;
        let beside = reliefs.iter().map(|relief| {
            let wall = walls.edges[relief.edge].walls[relief.side];
            Some((wall, sheet.relief(relief)?))
        });
        let between = corners.iter();
        let between = between.map(|corner| Some((corner.wall, sheet.corner_relief(corner)?)));
        let cuts = beside.chain(between).collect::<Option<Vec<_>>>();
        let plates = self.cut_plates(&sheet, &solids, plates, cuts)?;
        for join in &joins {
            if !sheet.starts_on_walls(join, &plates) {
                return Err(sheet.refused(join.edge, BendRefusal::Relief));
            }
        }

        let (mut tools, mut names) = (Vec::new(), NameRegistry::default());
        for join in &joins {
            let (tool, own) = sheet.bend(join).ok_or(ConvertError::Kernel)?;
            tools.push(tool);
            names.merge(own);
        }
        let tool = compound_of(&tools);
        let check = Check {
            volume: tool.volume(),
            samples: joins.iter().flat_map(|join| sheet.samples(join)).collect(),
        };
        let own = |solid: &Shape| plates.iter().any(|plate| plate.is_same(solid));
        let joined = self
            .fuse_into_solids(step, tool, names, Some(check), own)
            .map_err(|_| ConvertError::Kernel)?;
        if joined.solids().len() != solids.len() {
            return Err(ConvertError::Kernel);
        }
        let mut warn = |message, only_here| {
            self.warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: None,
                only_here,
            });
        };
        if let Some(edge) = sheet.sharing() {
            let message = format!(
                "Laid flat, the wall bent at {} would lie on another one. Pick another of its edges to bend it there instead.",
                sheet.picked(edge)
            );
            // The bent sheet is right, and the Flat pattern dialog tells of it too.
            warn(message, true);
        }
        for edge in open {
            let message = format!(
                "A hole reaches into the bend at {}, so the bend is open there. Move the hole, or enter a smaller inside radius.",
                sheet.picked(edge)
            );
            warn(message, false);
        }
        Ok(())
    }

    /// Parts the walls of the solid `hollow` and trims them at their edges, returning a plate for each. `solids` are
    /// those of the body before the step.
    fn part_walls(
        &mut self,
        sheet: &Sheet<'_>,
        hollow: &Shape,
        solids: &[Shape],
    ) -> Result<Vec<Shape>, ConvertError> {
        // Every edge is cut open a little, which leaves each wall as a plate of its own.
        let all = 0..sheet.walls.edges.len();
        let open = all.clone().map(|edge| sheet.setback(edge) / 2.0);
        let open = open.fold(f64::MAX, f64::min);
        let cuts = all.clone().map(|edge| sheet.corner(edge, open));
        let cuts = cuts
            .collect::<Option<Vec<_>>>()
            .ok_or(ConvertError::Kernel)?;
        let own = |solid: &Shape| solid.is_same(hollow);
        self.subtract_from_solids(sheet.step, &cuts, NameRegistry::default(), None, own)
            .map_err(|_| ConvertError::Kernel)?;
        let plates = sheet.plates(&self.new_solids(solids), |_| open)?;
        for (wall, plate) in plates.iter().enumerate() {
            sheet.walls.check_alone(wall, plate)?;
        }
        self.keep_solids(solids, &plates);
        // Then each plate alone is trimmed to size, as a cut along one edge would reach into the walls across
        // where they meet slanted. It takes what the cuts before took wrong too.
        let cuts = all.flat_map(|edge| [0, 1].map(|side| (edge, side)));
        let cuts = cuts.map(|(edge, side)| {
            let wall = sheet.walls.edges[edge].walls[side];
            Some((wall, sheet.trim(edge, side)?))
        });
        let cuts = cuts.collect::<Option<Vec<_>>>();
        self.cut_plates(sheet, solids, plates, cuts)
    }

    /// Takes each of `cuts` out of the plate of the wall it is given with, returning all plates. `solids` are those
    /// of the body before the step.
    fn cut_plates(
        &mut self,
        sheet: &Sheet<'_>,
        solids: &[Shape],
        plates: Vec<Shape>,
        cuts: Option<Vec<(usize, Named)>>,
    ) -> Result<Vec<Shape>, ConvertError> {
        let mut of_wall = vec![(Vec::new(), NameRegistry::default()); plates.len()];
        for (wall, (cut, names)) in cuts.ok_or(ConvertError::Kernel)? {
            of_wall[wall].0.push(cut);
            of_wall[wall].1.merge(names);
        }
        if of_wall.iter().all(|(cuts, _)| cuts.is_empty()) {
            return Ok(plates);
        }
        for (plate, (cuts, names)) in plates.iter().zip(of_wall) {
            if !cuts.is_empty() {
                let own = |solid: &Shape| solid.is_same(plate);
                self.subtract_from_solids(sheet.step, &cuts, names, None, own)
                    .map_err(|_| ConvertError::Kernel)?;
            }
        }
        let plates = sheet.plates(&self.new_solids(solids), |edge| sheet.setback(edge))?;
        self.keep_solids(solids, &plates);
        Ok(plates)
    }

    /// The solids of the body that are not in `before`.
    fn new_solids(&self, before: &[Shape]) -> Vec<Shape> {
        let mut solids = self.body.solids();
        solids.retain(|solid| before.iter().all(|other| !other.is_same(solid)));
        solids
    }

    /// Drops the solids of the body that are neither in `before` nor in `plates`.
    fn keep_solids(&mut self, before: &[Shape], plates: &[Shape]) {
        let mut solids = self.body.solids();
        let count = solids.len();
        solids.retain(|solid| {
            let mut kept = before.iter().chain(plates);
            kept.any(|other| other.is_same(solid))
        });
        if solids.len() < count {
            self.body = compound_of(&solids);
            self.names.retain_in(&self.body);
        }
    }
}

/// The name of what is made at the pick `pick` of `convert`.
fn parent(step: Uuid, convert: &ConvertToSheet, pick: usize) -> Option<TopoName> {
    let name = convert.bends.get(pick)?.name.clone();
    Some(numbered(step, name, convert.numbers()[pick]))
}

/// The picked edges as bends, each with its place among the `edges` of `walls`, refused unless every wall hangs
/// on one. `parent` names a pick.
fn bends_of(
    walls: &Walls,
    picked: &[(usize, Edge)],
    parent: impl Fn(usize) -> Option<TopoName>,
) -> Result<Vec<(usize, usize)>, ConvertError> {
    let mut bends: Vec<(usize, usize)> = Vec::new();
    let refused = |pick: usize, why| ConvertError::Edge {
        edge: PickedEdge(Some(pick)),
        why,
    };
    for (pick, edge) in picked {
        let Some(edge) = walls.edge_at(edge) else {
            return Err(refused(*pick, BendRefusal::NotBetweenWalls));
        };
        // The other line of an edge, or another piece of it, stands for the same bend, which is named after the one
        // with the smaller name, whatever order they were picked in.
        if let Some((known, _)) = bends.iter_mut().find(|(_, bent)| *bent == edge) {
            if parent(*pick) < parent(*known) {
                *known = *pick;
            }
            continue;
        }
        let bent: Vec<usize> = bends.iter().map(|(_, bent)| *bent).collect();
        let [from, to] = walls.edges[edge].walls;
        if !walls.way(&bent, from, to).is_empty() {
            return Err(refused(*pick, BendRefusal::Ring));
        }
        bends.push((*pick, edge));
    }
    if bends.len() + 1 < walls.all.len() {
        return Err(ConvertError::LooseWall);
    }
    Ok(bends)
}

/// What is made of the walls of a hollow body.
struct Sheet<'a> {
    step: Uuid,
    convert: &'a ConvertToSheet,
    walls: &'a Walls,
    /// The place of each bend among the picked edges and among those of the walls.
    bends: &'a [(usize, usize)],
    /// The names before the step.
    names: NameRegistry,
}

/// One piece of a bend.
struct Join {
    /// Its place among the edges of the walls.
    edge: usize,
    /// Where along the edge it starts and ends.
    range: [f64; 2],
}

/// A cut into one wall beside the end of a bend where the wall runs on.
struct Relief {
    edge: usize,
    /// Which of the two walls of the edge it is cut into.
    side: usize,
    /// Whether it lies at the start or the end of the bend.
    end: usize,
    /// Where along the edge its wall beside the bend and the one across lie.
    along: [f64; 2],
    /// How far it starts before the bend does, so also past the rim of the wall.
    before: f64,
}

/// The cut in the corner of a wall where two bends start, each as far from the corner as the relief is wide.
struct Corner {
    wall: usize,
    /// Where the lines the bends start at meet, on the side of the wall inside.
    at: Point3<f64>,
    ends: [CornerEnd; 2],
}

/// How one of the bends at a corner lies.
#[derive(Clone, Copy)]
struct CornerEnd {
    edge: usize,
    /// Whether the bend starts or ends there.
    end: usize,
    /// Along the edge away from the corner.
    away: Vector3<f64>,
    /// Away from the edge along the wall.
    into: Vector3<f64>,
}

/// What is made between the plates of the walls.
struct Made {
    joins: Vec<Join>,
    reliefs: Vec<Relief>,
    corners: Vec<Corner>,
    /// The edges where a hole opens a bend.
    open: Vec<usize>,
}

type Named = (Shape, NameRegistry);

impl Sheet<'_> {
    /// How the errors name the bent edge at the place `edge`.
    fn picked(&self, edge: usize) -> PickedEdge {
        let bend = self.bends.iter().find(|(_, bent)| *bent == edge);
        PickedEdge(bend.map(|(pick, _)| *pick))
    }

    fn refused(&self, edge: usize, why: BendRefusal) -> ConvertError {
        ConvertError::Edge {
            edge: self.picked(edge),
            why,
        }
    }

    fn is_bent(&self, edge: usize) -> bool {
        self.bends.iter().any(|(_, bent)| *bent == edge)
    }

    /// How far from where the insides meet the walls end at an edge.
    fn setback(&self, edge: usize) -> f64 {
        if self.is_bent(edge) {
            self.walls.edges[edge].bent_back(self.convert.bend_radius)
        } else {
            self.walls.edges[edge].ripped_back(self.convert.gap)
        }
    }

    /// The edge of a wall that would lie on another one once the sheet is flat.
    fn sharing(&self) -> Option<usize> {
        let bends: Vec<usize> = self.bends.iter().map(|(_, edge)| *edge).collect();
        let (radius, gap) = (self.convert.bend_radius, self.convert.gap);
        Layout::new(self.walls, radius, gap).sharing(&bends)
    }

    /// Refuses a bend or a rip that starts beyond one of its walls, before the cuts leave nothing of it.
    fn check_room(&self) -> Result<(), ConvertError> {
        for (_, at) in self.bends {
            let edge = &self.walls.edges[*at];
            for (wall, into) in edge.walls.iter().zip(&edge.into) {
                let points = points_of(&Shape::from_face(&self.walls.all[*wall].front));
                let reach = points.iter().map(|point| (point - edge.inside).dot(into));
                if reach.fold(0.0, f64::max) < self.setback(*at) + LEAST {
                    return Err(self.refused(*at, BendRefusal::NoRoom));
                }
            }
        }
        // A strip of a wall along an edge would be cut away whole.
        for (at, edge) in self.walls.edges.iter().enumerate() {
            let deep = self.setback(at) + SPARE;
            if !edge.rims.iter().all(|rim| edge.holds(rim, deep)) {
                return Err(if self.is_bent(at) {
                    self.refused(at, BendRefusal::NoRoom)
                } else {
                    ConvertError::CutsOff
                });
            }
        }
        Ok(())
    }

    /// Whether a hole takes the wall `side` of a bent edge right beside the end `end` of what is `left` of it, and
    /// not another edge that wall was cut at.
    fn ends_at_hole(&self, at: usize, side: usize, end: usize, left: f64) -> bool {
        let edge = &self.walls.edges[at];
        let deep = self.setback(at) + SPARE;
        let beside = if end == 0 { left - LEAST } else { left + LEAST };
        let mut own = edge.rims.iter();
        own.any(|rim| {
            (rim.side, rim.end) == (side, end)
                && edge.is_before(rim, beside, deep)
                && !edge.is_wall(rim, beside, deep)
        })
    }

    /// How far cuts pass a wall whose cut ends `setback` from the corner.
    fn spare(&self, edge: &WallEdge, setback: f64) -> f64 {
        SPARE
            .min(self.walls.thickness / 4.0)
            .min(setback / 2.0 / edge.tan.max(1.0))
    }

    const fn face_name(&self, tag: NameTag, parents: Vec<TopoName>) -> TopoName {
        TopoName {
            step: self.step,
            kind: SubshapeKind::Face,
            tag,
            parents,
        }
    }

    /// The name before the step of the face outside of a wall of `edge`.
    fn wall_name(&self, edge: &WallEdge, side: usize) -> Option<TopoName> {
        let face = Shape::from_face(&edge.faces[side]);
        self.names.name_of(&face).cloned()
    }

    /// The name of the picked edge at the place `edge`, which its bend is named after.
    fn parent(&self, edge: usize) -> Option<TopoName> {
        parent(self.step, self.convert, self.picked(edge).0?)
    }

    /// What parts the walls of an edge, up to `setback` from where their insides meet.
    fn corner(&self, at: usize, setback: f64) -> Option<Shape> {
        let edge = &self.walls.edges[at];
        let spare = self.spare(edge, setback);
        let [a, b] = [0, 1].map(|side| self.half(edge, side, setback, spare));
        let ring = [a[0], a[1], a[2], b[1], b[0], b[3]];
        let start = edge.axis * (edge.span[0] - spare);
        let length = 2.0f64.mul_add(spare, edge.span[1] - edge.span[0]);
        let (cut, _) = polygon(&ring.map(|at| (at + start, None)), &(edge.axis * length))?;
        Some(cut)
    }

    /// The section of what is cut off one wall of an edge: its end from the outside to the inside, then where both
    /// walls meet from the inside to the outside.
    fn half(&self, edge: &WallEdge, side: usize, setback: f64, spare: f64) -> [Point3<f64>; 4] {
        let deep = self.walls.thickness + spare;
        let end = edge.inside + edge.into[side] * setback;
        let across = (edge.out[0] + edge.out[1]) / (1.0 + edge.out[0].dot(&edge.out[1]));
        [
            end + edge.out[side] * deep,
            end - edge.out[side] * spare,
            edge.inside - across * spare,
            edge.inside + across * deep,
        ]
    }

    /// What is cut off the plate of one wall of an edge, up to where the bend starts or the wall ends.
    fn trim(&self, at: usize, side: usize) -> Option<Named> {
        let edge = &self.walls.edges[at];
        let setback = self.setback(at);
        let spare = self.spare(edge, setback);
        let parents = [side, 1 - side].map(|side| self.wall_name(edge, side));
        let parents = parents.into_iter().collect::<Option<Vec<_>>>();
        let name = parents.map(|parents| self.face_name(NameTag::SheetRip, parents));
        let (into, out) = (edge.into[side], edge.out[side]);
        // From where the cut ends in the wall to past the wall across.
        let deep = |at: usize| {
            let edge = &self.walls.edges[at];
            let setback = self.setback(at);
            let past = self
                .walls
                .thickness
                .mul_add(edge.tan, self.spare(edge, setback));
            [setback, -past]
        };
        let base = edge.inside - out * spare;
        // The corners at an end of the cut, from the one in the wall to the one past the wall across, and the wall
        // the edge there leads to.
        let end = |end: usize| {
            let away = if end == 0 { -edge.axis } else { edge.axis };
            let Some((next, corner)) = self.walls.next_inward(edge.walls[side], at, end) else {
                // Past the end of the edge as far as the wall gets longer up to there.
                let past = edge.flare(side, end, setback) + spare;
                let end = base + edge.axis * edge.span[end] + away * past;
                return (deep(at).map(|deep| end + into * deep).to_vec(), None);
            };
            let across = &self.walls.edges[next];
            let far = usize::from(across.walls[0] == edge.walls[side]);
            let across_into = across.into[1 - far];
            let (own, other) = (deep(at), deep(next));
            let (cos, sin) = (into.dot(&across_into), across_into.dot(&away));
            let corner = base + edge.axis * corner;
            let place = |along: f64, deep: f64| corner + into * deep + away * along;
            let met = |own: f64, other: f64| cos.mul_add(-own, other) / sin;
            // Past the walls both cuts overlap.
            let over = ((other[0] - other[1]) / 2.0 / sin).min(self.walls.thickness);
            let outer = place(met(own[1], other[1]) + over, own[1]);
            let points = if met(own[0], other[0]) < 0.0 {
                // At a blunt corner the deeper cut would end where the other one meets it, before the corner. It goes
                // on to the corner and leaves an end of the wall there.
                vec![place(0.0, own[0]), place(0.0, other[0] / cos), outer]
            } else if met(other[0], own[0]) < 0.0 {
                vec![place(own[0] * sin / cos, own[0]), outer]
            } else {
                vec![place(met(own[0], other[0]), own[0]), outer]
            };
            (points, Some((across, far)))
        };
        let end_name = |next: Option<(&WallEdge, usize)>| {
            let (next, far) = next?;
            let mut name = name.clone()?;
            name.parents.push(self.wall_name(next, far)?);
            Some(name)
        };
        let [(start, before), (end, after)] = [end(0), end(1)];
        let mut ring = vec![(start[0], name.clone())];
        ring.extend(end.iter().map(|at| (*at, None)));
        if end.len() > 2 {
            ring[1].1 = end_name(after);
        }
        ring.extend(start[1..].iter().rev().map(|at| (*at, None)));
        if start.len() > 2 {
            let last = ring.len() - 1;
            ring[last].1 = end_name(before);
        }
        let through = 2.0f64.mul_add(spare, self.walls.thickness);
        polygon(&ring, &(out * through))
    }

    /// Whether `piece` lies wholly in what was cut away at an edge, `setback` from where its insides meet. The kernel
    /// can leave it there as a piece of its own.
    fn is_cut(&self, piece: &Shape, setback: impl Fn(usize) -> f64) -> bool {
        let points = points_of(piece);
        self.walls.edges.iter().enumerate().any(|(at, edge)| {
            let setback = setback(at) + SPARE;
            points.iter().all(|point| {
                let off = point - edge.inside;
                let along = off.dot(&edge.axis);
                let deep = edge.out.map(|out| off.dot(&out));
                along > edge.span[0] - SPARE
                    && along < edge.span[1] + SPARE
                    && edge.into.iter().all(|into| off.dot(into) < setback)
                    && deep.iter().all(|deep| *deep < self.walls.thickness + SPARE)
                    && deep.iter().any(|deep| *deep > -SPARE)
            })
        })
    }

    /// The piece of each wall among the `pieces` the cuts left, in the order of the walls. The walls are cut off
    /// `setback` from where the insides of each edge meet.
    fn plates(
        &self,
        pieces: &[Shape],
        setback: impl Fn(usize) -> f64,
    ) -> Result<Vec<Shape>, ConvertError> {
        let mut plates: Vec<Option<Shape>> = vec![None; self.walls.all.len()];
        // The largest piece of a wall is its plate, whatever order the kernel has them in.
        let mut pieces: Vec<(&Shape, f64)> = pieces.iter().map(|p| (p, p.volume())).collect();
        pieces.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (piece, volume) in pieces {
            let sides: Vec<(Vector3<f64>, Point3<f64>)> = piece
                .faces()
                .filter_map(|face| Some((FaceNormal::Outward.of(&face)?, inner_point(&face)?)))
                .collect();
            let lies_on = |face: &Face, out: &Vector3<f64>| {
                sides.iter().any(|(normal, at)| {
                    (normal - out).norm() < 1e-6 && face.contains_point(&kernel_point(at)) && {
                        let on = inner_point(face).map(|on| (at - on).dot(out).abs());
                        on.is_some_and(|off| off < SAME)
                    }
                })
            };
            let walls: Vec<usize> = (0..plates.len())
                .filter(|wall| {
                    let wall = &self.walls.all[*wall];
                    lies_on(&wall.front, &wall.out) && lies_on(&wall.back, &-wall.out)
                })
                .collect();
            match walls.as_slice() {
                [wall] if plates[*wall].is_none() && !self.reaches_edge(*wall, piece, &setback) => {
                    plates[*wall] = Some(piece.clone());
                }
                _ if is_crumb(piece, volume) || self.is_cut(piece, &setback) => {}
                [wall] if plates[*wall].is_some() => return Err(ConvertError::CutsOff),
                [] => return Err(ConvertError::CutsOff),
                _ => return Err(ConvertError::InTheWay),
            }
        }
        let gone = plates.iter().position(Option::is_none);
        if let Some(wall) = gone {
            let edge = self.bends.iter().map(|(_, edge)| *edge);
            let mut edge = edge.filter(|edge| self.walls.edges[*edge].walls.contains(&wall));
            return Err(edge.next().map_or(ConvertError::CutsOff, |edge| {
                self.refused(edge, BendRefusal::NoRoom)
            }));
        }
        Ok(plates.into_iter().flatten().collect())
    }

    /// Whether something on the `plate` of a wall reaches over or under an edge it was cut at. What lies further
    /// away than the wall across is thick can be another part of the wall, as at an inward corner.
    fn reaches_edge(&self, wall: usize, plate: &Shape, setback: impl Fn(usize) -> f64) -> bool {
        let points = points_of(plate);
        self.walls.edges.iter().enumerate().any(|(at, edge)| {
            let Some(side) = (0..2).find(|side| edge.walls[*side] == wall) else {
                return false;
            };
            let setback = setback(at);
            let across = (self.walls.thickness + SPARE).mul_add(edge.tan, SAME);
            // Past an inward corner the wall goes on beside another edge.
            let corner = |end| Some(self.walls.next_inward(wall, at, end)?.1);
            let from = corner(0).map_or(edge.span[0], |corner| corner.max(edge.span[0]));
            let to = corner(1).map_or(edge.span[1], |corner| corner.min(edge.span[1]));
            points.iter().any(|point| {
                let off = point - edge.inside;
                let along = off.dot(&edge.axis);
                let deep = off.dot(&edge.into[side]);
                deep < setback - SAME && deep > -across && along > from + SAME && along < to - SAME
            })
        })
    }

    /// Where along a bent edge its wall `side` is left at the line the bend starts at.
    fn left(
        &self,
        at: usize,
        side: usize,
        plates: &[Shape],
    ) -> Result<Vec<[f64; 2]>, ConvertError> {
        let edge = &self.walls.edges[at];
        let into = &edge.into[side];
        let start = edge.inside + into * self.setback(at);
        let mut left = Vec::new();
        for face in plates[edge.walls[side]].faces() {
            let Some(normal) = FaceNormal::Outward.of(&face) else {
                continue;
            };
            let ends: Vec<Point3<f64>> = face.edges().flat_map(|edge| ends_of(&edge)).collect();
            let is_start = |point: &Point3<f64>| (point - start).dot(into).abs() < SAME;
            if (normal + into).norm() > 1e-6 || !ends.iter().all(is_start) {
                continue;
            }
            // Its ends on the inside and on the outside, which differ where the wall ends slanted.
            let level = [0.0, self.walls.thickness].map(|deep| {
                let on = ends.iter().map(|point| point - edge.inside);
                on.filter(|off| (off.dot(&edge.out[side]) - deep).abs() < SAME)
                    .map(|off| off.dot(&edge.axis))
                    .fold([f64::MAX, f64::MIN], |[from, to], at| {
                        [from.min(at), to.max(at)]
                    })
            });
            let lengths = level.map(|[from, to]| (to - from).max(0.0));
            let whole = f64::midpoint(lengths[0], lengths[1]) * self.walls.thickness;
            if (face.area().unwrap_or(0.0) - whole).abs() > 1e-4 * whole.max(1.0) {
                return Err(self.refused(at, BendRefusal::Uneven));
            }
            left.push([level[0][0].max(level[1][0]), level[0][1].min(level[1][1])]);
        }
        left.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Ok(left)
    }

    fn joins(&self, plates: &[Shape]) -> Result<Made, ConvertError> {
        let (mut joins, mut reliefs, mut open) = (Vec::new(), Vec::new(), Vec::new());
        let mut corners: Vec<Corner> = Vec::new();
        for (_, at) in self.bends {
            let left = [self.left(*at, 0, plates)?, self.left(*at, 1, plates)?];
            let mut ranges = Vec::new();
            for a in &left[0] {
                for b in &left[1] {
                    let range = [a[0].max(b[0]), a[1].min(b[1])];
                    if range[1] - range[0] > LEAST {
                        ranges.push((range, [*a, *b]));
                    }
                }
            }
            let (Some((first, _)), Some((last, _))) = (ranges.first(), ranges.last()) else {
                return Err(self.refused(*at, BendRefusal::NoRoom));
            };
            let (from, to) = (first[0], last[1]);
            let bent: f64 = ranges.iter().map(|(range, _)| range[1] - range[0]).sum();
            let is_open = left.iter().any(|side| {
                let parts = side.iter().map(|part| part[1].min(to) - part[0].max(from));
                parts.map(|part| part.max(0.0)).sum::<f64>() > bent + LEAST
            }) || left.iter().enumerate().any(|(side, parts)| {
                let ends = [parts[0][0], parts[parts.len() - 1][1]];
                (0..2).any(|end| self.ends_at_hole(*at, side, end, ends[end]))
            });
            if is_open {
                open.push(*at);
            }
            for (range, sides) in ranges {
                let mut join = Join { edge: *at, range };
                for end in 0..2 {
                    let towards: f64 = if end == 0 { 1.0 } else { -1.0 };
                    for (side, ends) in sides.iter().enumerate() {
                        if let Some(corner) = self.met(*at, side, end, ends[end]) {
                            let start = towards.mul_add(self.convert.relief, ends[end]);
                            if (start - join.range[end]) * towards > 0.0 {
                                join.range[end] = start;
                            }
                            // Both of its bends find it.
                            let is_same = |other: &Corner| {
                                let has = |own: &CornerEnd| {
                                    let mut ends = other.ends.iter();
                                    ends.any(|end| (end.edge, end.end) == (own.edge, own.end))
                                };
                                other.wall == corner.wall && corner.ends.iter().all(has)
                            };
                            if !corners.iter().any(is_same) {
                                corners.push(corner);
                            }
                        } else if self.runs_on(*at, side, range[end], towards, plates) {
                            let edge = &self.walls.edges[*at];
                            let past = self.walls.thickness.mul_add(edge.tan, self.setback(*at));
                            let outer = towards.mul_add(-self.convert.relief, range[end]);
                            reliefs.push(Relief {
                                edge: *at,
                                side,
                                end,
                                along: [range[end], outer],
                                before: past + SPARE,
                            });
                        }
                    }
                }
                if join.range[1] - join.range[0] < LEAST {
                    return Err(self.refused(*at, BendRefusal::NoRoom));
                }
                joins.push(join);
            }
        }
        Ok(Made {
            joins,
            reliefs,
            corners,
            open,
        })
    }

    /// The corner of its wall `side` that a bent edge ends in at the place `along` it, `None` when no other bend of
    /// that wall starts there. `end` tells whether it is the start or the end of the edge.
    fn met(&self, at: usize, side: usize, end: usize, along: f64) -> Option<Corner> {
        let edge = &self.walls.edges[at];
        let (wall, into) = (edge.walls[side], edge.into[side]);
        let away = if end == 0 { edge.axis } else { -edge.axis };
        let corner = edge.inside + into * self.setback(at) + edge.axis * along;
        self.bends.iter().find_map(|(_, other)| {
            let next = &self.walls.edges[*other];
            let near = (0..2).find(|side| next.walls[*side] == wall)?;
            let (off, next_into) = (corner - next.inside, next.into[near]);
            let along = off.dot(&next.axis);
            // The more slanted both meet, the further the corner lies from the end of the other edge.
            let setbacks = self.setback(at) + self.setback(*other);
            let turns = 1.0 + edge.tan + next.tan;
            let across = self.walls.thickness.mul_add(turns, setbacks);
            // None is needed at an inward corner, where the wall is cut back along both edges.
            let sin = away.dot(&next_into);
            let reach = 2.0 * across / sin;
            let is_met = *other != at
                && sin > TURNED
                && (off.dot(&next_into) - self.setback(*other)).abs() < 1e-4
                && along > next.span[0] - reach
                && along < next.span[1] + reach;
            let next_away = next.axis * next.axis.dot(&into).signum();
            is_met.then(|| Corner {
                wall,
                at: corner,
                ends: [
                    CornerEnd {
                        edge: at,
                        end,
                        away,
                        into,
                    },
                    CornerEnd {
                        edge: *other,
                        end: usize::from(next_away.dot(&next.axis) < 0.0),
                        away: next_away,
                        into: next_into,
                    },
                ],
            })
        })
    }

    /// Whether a wall goes on right past the end of a bend, nearer to the edge than where the bend starts.
    fn runs_on(&self, at: usize, side: usize, along: f64, towards: f64, plates: &[Shape]) -> bool {
        let edge = &self.walls.edges[at];
        let point = edge.inside
            + edge.into[side] * (self.setback(at) / 2.0)
            + edge.out[side] * (self.walls.thickness / 2.0)
            + edge.axis * ((4.0 * towards).mul_add(-SPARE, along));
        is_inside(&plates[edge.walls[side]], &[point])
    }

    /// The cut in a corner, whose walls stand square to the bends. Where they meet too deep in the wall it ends as
    /// deep as the relief instead.
    fn corner_relief(&self, corner: &Corner) -> Option<Named> {
        const DEEPEST: f64 = 2.0;
        // The wall across both bends is named after the first, so picks in another order don't change it.
        let [mut a, mut b] = corner.ends;
        if self.parent(b.edge) < self.parent(a.edge) {
            std::mem::swap(&mut a, &mut b);
        }
        let relief = self.convert.relief;
        let spare = SPARE.min(self.walls.thickness / 4.0);
        let side = |end: &CornerEnd| {
            let walls = self.walls.edges[end.edge].walls;
            (0..2).find(|side| walls[*side] == corner.wall)
        };
        let name = |end: &CornerEnd, wall| {
            let mut parents = vec![self.parent(end.edge)?];
            parents.extend(self.wall_name(&self.walls.edges[end.edge], side(end)?));
            let side = SIDES[end.end];
            Some(self.face_name(NameTag::FlangeRelief { side, wall }, parents))
        };
        let out = self.walls.edges[a.edge].out[side(&a)?];
        let base = corner.at - out * spare;
        let start = |end: &CornerEnd, deep: f64| base + end.away * relief + end.into * deep;
        let middle = a.away + b.away;
        let inner = 1.0 + a.away.dot(&b.away);
        let across = a.away.dot(&b.into);
        // How deep the walls meet for the width of the relief is the tangent of half the angle between both.
        let ends: Vec<(Point3<f64>, Option<TopoName>)> = if across <= DEEPEST * inner {
            vec![(
                base + middle * (relief / inner),
                name(&b, ReliefWall::Inner),
            )]
        } else {
            vec![
                (start(&a, relief), name(&a, ReliefWall::Back)),
                (start(&b, relief), name(&b, ReliefWall::Inner)),
            ]
        };
        let mut ring = vec![(start(&a, -spare), name(&a, ReliefWall::Inner))];
        ring.extend(ends);
        ring.push((start(&b, -spare), None));
        ring.push((base - middle * (spare / across), None));
        let through = 2.0f64.mul_add(spare, self.walls.thickness);
        polygon(&ring, &(out * through))
    }

    fn relief(&self, relief: &Relief) -> Option<Named> {
        let edge = &self.walls.edges[relief.edge];
        let into = edge.into[relief.side];
        let name = |wall| {
            let mut parents = vec![self.parent(relief.edge)?];
            parents.extend(self.wall_name(edge, relief.side));
            let side = SIDES[relief.end];
            Some(self.face_name(NameTag::FlangeRelief { side, wall }, parents))
        };
        let spare = SPARE.min(self.walls.thickness / 4.0);
        let start = edge.inside + into * self.setback(relief.edge) - edge.out[relief.side] * spare;
        let at = |along: f64, deep: f64| start + edge.axis * along + into * deep;
        let [inner, outer] = relief.along;
        let deep = self.convert.relief;
        let ring = [
            (at(inner, -relief.before), name(ReliefWall::Inner)),
            (at(inner, deep), name(ReliefWall::Back)),
            (at(outer, deep), name(ReliefWall::Outer)),
            (at(outer, -relief.before), None),
        ];
        let through = 2.0f64.mul_add(spare, self.walls.thickness);
        polygon(&ring, &(edge.out[relief.side] * through))
    }

    /// Whether both walls are still there right behind a bend, which another one's relief can take away.
    fn starts_on_walls(&self, join: &Join, plates: &[Shape]) -> bool {
        // So near that no slanted rim or relief reaches over the points beside the ends.
        const BEHIND: f64 = SPARE / 100.0;
        let edge = &self.walls.edges[join.edge];
        (0..2).all(|side| {
            let [from, to] = join.range;
            let behind = edge.inside
                + edge.into[side] * (self.setback(join.edge) + BEHIND)
                + edge.out[side] * (self.walls.thickness / 2.0);
            let points = [from + SPARE, f64::midpoint(from, to), to - SPARE];
            let points = points.map(|along| behind + edge.axis * along);
            is_inside(&plates[edge.walls[side]], &points)
        })
    }

    /// The middle of a bend's curve at the start of its edge.
    fn center(&self, edge: &WallEdge) -> Point3<f64> {
        let radius = self.convert.bend_radius;
        edge.inside + edge.into[0] * (radius * edge.tan) - edge.out[0] * radius
    }

    fn bend(&self, join: &Join) -> Option<Named> {
        let edge = &self.walls.edges[join.edge];
        let radius = self.convert.bend_radius;
        let center = self.center(edge) + edge.axis * join.range[0];
        // Counterclockwise from the first wall to the second, along the axis exactly or the faces are no cylinders.
        let turn = edge.axis * edge.out[0].cross(&edge.out[1]).dot(&edge.axis).signum();
        let at = |out: &Vector3<f64>, radius: f64| kernel_point(&(center + out * radius));
        let arc = |radius: f64, from: usize| {
            let [start, end] = [from, 1 - from].map(|side| at(&edge.out[side], radius));
            let normal = if from == 0 { turn } else { -turn };
            let normal = Direction::new(normal.x, normal.y, normal.z).ok()?;
            Edge::arc_around(&kernel_point(&center), &normal, &start, &end)
        };
        let outer = radius + self.walls.thickness;
        let line = |side: usize, from: f64, to: f64| {
            let out = &edge.out[side];
            Edge::line(&at(out, from), &at(out, to)).ok()
        };
        let parent = self.parent(join.edge)?;
        let name = |tag| Some(self.face_name(tag, vec![parent.clone()]));
        let face = |face| name(NameTag::FlangeBend { face });
        prism(
            &[
                (face(BendSide::Inside), arc(radius, 0)?),
                (None, line(1, radius, outer)?),
                (face(BendSide::Outside), arc(outer, 1)?),
                (None, line(0, outer, radius)?),
            ],
            &vector(&(edge.axis * (join.range[1] - join.range[0]))),
            SIDES.map(|side| name(NameTag::FlangeFlank { side })),
        )
    }

    /// Points spread through a bend, each with its weight in the volume.
    fn samples(&self, join: &Join) -> Vec<([f64; 3], f64)> {
        const COUNT: usize = 96;
        // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
        const STEPS: [f64; 3] = [
            0.819_172_513_396_164_4,
            0.671_043_606_703_789,
            0.549_700_477_901_970_1,
        ];
        let edge = &self.walls.edges[join.edge];
        let center = self.center(edge);
        let turn = 2.0 * math::atan2(edge.tan, 1.0);
        let across = (edge.out[1] - edge.out[0] * edge.out[0].dot(&edge.out[1])).normalize();
        let [from, to] = join.range;
        (1..=COUNT)
            .map(|n| {
                #[allow(clippy::cast_precision_loss)]
                let [along, turned, deep] = STEPS.map(|step| (n as f64).mul_add(step, 0.5).fract());
                let radius = deep.mul_add(self.walls.thickness, self.convert.bend_radius);
                let (sin, cos) = math::sin_cos(turned * turn);
                let point = center
                    + edge.axis * along.mul_add(to - from, from)
                    + (edge.out[0] * cos + across * sin) * radius;
                (point.into(), (to - from) * turn * radius)
            })
            .collect()
    }
}

/// The polygon swept `along`, each corner with the name of the face of the side that starts there.
fn polygon(ring: &[(Point3<f64>, Option<TopoName>)], along: &Vector3<f64>) -> Option<Named> {
    let next = ring.iter().cycle().skip(1);
    let sides = ring.iter().zip(next).map(|((from, name), (to, _))| {
        let side = Edge::line(&kernel_point(from), &kernel_point(to)).ok()?;
        Some((name.clone(), side))
    });
    prism(
        &sides.collect::<Option<Vec<_>>>()?,
        &vector(along),
        [None, None],
    )
}

/// Whether `piece` is no more than rounding of the kernel, too thin and too small to be missed.
fn is_crumb(piece: &Shape, volume: f64) -> bool {
    let around: f64 = piece.faces().filter_map(|face| face.area()).sum();
    // Of a thin piece the volume is its thickness times half of what is around it.
    volume < SPARE && 2.0 * volume < SPARE * around
}

fn ends_of(edge: &Edge) -> Vec<Point3<f64>> {
    edge.ends()
        .map_or_else(Vec::new, |(from, to)| vec![from.into(), to.into()])
}

/// Points along all edges of `shape`, the ends and the middle of straight ones.
fn points_of(shape: &Shape) -> Vec<Point3<f64>> {
    let of_edge = |edge: Edge| {
        let count = if edge.is_line() { 3 } else { 9 };
        edge.sample(count).unwrap_or_default()
    };
    let points = shape.edges().flat_map(of_edge);
    points.map(|point| point3(&point)).collect()
}

/// Whether all `points` lie in `solid`.
fn is_inside(solid: &Shape, points: &[Point3<f64>]) -> bool {
    let points: Vec<[f64; 3]> = points.iter().map(|point| (*point).into()).collect();
    solid
        .classify_points(&points, 1e-7)
        .is_some_and(|states| states.iter().all(|state| *state == PointState::Inside))
}
