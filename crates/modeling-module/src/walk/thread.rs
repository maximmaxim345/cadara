//! Real threads: a groove swept around a round wall, with a lead in where the wall ends free
//! and a run out where it doesn't (`docs/specs/thread.md`, How it builds).
//!
//! The lead in, run out and step, their share of the pitch, and the constants marked final shape every
//! saved thread, so they stay as they are (`docs/specs/thread.md`, What stays).

use super::{kernel_direction, kernel_point, point3, Check, WalkState};
use crate::operation::thread_step::{
    ThreadKind, ThreadLength, ThreadProfile, ThreadStep, MIN_COVER,
};
use crate::step_error::{FarWall, Length, StepNote, ThreadError};
use crate::topo::name::{CapSide, NameTag, SubshapeKind, ThreadFace, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Axis, PlaneAxis, Point, Transformation};
use occara::pipe_shell::PipeShell;
use occara::shape::{AddableToWire, Edge, Face, PointState, Shape, ShapeHistory, Wire};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use uuid::Uuid;

mod ridge;

/// The most turns a thread may have.
const MAX_TURNS: f64 = 100.0;
/// The fewest turns a thread may have.
const MIN_TURNS: f64 = 2.0;
/// The turns from which a thread builds slowly.
const MANY_TURNS: f64 = 30.0;
/// The thinnest thread most printers make, in mm.
const FINEST: f64 = 6.0;
/// The play that leaves two halves too little to hold on to, in pitches.
const MOST_PLAY: f64 = 0.2;
/// Walls nearer to the crest than this, in mm, keep their diameter. Final.
const SAME_RADIUS: f64 = 2e-3;
/// Where the turned faces close around the axis, in radians from the groove's start. Final.
///
/// The wall and every turn of the groove have an edge at 0, and one more there makes some cuts invalid.
const SEAM: f64 = 0.5;
/// How much a face must look away from the wall above it to be one below the wall, 1 for the bore of a tube.
/// The corner of a hexagon socket has 0.87, that of a triangular one 0.5.
const FACES_AWAY: f64 = 0.4;
/// Points spread through each tool for the checks of its cut.
const SAMPLES: usize = 384;

/// The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
const SPREAD: [f64; 3] = [
    0.819_172_513_396_164_4,
    0.671_043_606_703_789,
    0.549_700_477_901_970_1,
];

/// How a wall ends where a thread begins or stops.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// The wall ends in empty space at a flat face, so the thread starts with a cone.
    Free,
    /// The wall narrows from its end on, over `reach` mm, so the thread runs out through that.
    Tapered { reach: f64 },
    /// Material stands in the way or the wall goes on, so the thread stops on the wall.
    Closed,
}

/// The wall of a rod or a hole, seen from the end its thread starts at.
struct Wall {
    solid: Shape,
    /// The point of the axis at the thread's start.
    origin: Point3<f64>,
    /// Along the axis into the wall.
    along: Vector3<f64>,
    /// Across the axis, where the groove starts.
    out: Vector3<f64>,
    radius: f64,
    length: f64,
    boss: bool,
    start: End,
    end: End,
    /// The names of the faces the wall is made of, the picked one's first.
    names: Vec<TopoName>,
    /// The names of the faces beside the wall.
    beside: HashSet<TopoName>,
}

/// A point of a half plane through the axis: how far along it, and how deep below the crest.
type Along = [f64; 2];

/// The corners of an outline, each with the face the side after it makes.
type Outline = Vec<(Along, Option<ThreadFace>)>;

/// What a thread removes, as outlines in the half plane through the axis.
struct Cut {
    profile: ThreadProfile,
    /// What the turning removes. Empty when it removes nothing.
    turned: Vec<Outline>,
    /// Where the groove is cut.
    trim: Outline,
    /// How deep the groove reaches above the crest.
    above: f64,
    /// Where the groove's middle starts and ends along the axis.
    from: f64,
    to: f64,
}

