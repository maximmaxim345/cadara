//! A bent sheet laid flat, read from the finished solid.
//!
//! Both sides of the sheet are walked from a flat face over its smooth edges and laid out with the
//! same length for each bend, so an opening the bends pull apart shows as two outlines that differ.
//! What the walk can't follow is refused with the face it stopped at, never guessed.

mod bends;
mod rim;
mod share;
mod walk;

use super::sheet::{
    one_circle, segments_cross, Cut, Exact, Lies, Openings, Pocket, Ring, Sheet, SAME,
};
use super::{face_frame, Flat, FlatNote, BEND_DOWN, BEND_UP};
use crate::dxf::{self, Layer, LayerColor, LineType, NotFinite};
use crate::path2::{chained, straighten, to_segment, Curve2, Path2, JOIN};
use bends::Bent;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::sketch::ResolvedFrame;
use occara::shape::{Face, Shape, SurfaceType};
use rim::beside;
use share::Feature;
use std::collections::{hash_map::Entry, BTreeMap, HashMap, HashSet};
use std::slice;
use walk::{Map, Solid, Surface, Walked, CLOSE, PARALLEL};

/// What the walk takes, as the sheet it follows is read for its openings.
const WALKED: Exact = Exact {
    angle: Some(PARALLEL),
    depth: CLOSE,
};

/// A bent sheet laid flat, as seen on the face it was laid out from.
#[derive(Debug, Clone)]
pub struct Unfolded {
    pub flat: Flat,
    /// The plane of the face the sheet was laid out from, which stays where it is.
    pub frame: ResolvedFrame,
    pub thickness: f64,
    pub bends: Vec<Bend>,
    pub doubts: Vec<Doubt>,
}

/// A bend of an [`Unfolded`] sheet.
#[derive(Debug, Clone)]
pub struct Bend {
    /// Along its middle, in pieces where openings cross it.
    pub lines: Vec<[[f64; 2]; 2]>,
    /// How far it is bent, in radians.
    pub angle: f64,
    /// Of its inside.
    pub radius: f64,
    /// Towards the viewer of the flat sheet.
    pub up: bool,
    /// Its faces on both sides of the sheet.
    pub faces: Vec<Shape>,
}

/// Something about an [`Unfolded`] sheet to look at before it is cut.
#[derive(Debug, Clone)]
pub struct Doubt {
    pub kind: DoubtKind,
    /// The faces and edges it is about.
    pub at: Vec<Shape>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoubtKind {
    /// An opening across a bend is this much wider on one side of the sheet, and given at that size.
    Wider(f64),
    /// An opening lies elsewhere on the other side of the sheet, and is given as on this one.
    Slanted,
    /// The same of the outline.
    SlantedRim,
    /// An opening of the other side comes out at the rim, and the file has nothing of it.
    AtRim,
    /// An opening leads to one of the other side that another one leads to as well.
    Shared,
    /// Two bends meet in a point, where the sheet tears.
    NoRelief,
    /// Material between the two sides reaches past the outline, which leaves it out.
    PastRim,
    /// The sheet is thinner here, which the outline doesn't show.
    Thinner,
    /// The flat sheet has other material than the solid.
    Volume {
        /// The share of the solid it leaves out, negative for what it has more.
        left_out: f64,
        /// The notes and the other doubts account for it.
        told: bool,
    },
    /// Pieces that don't hang together with the unfolded one.
    OtherPieces(usize),
}

/// Why a solid has no [`Unfolded`] sheet.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{why}")]
pub struct UnfoldError {
    pub why: Refused,
    /// The faces and edges it is about.
    pub at: Vec<Shape>,
}

#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum Refused {
    #[error("This part has no flat face to start from.")]
    NoFlatFace,
    #[error("The base face is not flat. Pick a flat one.")]
    CurvedBase,
    #[error("Nothing flat lies behind the base face, so this is no sheet there.")]
    NoBack,
    #[error(
        "This part is not one bent sheet: its flat pattern would leave out {:.0} % of it. \
         Pick another base face, or export a flat face of it as DXF.",
        100.0 * left_out
    )]
    NoSheet { left_out: f64 },
    #[error("The base face is not on this part.")]
    OtherBase,
    #[error("The K factor has to lie between 0 and 1.")]
    KFactor,
    #[error("The kernel can't read this part of the model.")]
    Unread,
    #[error("The outline of the flat sheet has a gap here.")]
    Open,
    #[error("{}", change(*thickness, *here, LengthUnit::Millimeter))]
    Thickness {
        thickness: f64,
        /// `None` when nothing flat lies behind it.
        here: Option<f64>,
    },
    #[error("{}", sharp(*inside, *outside, LengthUnit::Millimeter))]
    Sharp {
        inside: f64,
        /// `None` when the outside has the radius already.
        outside: Option<f64>,
    },
    #[error("{}", uneven(*inside, *outside, LengthUnit::Millimeter))]
    Uneven { inside: f64, outside: f64 },
    #[error("This corner is stretched, not bent. Cut a relief there first.")]
    Stretched,
    #[error("This bend follows a curve, so the sheet is stretched there and can't be unfolded.")]
    Curved,
    #[error("This bend is a cone, which can't be unfolded yet.")]
    Cone,
    #[error("This stands on the sheet at its rim, so where the sheet ends is unclear.")]
    Raised,
    #[error("This bend goes further around than can be laid flat.")]
    Rolled,
    #[error("Two tabs bend by different angles from one edge. Cut a gap between them.")]
    TwoAngles,
    #[error("The sheet closes on itself. Cut it open first.")]
    Closed,
    #[error("This bend is only on one side of the sheet.")]
    OneSided,
    #[error("{}", super::words::export_overlap())]
    Overlap,
    #[error("This rim is rounded on both sides. Suppress this rounding first.")]
    RoundedRim,
}

