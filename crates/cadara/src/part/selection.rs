//! Dialog inputs filled by picking in the viewport.

use crate::App;
use modeling_module::body::Body;
use modeling_module::operation::joint::Snap;
use modeling_module::operation::move_body::default_pivot;
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, RegionSelection},
    fillet::FilletTarget,
    pattern::{AxisRef, Pattern, WorldAxis},
    sketch::{Plane, PlaneFrame, ResolvedFrame, SketchEntity, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::profile::RegionRef;
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_module::step_error::WalkError;
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName, TopoRef};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, PointPick, SelectedPick, SnapPick,
};
use uuid::Uuid;

/// A step input picked in the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickField {
    Profiles,
    EndFace,
    Edges,
    OpenFaces,
    Axis,
    Centers,
    BasePlane,
    Features,
    MirrorPlane,
    PatternAxis,
    PatternDirection,
    Path,
    Sections,
    MovingSnap,
    FixedSnap,
    MoveBody,
    ImagePlane,
}

impl PickField {
    const fn mode(self, operation: &ModelingOperation) -> PickMode {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                PickMode::Profiles
            }
            Self::Profiles | Self::Sections => PickMode::Regions,
            Self::EndFace | Self::OpenFaces | Self::BasePlane | Self::Features | Self::MoveBody => {
                PickMode::Faces
            }
            Self::MirrorPlane | Self::ImagePlane => PickMode::Plane,
            Self::PatternDirection => PickMode::Directions,
            Self::Edges => PickMode::Edges,
            Self::Axis | Self::PatternAxis | Self::Path => PickMode::Curves,
            Self::Centers => PickMode::Points,
            Self::MovingSnap | Self::FixedSnap => PickMode::Snaps,
        }
    }

    /// The field of the input whose failure `error` reports, if it names one.
    pub const fn failed(error: &WalkError, operation: &ModelingOperation) -> Option<Self> {
        use modeling_module::step_error::{
            ChamferError, ExtentError, FilletError, HoleError, MoveError, PatternError,
            ProfileError, ProfileFeature, ShellError,
        };
        Some(match error {
            WalkError::Fillet(FilletError::MissingTarget)
            | WalkError::Chamfer(ChamferError::MissingTarget) => Self::Edges,
            WalkError::Shell(ShellError::MissingFace) => Self::OpenFaces,
            WalkError::Profile(ProfileError::Extent(
                ExtentError::MissingEndFace | ExtentError::EndFaceOnSketchPlane,
            )) => Self::EndFace,
            WalkError::Profile(
                ProfileError::MissingSketch(ProfileFeature::Loft)
                | ProfileError::MissingRegion(ProfileFeature::Loft),
            ) => Self::Sections,
            WalkError::Profile(
                ProfileError::MissingSketch(_)
                | ProfileError::MissingRegion(_)
                | ProfileError::MissingFace,
            ) => Self::Profiles,
            WalkError::Profile(ProfileError::Axis(_)) => Self::Axis,
            WalkError::Profile(ProfileError::MissingPathSketch | ProfileError::MissingPath) => {
                Self::Path
            }
            WalkError::Hole(HoleError::Plane(_)) => Self::Centers,
            WalkError::Plane(_) if matches!(operation, ModelingOperation::Datum(_)) => {
                Self::BasePlane
            }
            WalkError::Plane(_) if matches!(operation, ModelingOperation::ReferenceImage(_)) => {
                Self::ImagePlane
            }
            WalkError::Pattern(PatternError::MissingSource) => Self::Features,
            WalkError::Pattern(PatternError::Plane(_)) => Self::MirrorPlane,
            WalkError::Pattern(PatternError::Axis(_))
                if matches!(
                    operation,
                    ModelingOperation::Pattern(Pattern::Circular { .. })
                ) =>
            {
                Self::PatternAxis
            }
            WalkError::Pattern(PatternError::Axis(_)) => Self::PatternDirection,
            WalkError::Move(MoveError::MissingBody) => Self::MoveBody,
            _ => return None,
        })
    }

    /// Picks on model topology need the model without the draft's own changes.
    pub const fn picks_model(self) -> bool {
        !matches!(
            self,
            Self::Profiles | Self::Axis | Self::PatternAxis | Self::Path | Self::Sections
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Profiles => "Profiles",
            Self::EndFace => "End face",
            Self::Edges => "Edges",
            Self::OpenFaces => "Faces to remove",
            Self::Axis | Self::PatternAxis => "Axis",
            Self::Centers => "Centers",
            Self::BasePlane => "Base plane",
            Self::Features => "Features",
            Self::MirrorPlane => "Mirror plane",
            Self::PatternDirection => "Direction",
            Self::Path => "Path",
            Self::Sections => "Sections",
            Self::MovingSnap => "Moving part snap",
            Self::FixedSnap => "Fixed to snap",
            Self::MoveBody => "Body",
            Self::ImagePlane => "Plane",
        }
    }

    pub const fn placeholder(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                "Pick regions or flat faces"
            }
            Self::Profiles => "Pick regions",
            Self::EndFace | Self::BasePlane => "Pick a flat face",
            Self::MirrorPlane | Self::ImagePlane => "Pick a plane or flat face",
            Self::PatternDirection => "Pick an edge or flat face",
            Self::Features => "Pick faces of features",
            Self::Path => "Pick a sketch curve",
            Self::Sections => "Pick a region per sketch",
            Self::Edges => "Pick edges",
            Self::OpenFaces => "Pick faces",
            Self::Axis | Self::PatternAxis => "Pick a sketch line",
            Self::Centers => "Pick points",
            Self::MovingSnap => "Pick a face or edge on the part that moves",
            Self::FixedSnap => "Pick a face or edge on another part",
            Self::MoveBody => "Pick a face of the body to move",
        }
    }

    /// The field a new draft of this operation starts picking into.
    pub const fn first(operation: &ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Extrude(_)
            | ModelingOperation::Revolve(_)
            | ModelingOperation::Sweep(_) => Some(Self::Profiles),
            ModelingOperation::Loft(_) => Some(Self::Sections),
            ModelingOperation::Pattern(_) => Some(Self::Features),
            ModelingOperation::Hole(_) => Some(Self::Centers),
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_) => Some(Self::Edges),
            ModelingOperation::Shell(_) => Some(Self::OpenFaces),
            ModelingOperation::Joint(_) => Some(Self::MovingSnap),
            ModelingOperation::Move(_) => Some(Self::MoveBody),
            _ => None,
        }
    }

    /// What the field holds, `None` when nothing is picked.
    pub fn summary(self, operation: &ModelingOperation) -> Option<String> {
        let count = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) if !e.faces.is_empty() => {
                count(e.faces.len(), "face", "faces")
            }
            (Self::Profiles, ModelingOperation::Extrude(e)) => profile_summary(&e.regions),
            (Self::Profiles, ModelingOperation::Revolve(r)) => profile_summary(&r.regions),
            (Self::Profiles, ModelingOperation::Sweep(s)) => profile_summary(&s.regions),
            (Self::Path, ModelingOperation::Sweep(s)) => s.path_entity.map(|_| "1 curve".into()),
            (Self::Sections, ModelingOperation::Loft(l)) => {
                count(l.sections.len(), "sketch", "sketches")
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                count(p.source_steps().len(), "feature", "features")
            }
            (Self::MirrorPlane, ModelingOperation::Pattern(Pattern::Mirror { plane, .. })) => {
                Some(plane_summary(plane))
            }
            (Self::PatternAxis, ModelingOperation::Pattern(Pattern::Circular { axis, .. })) => {
                Some(axis_summary(axis))
            }
            (
                Self::PatternDirection,
                ModelingOperation::Pattern(Pattern::Linear {
                    along: Some(along), ..
                }),
            ) => Some(axis_summary(along)),
            (Self::Axis, ModelingOperation::Revolve(r)) => r.axis.as_ref().map(axis_summary),
            (Self::Centers, ModelingOperation::Hole(h)) => {
                count(h.centers.len(), "point", "points")
            }
            (Self::BasePlane, ModelingOperation::Datum(d)) => Some(plane_summary(&d.base)),
            (Self::ImagePlane, ModelingOperation::ReferenceImage(i)) => {
                Some(plane_summary(&i.plane))
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                matches!(e.extent, ExtrudeExtent::UpToFace(_)).then(|| "1 face".into())
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => match &f.target {
                FilletTarget::WholeBody => Some("Whole body".into()),
                FilletTarget::Face(_) => Some("Edges of 1 face".into()),
                FilletTarget::Edges(edges) => count(edges.len(), "edge", "edges"),
            },
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                count(edges.len(), "edge", "edges")
            }
            (Self::OpenFaces, ModelingOperation::Shell(s)) => count(s.faces.len(), "face", "faces"),
            (Self::MovingSnap, ModelingOperation::Joint(j)) => {
                j.moving.as_ref().map(|_| "1 snap".into())
            }
            (Self::FixedSnap, ModelingOperation::Joint(j)) => {
                j.fixed.as_ref().map(|_| "1 snap".into())
            }
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                m.body.as_ref().map(|_| "1 body".into())
            }
            _ => None,
        }
    }

    /// Empties the field.
    pub fn clear(self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                e.regions = RegionSelection::Regions(vec![]);
                e.faces.clear();
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                    e.set_extent(ExtrudeExtent::ThroughAll);
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => f.target = FilletTarget::Edges(vec![]),
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                c.target = ChamferTarget::Edges(vec![]);
            }
            (Self::OpenFaces, ModelingOperation::Shell(s)) => s.faces.clear(),
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                r.regions = RegionSelection::Regions(vec![]);
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => r.axis = None,
            (Self::Centers, ModelingOperation::Hole(h)) => h.centers.clear(),
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                d.base = SketchPlane::World(Plane::XY);
            }
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                s.regions = RegionSelection::Regions(vec![]);
            }
            (Self::Path, ModelingOperation::Sweep(s)) => s.path_entity = None,
            (Self::Sections, ModelingOperation::Loft(l)) => l.sections.clear(),
            (Self::Features, ModelingOperation::Pattern(p)) => match p {
                Pattern::Mirror { source_steps, .. }
                | Pattern::Linear { source_steps, .. }
                | Pattern::Circular { source_steps, .. } => source_steps.clear(),
            },
            (Self::MirrorPlane, ModelingOperation::Pattern(Pattern::Mirror { plane, .. })) => {
                *plane = SketchPlane::World(Plane::YZ);
            }
            (Self::PatternAxis, ModelingOperation::Pattern(Pattern::Circular { axis, .. })) => {
                *axis = AxisRef::World(WorldAxis::Z);
            }
            (Self::PatternDirection, ModelingOperation::Pattern(Pattern::Linear { along, .. })) => {
                *along = None;
            }
            (Self::MovingSnap, ModelingOperation::Joint(j)) => j.moving = None,
            (Self::FixedSnap, ModelingOperation::Joint(j)) => j.fixed = None,
            (Self::MoveBody, ModelingOperation::Move(m)) => m.body = None,
            (Self::ImagePlane, ModelingOperation::ReferenceImage(i)) => {
                i.plane = SketchPlane::default();
            }
            _ => {}
        }
    }

    /// Shows the field's current value as viewport picks.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per field keeps each field's seeding together"
    )]
    fn seed<'a>(
        self,
        operation: &ModelingOperation,
        state: &mut ModelingViewportState,
        steps: &[Step],
        built: &dyn Fn() -> &'a BuiltModel,
    ) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                state
                    .selected
                    .extend(e.faces.iter().map(|r| to_pick(r, SubshapeKind::Face)));
                if let RegionSelection::Regions(list) = &e.regions {
                    state.picked_regions = seed_regions(state, e.sketch_id, list, steps);
                }
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if let ExtrudeExtent::UpToFace(face) = &e.extent {
                    state.selected.insert(to_pick(face, SubshapeKind::Face));
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                if let FilletTarget::Edges(edges) = &f.target {
                    state
                        .selected
                        .extend(edges.iter().map(|r| to_pick(r, SubshapeKind::Edge)));
                }
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                state
                    .selected
                    .extend(edges.iter().map(|r| to_pick(r, SubshapeKind::Edge)));
            }
            (Self::OpenFaces, ModelingOperation::Shell(s)) => {
                state
                    .selected
                    .extend(s.faces.iter().map(|r| to_pick(r, SubshapeKind::Face)));
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                if let RegionSelection::Regions(list) = &r.regions {
                    state.picked_regions = seed_regions(state, r.sketch_id, list, steps);
                }
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => {
                if let Some(AxisRef::SketchLine { sketch, entity }) = &r.axis {
                    state.picked_curves = vec![(*sketch, *entity)];
                }
            }
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                if let SketchPlane::Face { reference, .. } = &d.base {
                    state
                        .selected
                        .insert(to_pick(reference, SubshapeKind::Face));
                }
            }
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                if let RegionSelection::Regions(list) = &s.regions {
                    state.picked_regions = seed_regions(state, s.profile_sketch, list, steps);
                }
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                if let Some(entity) = s.path_entity {
                    state.picked_curves = vec![(s.path_sketch, entity)];
                }
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                state.picked_regions = l
                    .sections
                    .iter()
                    .filter_map(|id| Some((*id, first_region(steps, *id)?)))
                    .collect();
            }
            (
                Self::MirrorPlane,
                ModelingOperation::Pattern(Pattern::Mirror {
                    plane: SketchPlane::Face { reference, .. },
                    ..
                }),
            )
            | (
                Self::ImagePlane,
                ModelingOperation::ReferenceImage(
                    modeling_module::operation::reference_image::ReferenceImage {
                        plane: SketchPlane::Face { reference, .. },
                        ..
                    },
                ),
            ) => {
                state
                    .selected
                    .insert(to_pick(reference, SubshapeKind::Face));
            }
            (
                Self::PatternAxis,
                ModelingOperation::Pattern(Pattern::Circular {
                    axis: AxisRef::SketchLine { sketch, entity },
                    ..
                }),
            ) => {
                state.picked_curves = vec![(*sketch, *entity)];
            }
            (
                Self::PatternDirection,
                ModelingOperation::Pattern(Pattern::Linear {
                    along: Some(along), ..
                }),
            ) => match along {
                AxisRef::Edge(edge) => {
                    state.selected.insert(to_pick(edge, SubshapeKind::Edge));
                }
                AxisRef::PlaneNormal(plane) => {
                    if let SketchPlane::Face { reference, .. } = &**plane {
                        state
                            .selected
                            .insert(to_pick(reference, SubshapeKind::Face));
                    }
                }
                _ => {}
            },
            // The other snap shows too, so both markers stay in view.
            (Self::MovingSnap | Self::FixedSnap, ModelingOperation::Joint(j)) => {
                let (own, other) = if self == Self::MovingSnap {
                    (&j.moving, &j.fixed)
                } else {
                    (&j.fixed, &j.moving)
                };
                state.picked_snaps = [other, own]
                    .into_iter()
                    .flatten()
                    .filter_map(|snap| SnapPick::of(snap, built()))
                    .collect();
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                let built = built();
                state
                    .selected
                    .extend(p.source_steps().iter().filter_map(|step| {
                        Some(to_pick(&built.face_of_step(*step)?, SubshapeKind::Face))
                    }));
            }
            (Self::Centers, ModelingOperation::Hole(h)) => {
                state.picked_points = seed_centers(h, steps, built);
            }
            _ => {}
        }
    }

    /// Writes the viewport picks into the operation, dropping picks the
    /// field cannot hold from `state`.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per field keeps each field's reading together"
    )]
    fn read(
        self,
        operation: &mut ModelingOperation,
        state: &mut ModelingViewportState,
        context: &ReadContext,
    ) {
        let steps = context.steps;
        // Picks already in the field keep their order, new ones follow.
        let refs = |state: &ModelingViewportState, kind, current: &[TopoRef]| -> Vec<TopoRef> {
            let mut refs: Vec<TopoRef> = state
                .selected
                .iter()
                .filter(|p| p.kind == kind)
                .map(SelectedPick::reference)
                .collect();
            refs.sort_by_key(|r| {
                current
                    .iter()
                    .position(|c| c.name == r.name)
                    .unwrap_or(usize::MAX)
            });
            refs
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                unpick_pulled_sources(state, context.draft_id);
                state
                    .selected
                    .retain(|p| p.kind == SubshapeKind::Face && p.planar);
                // The kind picked last replaces the other.
                if e.faces.is_empty() {
                    if !state.selected.is_empty() {
                        state.picked_regions.clear();
                    }
                } else if !state.picked_regions.is_empty() {
                    state.selected.clear();
                }
                if state.selected.is_empty() {
                    e.faces.clear();
                    (e.sketch_id, e.regions) = read_profiles(state, e.sketch_id, steps);
                } else {
                    e.faces = refs(state, SubshapeKind::Face, &e.faces);
                    e.regions = RegionSelection::Regions(vec![]);
                }
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                (r.sketch_id, r.regions) = read_profiles(state, r.sketch_id, steps);
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => {
                if let Some((sketch, entity)) = read_line(state, steps) {
                    r.axis = Some(AxisRef::SketchLine { sketch, entity });
                }
            }
            (Self::PatternAxis, ModelingOperation::Pattern(Pattern::Circular { axis, .. })) => {
                if let Some((sketch, entity)) = read_line(state, steps) {
                    *axis = AxisRef::SketchLine { sketch, entity };
                }
            }
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                (s.profile_sketch, s.regions) = read_profiles(state, s.profile_sketch, steps);
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                if let Some(&(sketch, entity)) = state.picked_curves.last() {
                    state.picked_curves = vec![(sketch, entity)];
                    s.path_sketch = sketch;
                    s.path_entity = Some(entity);
                }
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                // One section per sketch, in pick order.
                let mut sections: Vec<Uuid> = Vec::new();
                state.picked_regions.retain(|(sketch, _)| {
                    let new = !sections.contains(sketch);
                    if new {
                        sections.push(*sketch);
                    }
                    new
                });
                l.sections = sections;
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                state
                    .selected
                    .retain(|pick| pick.name.step != context.draft_id);
                let mut features: Vec<Uuid> = Vec::new();
                for pick in &state.selected {
                    if !features.contains(&pick.name.step) {
                        features.push(pick.name.step);
                    }
                }
                let current = p.source_steps();
                features.sort_by_key(|f| current.iter().position(|c| c == f).unwrap_or(usize::MAX));
                match p {
                    Pattern::Mirror { source_steps, .. }
                    | Pattern::Linear { source_steps, .. }
                    | Pattern::Circular { source_steps, .. } => *source_steps = features,
                }
            }
            (Self::PatternDirection, ModelingOperation::Pattern(Pattern::Linear { along, .. })) => {
                state.picked_regions.clear();
                state
                    .selected
                    .retain(|p| p.kind == SubshapeKind::Edge || p.planar);
                // The newest pick replaces the one already in the field.
                let current = along.as_ref().and_then(|a| match a {
                    AxisRef::Edge(edge) => Some(edge.name.clone()),
                    AxisRef::PlaneNormal(plane) => match &**plane {
                        SketchPlane::Face { reference, .. } => Some(reference.name.clone()),
                        _ => None,
                    },
                    _ => None,
                });
                if state.selected.len() > 1 {
                    state.selected.retain(|p| Some(&p.name) != current.as_ref());
                }
                if let Some(pick) = state.selected.first() {
                    *along = Some(match pick.kind {
                        SubshapeKind::Edge => AxisRef::Edge(Box::new(pick.reference())),
                        _ => AxisRef::PlaneNormal(Box::new(crate::part::sketch_plane::face_plane(
                            pick.reference(),
                        ))),
                    });
                }
            }
            (Self::Centers, ModelingOperation::Hole(h)) => read_centers(h, state, context),
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                if let Some(face) = read_face_plane(state, &d.base) {
                    d.base = face;
                }
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                let current = match &e.extent {
                    ExtrudeExtent::UpToFace(face) => SketchPlane::Face {
                        reference: face.clone(),
                        frame_hint: PlaneFrame {
                            origin_hint: [0.0; 3],
                            x_hint: [1.0, 0.0, 0.0],
                        },
                    },
                    _ => SketchPlane::World(Plane::XY),
                };
                if let Some(SketchPlane::Face { reference, .. }) = read_face_plane(state, &current)
                {
                    e.set_extent(ExtrudeExtent::UpToFace(reference));
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                let current = match &f.target {
                    FilletTarget::Edges(edges) => edges.as_slice(),
                    _ => &[],
                };
                f.target = FilletTarget::Edges(refs(state, SubshapeKind::Edge, current));
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(current) = &c.target;
                c.target = ChamferTarget::Edges(refs(state, SubshapeKind::Edge, current));
            }
            (Self::OpenFaces, ModelingOperation::Shell(s)) => {
                s.faces = refs(state, SubshapeKind::Face, &s.faces);
            }
            (Self::MovingSnap | Self::FixedSnap, ModelingOperation::Joint(j)) => {
                let (field, other) = if self == Self::MovingSnap {
                    (&mut j.moving, &j.fixed)
                } else {
                    (&mut j.fixed, &j.moving)
                };
                let other = other.as_deref().and_then(SnapPick::name_of);
                let is_other = |pick: &SnapPick| other.as_ref() == Some(&pick.pick.name);
                // Clicking the picked snap again unpicks it.
                let Some(pick) = state.picked_snaps.iter().rfind(|p| !is_other(p)).cloned() else {
                    *field = None;
                    return;
                };
                if let Some(snap) = (context.snap)(&pick) {
                    *field = Some(Box::new(snap));
                }
                state.picked_snaps.retain(|p| *p == pick || is_other(p));
            }
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                // A pick on another body than the current one replaces it.
                let picked: Vec<_> = state
                    .selected
                    .iter()
                    .filter_map(|p| Some((p.clone(), (context.body_of)(&p.name)?)))
                    .collect();
                let Some((pick, body)) = picked
                    .iter()
                    .find(|(_, body)| m.body.as_ref() != Some(&body.id))
                    .or_else(|| picked.first())
                    .cloned()
                else {
                    return;
                };
                state.selected.retain(|p| *p == pick);
                m.pivot = default_pivot(&body.shape).unwrap_or(m.pivot);
                m.body = Some(body.id);
            }
            _ => {}
        }
    }
}