impl WalkState<'_> {
    pub(super) fn apply_thread(&mut self, step: Uuid, thread: &ThreadStep) {
        if thread.faces.is_empty() {
            return;
        }
        let faces: Vec<Face> = thread
            .faces
            .iter()
            .flat_map(|reference| self.names.resolve_all(reference))
            .filter_map(Shape::as_face)
            .collect();
        let (_, unresolved) = self.names.resolve_each(&thread.faces, Shape::as_face);
        if unresolved {
            self.lose_faces(step, &thread.faces);
            self.fail(step, ThreadError::MissingFace);
            return;
        }
        let mut walls: Vec<Wall> = Vec::new();
        for face in &faces {
            match self.thread_wall(thread, face) {
                Ok(wall) if walls.iter().any(|other| other.is_same(&wall)) => {}
                Ok(wall) => walls.push(wall),
                Err(e) => return self.fail(step, e),
            }
        }
        let before = (self.names.clone(), self.body.clone());
        // Each solid only meets the tools of its own walls, so a screw and its nut stay apart.
        let mut left: Vec<&Wall> = walls.iter().collect();
        while let Some(first) = left.first().copied() {
            let (own, others): (Vec<&Wall>, Vec<&Wall>) = left
                .into_iter()
                .partition(|wall| wall.solid.is_same(&first.solid));
            // The model with the thread shows it, not its tools.
            let shown = self.preview_step.take();
            let made = match thread.kind {
                ThreadKind::Screw => self.cut_threads(step, thread, &own),
                ThreadKind::JarLid => self.raise_ridges(step, thread, &own),
            };
            self.preview_step = shown;
            if let Err(e) = made {
                (self.names, self.body) = before;
                return self.fail(step, e);
            }
            left = others;
        }
        let wide = far_wall(thread, &walls).map(|wall| StepNote::sized(step, wall));
        let others = advice(thread, &walls).into_iter();
        let others = others.map(|message| StepNote::new(step, message));
        self.notes.extend(wide.into_iter().chain(others));
    }

    /// Cuts the thread into `walls`, which all belong to one solid.
    fn cut_threads(
        &mut self,
        step: Uuid,
        thread: &ThreadStep,
        walls: &[&Wall],
    ) -> Result<(), ThreadError> {
        let mut tools = Vec::new();
        let mut check = Check::empty();
        for wall in walls {
            let cut = Cut::of(thread, wall)?;
            let mut names = NameRegistry::default();
            let frame = cut.frame(wall, thread.left_handed);
            let tool = cut
                .tool(&frame, step, &mut names)
                .ok_or(ThreadError::Kernel)?;
            // What is left of a turned wall takes all of its names, which join the ones there.
            for (name, live) in names.entries() {
                let crest = wall.names.first() == Some(name.as_ref());
                let others = wall.names.iter().skip(1).filter(|_| crest);
                for name in std::iter::once(name.as_ref()).chain(others) {
                    for sub in live.iter() {
                        self.names.insert_live(name.clone(), sub.clone());
                    }
                }
            }
            check.add(self.volume_of(&tool), cut.samples(&frame));
            tools.push(tool);
        }
        let solids: Vec<Shape> = walls.iter().map(|wall| wall.solid.clone()).collect();
        self.subtract_from_solids(
            step,
            &tools,
            NameRegistry::default(),
            Some(check),
            |solid| solids.iter().any(|own| own.is_same(solid)),
        )
        .map_err(|_| ThreadError::Kernel)?;
        self.judge_threads(step, walls)
    }

    /// Whether the threads just cut into `walls` took only what lies on the walls.
    fn judge_threads(&self, step: Uuid, walls: &[&Wall]) -> Result<(), ThreadError> {
        let faces: Vec<Face> = self.body.faces().collect();
        // The sides of the tools without a name lie clear of the wall, so only what stands on it keeps a face of one.
        if faces
            .iter()
            .any(|face| self.names.name_of(&Shape::from_face(face)).is_none())
        {
            return Err(ThreadError::Blocked);
        }
        let mut around: HashMap<u64, Vec<&Face>> = HashMap::new();
        for face in &faces {
            for edge in face.edges() {
                around
                    .entry(Shape::from_edge(&edge).identity_hash())
                    .or_default()
                    .push(face);
            }
        }
        let whole = walls.iter().all(|wall| {
            // The pieces of a wall cut in two share the names of their threads.
            let pieces = walls
                .iter()
                .filter(|other| other.names.first() == wall.names.first());
            let beside: HashSet<&TopoName> = pieces.flat_map(|piece| &piece.beside).collect();
            let groove: Vec<&Face> = faces
                .iter()
                .filter(|face| self.in_groove_of(face, step, wall))
                .collect();
            let opens = groove.iter().flat_map(|face| face.edges()).any(|edge| {
                let sharing = around.get(&Shape::from_edge(&edge).identity_hash());
                sharing
                    .into_iter()
                    .flatten()
                    .any(|face| self.lies_under(face, &edge, wall, &beside))
            });
            !groove.is_empty() && !opens
        });
        if whole {
            Ok(())
        } else {
            Err(ThreadError::CutThrough)
        }
    }

    /// Whether `face` belongs to the groove `step` cut into `wall`.
    fn in_groove_of(&self, face: &Face, step: Uuid, wall: &Wall) -> bool {
        self.names
            .name_of(&Shape::from_face(face))
            .is_some_and(|name| {
                name.step == step
                    && name.parents.first() == wall.names.first()
                    && matches!(name.tag, NameTag::Thread { face, .. } if face.in_groove())
            })
    }

    /// Whether `face` closes the material below `wall` at `edge`, like the bore of a tube, rather than cross the wall.
    fn lies_under(
        &self,
        face: &Face,
        edge: &Edge,
        wall: &Wall,
        beside: &HashSet<&TopoName>,
    ) -> bool {
        let own = self.names.names_of(&Shape::from_face(face));
        let crosses = own.iter().any(|name| {
            // The flanks of a thread below lean too little to tell, but its other faces meet the groove as well.
            matches!(
                name.tag,
                NameTag::Thread {
                    face: ThreadFace::Flank { .. },
                    ..
                }
            ) || wall.names.contains(name)
                || beside.contains(name)
        });
        if crosses {
            return false;
        }
        // Where a groove opens into a narrow hole, only the middle of the edge lies right above it.
        edge.sample(5).into_iter().flatten().any(|point| {
            let at = point3(&point);
            let from = at - wall.origin;
            let out = from - wall.along * from.dot(&wall.along);
            let to_wall = if wall.boss { out } else { -out };
            face.normal_at(&point)
                .zip(to_wall.try_normalize(1e-9))
                .is_some_and(|(normal, to_wall)| {
                    let (x, y, z) = normal.get_components();
                    Vector3::new(x, y, z).dot(&to_wall) < -FACES_AWAY
                })
        })
    }

    /// The wall `face` lies on and how it ends.
    fn thread_wall(&self, thread: &ThreadStep, face: &Face) -> Result<Wall, ThreadError> {
        let (radius, span) = face
            .cylinder_radius()
            .zip(face.cylinder_span())
            .ok_or(ThreadError::NotRound)?;
        let [low, high] = [span.start, span.end].map(Point3::from);
        let length = (high - low).norm();
        let up = (high - low)
            .try_normalize(1e-9)
            .ok_or(ThreadError::NotRound)?;
        // Faces of one step start alike whichever way the kernel turned their axes.
        let (low, high, up) = if points_up(&up) {
            (low, high, up)
        } else {
            (high, low, -up)
        };
        let sub = Shape::from_face(face);
        let solid = self
            .body
            .solids()
            .into_iter()
            .find(|solid| solid.faces().any(|f| Shape::from_face(&f).is_same(&sub)))
            .ok_or(ThreadError::MissingFace)?;
        let (own, others): (Vec<Face>, Vec<Face>) = solid
            .faces()
            .partition(|other| same_wall(other, radius, span.boss, &low, &up, length));
        let covered: f64 = own.iter().filter_map(Face::area).sum();
        if covered < TAU * radius * length * MIN_COVER {
            return Err(ThreadError::PartOfTurn);
        }
        let (crest, lead) = match thread.kind {
            ThreadKind::Screw => {
                let profile = thread.profile(span.boss);
                (profile.crest, lead_depth(&profile))
            }
            ThreadKind::JarLid => (radius, 0.1 * thread.pitch),
        };
        let probe = Probe {
            solid: &solid,
            radius,
            boss: span.boss,
            crest,
            lead,
            pitch: thread.pitch,
        };
        let (at_low, mut low_past) = probe.end(&low, &-up);
        let (at_high, mut high_past) = probe.end(&high, &up);
        // A ridge stands on the wall alone, while a groove goes on through a small chamfer.
        if thread.kind == ThreadKind::JarLid {
            (low_past, high_past) = (0.0, 0.0);
        }
        // The thread starts at a free end, and at the upper one when both are alike.
        let from_low = (at_low != End::Closed && at_high == End::Closed) != thread.flipped;
        let full = length + low_past + high_past;
        let (origin, along, start, end) = if from_low {
            (low - up * low_past, up, at_low, at_high)
        } else {
            (high + up * high_past, -up, at_high, at_low)
        };
        let mut names: Vec<TopoName> = Vec::new();
        for face in std::iter::once(face).chain(&own) {
            for name in self.names.names_of(&Shape::from_face(face)) {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        let edges = |face: &Face| {
            let edges = face.edges();
            edges.map(|edge| Shape::from_edge(&edge).identity_hash())
        };
        let rim: HashSet<u64> = own.iter().flat_map(edges).collect();
        let beside = others
            .iter()
            .filter(|face| edges(face).any(|edge| rim.contains(&edge)))
            .flat_map(|face| self.names.names_of(&Shape::from_face(face)))
            .cloned()
            .collect();
        Ok(Wall {
            names,
            beside,
            out: start_side(&along),
            solid,
            origin,
            along,
            radius,
            length: full,
            boss: span.boss,
            start,
            end,
        })
    }
}

/// The first of `walls` a screw takes more off than the depth of its groove, or widens by more.
fn far_wall(thread: &ThreadStep, walls: &[Wall]) -> Option<FarWall> {
    if thread.kind != ThreadKind::Screw {
        return None;
    }
    walls.iter().find_map(|wall| {
        let profile = thread.profile(wall.boss);
        let off = (wall.radius - profile.crest).abs();
        (off > profile.depth).then(|| FarWall {
            boss: wall.boss,
            across: Length::mm(wall.radius * 2.0),
            off: Length::mm(off * 2.0),
            size: (thread.size.as_ref())
                .map_or_else(|| thread.label(), |size| size.designation.clone()),
        })
    })
}

/// What to know about a thread that builds but may not print or hold.
fn advice(thread: &ThreadStep, walls: &[Wall]) -> Vec<String> {
    let turns = walls.iter().map(|wall| thread.turns(wall.length));
    let turns = turns.fold(0.0, f64::max);
    let mut lines = Vec::new();
    let screw = thread.kind == ThreadKind::Screw;
    if screw && thread.diameter < FINEST {
        lines.push(
            "Too fine for most printers. Use M6 or larger, or a heat-set insert.".to_string(),
        );
    }
    if screw && thread.play > MOST_PLAY * thread.pitch {
        lines.push(
            "With this much play a screw and its nut barely hold. Enter less play.".to_string(),
        );
    }
    if !screw && thread.play > ridge::MOST_PLAY * thread.pitch {
        lines.push("With this much play a lid barely holds. Enter less play.".to_string());
    }
    if turns >= MANY_TURNS {
        lines.push(format!(
            "This thread has {turns:.0} turns, so every change takes some seconds."
        ));
    }
    lines
}

/// Whether an axis along `v` points up, the way a coil's axis does (`docs/specs/coil.md`).
fn points_up(v: &Vector3<f64>) -> bool {
    [v.z, v.y, v.x]
        .into_iter()
        .find(|c| c.abs() > 1e-6)
        .is_none_or(|c| c > 0.0)
}

/// Where a thread along `along` starts around its axis. Final.
fn start_side(along: &Vector3<f64>) -> Vector3<f64> {
    let reference = if along.x.abs() > 0.9 {
        Vector3::y()
    } else {
        Vector3::x()
    };
    (reference - along * reference.dot(along)).normalize()
}

/// Whether `face` lies on the wall of `radius` that runs `length` from `low` along `up`.
fn same_wall(
    face: &Face,
    radius: f64,
    boss: bool,
    low: &Point3<f64>,
    up: &Vector3<f64>,
    length: f64,
) -> bool {
    let Some(span) = face.cylinder_span().filter(|span| span.boss == boss) else {
        return false;
    };
    let along = [span.start, span.end].map(|end| (Point3::from(end) - low).dot(up));
    let off_axis = (Point3::from(span.start) - low - up * along[0]).norm();
    let ends = [along[0].min(along[1]), along[0].max(along[1])];
    face.cylinder_radius()
        .is_some_and(|other| (other - radius).abs() < 1e-6)
        && off_axis < 1e-6
        && (Point3::from(span.end) - low - up * along[1]).norm() < 1e-6
        && ends[0] < length - 1e-6
        && ends[1] > 1e-6
}

impl Wall {
    fn is_same(&self, other: &Self) -> bool {
        (self.origin - other.origin).norm() < 1e-6
            && self.boss == other.boss
            && (self.radius - other.radius).abs() < 1e-6
            && (self.along - other.along).norm() < 1e-6
    }
}

/// Looks for material around the end of a wall.
struct Probe<'a> {
    solid: &'a Shape,
    radius: f64,
    boss: bool,
    /// The radius the depths count from.
    crest: f64,
    /// How deep the thread's lead in goes.
    lead: f64,
    pitch: f64,
}

