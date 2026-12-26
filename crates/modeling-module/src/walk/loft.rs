use super::naming::{boundary_name, cap_name, face_touches_edge_endpoints, insert_told_apart};
use super::sweep::ChainError;
use super::WalkState;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::loft::Loft;
use crate::operation::sketch::{BoundaryEdge, SketchRegion};
use crate::step_error::{nth_section, ListPick, LoftFold, ProfileError, ProfileFeature, StepNote};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, RegionKey, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::closed_loft::ClosedLoft;
use occara::flat_sides::FlatSides;
use occara::pipe_shell::PipeShell;
use occara::shape::{Edge, Face, LoftError, LoftSection, Shape, ShapeHistory, Vertex, Wire};
use occara::tangent_loft::{LoftSide, TangentLoft, TangentLoftError};
use uuid::Uuid;

/// What a sketch gives a loft as one of its sections.
enum Section {
    Region(SketchRegion),
    Point(Vertex),
}

impl Section {
    const fn point(&self) -> Option<&Vertex> {
        match self {
            Self::Point(point) => Some(point),
            Self::Region(_) => None,
        }
    }
}

/// The faces grown from each edge of a loft's first region.
type Grown = Vec<Vec<Shape>>;

impl WalkState<'_> {
    /// Notes the `sections` of `step` whose sketch is gone, not one that is there and failed.
    fn lose_sections(&mut self, step: Uuid, sections: &[Uuid]) {
        for section in sections {
            if !self.sketch_outputs.contains_key(section)
                && self.errors.iter().all(|e| e.step != *section)
            {
                self.lose(step, ListPick::Step(*section));
            }
        }
    }

    fn loft_section(&self, l: &Loft, sketch: Uuid) -> Result<Section, ProfileError> {
        let output = self
            .sketch_outputs
            .get(&sketch)
            .ok_or(ProfileError::MissingSketch(ProfileFeature::Loft))?;
        if let Some(point) = l.point_of(sketch) {
            let at = output
                .sketch
                .point_position(point)
                .ok_or(ProfileError::MissingLoftPoint)?;
            return Ok(Section::Point(Vertex::from_point(&output.frame.lift(at))));
        }
        let mut curves = output.regions.iter().filter(|r| r.text.is_none());
        let (Some(region), None) = (curves.next(), curves.next()) else {
            return Err(if output.regions.is_empty() {
                ProfileError::NoRegions(ProfileFeature::Loft)
            } else {
                ProfileError::LoftSection
            });
        };
        // The caps are named by the sketch's only region, whatever its outline.
        let key = RegionKey {
            sketch: region.key.sketch,
            boundary: Vec::new(),
            ordinal: 0,
        };
        Ok(Section::Region(SketchRegion {
            key,
            ..region.clone()
        }))
    }

    /// Whether all `sketches` lie on one plane.
    fn on_one_plane(&self, sketches: &[Uuid]) -> bool {
        let mut frames = sketches
            .iter()
            .filter_map(|sketch| Some(&self.sketch_outputs.get(sketch)?.frame));
        let Some(first) = frames.next() else {
            return true;
        };
        frames.all(|frame| {
            frame.normal.cross(&first.normal).norm() < 1e-9
                && (frame.origin - first.origin).dot(&first.normal).abs() < 1e-7
        })
    }

    /// The solid through `sections` with the names of its faces and tips, `regions` being those of them that are regions.
    fn skin(
        &mut self,
        step: Uuid,
        l: &Loft,
        sections: &[Section],
        regions: &[&SketchRegion],
    ) -> Result<(Shape, NameRegistry), ProfileError> {
        let points = || sections.iter().filter_map(Section::point);
        if l.closed && points().next().is_some() {
            return Err(ProfileError::LoftClosedPoint);
        }
        if l.closed && l.centerline.curves.is_empty() {
            if self.on_one_plane(&l.sections) {
                return Err(ProfileError::NoVolume(ProfileFeature::Loft));
            }
            return ring(step, regions);
        }
        if l.is_tangent() {
            return self.tangent_skin(step, l, sections, regions);
        }
        if l.centerline.curves.is_empty() {
            let (loft, solid) =
                through(sections, l.follows_turns).map_err(|_| ProfileError::LoftSections)?;
            let names = if regions.len() == sections.len() {
                let caps = [loft.first_shape(), loft.last_shape()];
                region_names(step, sections, regions, caps, &solid)
            } else {
                let ends = [loft.first_shape(), loft.last_shape()];
                let mut names = end_names(step, sections, &solid, ends);
                name_pointed_sides(
                    &mut names,
                    step,
                    regions,
                    &grown(regions[0], |edge| loft.generated(edge)),
                    l.follows_turns,
                );
                name_tip_edges(&mut names, step, &solid);
                names
            };
            return Ok((solid, names));
        }
        if regions.len() > 1 && points().next().is_some() {
            return Err(ProfileError::LoftPointRegions);
        }
        let spine = self.chain_wire(&l.centerline).map_err(|e| match e {
            ChainError::Missing => ProfileError::MissingCenterline,
            ChainError::Wire => ProfileError::CenterlineWire,
        })?;
        if l.closed && !Shape::from_wire(&spine).is_closed() {
            return Err(ProfileError::LoftClosedCenterlineOpen);
        }
        // The points moved level with the end of the centerline, where the kernel ends the solid.
        let tips = sections
            .iter()
            .map(|section| section.point().map(|tip| at_end(&spine, tip)).transpose())
            .collect::<Result<Vec<_>, _>>()?;
        let mut outlines = outlines(sections);
        for (outline, tip) in outlines.iter_mut().zip(&tips) {
            if let Some(tip) = tip {
                *outline = LoftSection::Point(tip);
            }
        }
        let pipe = PipeShell::loft(&outlines, &spine);
        let solid = pipe.shape().map_err(|_| ProfileError::LoftCenterline)?;
        if broken_ring(&solid, &spine) {
            return Err(ProfileError::LoftClosedCenterline);
        }
        let ends = [pipe.first_shape(), pipe.last_shape()];
        if points().any(|tip| misses(&solid, tip)) {
            return Err(ProfileError::LoftPastPoint);
        }
        let mut names = end_names(step, sections, &solid, ends);
        let swept = grown(regions[0], |edge| pipe.generated(edge));
        let sides = grown_sides(step, regions[0], &swept, false);
        insert_told_apart(&mut names, &sides);
        name_tip_edges(&mut names, step, &solid);
        Ok((solid, names))
    }

    /// Like [`Self::skin`] for a loft that goes on from the faces beside an end, with the names of the same loft without.
    fn tangent_skin(
        &mut self,
        step: Uuid,
        l: &Loft,
        sections: &[Section],
        regions: &[&SketchRegion],
    ) -> Result<(Shape, NameRegistry), ProfileError> {
        let ends = [&sections[0], &sections[sections.len() - 1]];
        let sides = [CapSide::Start, CapSide::End];
        for ((section, side), end) in ends.into_iter().zip(sides).zip([l.start, l.end]) {
            if section.point().is_some() && !end.is_free() {
                return Err(ProfileError::LoftTangentPoint(side));
            }
        }
        let weights = [l.start.weight(), l.end.weight()];
        let (loft, solid) = match self.tangent_solid(l, sections, regions, weights) {
            Err(TangentError::Folded(lighter)) => {
                return Err(self.lighter_ends(l, sections, regions, lighter));
            }
            Err(TangentError::Other(error)) => return Err(error),
            Ok(built) => built,
        };
        for side in [LoftSide::Start, LoftSide::End] {
            if loft.is_unclear(side) {
                let message = format!(
                    "Two faces meet the {} section along an edge. The loft goes on from the steeper one.",
                    nth_section(side_of(side))
                );
                self.notes.push(StepNote::new(step, message));
            }
        }
        let caps = [loft.cap(LoftSide::Start), loft.cap(LoftSide::End)];
        if regions.len() == sections.len() {
            let names = region_names(step, sections, regions, caps, &solid);
            return Ok((solid, names));
        }
        let mut names = end_names(step, sections, &solid, caps);
        let sides = grown(regions[0], |edge| loft.generated(edge));
        name_pointed_sides(&mut names, step, regions, &sides, l.follows_turns);
        name_tip_edges(&mut names, step, &solid);
        Ok((solid, names))
    }

    /// The tangent loft through `sections` with its solid, checked for crossing itself.
    fn tangent_solid(
        &self,
        l: &Loft,
        sections: &[Section],
        regions: &[&SketchRegion],
        [start, end]: [Option<f64>; 2],
    ) -> Result<(TangentLoft, Shape), TangentError> {
        let cuts = l.mode == ExtrudeMode::Subtract;
        let loft = TangentLoft::through(&outlines(sections), &self.body, start, end, cuts)
            .map_err(|error| match error {
                TangentLoftError::Folded { start, end } => TangentError::Folded([start, end]),
                TangentLoftError::NoFace(side) => ProfileError::LoftNoFace(side_of(side)).into(),
                TangentLoftError::FlatFace(side) => {
                    ProfileError::LoftFlatFace(side_of(side)).into()
                }
                TangentLoftError::Loft(_) => ProfileError::LoftSections.into(),
            })?;
        let solid = loft.shape();
        // The kernel's checks can crash on a solid without volume.
        if solid.volume() <= flat_volume(regions) || !solid.is_valid() {
            return Err(ProfileError::LoftTangentBroken.into());
        }
        match solid.crosses_itself() {
            Some(false) => Ok((loft, solid)),
            Some(true) => Err(ProfileError::LoftTangentBroken.into()),
            None => Err(ProfileError::LoftTangentUnchecked.into()),
        }
    }

    /// Why a loft folds back over itself, with a weight that builds, `lighter` being those that end the fold.
    fn lighter_ends(
        &self,
        l: &Loft,
        sections: &[Section],
        regions: &[&SketchRegion],
        lighter: [Option<f64>; 2],
    ) -> ProfileError {
        let (end, most) = match lighter {
            [Some(most), None] => (Some(CapSide::Start), most),
            [None, Some(most)] => (Some(CapSide::End), most),
            [Some(most), Some(_)] => (None, most),
            [None, None] => return ProfileError::LoftFoldsAlways,
        };
        // A loft without a fold can still cross itself elsewhere, which a lighter one does less.
        for share in [1.0, 0.7, 0.4] {
            let hundredths = LoftFold::hundredths(most * share);
            let fold = LoftFold { end, hundredths };
            let weights = fold.lowered([l.start.weight(), l.end.weight()]);
            if self.tangent_solid(l, sections, regions, weights).is_ok() {
                return ProfileError::LoftFolds(fold);
            }
        }
        ProfileError::LoftFoldsAlways
    }

    pub(super) fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section, or a closed one its third, builds nothing.
        if l.sections.len() < 2 || l.closes_too_few() {
            return;
        }
        let mut sections: Vec<Section> = Vec::new();
        for sketch in &l.sections {
            match self.loft_section(l, *sketch) {
                Ok(section) => sections.push(section),
                Err(error @ ProfileError::MissingSketch(_)) => {
                    self.lose_sections(step, &l.sections);
                    self.fail_without(step, *sketch, error);
                    return;
                }
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        let regions: Vec<&SketchRegion> = sections
            .iter()
            .filter_map(|section| match section {
                Section::Region(region) => Some(region),
                Section::Point(_) => None,
            })
            .collect();
        if regions.is_empty() {
            self.fail(step, ProfileError::LoftPointsOnly);
            return;
        }
        let inner = &sections[1..sections.len() - 1];
        if inner.iter().any(|s| matches!(s, Section::Point(_))) {
            self.fail(step, ProfileError::LoftPointBetween);
            return;
        }
        let (solid, names) = match self.skin(step, l, &sections, &regions) {
            Ok(built) => built,
            Err(error) => {
                self.lose_curves(step, l.centerline.sketch, &l.centerline.curves);
                self.fail_without(step, l.centerline.sketch, error);
                return;
            }
        };
        if regions.len() < sections.len() && solid.volume() <= flat_volume(&regions) {
            self.fail(step, ProfileError::NoVolume(ProfileFeature::Loft));
            return;
        }
        let built = if l.makes_planes {
            on_planes(solid, names)
        } else {
            (solid, names)
        };
        let Ok(parts) = self.owned_parts(step, vec![built]) else {
            self.fail(step, ProfileError::LoftSections);
            return;
        };
        self.names.note_loft(step);
        self.merge_feature_tool(step, parts, l.mode, ProfileFeature::Loft, None, None);
    }
}