/// What reading picks into a field may look up.
struct ReadContext<'a> {
    steps: &'a [Step],
    draft_id: Uuid,
    face_frame: &'a dyn Fn(&TopoRef, &PlaneFrame) -> Option<ResolvedFrame>,
    snap: &'a dyn Fn(&SnapPick) -> Option<Snap>,
    body_of: &'a dyn Fn(&TopoName) -> Option<Body>,
}

fn plane_summary(plane: &SketchPlane) -> String {
    match plane {
        SketchPlane::World(plane) | SketchPlane::Offset { base: plane, .. } => {
            format!("{plane:?} plane")
        }
        SketchPlane::Datum(_) => "Datum plane".into(),
        SketchPlane::Face { .. } => "1 face".into(),
    }
}

fn axis_summary(axis: &AxisRef) -> String {
    match axis {
        AxisRef::World(axis) => format!("{axis:?} axis"),
        AxisRef::SketchLine { .. } => "1 line".into(),
        AxisRef::Edge(_) => "1 edge".into(),
        AxisRef::Datum(_) => "Datum normal".into(),
        AxisRef::PlaneNormal(plane) => match **plane {
            SketchPlane::Face { .. } => "Face normal".into(),
            _ => format!("{} normal", plane_summary(plane)),
        },
    }
}