impl Probe<'_> {
    /// Whether the solid has material anywhere around the axis at `depth` below the crest, for each of `past` beyond `at` along `away`.
    fn material(
        &self,
        at: &Point3<f64>,
        away: &Vector3<f64>,
        radius: f64,
        past: &[f64],
    ) -> Vec<bool> {
        const AROUND: u32 = 24;
        let x = start_side(away);
        let y = away.cross(&x);
        let points: Vec<[f64; 3]> = past
            .iter()
            .flat_map(|past| {
                (0..AROUND).map(move |k| {
                    let (sin, cos) = ((f64::from(k) + 0.37) / f64::from(AROUND) * TAU).sin_cos();
                    let p = at + away * *past + (x * cos + y * sin) * radius;
                    [p.x, p.y, p.z]
                })
            })
            .collect();
        self.solid.classify_points(&points, 1e-7).map_or_else(
            || vec![true; past.len()],
            |states| {
                states
                    .chunks(AROUND as usize)
                    .map(|around| around.contains(&PointState::Inside))
                    .collect()
            },
        )
    }

    /// How the wall ends at `at`, looking `away` from it, and how far past that the part itself ends.
    fn end(&self, at: &Point3<f64>, away: &Vector3<f64>) -> (End, f64) {
        const STEPS: u32 = 30;
        let pitch = self.pitch;
        let into: f64 = if self.boss { -1.0 } else { 1.0 };
        let past: Vec<f64> = (1..=STEPS).map(|k| f64::from(k) * 0.1 * pitch).collect();
        let material = |depth: f64, past: &[f64]| {
            let radius = into.mul_add(depth, self.crest);
            self.material(at, away, radius, past)
        };
        let beside = (0.005 * into).mul_add(-pitch, self.radius);
        let free = self
            .material(at, away, beside, &past)
            .iter()
            .take_while(|blocked| !**blocked)
            .count();
        // Where the material at `depth` ends, `None` when it goes on for as far as the wall is free.
        let ends = |depth: f64| {
            let inside = material(depth, &past)
                .iter()
                .take_while(|inside| **inside)
                .count();
            if inside >= free.saturating_sub(3) {
                return None;
            }
            if inside == 0 {
                return Some(0.0);
            }
            let (mut low, mut high) = (past[inside - 1], past[inside]);
            for _ in 0..20 {
                let middle = f64::midpoint(low, high);
                if material(depth, &[middle])[0] {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            Some(high)
        };
        let lead = self.lead;
        let Some(end) = ends(lead) else {
            return (End::Closed, 0.0);
        };
        // A chamfer deeper than the lead in goes on where the lead in would start.
        let deeper = ends(LEAD_PAST.mul_add(pitch, lead)).unwrap_or(f64::INFINITY) - end;
        if deeper > 0.02 * pitch && deeper < 0.5 * pitch {
            (End::Tapered { reach: end }, 0.0)
        } else {
            (End::Free, end)
        }
    }
}

/// How far the tools reach past a free end, in pitches.
const LEAD_PAST: f64 = 0.1;

/// How deep the lead in goes below the crest at the end of the part, a little deeper than the groove. Final.
const fn lead_depth(profile: &ThreadProfile) -> f64 {
    0.05_f64.mul_add(profile.pitch, profile.depth)
}

/// The sizes of the outlines at the ends of a thread, in mm.
struct EndShape {
    /// How far the wall stands above the crest, 0 when it isn't turned.
    high: f64,
    /// Where the outlines end above the wall, as a depth.
    top: f64,
    lead: f64,
    /// Where the turned part stops, counted from a closed end.
    foot: f64,
    /// Below the bottom of the groove.
    deep: f64,
    /// How far the groove's outline ends above the crest.
    clear: f64,
    /// How far a groove that runs out goes along the wall per depth.
    rise: f64,
    pitch: f64,
}

impl EndShape {
    /// The outlines of the turning and of the groove at an `end`, counted from it into the wall.
    fn outlines(&self, end: End, side: CapSide) -> (Outline, Outline) {
        let &Self {
            high,
            top,
            lead,
            foot,
            deep,
            clear,
            rise,
            pitch,
        } = self;
        let turns_down = high > 0.0;
        let through = |past: f64| vec![([-past, -clear], None), ([-past, deep], None)];
        match end {
            End::Free => {
                let past = LEAD_PAST * pitch;
                let foot = if turns_down { 0.0 } else { top };
                let turned = vec![
                    ([-past, top], None),
                    ([-past, lead + past], Some(ThreadFace::LeadIn { side })),
                    ([lead - foot, foot], None),
                ];
                (turned, through(past))
            }
            End::Tapered { reach } => {
                let past = 0.3_f64.mul_add(pitch, reach);
                let turned = if turns_down {
                    vec![([-past, top], None), ([-past, 0.0], None)]
                } else {
                    Vec::new()
                };
                (turned, through(past))
            }
            End::Closed => {
                let turned = if turns_down {
                    let step = 0.02_f64.mul_add(pitch, high);
                    vec![
                        ([foot - step, top], None),
                        ([foot - step, -step], Some(ThreadFace::Shoulder { side })),
                        ([foot, 0.0], None),
                    ]
                } else {
                    Vec::new()
                };
                // Where the groove has run out.
                let gone = 0.05_f64.mul_add(pitch, foot);
                let groove = vec![
                    (
                        [clear.mul_add(-rise, gone), -clear],
                        Some(ThreadFace::RunOut { side }),
                    ),
                    ([deep.mul_add(rise, gone), deep], None),
                ];
                (turned, groove)
            }
        }
    }
}

impl Cut {
    fn of(thread: &ThreadStep, wall: &Wall) -> Result<Self, ThreadError> {
        let profile = thread.profile(wall.boss);
        let ThreadProfile {
            crest,
            depth,
            pitch,
            ..
        } = profile;
        // How far the wall stands above the crest.
        let over = if wall.boss {
            wall.radius - crest
        } else {
            crest - wall.radius
        };
        let lead = lead_depth(&profile);
        let least = if wall.boss { lead } else { 0.0 };
        if crest <= 0.25_f64.mul_add(pitch, least) {
            return Err(ThreadError::TooCoarse);
        }
        if -over > depth / 2.0 {
            return Err(if wall.boss {
                ThreadError::TooThin
            } else {
                ThreadError::TooWide
            });
        }
        let distance = match thread.length {
            // What a shorter length would leave of the wall is no use, so it takes the thread too.
            ThreadLength::Distance { length } if length < 0.25_f64.mul_add(-pitch, wall.length) => {
                Some(length)
            }
            _ => None,
        };
        let turns = distance.unwrap_or(wall.length) / pitch;
        if turns < MIN_TURNS {
            return Err(ThreadError::TooShort);
        }
        if turns > MAX_TURNS {
            return Err(ThreadError::TooLong);
        }
        // A crest this near to the wall is the wall itself.
        let over = if over.abs() < SAME_RADIUS { 0.0 } else { over };
        let turns_down = over > 0.0;
        let high = over.max(0.0);
        // The outlines end this much above the wall, inside a hole short of its axis.
        let beyond = if wall.boss {
            0.1 * pitch
        } else {
            (0.1 * pitch).min(wall.radius / 2.0)
        };
        let above = 0.05 * pitch;
        let far = [wall.end, End::Closed][usize::from(distance.is_some())];
        let length = distance.unwrap_or(wall.length);
        let margin = if distance.is_some() { 0.0 } else { 0.05 };
        let shape = EndShape {
            high,
            top: -(high + beyond),
            lead,
            foot: pitch.mul_add(margin, high),
            deep: 0.1_f64.mul_add(pitch, depth),
            clear: 2.0 * above,
            rise: pitch / depth,
            pitch,
        };
        let (mut start_turned, start_groove) = shape.outlines(wall.start, CapSide::Start);
        let (end_turned, end_groove) = shape.outlines(far, CapSide::End);
        if let Some((_, face)) = start_turned.last_mut().filter(|_| turns_down) {
            *face = Some(ThreadFace::Crest);
        }
        let turned = if turns_down {
            vec![joined(start_turned, end_turned, length)]
        } else {
            let mirrored = joined(Vec::new(), end_turned, length);
            [start_turned, mirrored]
                .into_iter()
                .filter(|outline| !outline.is_empty())
                .collect()
        };
        let trim = joined(start_groove, end_groove, length);
        if trim.windows(2).any(|pair| {
            pair[1].0[1] >= shape.deep && pair[0].0[1] >= shape.deep && pair[1].0[0] <= pair[0].0[0]
        }) {
            return Err(ThreadError::TooShort);
        }
        let reach =
            |pick: fn(f64, f64) -> f64, from: f64| trim.iter().map(|(p, _)| p[0]).fold(from, pick);
        // The groove starts and ends outside of its trim, so none of the sweep's flat ends is left.
        let margin = 0.6 * pitch;
        Ok(Self {
            profile,
            from: reach(f64::min, f64::INFINITY) - margin,
            to: reach(f64::max, f64::NEG_INFINITY) + margin,
            turned,
            trim,
            above,
        })
    }

    /// Where the depths of the cut lie on `wall`.
    const fn frame<'a>(&self, wall: &'a Wall, left_handed: bool) -> Frame<'a> {
        Frame {
            wall,
            crest: self.profile.crest,
            left_handed,
        }
    }

    /// The solid the thread removes from the wall of `frame`, its faces named into `names`.
    fn tool(&self, frame: &Frame<'_>, step: Uuid, names: &mut NameRegistry) -> Option<Shape> {
        let mut found = NameRegistry::default();
        let groove = self.groove(frame, step, &mut found)?;
        let mut rings = Vec::new();
        for outline in &self.turned {
            rings.push(frame.ring(outline, step, &mut found)?);
        }
        let tool = if rings.is_empty() {
            groove
        } else {
            let op = groove.fuse_all_op(&rings);
            let tool = op.shape().ok()?;
            found.apply_history(&op, &tool);
            tool
        };
        names.merge(found);
        Some(tool)
    }

    /// The solid of the groove, cut to its trim.
    fn groove(&self, frame: &Frame<'_>, step: Uuid, found: &mut NameRegistry) -> Option<Shape> {
        let deep = self.profile.depth;
        let points = [
            (-self.above, -1.0),
            (deep, -1.0),
            (deep, 1.0),
            (-self.above, 1.0),
        ]
        .map(|(depth, side)| {
            let along = self.profile.half_width(depth).mul_add(side, self.from);
            frame.at(&frame.wall.out, [along, depth])
        });
        // The fourth side lies above the wall, so none of its face is left.
        let faces = [
            Some(ThreadFace::Flank {
                side: CapSide::Start,
            }),
            Some(ThreadFace::Root),
            Some(ThreadFace::Flank { side: CapSide::End }),
            None,
        ];
        let section = (0..4)
            .map(|i| Some((Edge::line(&points[i], &points[(i + 1) % 4]).ok()?, faces[i])))
            .collect::<Option<Vec<_>>>()?;
        let winding = Winding {
            from: self.from,
            to: self.to,
            middle: deep / 2.0,
            pitch: self.profile.pitch,
        };
        let groove = frame.wound(&section, winding, &self.trim, step, found)?;
        let expected = self.groove_volume(frame);
        ((groove.volume() - expected).abs() <= expected * 1e-3).then_some(groove)
    }

    /// The volume of the groove inside its trim, which covers the same share of a turn at every place along it.
    fn groove_volume(&self, frame: &Frame<'_>) -> f64 {
        let (low, high) = (-self.above, self.profile.depth);
        // Along the depth the trim's length and the groove's width are straight, so Simpson's rule is exact.
        let at = |depth: f64| {
            let [from, to] = self.trimmed(depth);
            TAU * frame.radius(depth) * 2.0 * self.profile.half_width(depth) / self.profile.pitch
                * (to - from)
        };
        (high - low) / 6.0 * 4.0_f64.mul_add(at(f64::midpoint(low, high)), at(low) + at(high))
    }

    /// Where the trim begins and ends along the axis at `depth`.
    fn trimmed(&self, depth: f64) -> [f64; 2] {
        across(&self.trim, depth).unwrap_or([0.0; 2])
    }

    /// Points spread evenly through the tool, each with its share of the volume.
    fn samples(&self, frame: &Frame<'_>) -> Vec<([f64; 3], f64)> {
        let depths = self
            .turned
            .iter()
            .flatten()
            .map(|(p, _)| p[1])
            .chain([-self.above, self.profile.depth]);
        let (low, high) = depths.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), d| {
            (low.min(d), high.max(d))
        });
        let mut samples = Vec::with_capacity(SAMPLES);
        for n in 1..=SAMPLES * 16 {
            if samples.len() == SAMPLES {
                break;
            }
            #[allow(clippy::cast_precision_loss)]
            let [turn, deep, far] = SPREAD.map(|step| (n as f64).mul_add(step, 0.5).fract());
            let depth = deep.mul_add(high - low, low);
            let along = far.mul_add(self.to - self.from, self.from);
            let turned = self
                .turned
                .iter()
                .any(|outline| within(outline, [along, depth]));
            let [from, to] = self.trimmed(depth);
            // How far the point lies from the middle of the nearest turn of the groove.
            let turns = (along - self.from) / self.profile.pitch - turn;
            let off = (turns - turns.round()).abs() * self.profile.pitch;
            let grooved = depth > -self.above
                && depth < self.profile.depth
                && along > from
                && along < to
                && off < self.profile.half_width(depth);
            if !(turned || grooved) {
                continue;
            }
            samples.push(frame.sample(turn, [along, depth]));
        }
        samples
    }
}