/// `solid` with a plane under each side that is flat, or as it is where the kernel takes none.
fn on_planes(solid: Shape, mut names: NameRegistry) -> (Shape, NameRegistry) {
    let Some(sides) = FlatSides::of(&solid).ok().filter(FlatSides::any) else {
        return (solid, names);
    };
    let flat = sides.shape();
    if !flat.is_valid() {
        log::warn!("A loft keeps splines on its flat sides, with planes it is no valid solid");
        return (solid, names);
    }
    names.apply_history(&sides, &flat);
    (flat, names)
}

/// Why a tangent loft has no solid.
enum TangentError {
    /// Its sides fold back over themselves, up to the weights given.
    Folded([Option<f64>; 2]),
    Other(ProfileError),
}

impl From<ProfileError> for TangentError {
    fn from(error: ProfileError) -> Self {
        Self::Other(error)
    }
}

const fn side_of(side: LoftSide) -> CapSide {
    match side {
        LoftSide::Start => CapSide::Start,
        LoftSide::End => CapSide::End,
    }
}

/// Whether a loft closed around `spine` came out without volume or with an edge that leaves its faces, which meshes for over a minute and with gaps.
fn broken_ring(solid: &Shape, spine: &Wire) -> bool {
    // The kernel's checks can crash on a solid without volume.
    Shape::from_wire(spine).is_closed() && (solid.volume() <= 0.0 || !solid.is_valid())
}