/// `value` in `unit`, with it: in steps of a hundredth in millimeters, else to five digits.
fn length(value: f64, unit: LengthUnit) -> String {
    let value = value / unit.millimeters();
    let decimals = if unit == LengthUnit::Millimeter {
        2
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let decimals = (4.0 - value.abs().log10().floor()).clamp(0.0, 9.0) as usize;
        decimals
    };
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    format!("{text} {}", unit.suffix())
}

fn change(thickness: f64, here: Option<f64>, unit: LengthUnit) -> String {
    let here = here.map_or_else(
        || "but not here".to_owned(),
        |here| format!("but {} here", length(here, unit)),
    );
    let thickness = length(thickness, unit);
    format!("The sheet is {thickness} at the base face, {here}.")
}

/// Added where an edge is sharp on both sides, as on a shelled box.
const CONVERT: &str = " Convert to sheet bends the edges of a hollow part at once.";

fn sharp(inside: f64, outside: Option<f64>, unit: LengthUnit) -> String {
    let rounding = rounding(Some(inside), outside, unit);
    let convert = outside.map_or("", |_| CONVERT);
    format!("This edge has no bend. {rounding}{convert}")
}

fn uneven(inside: f64, outside: f64, unit: LengthUnit) -> String {
    let rounding = rounding(None, Some(outside), unit);
    let inside = length(inside, unit);
    format!("The outside of this bend doesn't follow its inside, which has a radius of {inside}. {rounding}")
}

fn rounding(inside: Option<f64>, outside: Option<f64>, unit: LengthUnit) -> String {
    let sides = [(inside, "inside"), (outside, "outside")];
    let sides: Vec<String> = (sides.into_iter())
        .filter_map(|(radius, side)| Some(format!("{side} by {}", length(radius?, unit))))
        .collect();
    format!("Round it {} with Fillet.", sides.join(" and "))
}

impl UnfoldError {
    /// The message with its sizes in `unit`, where [`ToString`] writes millimeters.
    #[must_use]
    pub fn text(&self, unit: LengthUnit) -> String {
        match self.why {
            Refused::Thickness { thickness, here } => change(thickness, here, unit),
            Refused::Sharp { inside, outside } => sharp(inside, outside, unit),
            Refused::Uneven { inside, outside } => uneven(inside, outside, unit),
            why => why.to_string(),
        }
    }

    fn at(why: Refused, at: impl IntoIterator<Item = Shape>) -> Self {
        Self {
            why,
            at: at.into_iter().collect(),
        }
    }
}

/// A closed outline of one side of the flat sheet.
#[derive(Clone)]
struct Loop {
    ring: Ring,
    /// Into [`Solid::edges`].
    edges: Vec<usize>,
    /// The first piece of the flat part it is an opening of, when it touches no other part.
    within: Option<usize>,
    /// It runs over a bend.
    bent: bool,
}

/// One side of the sheet laid flat.
struct Laid {
    walked: Walked,
    /// The outline and the openings of each piece.
    pieces: Vec<Vec<Ring>>,
    /// The first piece of the flat part each one belongs to.
    parts: Vec<usize>,
    outline: Loop,
    openings: Vec<Loop>,
    /// The outlines of what stands on it.
    raised: Vec<Loop>,
}