/// The half plane through the axis of `wall` a thread is drawn in, its depths counted from `crest` into the material.
struct Frame<'a> {
    wall: &'a Wall,
    /// The radius at depth 0.
    crest: f64,
    left_handed: bool,
}

/// How a section winds around the axis.
#[derive(Clone, Copy)]
struct Winding {
    /// Where the section's middle starts and ends along the axis.
    from: f64,
    to: f64,
    /// The depth of the helix it follows.
    middle: f64,
    pitch: f64,
}

impl Frame<'_> {
    fn radius(&self, depth: f64) -> f64 {
        if self.wall.boss {
            self.crest - depth
        } else {
            self.crest + depth
        }
    }

    /// The point `along` and `depth` show in the half plane on the side `out` of the axis.
    fn at(&self, out: &Vector3<f64>, [along, depth]: Along) -> Point {
        let wall = self.wall;
        kernel_point(&(wall.origin + wall.along * along + out * self.radius(depth)))
    }

    /// The point `turn` around the axis from where the thread starts, weighing its share of a turn.
    fn sample(&self, turn: f64, [along, depth]: Along) -> ([f64; 3], f64) {
        let wall = self.wall;
        let side = wall.along.cross(&wall.out) * if self.left_handed { -1.0 } else { 1.0 };
        let radius = self.radius(depth);
        let (sin, cos) = (turn * TAU).sin_cos();
        let point = wall.origin + wall.along * along + (wall.out * cos + side * sin) * radius;
        ([point.x, point.y, point.z], radius)
    }

    /// The name of a face `step` makes on the wall.
    fn name(&self, step: Uuid, face: ThreadFace, turn: u32) -> TopoName {
        match (face, self.wall.names.first()) {
            (ThreadFace::Crest, Some(wall)) => wall.clone(),
            (_, wall) => TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::Thread { face, turn },
                parents: wall.into_iter().cloned().collect(),
            },
        }
    }

    /// The solid `outline` makes turned around the axis.
    fn ring(
        &self,
        outline: &[(Along, Option<ThreadFace>)],
        step: Uuid,
        found: &mut NameRegistry,
    ) -> Option<Shape> {
        let wall = self.wall;
        let out = wall.out * SEAM.cos() + wall.along.cross(&wall.out) * SEAM.sin();
        let at = |point: Along| self.at(&out, point);
        let edges = outline
            .iter()
            .zip(outline.iter().cycle().skip(1))
            .map(|((from, _), (to, _))| Edge::line(&at(*from), &at(*to)).ok())
            .collect::<Option<Vec<_>>>()?;
        let (face, sides) = face_of(edges.iter())?;
        let along = kernel_direction(&wall.along).ok()?;
        let turned = face.revolve_op(&Axis::new(&kernel_point(&wall.origin), &along), TAU);
        let solid = turned.shape().ok()?;
        for (side, (_, made)) in sides.iter().zip(outline) {
            let Some(made) = made else { continue };
            for shape in turned.generated(&Shape::from_edge(side)) {
                found.insert(self.name(step, *made, 0), shape);
            }
        }
        Some(solid)
    }

    /// The solid of `section`, whose edges name the face each sweeps, wound around the axis and cut to `trim`.
    fn wound(
        &self,
        section: &[(Edge, Option<ThreadFace>)],
        winding: Winding,
        trim: &[(Along, Option<ThreadFace>)],
        step: Uuid,
        found: &mut NameRegistry,
    ) -> Option<Shape> {
        let wall = self.wall;
        let (face, sides) = face_of(section.iter().map(|(edge, _)| edge))?;
        let along = kernel_direction(&wall.along).ok()?;
        let start = kernel_point(&(wall.origin + wall.along * winding.from));
        let pipe = PipeShell::coil(
            &face,
            &Axis::new(&start, &along),
            &kernel_direction(&wall.out).ok()?,
            self.radius(winding.middle),
            winding.pitch,
            (winding.to - winding.from) / winding.pitch,
        );
        let mut swept = pipe.shape().ok()?;
        for (side, (_, made)) in sides.iter().zip(section) {
            let Some(made) = made else { continue };
            for (turn, shape) in (0..).zip(pipe.generated(&Shape::from_edge(side))) {
                found.insert(self.name(step, *made, turn), shape);
            }
        }
        if self.left_handed {
            let mirror = PlaneAxis::new(
                &kernel_point(&wall.origin),
                &kernel_direction(&wall.along.cross(&wall.out)).ok()?,
            );
            let op = swept.transform_op(&Transformation::plane_mirror(&mirror));
            swept = op.shape().ok()?;
            found.apply_history(&op, &swept);
        }
        let trim = self.ring(trim, step, found)?;
        let op = swept.intersect_op(&trim);
        let wound = op.shape().ok()?;
        found.apply_history(&op, &wound);
        Some(wound)
    }
}