type Sides = Vec<(TopoName, (u32, CurveFragmentKey), Shape)>;

fn outlines(sections: &[Section]) -> Vec<LoftSection<'_>> {
    sections
        .iter()
        .map(|section| match section {
            Section::Region(region) => LoftSection::Wire(&region.outer),
            Section::Point(vertex) => LoftSection::Point(vertex),
        })
        .collect()
}

/// The kernel's loft through `sections` with its solid.
fn through(
    sections: &[Section],
    follows_turns: bool,
) -> Result<(occara::shape::Loft, Shape), LoftError> {
    let mut loft = occara::shape::Loft::new_solid();
    loft.add_sections(&outlines(sections))
        .ensure_wire_compatibility(true)
        .follow_turns(follows_turns);
    let solid = loft.build()?;
    Ok((loft, solid))
}

/// The ring through `regions` with the names of its sides, which are those of the open loft where the regions have as many corners.
fn ring(step: Uuid, regions: &[&SketchRegion]) -> Result<(Shape, NameRegistry), ProfileError> {
    let outlines: Vec<_> = regions.iter().map(|region| &region.outer).collect();
    let loft = ClosedLoft::through(&outlines).map_err(|_| ProfileError::LoftSections)?;
    let solid = loft.shape();
    // The kernel's checks can crash on a solid without volume.
    if solid.volume() <= flat_volume(regions) || !solid.is_valid() {
        return Err(ProfileError::LoftClosedBroken);
    }
    match solid.crosses_itself() {
        Some(false) => {}
        Some(true) => return Err(ProfileError::LoftClosedBroken),
        None => return Err(ProfileError::LoftClosedUnchecked),
    }
    let swept = grown(regions[0], |edge| loft.generated(edge));
    let mut names = NameRegistry::default();
    insert_told_apart(&mut names, &grown_sides(step, regions[0], &swept, true));
    Ok((solid, names))
}