/// The newest picked sketch line, dropping every other curve pick.
fn read_line(state: &mut ModelingViewportState, steps: &[Step]) -> Option<(Uuid, Uuid)> {
    state.picked_curves.retain(|(sketch, entity)| {
        sketch_of(steps, *sketch).is_some_and(|s| {
            s.entities
                .iter()
                .any(|(id, e)| id == entity && matches!(e, SketchEntity::Line { .. }))
        })
    });
    let last = *state.picked_curves.last()?;
    state.picked_curves = vec![last];
    Some(last)
}

/// The newest picked flat face as a plane, dropping every other face pick.
fn read_face_plane(
    state: &mut ModelingViewportState,
    current: &SketchPlane,
) -> Option<SketchPlane> {
    state.selected.retain(|p| p.planar);
    let current = match current {
        SketchPlane::Face { reference, .. } => Some(reference.name.clone()),
        _ => None,
    };
    if state.selected.len() > 1 {
        state.selected.retain(|p| Some(&p.name) != current.as_ref());
    }
    let pick = state.selected.first()?;
    Some(SketchPlane::Face {
        reference: Box::new(pick.reference()),
        frame_hint: PlaneFrame {
            origin_hint: pick.fingerprint.centroid,
            x_hint: [1.0, 0.0, 0.0],
        },
    })
}