impl Unfolded {
    /// The sheet `shape` is bent from, laid out from the flat face `base`, or from its largest one.
    ///
    /// `k_factor` says how far from the inside of a bend the material keeps its length, as a share
    /// of its thickness.
    ///
    /// # Errors
    /// Returns [`UnfoldError`] when the shape is no evenly thick sheet with plain bends.
    pub fn of(shape: &Shape, base: Option<&Face>, k_factor: f64) -> Result<Self, UnfoldError> {
        if !(0.0..=1.0).contains(&k_factor) {
            return Err(UnfoldError::at(Refused::KFactor, []));
        }
        let solids = shape.solids();
        let own = base.map(Shape::from_face);
        let largest = |solid: &Shape| {
            let flat = |face: &Face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. }));
            let areas = solid.faces().filter(flat);
            areas.fold(0.0, |most, face| face.area().unwrap_or(0.0).max(most))
        };
        let solid = (solids.iter())
            .filter(|solid| {
                let holds = |own: &Shape| solid.faces().any(|f| Shape::from_face(&f).is_same(own));
                own.as_ref().is_none_or(holds)
            })
            .reduce(|a, b| if largest(b) > largest(a) { b } else { a });
        let solid = Solid::read(solid.unwrap_or(shape).clone())?;
        let base = match &own {
            Some(own) => (0..solid.faces.len())
                .find(|at| solid.face(*at).is_same(own))
                .ok_or(Refused::OtherBase),
            None => solid.largest_flat().ok_or(Refused::NoFlatFace),
        };
        let base = base.map_err(|why| UnfoldError::at(why, []))?;
        let mut unfolded = unfold(&solid, base, k_factor)?;
        if solids.len() > 1 {
            unfolded.doubts.push(Doubt {
                kind: DoubtKind::OtherPieces(solids.len() - 1),
                at: Vec::new(),
            });
        }
        Ok(unfolded)
    }

    /// The DXF file of it, with a layer for the bends each way when `bend_lines` are wanted.
    ///
    /// # Errors
    /// Returns [`NotFinite`] when a number of a curve is not finite.
    pub fn dxf(&self, bend_lines: bool) -> Result<String, NotFinite> {
        let lines = |up: bool| -> Vec<Path2> {
            let bends = self.bends.iter().filter(|bend| bend_lines && bend.up == up);
            bends
                .flat_map(|bend| &bend.lines)
                .map(|line| Path2 {
                    curves: vec![Curve2::Line(*line)],
                })
                .collect()
        };
        let (up, down) = (lines(true), lines(false));
        let mut layers = self.flat.layers();
        layers.extend(
            [
                (BEND_UP, LayerColor::Green, &up),
                (BEND_DOWN, LayerColor::Red, &down),
            ]
            .into_iter()
            .filter(|(_, _, paths)| !paths.is_empty())
            .map(|(name, color, paths)| Layer {
                name,
                color,
                line: LineType::Full,
                paths,
            }),
        );
        dxf::write(&layers)
    }
}

fn unfold(solid: &Solid, base: usize, k_factor: f64) -> Result<Unfolded, UnfoldError> {
    let frame = face_frame(&solid.faces[base].face)
        .ok_or_else(|| UnfoldError::at(Refused::CurvedBase, [solid.face(base)]))?;
    let (back, thickness) = solid
        .back(base)
        .ok_or_else(|| UnfoldError::at(Refused::NoBack, [solid.face(base)]))?;
    let lay = |from| {
        let walked = solid.walk(from, frame.clone(), thickness, k_factor)?;
        Laid::new(solid, walked)
    };
    let (own, other) = (lay(base)?, lay(back)?);

    let (bends, others) = (own.bends(solid), other.bends(solid));
    for (bends, others) in [(&bends, &others), (&others, &bends)] {
        if let Some(bend) = bends.iter().find(|bend| bend.among(others).is_none()) {
            let faces = bend.faces.iter().map(|face| solid.face(*face));
            return Err(UnfoldError::at(Refused::OneSided, faces));
        }
    }
    own.overlap(solid)?;

    let mut judge = Judge {
        solid,
        own: &own,
        other: &other,
        outline: Path2::default(),
        notes: Vec::new(),
        found: Openings::default(),
        doubts: Vec::new(),
        features: Vec::new(),
        feature_at: HashMap::new(),
        loop_at: ([&own, &other].into_iter())
            .flat_map(|side| side.openings.iter().chain(&side.raised))
            .flat_map(|opening| opening.edges.iter().map(move |edge| (*edge, opening)))
            .collect(),
        thickness,
    };
    let rim = judge.outline()?;
    judge.openings()?;
    judge.reliefs(&bends, &others);
    let volume = judge.volume(&rim);
    let volume = volume.map_err(|why| UnfoldError::at(why, [solid.face(base)]))?;
    judge.doubts.extend(volume);
    let (flat, doubts) = judge.finish();

    let cut: Vec<Ring> = (flat.cut.iter())
        .map(|path| Ring::new(path.clone(), Vec::new()))
        .collect();
    let bends = bends
        .iter()
        .map(|bend| {
            let both = bend.among(&others).map(|b| &others[b].faces);
            let faces = bend.faces.iter().chain(both.into_iter().flatten());
            let (radius, up) = match bend.surface {
                Surface::Round { radius, convex, .. } if convex => (radius - thickness, false),
                Surface::Round { radius, .. } => (radius, true),
                _ => (0.0, false),
            };
            Bend {
                lines: bend.lines(&cut),
                angle: (bend.range[1] - bend.range[0]) / bend.scale,
                radius,
                up,
                faces: faces.map(|face| solid.face(*face)).collect(),
            }
        })
        .collect();
    Ok(Unfolded {
        flat,
        frame,
        thickness,
        bends,
        doubts,
    })
}