fn grown(first: &SketchRegion, generated: impl Fn(&Shape) -> Vec<Shape>) -> Grown {
    first
        .boundary_edges
        .iter()
        .map(|b| {
            let mut faces = generated(&Shape::from_edge(&b.edge));
            faces.retain(|face| face.as_face().is_some());
            faces
        })
        .collect()
}

/// The names of the cap or the tip at each end of `solid`, whose faces on the first and last section are `caps`.
fn end_names(
    step: Uuid,
    sections: &[Section],
    solid: &Shape,
    caps: [Option<Shape>; 2],
) -> NameRegistry {
    let mut names = NameRegistry::default();
    let ends = [&sections[0], &sections[sections.len() - 1]];
    let sides = [CapSide::Start, CapSide::End];
    for ((section, side), cap) in ends.into_iter().zip(sides).zip(caps) {
        match section {
            Section::Region(region) => {
                if let Some(cap) = cap {
                    names.insert(cap_name(step, region, side), cap);
                }
            }
            Section::Point(tip) => {
                let corner = nearest_corner(solid, tip);
                if let Some((_, corner)) = corner.filter(|(off, _)| *off <= PIPE_TOLERANCE) {
                    names.insert(tip_name(step, side), Shape::from_vertex(&corner));
                }
            }
        }
    }
    names
}