/// A reference to the first region of a sketch, to show a loft section.
fn first_region(steps: &[Step], sketch_id: Uuid) -> Option<RegionRef> {
    let profile = modeling_module::profile::build_profile(sketch_id, sketch_of(steps, sketch_id)?);
    let region = profile.regions.first()?;
    Some(RegionRef {
        key: region.key.clone(),
        probe: modeling_module::operation::sketch::Point2D::new(0.0, 0.0),
        boundary: region.key.boundary.clone(),
        pattern: None,
    })
}

fn profile_summary(regions: &RegionSelection) -> Option<String> {
    match regions {
        RegionSelection::All => Some("All regions".into()),
        RegionSelection::Regions(list) => match list.len() {
            0 => None,
            1 => Some("1 profile".into()),
            n => Some(format!("{n} profiles")),
        },
    }
}

/// Turns a click on the draft's own pulled face preview into unpicking its source face.
fn unpick_pulled_sources(state: &mut ModelingViewportState, draft_id: Uuid) {
    let own: Vec<SelectedPick> = state
        .selected
        .iter()
        .filter(|p| p.name.step == draft_id)
        .cloned()
        .collect();
    for pick in own {
        state.selected.remove(&pick);
        if matches!(
            pick.name.tag,
            NameTag::FaceExtrudeCap { .. } | NameTag::FaceExtrudeSide { .. }
        ) {
            if let Some(source) = pick.name.parents.first() {
                state.selected.retain(|p| p.name != *source);
            }
        }
    }
}