impl Laid {
    fn new(solid: &Solid, walked: Walked) -> Result<Self, UnfoldError> {
        let mut pieces = Vec::new();
        // The openings of one piece, then every curve of the loops that touch several.
        let mut whole: Vec<(Path2, Vec<u64>)> = Vec::new();
        let mut loose: Vec<(Curve2, u64)> = Vec::new();
        for piece in &walked.pieces {
            let side = &solid.faces[piece.face];
            let mut rings = Vec::new();
            for wire in Shape::from_face(&side.face).children() {
                let mut curves = Vec::new();
                for edge in wire.edges() {
                    let hash = Shape::from_edge(&edge).identity_hash();
                    let Some(at) = solid.edge_of.get(&hash) else {
                        continue;
                    };
                    let curve = piece.map.curve(&edge, &solid.edges[*at]);
                    let curve =
                        curve.ok_or_else(|| UnfoldError::at(Refused::Unread, [solid.edge(*at)]))?;
                    curves.push((curve, hash));
                }
                let joined = |hash: &u64| walked.joined.contains(&solid.edge_of[hash]);
                let shared = curves.iter().any(|(_, hash)| joined(hash));
                loose.extend(
                    (curves.iter())
                        .filter(|(_, hash)| shared && !joined(hash))
                        .cloned(),
                );
                for (path, edges) in chained(curves, JOIN) {
                    let path = one_circle(path);
                    if !shared {
                        whole.push((path.clone(), edges.clone()));
                    }
                    rings.push(Ring::new(path, edges));
                }
            }
            rings.sort_by(|a, b| b.area().total_cmp(&a.area()));
            pieces.push(rings);
        }
        whole.extend(chained(loose, JOIN));

        let is_flat = |at: usize| matches!(walked.pieces[at].map, Map::Flat(_));
        // Flat faces that hang together smoothly are one flat part, split as in many STEP files.
        let parts = walked.groups(solid, |a, b| is_flat(a) && is_flat(b));
        let mut loops = Vec::new();
        for (path, hashes) in whole {
            let edges: Vec<usize> = hashes.iter().map(|hash| solid.edge_of[hash]).collect();
            if !path.closed() {
                let edges = edges.into_iter().map(|edge| solid.edge(edge));
                return Err(UnfoldError::at(Refused::Open, edges));
            }
            let mut touched: Vec<usize> = (edges.iter())
                .flat_map(|edge| &solid.edges[*edge].faces)
                .filter_map(|face| walked.piece_of.get(face).copied())
                .collect();
            let bent = !touched.iter().all(|piece| is_flat(*piece));
            for piece in &mut touched {
                *piece = parts[*piece];
            }
            touched.dedup();
            let within = match touched[..] {
                [part] if !bent => Some(part),
                _ => None,
            };
            loops.push(Loop {
                // All of a circle is one curve, whatever it was made of.
                ring: Ring::new(one_circle(path), hashes),
                edges,
                within,
                bent,
            });
        }
        loops.sort_by(|a, b| b.ring.area().total_cmp(&a.ring.area()));
        let mut loops = loops.into_iter();
        let mut outline = loops
            .next()
            .ok_or_else(|| UnfoldError::at(Refused::Unread, []))?;
        if outline.ring.path.area() < 0.0 {
            let path = std::mem::take(&mut outline.ring.path).reversed();
            outline.ring = Ring::new(path, outline.ring.edges);
            outline.edges.reverse();
        }

        // What rises all around an opening stands on the sheet, anything else hides where it ends.
        let rises = |edge: &usize| walked.rises.get(edge);
        if let Some(why) = outline.edges.iter().find_map(rises) {
            return Err(why.clone());
        }
        let (mut openings, mut raised) = (Vec::new(), Vec::new());
        for opening in loops {
            match (
                opening.edges.iter().find_map(rises),
                opening.edges.iter().all(|edge| rises(edge).is_some()),
            ) {
                (None, _) => openings.push(opening),
                (Some(_), true) => raised.push(opening),
                (Some(why), false) => return Err(why.clone()),
            }
        }
        Ok(Self {
            walked,
            pieces,
            parts,
            outline,
            openings,
            raised,
        })
    }