const fn tip_name(step: Uuid, side: CapSide) -> TopoName {
    TopoName {
        step,
        kind: SubshapeKind::Vertex,
        tag: NameTag::LoftTip { side },
        parents: vec![],
    }
}

/// Names the edge without length each side of `solid` has at a tip after both, so it takes no number from the edges between the sides.
fn name_tip_edges(names: &mut NameRegistry, step: Uuid, solid: &Shape) {
    for side in [CapSide::Start, CapSide::End] {
        let tip = tip_name(step, side);
        let [at] = names.resolve(&tip) else {
            continue;
        };
        let at = at.shape.clone();
        for face in solid.faces() {
            let Some(name) = names.name_of(&Shape::from_face(&face)).cloned() else {
                continue;
            };
            let around = face.edges().map(|e| Shape::from_edge(&e));
            for edge in around.filter(|e| e.vertices().all(|v| Shape::from_vertex(&v).is_same(&at)))
            {
                let name = TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: NameTag::EdgeBetween { index: 0 },
                    parents: vec![tip.clone(), name.clone()],
                };
                names.insert(name, edge);
            }
        }
    }
}

/// The names of a `loft` whose `sections` all are `regions`.
fn region_names(
    step: Uuid,
    sections: &[Section],
    regions: &[&SketchRegion],
    caps: [Option<Shape>; 2],
    solid: &Shape,
) -> NameRegistry {
    let mut names = end_names(step, sections, solid, caps);
    let sides = touching_sides(step, solid, &names, regions);
    insert_told_apart(&mut names, &sides);
    names
}

/// Names the side faces `pointed` of a loft that starts or ends at a point as in the same loft without the point,
/// which is built for its names alone.
fn name_pointed_sides(
    names: &mut NameRegistry,
    step: Uuid,
    regions: &[&SketchRegion],
    pointed: &Grown,
    follows_turns: bool,
) {
    let alone: Vec<Section> = regions
        .iter()
        .map(|region| Section::Region((*region).clone()))
        .collect();
    let built = if alone.len() > 1 {
        through(&alone, follows_turns).ok()
    } else {
        None
    };
    if let Some((loft, solid)) = built {
        let blunt = grown(regions[0], |edge| loft.generated(edge));
        let cut_alike = pointed.iter().zip(&blunt).all(|(a, b)| a.len() == b.len());
        if cut_alike {
            let caps = [loft.first_shape(), loft.last_shape()];
            let mut known = region_names(step, &alone, regions, caps, &solid);
            known.name_unnamed(step, &solid);
            for (face, twin) in pointed.iter().flatten().zip(blunt.iter().flatten()) {
                if let Some(name) = known.name_of(twin) {
                    names.insert(name.clone(), face.clone());
                }
            }
            return;
        }
    }
    insert_told_apart(names, &grown_sides(step, regions[0], pointed, true));
}

/// The volume over the largest of `regions` at the kernel's tolerance, more than rounding leaves of a flat loft.
fn flat_volume(regions: &[&SketchRegion]) -> f64 {
    regions
        .iter()
        .filter_map(|region| region.face.centroid_and_area())
        .map(|(_, area)| area * 1e-7)
        .fold(0.0, f64::max)
}

/// How far the pipe may put its corners from the sections, its own default tolerance.
const PIPE_TOLERANCE: f64 = 1e-4;