/// The picked regions of the latest pick's sketch, marked with the patterns they cover, and that sketch.
fn read_profiles(
    state: &mut ModelingViewportState,
    sketch_id: Uuid,
    steps: &[Step],
) -> (Uuid, RegionSelection) {
    let sketch = state
        .picked_regions
        .last()
        .map_or(sketch_id, |(sketch, _)| *sketch);
    state.picked_regions.retain(|(s, _)| *s == sketch);
    let mut refs: Vec<RegionRef> = state
        .picked_regions
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    // Regions are picked in the sketch the walk built, with counts its expressions resolved.
    let walked = state
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch)
        .map(|(_, _, walked)| walked);
    if let Some(source) = walked.or_else(|| sketch_of(steps, sketch)) {
        source.mark_pattern_regions(sketch, &mut refs);
    }
    (sketch, RegionSelection::Regions(refs))
}

/// Every region the stored references cover now, so both pieces of a split region show picked.
fn seed_regions(
    state: &ModelingViewportState,
    sketch_id: Uuid,
    list: &[RegionRef],
    steps: &[Step],
) -> Vec<(Uuid, RegionRef)> {
    let walked = state
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch_id)
        .map(|(_, _, walked)| walked);
    let Some(sketch) = walked.or_else(|| sketch_of(steps, sketch_id)) else {
        return list.iter().map(|r| (sketch_id, r.clone())).collect();
    };
    let profile = modeling_module::profile::build_profile(sketch_id, sketch);
    let mut seeded: Vec<(Uuid, RegionRef)> = Vec::new();
    for r in list {
        let covered = profile.covered_by(r);
        if covered.is_empty() || covered.iter().any(|region| region.key == r.key) {
            seeded.push((sketch_id, r.clone()));
            continue;
        }
        for region in covered {
            if seeded.iter().all(|(_, s)| s.key != region.key) {
                seeded.push((
                    sketch_id,
                    RegionRef {
                        key: region.key.clone(),
                        probe: region.probe,
                        boundary: region.key.boundary.clone(),
                        pattern: r.pattern,
                    },
                ));
            }
        }
    }
    seeded
}