    /// Whether `face` is a bend of this side.
    fn is_bend(&self, face: usize) -> bool {
        let piece = self.walked.piece_of.get(&face);
        piece.is_some_and(|piece| matches!(self.walked.pieces[*piece].map, Map::Bend(_)))
    }

    /// Refuses pieces that lie on one another in the flat sheet.
    fn overlap(&self, solid: &Solid) -> Result<(), UnfoldError> {
        for (at, a) in self.pieces.iter().enumerate() {
            for (other, b) in self.pieces.iter().enumerate().skip(at + 1) {
                if overlap(a, b) {
                    let faces = [at, other].map(|piece| self.walked.pieces[piece].face);
                    let faces = faces.map(|face| solid.face(face));
                    return Err(UnfoldError::at(Refused::Overlap, faces));
                }
            }
        }
        Ok(())
    }
}

/// Whether two pieces, each an outline and its openings, share more than a rim.
fn overlap(a: &[Ring], b: &[Ring]) -> bool {
    let (Some(first), Some(second)) = (a.first(), b.first()) else {
        return false;
    };
    let apart = |axis: usize| {
        first.bounds[0][axis] > second.bounds[1][axis] - SAME
            || second.bounds[0][axis] > first.bounds[1][axis] - SAME
    };
    if apart(0) || apart(1) {
        return false;
    }
    let deep = |p: [f64; 2], piece: &[Ring]| {
        piece[0].holds(p)
            && !piece.iter().any(|ring| ring.touches(p))
            && !piece[1..].iter().any(|opening| opening.holds(p))
    };
    let within = |a: &[Ring], b: &[Ring]| {
        let mut points = a[0].points.iter().copied().chain([a[0].middle()]);
        points.any(|p| deep(p, b))
    };
    let crosses = |(a, b), (c, d)| {
        let far = |p, [q, r]: [[f64; 2]; 2]| to_segment(p, q, r) > SAME;
        segments_cross(a, b, c, d)
            && far(a, [c, d])
            && far(b, [c, d])
            && far(c, [a, b])
            && far(d, [a, b])
    };
    // A crossing can fall exactly on a point added inside each straight
    // side. Only real corners can end a shared rim there.
    let straight = |curve: &Curve2| match curve {
        Curve2::Line([a, b]) => Some((*a, *b)),
        _ => None,
    };
    within(a, b)
        || within(b, a)
        || first.path.curves.iter().filter_map(straight).any(|side| {
            second
                .path
                .curves
                .iter()
                .filter_map(straight)
                .any(|other| crosses(side, other))
        })
        || first
            .sides()
            .any(|side| second.sides().any(|other| crosses(side, other)))
}

/// The number of the opening at each edge.
fn number(openings: &[Loop]) -> HashMap<usize, usize> {
    let numbered = openings.iter().enumerate();
    numbered
        .flat_map(|(at, opening)| opening.edges.iter().map(move |edge| (*edge, at)))
        .collect()
}

/// A height that something on a flat part of the sheet has flat tops at.
struct Level {
    part: usize,
    height: f64,
    /// The first face there.
    top: usize,
    /// Of the part, moved up to it.
    frame: ResolvedFrame,
}

/// Both sides of the sheet put together into what to cut.
struct Judge<'a> {
    solid: &'a Solid,
    own: &'a Laid,
    other: &'a Laid,
    outline: Path2,
    notes: Vec<FlatNote>,
    found: Openings,
    features: Vec<Feature>,
    /// The feature that meets the sheet at each edge.
    feature_at: HashMap<usize, usize>,
    /// The openings of both sides and what stands on them, by their edges.
    loop_at: HashMap<usize, &'a Loop>,
    doubts: Vec<Doubt>,
    thickness: f64,
}

impl<'a> Judge<'a> {
    fn doubt(&mut self, kind: DoubtKind, edges: &[usize]) {
        let at = edges.iter().map(|edge| self.solid.edge(*edge)).collect();
        self.doubts.push(Doubt { kind, at });
    }

    fn walls(&self, edges: &[usize]) -> (Vec<usize>, Vec<usize>) {
        let sides = [&self.own.walked, &self.other.walked];
        self.solid.walls(edges, sides)
    }