/// The corner of `solid` nearest to `tip` with its distance.
fn nearest_corner(solid: &Shape, tip: &Vertex) -> Option<(f64, Vertex)> {
    let to = tip.get_coordinates();
    solid
        .vertices()
        .map(|corner| {
            let at = corner.get_coordinates();
            let off = (at.0 - to.0).hypot(at.1 - to.1).hypot(at.2 - to.2);
            (off, corner)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How far a centerline may run on past a point and still end there, as curves that join in a sketch may lie apart.
const END_TOLERANCE: f64 = 1e-6;

/// `tip` level with the end of the centerline `spine`, which may stop short of it but not go on past it.
fn at_end(spine: &Wire, tip: &Vertex) -> Result<Vertex, ProfileError> {
    let end = spine
        .end_by(&tip.point())
        .ok_or(ProfileError::LoftCenterline)?;
    if end.past > END_TOLERANCE {
        Err(ProfileError::LoftPastPoint)
    } else if end.past > 0.0 {
        Ok(Vertex::from_point(&end.level))
    } else {
        Ok(tip.clone())
    }
}

/// Whether a pipe has no corner at `tip`.
fn misses(solid: &Shape, tip: &Vertex) -> bool {
    nearest_corner(solid, tip).is_none_or(|(off, _)| off > PIPE_TOLERANCE)
}

/// The side faces of a loft without a centerline or a point, whose sections all are `regions`.
fn touching_sides(
    step: Uuid,
    solid: &Shape,
    names: &NameRegistry,
    regions: &[&SketchRegion],
) -> Sides {
    let mut sides = Vec::new();
    // The kernel remakes lateral edges, so lateral faces are attributed
    // geometrically: a lateral face has corners at both endpoints of the
    // section fragment it was skinned from, and runs along it.
    for face in solid.faces() {
        let sub = Shape::from_face(&face);
        if names.name_of(&sub).is_some() {
            continue;
        }
        let touching: Vec<(u32, &BoundaryEdge)> = (0..)
            .zip(regions)
            .flat_map(|(ordinal, region)| region.boundary_edges.iter().map(move |b| (ordinal, b)))
            .filter(|(_, b)| face_touches_edge_endpoints(&sub, &b.edge))
            .collect();
        let Some(&(ordinal, first)) = touching.first() else {
            continue;
        };
        let source = touching
            .iter()
            .find(|(_, b)| runs_along(&face, &b.edge))
            .map_or((ordinal, first.key), |(ordinal, b)| (*ordinal, b.key));
        let name = boundary_name(first, |boundary| TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::LoftSide {
                section: ordinal,
                boundary,
            },
            parents: vec![],
        });
        sides.push((name, source, sub));
    }
    sides
}

/// The faces grown from each fragment of the `first` region, several where the
/// centerline has several curves or another section has more fragments.
/// `by_ends` names them as [`touching_sides`] does, after the first fragment with the same two ends.
fn grown_sides(step: Uuid, first: &SketchRegion, swept: &Grown, by_ends: bool) -> Sides {
    let mut sides = Vec::new();
    for (boundary, faces) in first.boundary_edges.iter().zip(swept) {
        let edge = Shape::from_edge(&boundary.edge);
        let named = first
            .boundary_edges
            .iter()
            .find(|other| by_ends && face_touches_edge_endpoints(&edge, &other.edge))
            .unwrap_or(boundary);
        for (curve, face) in (0..).zip(faces) {
            let name = boundary_name(named, |key| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::LoftSide {
                    section: 0,
                    boundary: key,
                },
                parents: vec![],
            });
            sides.push((name, (curve, boundary.key), face.clone()));
        }
    }
    sides
}

/// Whether `face` has an edge lying where `edge` does.
fn runs_along(face: &Face, edge: &Edge) -> bool {
    let Some((at, length)) = edge.centroid_and_length() else {
        return false;
    };
    face.edges().any(|e| {
        e.centroid_and_length().is_some_and(|(c, l)| {
            (l - length).abs() < 1e-7 && (0..3).all(|i| (c[i] - at[i]).abs() < 1e-7)
        })
    })
}