fn sketch_of(steps: &[Step], id: Uuid) -> Option<&modeling_module::operation::sketch::Sketch> {
    steps.iter().find_map(|s| match &s.operation {
        ModelingOperation::Sketch(sketch) if s.id == id => Some(sketch),
        _ => None,
    })
}

/// Hole centers and plane from the points picked on the latest pick's sketch or face.
fn read_centers(
    hole: &mut modeling_module::operation::hole::Hole,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    let Some(last) = state.picked_points.last().cloned() else {
        hole.centers.clear();
        return;
    };
    match last {
        PointPick::Sketch { sketch, .. } => {
            state
                .picked_points
                .retain(|p| matches!(p, PointPick::Sketch { sketch: s, .. } if *s == sketch));
            let Some(source) = sketch_of(context.steps, sketch) else {
                return;
            };
            hole.plane = source.plane.clone();
            hole.centers = state
                .picked_points
                .iter()
                .filter_map(|p| match p {
                    PointPick::Sketch { point, .. } => source
                        .points
                        .iter()
                        .find(|(id, _)| id == point)
                        .map(|(_, p)| p.pos),
                    PointPick::Face { .. } => None,
                })
                .collect();
        }
        PointPick::Face { face, .. } => {
            state
                .picked_points
                .retain(|p| matches!(p, PointPick::Face { face: f, .. } if f.name == face.name));
            let Some(PointPick::Face { at, .. }) = state.picked_points.first().cloned() else {
                return;
            };
            let reference = face.reference();
            let frame_hint = PlaneFrame {
                origin_hint: at,
                x_hint: [1.0, 0.0, 0.0],
            };
            // The frame must match how the model resolves the face plane.
            let Some(frame) = (context.face_frame)(&reference, &frame_hint) else {
                return;
            };
            hole.plane = SketchPlane::Face {
                reference: Box::new(reference),
                frame_hint,
            };
            hole.centers = state
                .picked_points
                .iter()
                .filter_map(|p| match p {
                    PointPick::Face { at, .. } => Some(frame.project((*at).into())),
                    PointPick::Sketch { .. } => None,
                })
                .collect();
        }
    }
}