    fn openings(&mut self) -> Result<(), UnfoldError> {
        let (theirs, below) = (number(&self.other.openings), number(&self.other.raised));
        let standing = number(&self.own.raised);
        let rims: HashSet<usize> = [self.own, self.other]
            .into_iter()
            .flat_map(|side| side.outline.edges.iter().copied())
            .collect();
        let mut used = HashSet::new();
        // Exits that are in the file.
        let mut written = HashSet::new();
        // Only flat parts with openings are read, each one once.
        let mut sheets: HashMap<usize, Sheet<'a>> = HashMap::new();
        let mut across = Vec::new();
        let loops = &self.other.openings;
        for opening in &self.own.openings {
            let (cuts, noted) = (self.found.cut.len(), self.noted());
            let ends = self.walls(&opening.edges).1;
            let mut exits: Vec<usize> =
                ends.iter().filter_map(|e| theirs.get(e)).copied().collect();
            exits.sort_unstable();
            exits.dedup();
            used.extend(exits.iter().copied());
            // A cross hole leads on to the exits of other openings, one from the side to the rim.
            let own = |exit: &usize| loops[*exit].ring.against(&opening.ring) != Lies::Beside;
            let rim = !exits.iter().any(own) && ends.iter().any(|end| rims.contains(end));
            let collar = ends.iter().any(|end| below.contains_key(end));
            let feature = self.feature(&opening.edges, ends);
            let flat = exits.iter().all(|exit| loops[*exit].within.is_some()) && !rim;
            let known = match opening.within.filter(|_| flat) {
                Some(part) => self.opening_of(part, opening, &mut sheets)?,
                None => false,
            };
            if !known {
                // Through what stands on the other side.
                let collar = exits.is_empty() && !rim && collar;
                across.push((opening, exits, rim, collar, feature));
                continue;
            }
            if self.found.cut.len() > cuts {
                written.extend(exits.into_iter().filter(own));
            }
            self.written(feature, cuts, self.noted() > noted);
        }
        for (opening, exits, rim, collar, feature) in across {
            let (cuts, noted) = (self.found.cut.len(), self.noted());
            if collar {
                self.found.raised_holes += 1;
            } else {
                self.across(opening, exits, rim, &mut written);
            }
            self.written(feature, cuts, self.noted() > noted);
        }

        self.found.raised += self.own.raised.len() + self.other.raised.len();
        let bores = self.raised(&below)?;
        for opening in &self.other.raised {
            let ends = self.walls(&opening.edges).1;
            let feature = self.feature(&opening.edges, ends);
            self.written(feature, self.found.cut.len(), true);
        }
        for (at, opening) in self.other.openings.iter().enumerate() {
            if used.contains(&at) {
                continue;
            }
            let ends = self.walls(&opening.edges).1;
            if ends.iter().any(|end| standing.contains_key(end)) {
                let beside = |bore: &Ring| bore.against(&opening.ring) == Lies::Beside;
                self.found.raised_holes += usize::from(bores.iter().all(beside));
            } else if ends.iter().any(|end| rims.contains(end)) {
                self.doubt(DoubtKind::AtRim, &opening.edges);
            } else {
                self.found.others += 1;
            }
            let feature = self.feature(&opening.edges, ends);
            self.written(feature, self.found.cut.len(), true);
        }
        Ok(())
    }

    /// Adds what stands on this side with the clear holes through it, which it returns. Some of it
    /// stands on the other side as well, at the edges `below`.
    fn raised(&mut self, below: &HashMap<usize, usize>) -> Result<Vec<Ring>, UnfoldError> {
        let (mut bores, mut tops, mut on_top) = (Vec::<Ring>::new(), HashSet::new(), Vec::new());
        let walls = self.own.raised.iter();
        let walls: Vec<_> = walls.map(|opening| self.walls(&opening.edges)).collect();
        let mut levels = Vec::new();
        for (opening, (walls, _)) in self.own.raised.iter().zip(&walls) {
            let new = walls.iter().copied().filter(|wall| tops.insert(*wall));
            on_top.push(self.tops(opening, new, &mut levels));
        }
        let sheets = levels.iter().map(|level| {
            let face = &self.solid.faces[level.top].face;
            Sheet::read(
                &self.solid.shape,
                slice::from_ref(face),
                &level.frame,
                WALKED,
            )
            .map_err(|_| UnfoldError::at(Refused::Unread, [self.solid.face(level.top)]))
        });
        let sheets: Vec<Sheet<'_>> = sheets.collect::<Result<_, _>>()?;
        let raised = self.own.raised.iter().zip(walls).zip(on_top);
        for ((opening, (_, ends)), tops) in raised {
            let cuts = self.found.cut.len();
            // A hole through what stands on both sides, as in a bushing.
            let mut through: Vec<usize> =
                ends.iter().filter_map(|e| below.get(e)).copied().collect();
            through.sort_unstable();
            through.dedup();
            through.retain(|at| self.other.raised[*at].ring.against(&opening.ring) != Lies::Beside);
            let unclear = self.bores(&tops, &sheets, &mut bores);
            let missing = through.iter().filter(|at| {
                let below = &self.other.raised[**at].ring;
                bores.iter().all(|bore| bore.against(below) == Lies::Beside)
            });
            self.found.raised_holes += match (through.len(), missing.count()) {
                (0, _) => 0,
                (_, missing) => missing.max(unclear),
            };
            let feature = self.feature(&opening.edges, ends);
            self.written(feature, cuts, true);
        }
        Ok(bores)
    }