/// The outline from `start` to `end`, which is counted back from `length`.
fn joined(start: Outline, end: Outline, length: f64) -> Outline {
    // A face belongs to the side after its point, which is the point before it seen from the other end.
    let faces: Vec<_> = end.iter().map(|(_, face)| *face).collect();
    let back = end
        .into_iter()
        .enumerate()
        .rev()
        .map(|(i, ([along, depth], _))| {
            let face = i.checked_sub(1).and_then(|before| faces[before]);
            ([length - along, depth], face)
        });
    start.into_iter().chain(back).collect()
}

/// Where a convex `outline` begins and ends along the axis at `depth`, `None` where it isn't.
fn across(outline: &[(Along, Option<ThreadFace>)], depth: f64) -> Option<[f64; 2]> {
    let mut reach: Option<[f64; 2]> = None;
    for ((from, _), (to, _)) in outline.iter().zip(outline.iter().cycle().skip(1)) {
        let (low, high) = (from[1].min(to[1]), from[1].max(to[1]));
        if depth < low || depth > high || high - low < 1e-12 {
            continue;
        }
        let along = from[0] + (to[0] - from[0]) * (depth - from[1]) / (to[1] - from[1]);
        reach = Some(reach.map_or([along; 2], |[a, b]| [a.min(along), b.max(along)]));
    }
    reach
}