/// The picks showing a hole's centers, on the sketch or face they came from.
fn seed_centers<'a>(
    hole: &modeling_module::operation::hole::Hole,
    steps: &[Step],
    built: &dyn Fn() -> &'a BuiltModel,
) -> Vec<PointPick> {
    if hole.centers.is_empty() {
        return vec![];
    }
    if let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    {
        let Some(frame) = built().face_frame(reference, frame_hint) else {
            return vec![];
        };
        let face = to_pick(reference, SubshapeKind::Face);
        return hole
            .centers
            .iter()
            .map(|c| {
                let at = frame.lift(*c);
                PointPick::Face {
                    face: Box::new(face.clone()),
                    at: [at.x(), at.y(), at.z()],
                }
            })
            .collect();
    }
    steps
        .iter()
        .find_map(|step| {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                return None;
            };
            if sketch.plane != hole.plane {
                return None;
            }
            hole.centers
                .iter()
                .map(|c| {
                    let (point, _) = sketch.points.iter().find(|(_, p)| p.pos == *c)?;
                    Some(PointPick::Sketch {
                        sketch: step.id,
                        point: *point,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn to_pick(reference: &TopoRef, kind: SubshapeKind) -> SelectedPick {
    SelectedPick {
        name: reference.name.clone(),
        kind,
        fingerprint: reference.fingerprint,
        planar: true,
        adjacency: reference.adjacency.clone(),
    }
}

/// The picks of a viewport state, compared to skip unchanged reads.
pub type PickSnapshot = (
    Vec<SelectedPick>,
    Vec<(Uuid, RegionRef)>,
    Vec<(Uuid, Uuid)>,
    Vec<PointPick>,
    Vec<SnapPick>,
);

fn pick_snapshot(state: &ModelingViewportState) -> PickSnapshot {
    (
        state.selected.iter().cloned().collect(),
        state.picked_regions.clone(),
        state.picked_curves.clone(),
        state.picked_points.clone(),
        state.picked_snaps.clone(),
    )
}

fn clear_picks(state: &mut ModelingViewportState) {
    state.selected.clear();
    state.selected_part = None;
    state.selected_sketch = None;
    state.picked_regions.clear();
    state.picked_curves.clear();
    state.picked_points.clear();
    state.picked_snaps.clear();
}

impl App {
    /// Sends viewport picks to `field` of the open draft.
    pub(crate) fn activate_field(&mut self, field: PickField) {
        let Some(draft) = self.draft().cloned() else {
            return;
        };
        self.doc.part.active_field = Some(field);
        self.doc.part.draft_batch = None;
        let steps = self.steps();
        // Features are whole steps, so the pattern's copies can show while picking them.
        let preview =
            (field == PickField::Features || !field.picks_model()) && !self.preview_held();
        if draft.preview != preview {
            self.commit_session(SessionChange::SetDraftPreview(preview));
        }
        let view = std::sync::Arc::clone(&self.project_view);
        let (data_uuid, document) = (self.doc.data_uuid, self.doc.document_id);
        let model = std::cell::OnceCell::new();
        let built = || {
            model.get_or_init(|| {
                let data = view
                    .open_data_by_id::<modeling_module::ModelingModule>(data_uuid)
                    .expect("the open document holds its modeling data");
                data.persistent.build_session_with(
                    data.session_data,
                    &modeling_workspace::inserts::ViewInputs::of_view(&view, document),
                )
            })
        };
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = field.mode(&draft.step.operation);
                clear_picks(s);
                field.seed(&draft.step.operation, s, &steps, &built);
            });
        // Only picks made after activation change the field.
        self.doc.part.read_picks = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Whether a timeline click on `step` picks it into the Features field.
    pub(crate) fn picks_feature_row(&self, step: &Step) -> bool {
        self.doc.part.active_field == Some(PickField::Features)
            && self.draft().is_some_and(|d| d.step.id != step.id)
            && !matches!(
                step.operation,
                ModelingOperation::Sketch(_)
                    | ModelingOperation::Datum(_)
                    | ModelingOperation::Insert(_)
                    | ModelingOperation::Joint(_)
                    | ModelingOperation::ReferenceImage(_)
            )
    }

    /// Toggles `step` in the Features field as if one of its faces was picked.
    pub(crate) fn pick_feature_row(&mut self, step: Uuid) {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.selected.iter().any(|p| p.name.step == step) {
                    s.selected.retain(|p| p.name.step != step);
                } else if let Some(face) = s.step_faces.iter().find(|f| f.name.step == step) {
                    s.selected.insert(face.clone());
                }
            });
        self.sync_field();
    }

    /// Stops picking into the draft, keeping what is picked.
    pub(crate) fn deactivate_field(&mut self) {
        self.doc.part.active_field = None;
        self.doc.part.draft_batch = None;
        self.doc.part.read_picks = None;
        if !self.preview_held() && self.draft().is_some_and(|d| !d.preview) {
            self.commit_session(SessionChange::SetDraftPreview(true));
        }
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Off;
                clear_picks(s);
            });
    }

    pub(crate) fn preview_held(&self) -> bool {
        self.project_path()
            .is_some_and(|folder| self.preview_guards.is_held(folder, self.doc.data_uuid))
    }

    /// The model the viewport drew last.
    pub(crate) fn shown_model(
        &self,
    ) -> Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>> {
        self.doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.model.as_ref().map(|m| std::sync::Arc::clone(&m.0)))
    }

    /// Ends the preview hold of the open draft and drops its notice, `true` when it had one.
    pub(crate) fn end_preview_hold(&mut self) -> bool {
        let Some(folder) = self.project_path().map(std::path::Path::to_path_buf) else {
            return false;
        };
        let shown = self.shown_model();
        if !self
            .preview_guards
            .release(&folder, self.doc.data_uuid, shown.as_ref())
        {
            return false;
        }
        let notice = self.session().draft_notice.clone();
        let kept = crate::ui::recovery::notice_without_hold(notice.as_deref());
        if kept != notice {
            self.commit_session(SessionChange::NoteDraft(kept));
        }
        true
    }

    /// Guards the preview of the shown draft until a build of it is drawn.
    pub(crate) fn arm_preview_guard(&mut self) {
        let Some(folder) = self.project_path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let shown = self.shown_model();
        // A parked tab's draft cannot change, so its cached preview build stays safe.
        if shown.as_ref().is_some_and(|m| m.preview.is_some()) {
            return;
        }
        self.preview_guards
            .arm(&folder, self.doc.data_uuid, shown.as_ref());
    }

    /// Drops the guard of the shown draft as it leaves the screen, keeping a hold.
    pub(crate) fn disarm_preview_guard(&mut self) {
        if let Some(folder) = self.project_path().map(std::path::Path::to_path_buf) {
            self.preview_guards.disarm(&folder, self.doc.data_uuid);
        }
    }

    /// Ends the guard of the shown draft once the viewport drew a build of it.
    pub(crate) fn sync_preview_guard(&mut self) {
        // A build missing attachments still to arrive did not run the draft on its real input.
        if !self.loading_attachments.is_empty() {
            return;
        }
        let Some(folder) = self.project_path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let shown = self.shown_model();
        let draft_open = self.draft().is_some();
        self.preview_guards
            .drawn(&folder, self.doc.data_uuid, shown.as_ref(), draft_open);
    }

    /// Returns the viewport to plain model selection after a dialog closes.
    pub(crate) fn release_fields(&mut self) {
        self.doc.part.active_field = None;
        self.doc.part.read_picks = None;
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Normal;
                clear_picks(s);
            });
    }

    /// Empties `field` of the draft and picks into it.
    pub(crate) fn clear_field(&mut self, field: PickField) {
        self.edit_draft(|op| field.clear(op));
        self.activate_field(field);
    }

    /// Copies the active field's viewport picks into the draft.
    pub(crate) fn sync_field(&mut self) {
        let Some(field) = self.doc.part.active_field else {
            return;
        };
        let Some(draft) = self.draft().cloned() else {
            self.release_fields();
            return;
        };
        let Some(state) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
        else {
            return;
        };
        let picks = pick_snapshot(&state);
        if self.doc.part.read_picks.as_ref() == Some(&picks) {
            return;
        }
        let mut read = state.clone();
        // A previewed draft shows its own faces and edges, which cannot be its inputs.
        read.selected.retain(|p| p.name.step != draft.step.id);
        let mut operation = draft.step.operation.clone();
        let steps = self.steps();
        let face_frame = |reference: &TopoRef, hint: &PlaneFrame| {
            self.build_session().face_frame(reference, hint)
        };
        let built = std::cell::OnceCell::new();
        let snap = |pick: &SnapPick| {
            pick.snap(built.get_or_init(|| {
                self.project_view
                    .open_data_by_id::<modeling_module::ModelingModule>(self.doc.data_uuid)
                    .expect("the open document holds its modeling data")
                    .persistent
                    .build_session_with(
                        self.session(),
                        &modeling_workspace::inserts::ViewInputs::of_view(
                            &self.project_view,
                            self.doc.document_id,
                        ),
                    )
            }))
        };
        let body_of = |face: &TopoName| {
            let built = built.get_or_init(|| self.build_session());
            built.body_of_face(face).cloned()
        };
        field.read(
            &mut operation,
            &mut read,
            &ReadContext {
                steps: &steps,
                draft_id: draft.step.id,
                face_frame: &face_frame,
                snap: &snap,
                body_of: &body_of,
            },
        );
        self.doc.part.read_picks = Some(pick_snapshot(&read));
        if read != state {
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| *s = read);
        }
        if operation == draft.step.operation {
            return;
        }
        let first_pick = field != PickField::PatternDirection
            && field.summary(&draft.step.operation).is_none()
            && matches!(draft.origin, DraftOrigin::New { .. })
            && !self.doc.part.numbers_edited;
        if first_pick {
            self.size_to_first_pick(&mut operation);
        }
        self.edit_draft(|op| *op = operation);
        if first_pick {
            self.load_numbers();
        }
        self.advance_joint_field(field);
    }

    /// Scales a new draft's default size to what was picked first.
    fn size_to_first_pick(&self, operation: &mut ModelingOperation) {
        match operation {
            ModelingOperation::Extrude(e) => {
                let sketch = self.step(e.sketch_id).map(|s| s.operation);
                if let ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } =
                    &mut e.extent
                {
                    if !e.faces.is_empty() {
                        *depth = crate::part::draft::default_face_depth(&e.faces);
                    } else if let Some(ModelingOperation::Sketch(sketch)) = sketch {
                        *depth = crate::part::draft::default_depth(&sketch);
                    }
                }
            }
            ModelingOperation::Fillet(f) if self.part_session.last_sizes.fillet.is_none() => {
                if let FilletTarget::Edges(edges) = &f.target {
                    f.radius = crate::part::draft::default_radius(edges);
                }
            }
            ModelingOperation::Chamfer(c) if self.part_session.last_sizes.chamfer.is_none() => {
                let ChamferTarget::Edges(edges) = &c.target;
                c.distance = crate::part::draft::default_radius(edges);
            }
            ModelingOperation::Pattern(Pattern::Linear {
                source_steps,
                direction,
                count,
                spacing,
                ..
            }) => {
                let mut session = self.session().clone();
                if let Some(draft) = &mut session.draft {
                    draft.preview = false;
                }
                let built = self
                    .project_view
                    .open_data_by_id::<modeling_module::ModelingModule>(self.doc.data_uuid)
                    .expect("the open document holds its modeling data")
                    .persistent
                    .build_session_with(
                        &session,
                        &modeling_workspace::inserts::ViewInputs::of_view(
                            &self.project_view,
                            self.doc.document_id,
                        ),
                    );
                let body = built.body_of_steps(source_steps).unwrap_or(&built.shape);
                if let (Some(body), Some(feature)) =
                    (body.bounding_box(), built.steps_bounds(source_steps))
                {
                    let normal = source_steps
                        .first()
                        .and_then(|step| self.placement_normal(&built, *step));
                    (*direction, *spacing) = modeling_module::operation::pattern::fitted_linear(
                        body, feature, normal, *count,
                    );
                }
            }
            _ => {}
        }
    }

    /// Normal of the plane `step` was placed on, for steps placed on one.
    fn placement_normal(&self, built: &BuiltModel, step: Uuid) -> Option<[f64; 3]> {
        let frame_of = |frames: &[(Uuid, ResolvedFrame)], id: Uuid| {
            frames
                .iter()
                .find(|(f, _)| *f == id)
                .map(|(_, f)| f.normal.into())
        };
        match self.step(step)?.operation {
            ModelingOperation::Extrude(e) => frame_of(&built.sketch_frames, e.sketch_id),
            ModelingOperation::Hole(h) => match &h.plane {
                SketchPlane::World(plane) | SketchPlane::Offset { base: plane, .. } => {
                    Some(ResolvedFrame::world(*plane).normal.into())
                }
                SketchPlane::Datum(id) => frame_of(&built.datum_frames, *id),
                SketchPlane::Face {
                    reference,
                    frame_hint,
                } => built
                    .face_frame(reference, frame_hint)
                    .map(|f| f.normal.into()),
            },
            _ => None,
        }
    }
}