    /// The flat ones of the `walls` of what stands at `opening` that have holes, each with its
    /// height into `levels`.
    fn tops(
        &self,
        opening: &Loop,
        walls: impl Iterator<Item = usize>,
        levels: &mut Vec<Level>,
    ) -> Vec<(usize, usize)> {
        let part = opening
            .within
            .map(|part| (part, &self.own.walked.pieces[part]));
        let Some((part, Map::Flat(frame), piece)) = part.map(|(at, p)| (at, &p.map, p.face)) else {
            return Vec::new();
        };
        let Surface::Flat { at: sheet, normal } = self.solid.faces[piece].surface else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for wall in walls {
            let height = match self.solid.faces[wall].surface {
                Surface::Flat { at, normal: n } if n.dot(&normal) > PARALLEL.cos() => {
                    (at - sheet).dot(&normal)
                }
                _ => continue,
            };
            let face = &self.solid.faces[wall].face;
            if height < CLOSE || Shape::from_face(face).children().len() < 2 {
                continue;
            }
            let same = |level: &Level| level.part == part && (level.height - height).abs() < CLOSE;
            let level = levels.iter().position(same).unwrap_or_else(|| {
                let mut frame = frame.clone();
                frame.origin += frame.normal * height;
                levels.push(Level {
                    part,
                    height,
                    top: wall,
                    frame,
                });
                levels.len() - 1
            });
            found.push((wall, level));
        }
        found
    }