/// Whether `point` lies inside `outline`.
fn within(outline: &[(Along, Option<ThreadFace>)], [along, depth]: Along) -> bool {
    let sides = outline.iter().zip(outline.iter().cycle().skip(1));
    let crossed = sides.filter(|((from, _), (to, _))| {
        (from[1] > depth) != (to[1] > depth)
            && along < from[0] + (to[0] - from[0]) * (depth - from[1]) / (to[1] - from[1])
    });
    crossed.count() % 2 == 1
}

/// The flat face within `edges` and its own edges in the same order, which the history of a sweep knows.
fn face_of<'a>(edges: impl Iterator<Item = &'a Edge> + Clone) -> Option<(Face, Vec<Edge>)> {
    let wire: Vec<&dyn AddableToWire> = edges.clone().map(|e| e as &dyn AddableToWire).collect();
    let face = Face::from_wires(&Wire::new(&wire).ok()?, &[]).ok()?;
    let mut own: Vec<Option<Edge>> = Shape::from_face(&face).edges().map(Some).collect();
    let ordered = edges
        .map(|edge| {
            let middle = point3(&edge.centroid()?);
            own.iter_mut()
                .find(|candidate| {
                    candidate
                        .as_ref()
                        .and_then(Edge::centroid)
                        .is_some_and(|c| (point3(&c) - middle).norm() < 1e-7)
                })
                .and_then(Option::take)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((face, ordered))
}