    /// Cuts the holes that lead from the `tops` of what stands on the sheet to its other side, adds
    /// them to `bores` and says how many are not clear.
    fn bores(
        &mut self,
        tops: &[(usize, usize)],
        sheets: &[Sheet<'_>],
        bores: &mut Vec<Ring>,
    ) -> usize {
        let mut unclear = 0;
        let mut found = Vec::<(Ring, bool)>::new();
        for (top, level) in tops {
            let outer = self.solid.faces[*top].face.outer_wire();
            let outer = outer.and_then(|wire| Shape::from_wire(&wire).edges().next());
            let Some(edge) = outer.map(|edge| Shape::from_edge(&edge).identity_hash()) else {
                continue;
            };
            for hole in sheets[*level].holes(edge) {
                let Some((hole, narrowed)) = hole else {
                    unclear += 1;
                    continue;
                };
                // The floor of a counterbore leads to the same one.
                let same = |other: &&mut (Ring, bool)| hole.against(&other.0) != Lies::Beside;
                match found.iter_mut().find(same) {
                    Some(other) => {
                        if hole.against(&other.0) == Lies::Inside {
                            other.0 = hole;
                        }
                        other.1 |= narrowed;
                    }
                    None => found.push((hole, narrowed)),
                }
            }
        }
        for (ring, narrowed) in found {
            self.found.narrowed += usize::from(narrowed);
            bores.push(ring.clone());
            self.found.cut.push(Cut { ring, end: None });
        }
        unclear
    }

    /// How many notes and doubts there are.
    fn noted(&self) -> usize {
        self.found.noted() + self.doubts.len()
    }

    /// Adds an opening of the flat `part` as the export of a face does, `false` when it doesn't
    /// find it.
    fn opening_of(
        &mut self,
        part: usize,
        opening: &Loop,
        sheets: &mut HashMap<usize, Sheet<'a>>,
    ) -> Result<bool, UnfoldError> {
        let own: &'a Laid = self.own;
        let piece = &own.walked.pieces[part];
        let Map::Flat(frame) = &piece.map else {
            return Ok(false);
        };
        let sheet =
            match sheets.entry(part) {
                Entry::Occupied(sheet) => sheet.into_mut(),
                Entry::Vacant(slot) => {
                    let pieces = own.parts.iter().zip(&own.walked.pieces);
                    let pieces = pieces.filter(|(of, _)| **of == part);
                    let faces = pieces.map(|(_, piece)| self.solid.faces[piece.face].face.clone());
                    let faces: Vec<Face> = faces.collect();
                    let sheet = Sheet::read(&self.solid.shape, &faces, frame, WALKED);
                    slot.insert(sheet.map_err(|_| {
                        UnfoldError::at(Refused::Unread, [self.solid.face(piece.face)])
                    })?)
                }
            };
        let slanted = self.found.slanted;
        let known = sheet.opening_at(opening.ring.edges[0], &mut self.found);
        if self.found.slanted > slanted {
            self.doubt(DoubtKind::Slanted, &opening.edges);
        }
        Ok(known)
    }

    fn cut(&mut self, opening: &Loop) {
        let ring = opening.ring.clone();
        self.found.cut.push(Cut { ring, end: None });
    }

    /// An opening that touches a bend and comes out at `exits`, or at the `rim` of the sheet.
    /// Those `written` are in the file already.
    ///
    /// Unlike in a flat part, nobody looks whether the opening is clear all the way through.
    fn across(
        &mut self,
        opening: &Loop,
        mut exits: Vec<usize>,
        rim: bool,
        written: &mut HashSet<usize>,
    ) {
        let loops = &self.other.openings;
        let own = |exit: &usize| loops[*exit].ring.against(&opening.ring) != Lies::Beside;
        if exits.iter().any(own) {
            exits.retain(own);
        }
        let several = exits.len() > 1;
        let taken = exits.iter().any(|exit| written.contains(exit));
        exits.retain(|exit| written.insert(*exit));
        // Two openings that come out as one lead to it at a slant.
        if rim || (taken && exits.is_empty()) {
            self.cut(opening);
            self.doubt(DoubtKind::Slanted, &opening.edges);
            return;
        }
        let exits: Vec<&Loop> = exits.iter().map(|at| &loops[*at]).collect();
        let exit = match exits[..] {
            [exit] if !several => exit,
            _ => {
                if taken {
                    self.doubt(DoubtKind::Shared, &opening.edges);
                }
                self.found.pockets.push(Pocket {
                    ring: opening.ring.clone(),
                    bottom: self.thickness,
                });
                for exit in exits {
                    self.cut(exit);
                }
                return;
            }
        };
        let (larger, smaller) = match opening.ring.against(&exit.ring) {
            Lies::Inside => (exit, opening),
            Lies::Alike | Lies::Around => (opening, exit),
            Lies::Beside | Lies::Across => {
                self.cut(opening);
                self.doubt(DoubtKind::Slanted, &opening.edges);
                return;
            }
        };
        let points = larger.ring.points.iter();
        let by = (points.map(|p| beside(&smaller.ring, *p))).fold(0.0, f64::max);
        let by = by.max(self.narrows(opening, &larger.ring));
        if by <= SAME {
            self.cut(larger);
        } else if larger.bent || smaller.bent {
            // A drill leaves a bend at a slant, so the bolt needs the larger one.
            self.cut(larger);
            self.doubt(DoubtKind::Wider(by), &larger.edges);
        } else {
            // A flat countersink is made after cutting.
            self.cut(smaller);
            self.found.narrowed += 1;
        }
    }

    /// How far the walls of `opening` reach in from its outline `larger`, as between two chamfers.
    fn narrows(&self, opening: &Loop, larger: &Ring) -> f64 {
        let mut most = 0.0f64;
        for (wall, near) in self.beside(&opening.edges) {
            let edges = self.solid.faces[wall].edges.iter();
            for p in edges.flat_map(|edge| &self.solid.edges[*edge].points) {
                let within = self.flat(*p, &near).filter(|p| larger.holds(*p));
                most = within.map_or(most, |p| most.max(beside(larger, p)));
            }
        }
        most
    }

    /// Doubts the places where two bends of either side end in one point.
    fn reliefs(&mut self, own: &[Bent], other: &[Bent]) {
        let mut found: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (bends, side) in [(own, self.own), (other, self.other)] {
            let ends: Vec<_> = bends
                .iter()
                .map(|bend| {
                    let faces = bend.faces.iter();
                    faces
                        .flat_map(|face| self.solid.bend_ends(*face, &side.walked))
                        .collect::<Vec<_>>()
                })
                .collect();
            for (at, a) in ends.iter().enumerate() {
                for (next, b) in ends.iter().enumerate().skip(at + 1) {
                    if bends[at].across.perp(&bends[next].across).abs() < 1e-3 {
                        continue;
                    }
                    for (edge, p) in a {
                        let meets = b.iter().filter(|(_, q)| (p - q).norm() < CLOSE);
                        for (second, _) in meets {
                            // Both sides name their bends in the same order only by their axes.
                            let pair = |bend: &Bent| bend.among(own);
                            let (Some(i), Some(j)) = (pair(&bends[at]), pair(&bends[next])) else {
                                continue;
                            };
                            let edges = found.entry((i.min(j), i.max(j))).or_default();
                            edges.extend([*edge, *second]);
                        }
                    }
                }
            }
        }
        for mut edges in found.into_values() {
            edges.sort_unstable();
            edges.dedup();
            self.doubt(DoubtKind::NoRelief, &edges);
        }
    }

    /// What to cut with the notes on it, and the doubts.
    fn finish(mut self) -> (Flat, Vec<Doubt>) {
        // Each of them has a doubt.
        self.found.slanted = 0;
        let mut flat = self.found.into_flat(self.outline, self.notes);
        let paths = flat.cut.iter_mut().chain(&mut flat.pockets);
        paths.for_each(straighten);
        (flat, self.doubts)
    }
}
