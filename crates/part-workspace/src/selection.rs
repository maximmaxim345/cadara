//! Dialog inputs filled by picking in the viewport.

mod failed;
mod preselection;
mod read;

use crate::align::align_of;
use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::body::{Body, BodyId, PieceMark};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::{
    chamfer::ChamferTarget,
    coil::CoilProfile,
    datum::{DatumKind, DatumPlane},
    datum_point::DatumPoint,
    extrude::{Extrude, ExtrudeExtent, RegionSelection},
    fillet::FilletTarget,
    gear::{Gear, GearCenter},
    hole::Hole,
    move_face::{MoveFace, MoveFaceKind},
    pattern::{Axis, AxisRef, Pattern, PatternSource},
    point::PointRef,
    scale::{Scale, ScaleCenter},
    sketch::{Sketch, SketchPlane},
    split::{Split, SplitTool},
    sweep::{PathCurve, Sweep},
    thread_step::ThreadKind,
    ModelingOperation,
};
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::profile::{shown_profile, Profile, RegionLookup, RegionRef};
use modeling_module::session_data::StepDraft;
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::tool::{
    coil::{self, CoilInput},
    combine::{self, CombineInput},
    contour_flange,
    convert_to_sheet::{self, ConvertInput},
    datum::{self, DatumInput},
    draft::DraftInput,
    extrude::{self, ExtrudeInput},
    faces::{bring_faces, faces_of},
    fillet::FilletInput,
    flange,
    hole::{self, HoleInput},
    inputs::{self, in_held_order, StepInput},
    kind::{FirstPick, Only},
    loft::LoftInput,
    move_body::{self, MoveInput},
    move_face::{self, MoveFaceInput},
    pattern::{self, PatternInput},
    revolve::{self, RevolveInput},
    rib,
    scale::{self, ScaleInput},
    split::{self, SplitInput},
    sweep::{self, SweepInput},
    thread, StepTool,
};
use modeling_module::topo::name::{Fingerprint, SubshapeKind, TopoName, TopoRef};
use modeling_workspace::viewport::axis_pick::AxisCandidate;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, Picks, PointPick, SelectedPick, ShownAxis, SnapPick,
};
use preselection::clicked_face;
pub use preselection::{describe, Filled, Preselection};
use read::{
    centers_of, circle_center, curve_center, first_region, is_straight, picked_points, read_axis,
    read_bodies, read_center, read_centers, read_chain, read_datum, read_end_datum,
    read_face_plane, read_newest_pick, read_path, read_profiles, read_references, read_sections,
    regions_in, seed_centers, show_edges, show_path, tangent, unpick_pulled_sources, ReadContext,
};
pub use read::{chain_picks, seed_regions};
use std::borrow::Cow;
use std::collections::HashMap;
use uuid::Uuid;
use workspace::Read;

/// A step input picked in the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickField {
    Profiles,
    EndFace,
    Edges,
    /// The edges of a Fillet's further set with this id.
    SetEdges(Uuid),
    /// The faces a Shell opens, a Thread is cut into or another step takes.
    Faces,
    /// The axis of a Revolve or Coil, or the axis or direction of a Pattern or Move face.
    Axis,
    /// Where a Gear sits.
    Center,
    Centers,
    /// The edges a face hole's center keeps its distances to.
    References,
    /// The second line of a datum point where two cross.
    SecondAxis,
    /// The plane of a Datum, Mirror or Image, or the neutral plane of a Draft.
    Plane,
    /// The Second plane of a Midway datum or a datum axis.
    SecondPlane,
    /// The points of a datum through two or three.
    Points,
    /// The one point of a datum made of one.
    Point,
    /// The cylinder a Tangent datum touches.
    Cylinder,
    Features,
    Bodies,
    Path,
    GuideRail,
    Sections,
    Centerline,
    MoveBody,
    /// The body a Combine merges its tools into.
    Target,
    /// The bodies a Combine merges into its target.
    Tools,
    /// The plane or face a Split cuts with.
    Splitter,
    /// The point on the moved body an Align lays on its To.
    AlignFrom,
    /// Where an Align puts its From.
    AlignTo,
    /// The open curve of a Rib or Contour flange.
    Curve,
    /// The flat face a lid lies on, or one of its edges.
    Rim,
    /// The face of a hollow body that stays in place as it becomes a sheet.
    Face,
    /// The vertex a Scale keeps in place.
    Vertex,
}

impl PickField {
    /// The input of `operation` the field takes picks for, also the End face To face waits for.
    pub fn input(self, operation: &ModelingOperation) -> Option<StepInput> {
        let mut inputs = StepInput::of(operation, true).into_iter();
        inputs.find(|input| Self::of(*input) == self)
    }

    /// The input of `operation` the field takes a list of whole faces or edges for, with their kind.
    pub fn list_input(self, operation: &ModelingOperation) -> Option<(StepInput, SubshapeKind)> {
        let input = self.input(operation)?;
        Some((input, input.lists()?))
    }

    /// The field that takes the picks of `input`.
    pub const fn of(input: StepInput) -> Self {
        match input {
            StepInput::Extrude(ExtrudeInput::Profiles)
            | StepInput::Revolve(RevolveInput::Profiles)
            | StepInput::Sweep(SweepInput::Profiles)
            | StepInput::Coil(CoilInput::Profiles) => Self::Profiles,
            StepInput::Extrude(ExtrudeInput::EndFace) | StepInput::Hole(HoleInput::EndFace) => {
                Self::EndFace
            }
            StepInput::Fillet(FilletInput::Edges)
            | StepInput::Chamfer(Only)
            | StepInput::Flange(Only)
            | StepInput::ConvertToSheet(ConvertInput::Edges) => Self::Edges,
            StepInput::Fillet(FilletInput::SetEdges(id)) => Self::SetEdges(id),
            StepInput::Hole(HoleInput::Centers) => Self::Centers,
            StepInput::Hole(HoleInput::References) => Self::References,
            StepInput::Datum(DatumInput::Plane)
            | StepInput::Pattern(PatternInput::Plane)
            | StepInput::Draft(DraftInput::Neutral)
            | StepInput::ReferenceImage(Only) => Self::Plane,
            StepInput::Revolve(RevolveInput::Axis)
            | StepInput::Datum(DatumInput::Axis)
            | StepInput::Pattern(PatternInput::Direction | PatternInput::Axis)
            | StepInput::Coil(CoilInput::Axis)
            | StepInput::MoveFace(MoveFaceInput::Axis) => Self::Axis,
            StepInput::Datum(DatumInput::SecondAxis)
            | StepInput::Pattern(PatternInput::SecondDirection) => Self::SecondAxis,
            StepInput::Datum(DatumInput::SecondPlane) => Self::SecondPlane,
            StepInput::Datum(DatumInput::Points) => Self::Points,
            StepInput::Datum(DatumInput::Point) => Self::Point,
            StepInput::Datum(DatumInput::Cylinder) => Self::Cylinder,
            StepInput::Shell(Only)
            | StepInput::Draft(DraftInput::Faces)
            | StepInput::Thread(Only)
            | StepInput::Thicken(Only)
            | StepInput::OffsetFace(Only)
            | StepInput::MoveFace(MoveFaceInput::Faces)
            | StepInput::DeleteFace(Only) => Self::Faces,
            StepInput::Pattern(PatternInput::Features) => Self::Features,
            StepInput::Pattern(PatternInput::Bodies)
            | StepInput::Scale(ScaleInput::Bodies)
            | StepInput::Split(SplitInput::Bodies) => Self::Bodies,
            StepInput::Sweep(SweepInput::Path) => Self::Path,
            StepInput::Sweep(SweepInput::GuideRail) => Self::GuideRail,
            StepInput::Loft(LoftInput::Sections) => Self::Sections,
            StepInput::Loft(LoftInput::Centerline) => Self::Centerline,
            StepInput::Combine(CombineInput::Target) => Self::Target,
            StepInput::Combine(CombineInput::Tools) => Self::Tools,
            StepInput::Move(MoveInput::Body) => Self::MoveBody,
            StepInput::Move(MoveInput::From) => Self::AlignFrom,
            StepInput::Move(MoveInput::To) => Self::AlignTo,
            StepInput::Scale(ScaleInput::Vertex) => Self::Vertex,
            StepInput::Split(SplitInput::Splitter) => Self::Splitter,
            StepInput::Rib(Only) | StepInput::ContourFlange(Only) => Self::Curve,
            StepInput::Gear(Only) => Self::Center,
            StepInput::Lid(Only) => Self::Rim,
            StepInput::ConvertToSheet(ConvertInput::Face) => Self::Face,
        }
    }

    const fn mode(self, operation: &ModelingOperation) -> PickMode {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                PickMode::Profiles
            }
            Self::Profiles => PickMode::Regions,
            Self::Sections => PickMode::Sections,
            Self::EndFace => PickMode::FacesOrDatums,
            Self::Faces
            | Self::Features
            | Self::Bodies
            | Self::MoveBody
            | Self::Target
            | Self::Tools
            | Self::Cylinder
            | Self::Face => PickMode::Faces,
            Self::Plane | Self::SecondPlane => PickMode::Plane,
            Self::Splitter => PickMode::PlanesOrFaces,
            Self::Vertex => PickMode::Corners,
            Self::Edges | Self::SetEdges(_) | Self::References => PickMode::Edges,
            Self::Axis | Self::SecondAxis => PickMode::Axis,
            Self::Path => PickMode::CurvesAndEdges,
            Self::GuideRail | Self::Centerline | Self::Curve => PickMode::Curves,
            Self::Center => PickMode::Center,
            Self::Centers => PickMode::Points,
            Self::AlignFrom => PickMode::PartSnaps { planes: false },
            Self::AlignTo => PickMode::PartSnaps { planes: true },
            Self::Points | Self::Point => PickMode::ExactPoints,
            Self::Rim => PickMode::Rim,
        }
    }

    /// Picks on model topology need the model without the draft's own changes.
    pub const fn picks_model(self) -> bool {
        !matches!(
            self,
            Self::Profiles | Self::GuideRail | Self::Sections | Self::Centerline | Self::Curve
        )
    }

    /// Whether picking into the field turns the preview off. Fields of a datum, the faces of a thread and fields picking whole features, bodies, edges, a path or hole centers keep it.
    pub const fn hides_preview(self, operation: &ModelingOperation) -> bool {
        // The pieces a previewed Split shows can't be the bodies it splits.
        if matches!(operation, ModelingOperation::Split(_)) {
            return true;
        }
        !matches!(operation, ModelingOperation::Datum(_))
            && !matches!(
                (self, operation),
                (Self::Faces, ModelingOperation::Thread(_))
            )
            && self.picks_model()
            && !matches!(
                self,
                Self::Features
                    | Self::Bodies
                    | Self::Edges
                    | Self::SetEdges(_)
                    | Self::Path
                    | Self::References
                    | Self::Centers
            )
    }

    /// Whether the field picks planes, like the Plane and Second plane fields.
    pub(crate) const fn mode_is_plane(self) -> bool {
        matches!(self, Self::Plane | Self::SecondPlane | Self::Splitter)
    }

    /// Whether the field picks axes, like the Axis and Second line fields.
    pub(crate) const fn mode_is_axis(self) -> bool {
        matches!(self, Self::Axis | Self::SecondAxis)
    }

    /// Whether the field picks points of the model, like the Points and Point fields.
    pub(crate) const fn mode_is_points(self) -> bool {
        matches!(self, Self::Points | Self::Point)
    }

    /// Whether one pick fills the field and ends picking into it.
    pub(crate) const fn takes_one(self) -> bool {
        matches!(
            self,
            Self::EndFace
                | Self::MoveBody
                | Self::Target
                | Self::Rim
                | Self::Splitter
                | Self::AlignFrom
                | Self::AlignTo
                | Self::Point
                | Self::Cylinder
                | Self::Face
                | Self::Vertex
                | Self::Center
        )
    }

    /// Whether the field holds a list of picks, which it keeps when the model changes under it.
    pub(crate) const fn holds_list(self) -> bool {
        !self.takes_one()
            && !matches!(
                self,
                Self::Plane
                    | Self::SecondPlane
                    | Self::Axis
                    | Self::SecondAxis
                    | Self::Points
                    | Self::Curve
            )
    }

    /// Whether the field picks snaps of the part, like From and To of an Align.
    pub(crate) const fn picks_snaps(self) -> bool {
        matches!(self, Self::AlignFrom | Self::AlignTo)
    }

    /// Whether the field takes a datum by its Design tree row.
    pub(crate) const fn takes_plane_row(self) -> bool {
        self.mode_is_plane() || matches!(self, Self::EndFace | Self::AlignTo)
    }

    /// Whether the field picks whole bodies, by a face or their Parts row.
    pub(crate) const fn picks_bodies(self) -> bool {
        matches!(
            self,
            Self::Bodies | Self::MoveBody | Self::Target | Self::Tools
        )
    }

    /// The bodies the field holds in `operation`.
    fn bodies(self, operation: &ModelingOperation) -> &[BodyId] {
        let mut fields = operation.body_fields().into_iter();
        fields
            .find(|(_, missing)| Self::failed(missing, operation) == Some(self))
            .map_or(&[], |(bodies, _)| bodies)
    }

    pub const fn label(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Plane => match operation {
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Midway { .. } | DatumKind::Axis(_),
                    ..
                }) => "First plane",
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Point(_),
                    ..
                }) => "Plane",
                ModelingOperation::Datum(_) => "Base plane",
                ModelingOperation::Pattern(_) => "Mirror plane",
                ModelingOperation::Draft(_) => "Neutral plane",
                _ => "Plane",
            },
            Self::SecondPlane => "Second plane",
            Self::Profiles => "Profiles",
            Self::EndFace => "End face",
            Self::Edges | Self::SetEdges(_) => "Edges",
            Self::Faces
                if matches!(
                    operation,
                    ModelingOperation::Draft(_)
                        | ModelingOperation::DeleteFace(_)
                        | ModelingOperation::OffsetFace(_)
                        | ModelingOperation::MoveFace(_)
                        | ModelingOperation::Thicken(_)
                        | ModelingOperation::Thread(_)
                ) =>
            {
                "Faces"
            }
            Self::Faces => "Leave open",
            Self::Axis
                if matches!(
                    operation,
                    ModelingOperation::Pattern(Pattern::Linear { .. })
                        | ModelingOperation::MoveFace(MoveFace {
                            kind: MoveFaceKind::Along,
                            ..
                        })
                ) =>
            {
                "Direction"
            }
            Self::Axis if takes_two_lines(operation) => "First line",
            Self::Axis if through_line(operation) => "Line",
            Self::Axis => "Axis",
            Self::Center => "Center",
            Self::SecondAxis if matches!(operation, ModelingOperation::Pattern(_)) => "Direction 2",
            Self::SecondAxis => "Second line",
            Self::Points => "Points",
            Self::Point => "Point",
            Self::Cylinder => "Cylinder",
            Self::Centers => "Centers",
            Self::References => "From edges",
            Self::Features => "Steps",
            Self::Bodies => "Bodies",
            Self::Path => "Path",
            Self::GuideRail => "Guide rail",
            Self::Sections => "Sections",
            Self::Centerline => "Centerline",
            Self::MoveBody => "Body",
            Self::Target => "Body to keep",
            Self::Tools => "Other bodies",
            Self::Splitter => "Split with",
            Self::AlignFrom => "From",
            Self::AlignTo => "To",
            Self::Curve => "Curve",
            Self::Rim => "Rim",
            Self::Face => "Face",
            Self::Vertex => "Vertex",
        }
    }

    pub const fn placeholder(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                "Pick regions or flat faces"
            }
            Self::Profiles => "Pick regions",
            Self::EndFace | Self::Splitter => "Pick a face or plane",
            Self::Vertex => "Pick a vertex",
            Self::Plane | Self::SecondPlane => PLANE_PLACEHOLDER,
            Self::Features => "Pick faces the steps made",
            Self::Bodies | Self::Tools => "Pick faces or body rows",
            Self::Path => "Pick a sketch curve or edge",
            Self::GuideRail | Self::Curve => "Pick a sketch curve",
            Self::Sections => "Pick a region or point per sketch",
            Self::Centerline => "Optional, pick a sketch curve",
            Self::Edges | Self::SetEdges(_) => "Pick edges",
            Self::Faces if matches!(operation, ModelingOperation::Thread(_)) => "Pick round faces",
            Self::Faces => "Pick faces",
            Self::Axis | Self::SecondAxis => "Pick a line, edge or face",
            Self::Points if makes_axis(operation) => "Pick two points",
            Self::Points => "Pick three points",
            Self::Point => "Pick a point",
            Self::Cylinder => "Pick a round face",
            Self::Center => "Pick a face, round edge or point",
            Self::Centers => "Pick a face or sketch points",
            Self::References => "Optional, pick straight edges",
            Self::MoveBody => "Pick a face",
            Self::Target => "Pick a face or body row",
            Self::Rim => "Pick a flat rim",
            Self::Face => "Pick a flat face",
            Self::AlignFrom => "Pick a face or round edge",
            Self::AlignTo => "Pick a face, edge or plane",
        }
    }

    /// The sentence asking for this field's picks.
    pub fn hint(self, operation: &ModelingOperation) -> Cow<'static, str> {
        let input = self.input(operation);
        input.map_or_default(|input| input.hint(operation))
    }

    /// The field a new draft of this operation starts picking into.
    pub const fn first(operation: &ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Extrude(_)
            | ModelingOperation::Revolve(_)
            | ModelingOperation::Sweep(Sweep { round: None, .. }) => Some(Self::Profiles),
            ModelingOperation::Sweep(_) => Some(Self::Path),
            ModelingOperation::Loft(_) => Some(Self::Sections),
            ModelingOperation::Pattern(p) => Some(match p.source() {
                PatternSource::Features(_) => Self::Features,
                PatternSource::Bodies { .. } => Self::Bodies,
            }),
            ModelingOperation::Hole(_) => Some(Self::Centers),
            ModelingOperation::Fillet(_)
            | ModelingOperation::Chamfer(_)
            | ModelingOperation::Flange(_) => Some(Self::Edges),
            ModelingOperation::Shell(_)
            | ModelingOperation::Draft(_)
            | ModelingOperation::DeleteFace(_)
            | ModelingOperation::OffsetFace(_)
            | ModelingOperation::MoveFace(_)
            | ModelingOperation::Thicken(_)
            | ModelingOperation::Thread(_) => Some(Self::Faces),
            ModelingOperation::Lid(_) => Some(Self::Rim),
            ModelingOperation::Move(_) => Some(Self::MoveBody),
            ModelingOperation::Combine(_) => Some(Self::Target),
            ModelingOperation::Rib(_) | ModelingOperation::ContourFlange(_) => Some(Self::Curve),
            ModelingOperation::ConvertToSheet(_) => Some(Self::Face),
            ModelingOperation::Split(_) | ModelingOperation::Scale(_) => Some(Self::Bodies),
            ModelingOperation::Sketch(_)
            | ModelingOperation::Datum(_)
            | ModelingOperation::ReferenceImage(_)
            | ModelingOperation::Import(_)
            | ModelingOperation::Coil(_)
            | ModelingOperation::Gear(_) => None,
        }
    }

    /// The pick fields the dialog of `operation` shows, in dialog order.
    pub fn fields(operation: &ModelingOperation) -> Vec<Self> {
        let inputs = StepInput::of(operation, false).into_iter();
        inputs.map(Self::of).collect()
    }

    /// The field a dialog opens picking into: the first empty required one, else
    /// the first when it picks regions, sketch curves or edges, which keep the preview.
    pub fn opening(operation: &ModelingOperation) -> Option<Self> {
        // From also gives an Align its body.
        if align_of(operation).is_some() && Self::AlignFrom.summary(operation).is_none() {
            return Some(Self::AlignFrom);
        }
        let fields = Self::fields(operation);
        let empty = fields.iter().find(|f| f.waits(operation));
        empty.copied().or_else(|| {
            Self::first(operation)
                .filter(|f| !f.picks_model())
                .or_else(|| fields.contains(&Self::Edges).then_some(Self::Edges))
        })
    }

    /// Whether the step builds with the field empty.
    pub const fn optional(self) -> bool {
        matches!(self, Self::References | Self::Centerline)
    }

    /// Whether the step can't build before the field takes a pick.
    pub fn waits(self, operation: &ModelingOperation) -> bool {
        let short = matches!((self, operation), (Self::Points, ModelingOperation::Datum(d))
            if d.kind.points().len() < d.kind.points_needed());
        !self.optional() && (short || self.summary(operation).is_none())
    }

    /// What the field holds, `None` when nothing is picked.
    #[allow(clippy::too_many_lines)]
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
            (Self::Profiles, ModelingOperation::Coil(c)) => c
                .profile
                .as_ref()
                .and_then(|profile| profile_summary(&profile.regions)),
            (Self::Path, ModelingOperation::Sweep(s)) => {
                let edges = (s.along.iter())
                    .filter(|c| matches!(c, PathCurve::Edge { .. }))
                    .count();
                let counts = [
                    count(s.path_len() - edges, "curve", "curves"),
                    count(edges, "edge", "edges"),
                ];
                let counts: Vec<String> = counts.into_iter().flatten().collect();
                (!counts.is_empty()).then(|| counts.join(" and "))
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => s
                .guide
                .as_ref()
                .and_then(|g| count(g.rail.curves.len(), "curve", "curves")),
            (Self::Centerline, ModelingOperation::Loft(l)) => {
                count(l.centerline.curves.len(), "curve", "curves")
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                let regions = count(l.region_count(), "sketch", "sketches");
                let points = count(l.sections.len() - l.region_count(), "point", "points");
                match (regions, points) {
                    (Some(regions), Some(points)) => Some(format!("{regions} and {points}")),
                    (regions, points) => regions.or(points),
                }
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                count(p.source_steps().len(), "step", "steps")
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => match p.source() {
                PatternSource::Bodies { bodies, .. } => count(bodies.len(), "body", "bodies"),
                PatternSource::Features(_) => None,
            },
            (Self::Axis | Self::SecondAxis, operation) => {
                axis_in(self, operation).map(|axis| axis_summary(&axis.reference))
            }
            (Self::Center, ModelingOperation::Gear(g)) => Some(
                match g.center {
                    GearCenter::Origin => "Origin",
                    GearCenter::Face(_) => "1 face",
                    GearCenter::Edge(_) => "1 edge",
                    GearCenter::Point { .. } => "1 point",
                }
                .into(),
            ),
            (Self::Centers, ModelingOperation::Hole(h)) => match &h.points {
                Some(points) => count(points.points.len(), "point", "points"),
                None if h.on_cylinder().is_some() => Some("1 point on a round face".into()),
                None if h.followed().is_some() => Some("Center of a round edge".into()),
                None if h.centers.len() == 1 && matches!(h.plane, SketchPlane::Face { .. }) => {
                    Some("1 point on a face".into())
                }
                None => count(h.centers.len(), "point", "points"),
            },
            (Self::References, ModelingOperation::Hole(h)) => {
                count(h.references.len(), "edge", "edges")
            }
            (Self::Plane, operation) => plane_of(operation).map(plane_summary),
            (Self::SecondPlane, operation) => second_plane_of(operation).map(plane_summary),
            (Self::Points, ModelingOperation::Datum(d)) => {
                match (d.kind.points().len(), d.kind.points_needed()) {
                    (0, _) => None,
                    (n, needed) if n >= needed => Some(format!("{n} points")),
                    (n, needed) => Some(format!("{n} of {needed} points")),
                }
            }
            (Self::Point, ModelingOperation::Datum(d)) => {
                count(d.kind.points().len(), "point", "points")
            }
            (
                Self::Cylinder,
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Tangent { face, .. },
                    ..
                }),
            ) => face.as_ref().map(|_| "1 face".into()),
            (
                Self::EndFace,
                ModelingOperation::Extrude(Extrude { extent, .. })
                | ModelingOperation::Hole(Hole { extent, .. }),
            ) => match extent {
                ExtrudeExtent::UpToFace(_) => Some("1 face".into()),
                ExtrudeExtent::UpToDatum(_) => Some("Datum plane".into()),
                _ => None,
            },
            (Self::Edges, ModelingOperation::Fillet(f)) => match &f.target {
                FilletTarget::WholeBody => Some("Whole body".into()),
                FilletTarget::Face(_) => Some("Edges of 1 face".into()),
                FilletTarget::Edges(edges) => count(edges.len(), "edge", "edges"),
            },
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                count(f.set(id)?.edges.len(), "edge", "edges")
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                count(edges.len(), "edge", "edges")
            }
            (Self::Edges, ModelingOperation::Flange(f)) => count(f.edges.len(), "edge", "edges"),
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                c.face.as_ref().map(|_| "1 face".into())
            }
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => {
                count(c.bends.len(), "edge", "edges")
            }
            (Self::Faces, ModelingOperation::Shell(s)) => count(s.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Draft(d)) => count(d.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::DeleteFace(d)) => {
                count(d.faces.len(), "face", "faces")
            }
            (Self::Faces, ModelingOperation::OffsetFace(o)) => {
                count(o.faces.len(), "face", "faces")
            }
            (Self::Faces, ModelingOperation::MoveFace(m)) => count(m.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Thicken(t)) => count(t.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Thread(t)) => {
                count(t.faces.len(), "round face", "round faces")
            }
            (Self::Rim, ModelingOperation::Lid(l)) => l.rim.as_ref().map(|_| "1 rim".into()),
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                m.body.as_ref().map(|_| "1 body".into())
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                c.target.as_ref().map(|_| "1 body".into())
            }
            (Self::Tools, ModelingOperation::Combine(c)) => count(c.tools.len(), "body", "bodies"),
            (Self::Bodies, ModelingOperation::Split(s)) => count(s.bodies.len(), "body", "bodies"),
            (Self::Splitter, ModelingOperation::Split(s)) => {
                split_plane_of(s).as_ref().map(plane_summary)
            }
            (Self::Bodies, ModelingOperation::Scale(s)) => count(s.bodies.len(), "body", "bodies"),
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                matches!(s.center, ScaleCenter::Vertex(Some(_))).then(|| "1 vertex".into())
            }
            (Self::AlignFrom | Self::AlignTo, operation) => {
                align_of(operation).and_then(|align| crate::align::summary(self, align))
            }
            (Self::Curve, ModelingOperation::Rib(r)) => {
                count(r.curve.curves.len(), "curve", "curves")
            }
            (Self::Curve, ModelingOperation::ContourFlange(f)) => {
                count(f.curve.curves.len(), "curve", "curves")
            }
            _ => None,
        }
    }

    /// Empties the field.
    pub fn clear(self, operation: &mut ModelingOperation) {
        if let Some(input) = self.input(operation) {
            input.clear(operation);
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
        marks: &[PieceMark],
        state: &mut ModelingViewportState,
        steps: &[Step],
        inputs: &dyn ProjectInputs,
        built: &dyn Fn() -> &'a BuiltModel,
    ) {
        if let (Self::Edges, ModelingOperation::ConvertToSheet(c)) = (self, operation) {
            show_edges(state, &c.bends);
            return;
        }
        if let Some((input, kind)) = self.list_input(operation) {
            let held = input.held(operation).iter();
            state.view.selected.extend(held.map(|r| to_pick(r, kind)));
            return;
        }
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                state
                    .view
                    .selected
                    .extend(e.faces.iter().map(|r| to_pick(r, SubshapeKind::Face)));
                if let RegionSelection::Regions(list) = &e.regions {
                    state.view.picked_regions =
                        seed_regions(state, e.sketch_id, list, steps, inputs);
                }
            }
            (
                Self::EndFace,
                ModelingOperation::Extrude(Extrude { extent, .. })
                | ModelingOperation::Hole(Hole { extent, .. }),
            ) => match extent {
                ExtrudeExtent::UpToFace(face) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                ExtrudeExtent::UpToDatum(id) => state.view.selected_datums = vec![*id],
                _ => {}
            },
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                let face = c.face.iter().map(|r| to_pick(r, SubshapeKind::Face));
                state.view.selected.extend(face);
            }
            (Self::Rim, ModelingOperation::Lid(l)) => {
                let picks = l.rim.iter().map(|rim| to_pick(rim, rim.name.kind));
                state.view.selected.extend(picks);
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                if let RegionSelection::Regions(list) = &r.regions {
                    state.view.picked_regions =
                        seed_regions(state, r.sketch_id, list, steps, inputs);
                }
            }
            (Self::Axis | Self::SecondAxis, operation) => {
                match axis_in(self, operation).map(|axis| &axis.reference) {
                    Some(AxisRef::SketchLine { sketch, entity }) => {
                        state.view.picked_curves = vec![(*sketch, *entity)];
                    }
                    Some(AxisRef::Edge(edge)) => {
                        state
                            .view
                            .selected
                            .insert(to_pick(edge, SubshapeKind::Edge));
                    }
                    Some(AxisRef::Face(face)) => {
                        state
                            .view
                            .selected
                            .insert(to_pick(face, SubshapeKind::Face));
                    }
                    Some(AxisRef::World(_) | AxisRef::Datum(_) | AxisRef::DatumAxis(_)) | None => {}
                }
            }
            (Self::Points | Self::Point, ModelingOperation::Datum(d)) => {
                state.view.picked_points = d.kind.points().iter().map(PointPick::of).collect();
            }
            (
                Self::Cylinder,
                ModelingOperation::Datum(DatumPlane {
                    kind:
                        DatumKind::Tangent {
                            face: Some(face), ..
                        },
                    ..
                }),
            ) => {
                state
                    .view
                    .selected
                    .insert(to_pick(face, SubshapeKind::Face));
            }
            (Self::Plane | Self::SecondPlane, operation) => match plane_in(self, operation) {
                Some(SketchPlane::Face { reference, .. }) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(reference, SubshapeKind::Face));
                }
                Some(SketchPlane::World(plane)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::World(*plane));
                }
                Some(SketchPlane::Datum(id)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::Datum(*id));
                }
                Some(SketchPlane::Offset { .. }) | None => {}
            },
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                if let RegionSelection::Regions(list) = &s.regions {
                    state.view.picked_regions =
                        seed_regions(state, s.profile_sketch, list, steps, inputs);
                }
            }
            (Self::Profiles, ModelingOperation::Coil(c)) => {
                if let Some(CoilProfile {
                    sketch_id,
                    regions: RegionSelection::Regions(list),
                }) = &c.profile
                {
                    state.view.picked_regions =
                        seed_regions(state, *sketch_id, list, steps, inputs);
                }
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                show_path(&s.path_curves(), state);
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &s.guide {
                    state.view.picked_curves = chain_picks(&guide.rail);
                }
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => {
                state.view.picked_curves = chain_picks(&l.centerline);
            }
            (Self::Curve, ModelingOperation::Rib(r)) => {
                state.view.picked_curves = chain_picks(&r.curve);
            }
            (Self::Curve, ModelingOperation::ContourFlange(f)) => {
                state.view.picked_curves = chain_picks(&f.curve);
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                state.view.picked_regions = l
                    .sections
                    .iter()
                    .filter(|id| l.point_of(**id).is_none())
                    .filter_map(|id| Some((*id, first_region(steps, *id, inputs)?)))
                    .collect();
                state.view.picked_points = l
                    .points
                    .iter()
                    .filter(|p| {
                        sketch_of(steps, p.sketch)
                            .is_some_and(|s| s.points.iter().any(|(id, _)| *id == p.point))
                    })
                    .map(|p| PointPick::Sketch {
                        sketch: p.sketch,
                        point: p.point,
                    })
                    .collect();
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                let built = built();
                state
                    .view
                    .selected
                    .extend(p.source_steps().iter().filter_map(|step| {
                        Some(to_pick(&built.face_of_step(*step)?, SubshapeKind::Face))
                    }));
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                if let PatternSource::Bodies { bodies, .. } = p.source() {
                    let built = built();
                    state.view.selected.extend(
                        bodies
                            .iter()
                            .flat_map(|id| built.picked_body_faces(id, marks))
                            .map(|face| to_pick(&face, SubshapeKind::Face)),
                    );
                }
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                let built = built();
                state.view.selected.extend(
                    c.target
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (Self::Tools, ModelingOperation::Combine(c)) => {
                let built = built();
                state.view.selected.extend(
                    c.tools
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (
                Self::Bodies,
                ModelingOperation::Split(Split { bodies, .. })
                | ModelingOperation::Scale(Scale { bodies, .. }),
            ) => {
                let built = built();
                state.view.selected.extend(
                    bodies
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                if let ScaleCenter::Vertex(Some(vertex)) = &s.center {
                    state.view.picked_snaps =
                        SnapPick::of_vertex(vertex, built()).into_iter().collect();
                }
            }
            (Self::Splitter, ModelingOperation::Split(s)) => match &s.tool {
                Some(SplitTool::Face(face)) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                Some(SplitTool::World(plane)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::World(*plane));
                }
                Some(SplitTool::Datum(id)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::Datum(*id));
                }
                None => {}
            },
            (Self::Center, ModelingOperation::Gear(g)) => match &g.center {
                GearCenter::Origin => {}
                GearCenter::Face(face) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                GearCenter::Edge(edge) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(edge, SubshapeKind::Edge));
                }
                GearCenter::Point { sketch, point } => {
                    state.view.picked_points = vec![PointPick::Sketch {
                        sketch: *sketch,
                        point: *point,
                    }];
                }
            },
            (Self::Centers, ModelingOperation::Hole(h)) => {
                state.view.picked_points = seed_centers(h, steps, built);
            }
            (Self::References, ModelingOperation::Hole(h)) => {
                state.view.selected.extend(
                    h.references
                        .iter()
                        .map(|r| to_pick(&r.edge, SubshapeKind::Edge)),
                );
            }
            (Self::AlignFrom | Self::AlignTo, operation) => {
                if let Some(align) = align_of(operation) {
                    crate::align::seed(self, align, state, built());
                }
            }
            _ => {}
        }
    }

    /// Keeps the picks a click into the field could make. Faces stand for their
    /// edges in an edge field, the selected body row for its faces in a body field
    /// and the selected Design tree rows for their faces `row_faces` in the Features field.
    #[allow(clippy::too_many_lines)]
    fn admit(
        self,
        operation: &ModelingOperation,
        picks: &mut ModelingViewportState,
        body: Option<&BodyId>,
        row_faces: &[TopoRef],
        context: &ReadContext,
        boundary_edges: &dyn Fn(&[Fingerprint]) -> Vec<Vec<TopoRef>>,
    ) {
        let mode = self.mode(operation);
        let by_face = !matches!(operation, ModelingOperation::ConvertToSheet(_));
        if mode == PickMode::Edges && self != Self::References && by_face {
            let faces: Vec<_> = picks
                .view
                .selected
                .iter()
                .filter(|p| p.kind == SubshapeKind::Face)
                .map(|p| p.fingerprint)
                .collect();
            if !faces.is_empty() {
                let picked = &picks.view.selected;
                let mut edges = Picks::default();
                let mut around = boundary_edges(&faces).into_iter();
                for pick in picked.iter() {
                    if pick.kind != SubshapeKind::Face {
                        edges.insert(pick.clone());
                        continue;
                    }
                    for edge in around.next().unwrap_or_default() {
                        let same = |p: &&SelectedPick| p.fingerprint == edge.fingerprint;
                        if edges.iter().any(|e| same(&e)) {
                            continue;
                        }
                        // An edge also picked by itself stays that pick.
                        let own = picked.iter().filter(same).cloned();
                        edges.extend(own);
                        if !edges.iter().any(|e| same(&e)) {
                            edges.insert(to_pick(&edge, SubshapeKind::Edge));
                        }
                    }
                }
                picks.view.selected = edges.into();
            }
        }
        // A circular edge stands for its center on the flat face it bounds.
        if self == Self::Centers {
            let centers: Vec<PointPick> = picks
                .view
                .selected
                .iter()
                .filter(|p| p.kind == SubshapeKind::Edge)
                .filter_map(|p| (context.circle_center)(&p.reference(), None))
                .collect();
            for center in centers {
                // Both rims of a hole stand for the same sketch point.
                if !picks.view.picked_points.contains(&center) {
                    picks.view.picked_points.push(center);
                }
            }
        }
        // A circle of a sketch stands for its center.
        if matches!(self, Self::Center | Self::Centers) {
            let sketch_centers: Vec<PointPick> = picks
                .view
                .picked_curves
                .iter()
                .filter_map(|&(sketch, curve)| {
                    let point = curve_center(context, sketch, curve)?;
                    Some(PointPick::Sketch { sketch, point })
                })
                .collect();
            picks.view.picked_points.extend(sketch_centers);
            // A face stands for the spot it was clicked at.
            if picks.view.picked_points.is_empty() {
                let spot = clicked_face(&picks.view);
                picks.view.picked_points.extend(spot);
            }
        }
        // The faces selected for an Align are its From and To.
        if self == Self::MoveBody && align_of(operation).is_some() {
            picks.view.selected = Shared::default();
        }
        if mode == PickMode::ExactPoints {
            let centers = centers_of(&picks.view, context);
            picks.view.picked_points.retain(|p| p.reference().is_some());
            picks
                .view
                .picked_points
                .extend(centers.iter().map(PointPick::of));
        }
        // A line beside a circle is the line, the circle's center the point.
        if self == Self::Axis && through_line(operation) {
            let selected = &picks.view.selected;
            let straight = selected.iter().any(|p| is_straight(p, context));
            if straight || !picks.view.picked_curves.is_empty() {
                picks.view.selected.retain(|p| is_straight(p, context));
            }
        }
        if let (true, Some(body)) = (self.picks_bodies(), body) {
            picks.view.selected.extend(
                (context.body_faces)(body)
                    .iter()
                    .map(|face| to_pick(face, SubshapeKind::Face)),
            );
        }
        if self == Self::Features {
            let faces = row_faces.iter();
            picks
                .view
                .selected
                .extend(faces.map(|face| to_pick(face, SubshapeKind::Face)));
        }
        picks.view.selected.retain(|p| match mode {
            PickMode::Edges | PickMode::CurvesAndEdges => p.kind == SubshapeKind::Edge,
            PickMode::Faces | PickMode::FacesOrDatums | PickMode::PlanesOrFaces => {
                p.kind == SubshapeKind::Face
            }
            PickMode::Axis | PickMode::PartSnaps { .. } => {
                matches!(p.kind, SubshapeKind::Edge | SubshapeKind::Face)
            }
            PickMode::Rim => p.kind == SubshapeKind::Edge || p.planar,
            PickMode::Profiles | PickMode::Plane => p.kind == SubshapeKind::Face && p.planar,
            PickMode::Center => match p.kind {
                SubshapeKind::Face => p.planar,
                SubshapeKind::Edge => (context.is_round)(&p.reference()),
                SubshapeKind::Vertex => false,
            },
            _ => false,
        });
        if !matches!(
            mode,
            PickMode::Plane
                | PickMode::PlanesOrFaces
                | PickMode::Axis
                | PickMode::FacesOrDatums
                | PickMode::PartSnaps { planes: true }
        ) {
            picks.view.selected_datums.clear();
        }
        if !matches!(
            mode,
            PickMode::Regions | PickMode::Sections | PickMode::Profiles
        ) {
            picks.view.picked_regions.clear();
        }
        // Profiles take the selected regions over the faces they lie on.
        if mode == PickMode::Profiles && !picks.view.picked_regions.is_empty() {
            picks.view.selected = Shared::default();
        }
        if !matches!(
            mode,
            PickMode::Curves | PickMode::CurvesAndEdges | PickMode::Axis
        ) {
            picks.view.picked_curves.clear();
        }
        if !matches!(
            mode,
            PickMode::Points | PickMode::ExactPoints | PickMode::Sections | PickMode::Center
        ) {
            picks.view.picked_points.clear();
        }
        if !matches!(
            mode,
            PickMode::Snaps | PickMode::PartSnaps { .. } | PickMode::Corners
        ) {
            picks.view.picked_snaps.clear();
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
        let refs = |state: &ModelingViewportState, kind, current: &[TopoRef]| -> Vec<TopoRef> {
            let picked = state.view.selected.iter().filter(|p| p.kind == kind);
            in_held_order(picked.map(SelectedPick::reference).collect(), current)
        };
        if matches!(operation, ModelingOperation::Thread(_)) {
            state.view.selected.retain(|p| (context.round)(p));
        }
        if let Some((input, kind)) = self.list_input(operation) {
            input.take(operation, refs(state, kind, input.held(operation)));
            return;
        }
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                unpick_pulled_sources(state, context.draft_id);
                state
                    .view
                    .selected
                    .retain(|p| p.kind == SubshapeKind::Face && p.planar);
                // The kind picked last replaces the other.
                if e.faces.is_empty() {
                    if !state.view.selected.is_empty() {
                        state.view.picked_regions.clear();
                    }
                } else if !state.view.picked_regions.is_empty() {
                    state.view.selected = Shared::default();
                }
                if state.view.selected.is_empty() {
                    let (sketch_id, regions) =
                        read_profiles(state, e.sketch_id, &e.regions, context);
                    extrude::take_regions(e, sketch_id, regions);
                } else {
                    let faces = refs(state, SubshapeKind::Face, &e.faces);
                    extrude::take_faces(e, faces);
                }
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                let (sketch_id, regions) = read_profiles(state, r.sketch_id, &r.regions, context);
                revolve::take_regions(r, sketch_id, regions);
            }
            (Self::Axis | Self::SecondAxis, operation) => {
                read_axis(self, operation, state, context);
            }
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                let (sketch_id, regions) =
                    read_profiles(state, s.profile_sketch, &s.regions, context);
                sweep::take_regions(s, sketch_id, regions);
            }
            (Self::Profiles, ModelingOperation::Coil(c)) => {
                let (sketch_id, held) = c.profile.clone().map_or_else(
                    || (Uuid::nil(), RegionSelection::Regions(vec![])),
                    |p| (p.sketch_id, p.regions),
                );
                let (sketch_id, regions) = read_profiles(state, sketch_id, &held, context);
                coil::take_regions(c, sketch_id, regions);
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                read_path(s, state, context);
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &s.guide {
                    let mut rail = guide.rail.clone();
                    let curves = (&mut rail.sketch, &mut rail.curves);
                    read_chain(curves, tangent(s.chain), state, steps);
                    sweep::take_rail(s, rail);
                }
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => read_chain(
                (&mut l.centerline.sketch, &mut l.centerline.curves),
                tangent(true),
                state,
                steps,
            ),
            (Self::Curve, ModelingOperation::Rib(r)) => read_chain(
                (&mut r.curve.sketch, &mut r.curve.curves),
                Some(Sketch::drawn_chain),
                state,
                steps,
            ),
            (Self::Curve, ModelingOperation::ContourFlange(f)) => read_chain(
                (&mut f.curve.sketch, &mut f.curve.curves),
                Some(Sketch::drawn_chain),
                state,
                steps,
            ),
            (Self::Sections, ModelingOperation::Loft(l)) => read_sections(l, state),
            (Self::Features, ModelingOperation::Pattern(p)) => {
                state
                    .view
                    .selected
                    .retain(|pick| pick.name.step != context.draft_id);
                let mut features: Vec<Uuid> = Vec::new();
                for pick in state.view.selected.iter() {
                    if !features.contains(&pick.name.step) {
                        features.push(pick.name.step);
                    }
                }
                pattern::take_features(p, features);
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                let PatternSource::Bodies { bodies, .. } = p.source_mut() else {
                    return;
                };
                read_bodies(bodies, state, context);
            }
            (
                Self::Bodies,
                ModelingOperation::Split(Split { bodies, .. })
                | ModelingOperation::Scale(Scale { bodies, .. }),
            ) => read_bodies(bodies, state, context),
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                let Some(corner) = state.view.picked_snaps.pop() else {
                    return;
                };
                if let Some(vertex) = (context.vertex_of)(&corner) {
                    scale::take_vertex(s, vertex);
                }
                state.view.picked_snaps = vec![corner];
            }
            (Self::Splitter, ModelingOperation::Split(s)) => {
                if let Some(plane) = read_datum(state) {
                    split::take_plane(s, plane);
                    return;
                }
                let current = match &s.tool {
                    Some(SplitTool::Face(face)) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    s.tool = Some(SplitTool::Face(Box::new(pick.reference())));
                }
            }
            (Self::Center, ModelingOperation::Gear(g)) => read_center(g, state),
            (Self::Centers, ModelingOperation::Hole(h)) => read_centers(h, state, context),
            (Self::References, ModelingOperation::Hole(h)) => read_references(h, state, context),
            (Self::Plane | Self::SecondPlane, operation) => {
                let current = plane_in(self, operation).cloned().unwrap_or_default();
                if let Some(picked) = read_datum(state).or_else(|| read_face_plane(state, &current))
                {
                    put_plane(self, operation, picked, context.model);
                }
            }
            (Self::Points | Self::Point, ModelingOperation::Datum(d)) => {
                datum::take_points(d, &picked_points(state), context.model);
                state.view.picked_points = d.kind.points().iter().map(PointPick::of).collect();
            }
            (Self::Cylinder, ModelingOperation::Datum(d)) => {
                state
                    .view
                    .selected
                    .retain(|p| datum::is_cylinder(context.model, &p.reference()));
                let current = match &d.kind {
                    DatumKind::Tangent { face, .. } => face.as_ref().map(|face| face.name.clone()),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current.as_ref()) {
                    datum::take_cylinder(d, pick.reference());
                }
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if let Some(datum) = read_end_datum(state, &e.extent) {
                    extrude::end_on_datum(e, datum);
                    return;
                }
                let current = match &e.extent {
                    ExtrudeExtent::UpToFace(face) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    extrude::end_on_face(e, pick.reference());
                    state.view.selected_datums.clear();
                }
            }
            (Self::EndFace, ModelingOperation::Hole(h)) => {
                if let Some(datum) = read_end_datum(state, &h.extent) {
                    hole::end_on_datum(h, datum);
                    return;
                }
                let current = match &h.extent {
                    ExtrudeExtent::UpToFace(face) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    hole::end_on_face(h, pick.reference());
                    state.view.selected_datums.clear();
                }
            }
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                let current = c.face.as_ref().map(|face| &face.name);
                if let Some(pick) = read_newest_pick(state, current) {
                    convert_to_sheet::take_face(c, pick.reference());
                }
            }
            (Self::Rim, ModelingOperation::Lid(l)) => {
                let current = l.rim.as_ref().map(|rim| &rim.name);
                if let Some(pick) = read_newest_pick(state, current) {
                    l.rim = Some(pick.reference());
                }
            }
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                // A pick on another body than the current one replaces it.
                let current = m.body.as_ref().and_then(|id| context.body_now(id));
                let picked: Vec<_> = state
                    .view
                    .selected
                    .iter()
                    .filter_map(|p| Some((p.clone(), (context.body_of)(&p.name)?)))
                    .collect();
                let Some((pick, body)) = picked
                    .iter()
                    .find(|(_, body)| current.as_ref() != Some(&body.id))
                    .or_else(|| picked.first())
                    .cloned()
                else {
                    return;
                };
                state.view.selected.retain(|p| *p == pick);
                move_body::take_body(m, &body);
            }
            (Self::AlignFrom, ModelingOperation::Move(m)) => {
                crate::align::read_from(m, state, context.model);
            }
            (Self::AlignTo, ModelingOperation::Move(m)) => {
                crate::align::read_to(m, state, context.model);
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                // A pick on another body than the current one replaces it.
                let current = c.target.as_ref().and_then(|id| context.body_now(id));
                let picked: Vec<Body> = state
                    .view
                    .selected
                    .iter()
                    .filter_map(|p| (context.body_of)(&p.name))
                    .collect();
                let Some(body) = picked
                    .iter()
                    .find(|body| current.as_ref() != Some(&body.id))
                    .or_else(|| picked.first())
                else {
                    return;
                };
                state.view.selected = (context.body_faces)(&body.id)
                    .iter()
                    .map(|face| to_pick(face, SubshapeKind::Face))
                    .collect();
                combine::take_target(c, body.id.clone(), context.model);
            }
            (Self::Tools, ModelingOperation::Combine(c)) => {
                if let Some(target) = &c.target {
                    let faces = (context.body_faces)(target);
                    state
                        .view
                        .selected
                        .retain(|p| faces.iter().all(|face| face.name != p.name));
                }
                read_bodies(&mut c.tools, state, context);
            }
            _ => {}
        }
    }
}

/// Whether a pick into `field` sets the direction of a linear pattern.
pub const fn sets_direction(field: PickField, operation: &ModelingOperation) -> bool {
    matches!(
        (field, operation),
        (
            PickField::Axis | PickField::SecondAxis,
            ModelingOperation::Pattern(Pattern::Linear { .. })
        )
    )
}

/// Whether `operation` is a datum made of a line, which its Axis field takes, and not turned about one.
const fn through_line(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::LineAndPoint { .. } | DatumKind::Axis(_) | DatumKind::Point(_),
            ..
        })
    )
}

const fn makes_axis(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::Axis(_),
            ..
        })
    )
}

const fn takes_two_lines(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::Point(DatumPoint::Lines { .. }),
            ..
        })
    )
}

/// What the plane field of the dialogs shows while empty, the sketch's included.
pub const PLANE_PLACEHOLDER: &str = "Pick a plane or flat face";

pub const fn plane_of(operation: &ModelingOperation) -> Option<&SketchPlane> {
    match operation {
        ModelingOperation::Datum(d) => Some(&d.base),
        ModelingOperation::Pattern(Pattern::Mirror { plane, .. }) => Some(plane),
        ModelingOperation::ReferenceImage(i) => Some(&i.plane),
        ModelingOperation::Draft(d) => d.neutral.as_ref(),
        ModelingOperation::Pattern(Pattern::Linear { .. } | Pattern::Circular { .. })
        | ModelingOperation::Sketch(_)
        | ModelingOperation::Extrude(_)
        | ModelingOperation::Fillet(_)
        | ModelingOperation::Chamfer(_)
        | ModelingOperation::Hole(_)
        | ModelingOperation::Shell(_)
        | ModelingOperation::Revolve(_)
        | ModelingOperation::Sweep(_)
        | ModelingOperation::Loft(_)
        | ModelingOperation::Move(_)
        | ModelingOperation::Import(_)
        | ModelingOperation::Combine(_)
        | ModelingOperation::Coil(_)
        | ModelingOperation::Split(_)
        | ModelingOperation::Gear(_)
        | ModelingOperation::Rib(_)
        | ModelingOperation::DeleteFace(_)
        | ModelingOperation::OffsetFace(_)
        | ModelingOperation::MoveFace(_)
        | ModelingOperation::Thicken(_)
        | ModelingOperation::Lid(_)
        | ModelingOperation::ContourFlange(_)
        | ModelingOperation::Flange(_)
        | ModelingOperation::ConvertToSheet(_)
        | ModelingOperation::Scale(_)
        | ModelingOperation::Thread(_) => None,
    }
}

/// The plane of a datum's Second plane field.
pub const fn second_plane_of(operation: &ModelingOperation) -> Option<&SketchPlane> {
    match operation {
        ModelingOperation::Datum(datum) => datum.kind.second_plane(),
        _ => None,
    }
}

/// What `split` cuts with as the plane or face of a plane field.
pub fn split_plane_of(split: &Split) -> Option<SketchPlane> {
    Some(match split.tool.as_ref()? {
        SplitTool::World(plane) => SketchPlane::World(*plane),
        SplitTool::Datum(id) => SketchPlane::Datum(*id),
        SplitTool::Face(face) => SketchPlane::on_face((**face).clone()),
    })
}

/// The plane `field` holds, for the Plane and Second plane fields.
pub const fn plane_in(field: PickField, operation: &ModelingOperation) -> Option<&SketchPlane> {
    match field {
        PickField::SecondPlane => second_plane_of(operation),
        _ => plane_of(operation),
    }
}

/// Puts `plane` into the Plane or Second plane `field` of `operation`.
fn put_plane(
    field: PickField,
    operation: &mut ModelingOperation,
    plane: SketchPlane,
    model: &BuiltModel,
) {
    if let Some(input) = field.input(operation) {
        input.take_plane(operation, plane, model);
    }
}

/// Keeps a Datum `operation` facing or running its way after its picks changed from those of
/// `before`, a draft of the step `saved`.
fn settle_datum(
    operation: &mut ModelingOperation,
    before: &ModelingOperation,
    saved: Option<&Step>,
    model: &BuiltModel,
) {
    let saved = saved.and_then(|step| match &step.operation {
        ModelingOperation::Datum(saved) => Some(saved),
        _ => None,
    });
    if let (ModelingOperation::Datum(now), ModelingOperation::Datum(before)) = (operation, before) {
        datum::settle(now, before, saved, model);
    }
}

fn plane_summary(plane: &SketchPlane) -> String {
    match plane {
        SketchPlane::World(plane) => format!("{plane:?} plane"),
        SketchPlane::Offset { base, .. } => plane_summary(base),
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
        AxisRef::DatumAxis(_) => "Datum axis".into(),
        AxisRef::Face(_) => "1 face".into(),
    }
}

pub const fn axis_of(operation: &ModelingOperation) -> Option<&Axis> {
    match operation {
        ModelingOperation::Revolve(r) => r.axis.as_ref(),
        ModelingOperation::Coil(c) => c.axis.as_ref(),
        ModelingOperation::Datum(datum) => datum.kind.line(),
        ModelingOperation::MoveFace(m) => m.axis.as_ref(),
        ModelingOperation::Pattern(
            Pattern::Linear {
                direction: axis, ..
            }
            | Pattern::Circular { axis, .. },
        ) => Some(axis),
        ModelingOperation::Pattern(Pattern::Mirror { .. })
        | ModelingOperation::Sketch(_)
        | ModelingOperation::Extrude(_)
        | ModelingOperation::Fillet(_)
        | ModelingOperation::Chamfer(_)
        | ModelingOperation::Hole(_)
        | ModelingOperation::Shell(_)
        | ModelingOperation::Sweep(_)
        | ModelingOperation::Loft(_)
        | ModelingOperation::Move(_)
        | ModelingOperation::ReferenceImage(_)
        | ModelingOperation::Import(_)
        | ModelingOperation::Combine(_)
        | ModelingOperation::Split(_)
        | ModelingOperation::Gear(_)
        | ModelingOperation::Rib(_)
        | ModelingOperation::Draft(_)
        | ModelingOperation::DeleteFace(_)
        | ModelingOperation::OffsetFace(_)
        | ModelingOperation::Thicken(_)
        | ModelingOperation::Lid(_)
        | ModelingOperation::ContourFlange(_)
        | ModelingOperation::Flange(_)
        | ModelingOperation::ConvertToSheet(_)
        | ModelingOperation::Scale(_)
        | ModelingOperation::Thread(_) => None,
    }
}

/// The axis `field` holds, for the Axis and Second line fields.
pub const fn axis_in(field: PickField, operation: &ModelingOperation) -> Option<&Axis> {
    match (field, operation) {
        (PickField::SecondAxis, ModelingOperation::Datum(datum)) => datum.kind.second_line(),
        (PickField::SecondAxis, ModelingOperation::Pattern(pattern)) => match pattern.second() {
            Some(second) => Some(&second.direction),
            None => None,
        },
        (PickField::SecondAxis, _) => None,
        _ => axis_of(operation),
    }
}

/// Puts `reference` into the Axis or Second line `field` of `operation`, with Flip off when the axis changes.
fn put_axis(
    field: PickField,
    operation: &mut ModelingOperation,
    reference: AxisRef,
    model: &BuiltModel,
) {
    if let Some(input) = field.input(operation) {
        input.take_axis(operation, reference, model);
    }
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

/// The curves a picked curve takes with it in a walked sketch, given the stored one.
type Chaining = fn(&Sketch, &Sketch, Uuid) -> Vec<Uuid>;

pub fn sketch_of(steps: &[Step], id: Uuid) -> Option<&Sketch> {
    steps.iter().find_map(|s| match &s.operation {
        ModelingOperation::Sketch(sketch) if s.id == id => Some(sketch),
        _ => None,
    })
}

/// The field that takes clicks once a hole sits on a face, as nothing else does then.
pub fn edges_next(hole: &Hole) -> Option<PickField> {
    hole::awaits_references(hole).then_some(PickField::References)
}

/// The lines from what holds a hole on a face to its center, in the world: from the reference
/// edges of one on a flat face, from the end of its cylinder for one on a round face.
fn hole_guides(hole: &Hole, model: &BuiltModel, steps: &[Step]) -> Vec<[glam::Vec3; 2]> {
    if let Some(placed) = hole.on_cylinder() {
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let world = |p: [f64; 3]| glam::Vec3::from_array(p.map(|v| v as f32));
        return model
            .cylinder_seat(placed)
            .map(|seat| [world(seat.end_point().into()), world(seat.point().into())])
            .into_iter()
            .collect();
    }
    let (
        SketchPlane::Face {
            reference,
            frame_hint,
        },
        Some(placed),
    ) = (&hole.plane, hole.centers.first())
    else {
        return Vec::new();
    };
    let Some(frame) = model.face_frame(reference, frame_hint) else {
        return Vec::new();
    };
    let Some(lines) = hole
        .references
        .iter()
        .map(|r| model.hole_edge(&r.edge, &frame).ok())
        .collect::<Option<Vec<_>>>()
    else {
        return Vec::new();
    };
    let center = model.hole_center(hole, &frame, steps).unwrap_or(*placed);
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let world = |p| {
        let p = frame.lift(p);
        glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
    };
    lines
        .iter()
        .map(|line| [world(line.foot(center)), world(center)])
        .collect()
}

pub fn to_pick(reference: &TopoRef, kind: SubshapeKind) -> SelectedPick {
    SelectedPick {
        name: reference.name.clone(),
        kind,
        fingerprint: reference.fingerprint,
        planar: true,
        adjacency: reference.adjacency.clone(),
        thread: None,
    }
}

/// The picks of a viewport state, compared to skip unchanged reads.
pub type PickSnapshot = (
    Vec<SelectedPick>,
    Vec<(Uuid, RegionRef)>,
    Vec<(Uuid, Uuid)>,
    Vec<PointPick>,
    Vec<SnapPick>,
    Vec<Uuid>,
);

pub fn pick_snapshot(state: &ModelingViewportState) -> PickSnapshot {
    (
        state.view.selected.iter().cloned().collect(),
        state.view.picked_regions.clone(),
        state.view.picked_curves.clone(),
        state.view.picked_points.clone(),
        state.view.picked_snaps.clone(),
        state.view.selected_datums.clone(),
    )
}

/// Ends every selection in the view.
pub fn clear_picks(state: &mut ModelingViewportState) {
    state.view.selected = Shared::default();
    state.view.selected_datums.clear();
    state.inbox.held_plane = None;
    state.view.plane_hover = None;
    state.view.axis_hover = None;
    state.view.selected_sketch = None;
    state.view.picked_regions.clear();
    state.view.picked_curves.clear();
    state.view.picked_points.clear();
    state.view.picked_snaps.clear();
    state.view.hovered_snap = None;
    state.view.hovered_snap_pick = None;
    state.view.snap_candidates.clear();
}

impl PartWorkspace {
    /// Sends viewport picks to `field` of the open draft.
    pub(crate) fn activate_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        self.active_field = Some(field);
        self.number_target =
            crate::fillet_sets::radius_beside(&draft.item.operation, field).or(self.number_target);
        self.picks_again = false;
        self.dialog.batch.end();
        let preview =
            !field.hides_preview(&draft.item.operation) && !Self::preview_held(&cx.read());
        if draft.preview != preview {
            Self::commit_session(cx, SessionChange::SetDraftPreview(preview));
        }
        // The previewed step may have consumed what the field holds, like a Combine its tools.
        self.seed_on_land = draft.preview && !preview;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = field.mode(&draft.item.operation);
                s.inbox.thread_faces = field == PickField::Features;
                s.inbox.single_edges = field == PickField::References;
                s.inbox.picks_pieces = matches!(field, PickField::Edges | PickField::SetEdges(_));
                clear_picks(s);
            });
        if !self.seed_on_land {
            self.show_picks(&cx.read(), field, &draft.item);
        }
        self.unshown_picks.clear();
        self.picks_shown_in = None;
        // Only picks made after activation change the field.
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Shows what `field` of the drafted `step` holds as the picks of the model they lie on.
    pub(crate) fn show_picks(&self, cx: &ViewCx<'_>, field: PickField, step: &Step) {
        let steps = Self::steps(cx);
        let model = self.model_picked_on(cx, field);
        let built = || &*model;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                clear_picks(s);
                field.seed(
                    &step.operation,
                    &step.piece_marks,
                    s,
                    &steps,
                    &**cx.view,
                    &built,
                );
            });
    }

    /// Fills the pick fields of the new step `id` from `preselection`, reading
    /// against the model in view. A `typed` Datum keeps its type.
    pub(crate) fn preselect(
        cx: &ViewCx<'_>,
        preselection: &Preselection,
        operation: &mut ModelingOperation,
        id: Uuid,
        typed: bool,
    ) -> Filled {
        let before = operation.clone();
        let filled = Self::fill_fields(cx, preselection, operation, id, typed);
        settle_datum(operation, &before, None, &Self::model_in_view(cx));
        filled
    }

    fn fill_fields(
        cx: &ViewCx<'_>,
        preselection: &Preselection,
        operation: &mut ModelingOperation,
        id: Uuid,
        typed: bool,
    ) -> Filled {
        if preselection.no_picks() && preselection.body().is_none() && preselection.rows.is_empty()
        {
            return Filled::default();
        }
        let model = Self::model_in_view(cx);
        let threaded = matches!(operation, ModelingOperation::Pattern(_))
            .then(|| preselection.with_threads(&model));
        let preselection = threaded.as_ref().unwrap_or(preselection);
        // A sketch or a suppressed step makes nothing to copy and has no face.
        let row_faces: Vec<TopoRef> = (preselection.rows.iter())
            .filter_map(|step| model.face_of_step(*step))
            .collect();
        let steps = Self::steps(cx);
        let is_round = |edge: &TopoRef| {
            model
                .names
                .resolve_single(edge)
                .and_then(|shape| shape.as_edge()?.circle_axis())
                .is_some()
        };
        let circle_center =
            |edge: &TopoRef, face: Option<&TopoRef>| circle_center(&model, &steps, edge, face);
        let round = |pick: &SelectedPick| {
            pick.kind == SubshapeKind::Face
                && !pick.planar
                && model.round_wall(&pick.reference()).is_some()
        };
        let body_of = |face: &TopoName| model.body_of_face(face).cloned();
        let body_faces = |body: &BodyId| model.body_faces(body);
        let vertex_of = |corner: &SnapPick| corner.vertex(&model);
        let gives_axis =
            |reference: &AxisRef| model.axis_line(&Axis::picked(reference.clone())).is_some();
        let edge_chain = |edge: &TopoRef| {
            model.names.resolve_single(edge)?;
            Some(model.edge_chain(edge))
        };
        let holds_edge = |edge: &TopoRef| model.holds_edge(edge);
        let mut filled = preselection.fill(
            operation,
            typed,
            &ReadContext {
                steps: &steps,
                sketches: &model.sketches,
                inputs: &**cx.view,
                draft_id: id,
                model: &model,
                gives_axis: &gives_axis,
                is_round: &is_round,
                circle_center: &circle_center,
                round: &round,
                body_of: &body_of,
                body_faces: &body_faces,
                rounding: Self::rounding(cx),
                edge_chain: &edge_chain,
                holds_edge: &holds_edge,
                vertex_of: &vertex_of,
            },
            &|faces| model.face_boundary_edges(faces),
            &row_faces,
        );
        if matches!(
            operation,
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_)
        ) {
            filled.faces = preselection.faces_of_edges(operation, &model);
        }
        filled
    }

    /// Whether a timeline click on `step` picks it into the Features field.
    pub(crate) fn picks_feature_row(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        self.active_field == Some(PickField::Features)
            && Self::draft(cx).is_some_and(|d| d.item.id != step.id)
            && !matches!(
                step.operation,
                ModelingOperation::Sketch(_)
                    | ModelingOperation::Datum(_)
                    | ModelingOperation::ReferenceImage(_)
            )
    }

    /// Toggles `step` in the Features field as if one of its faces was picked.
    pub(crate) fn pick_feature_row(&mut self, cx: &mut Cx<'_>, step: Uuid) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.view.selected.iter().any(|p| p.name.step == step) {
                    s.view.selected.retain(|p| p.name.step != step);
                } else if let Some(face) = s.outbox.step_faces.iter().find(|f| f.name.step == step)
                {
                    s.view.selected.insert(face.clone());
                }
            });
        self.sync_field(cx);
    }

    /// Toggles `body` in the active body field as if one of its faces was clicked.
    pub(crate) fn pick_body_row(&mut self, cx: &mut Cx<'_>, body: &BodyId) {
        let Some(model) = Self::shown_model(&cx.read()) else {
            return;
        };
        let faces = model.body_faces(body);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let of_body = |p: &SelectedPick| faces.iter().any(|f| f.name == p.name);
                if s.view.selected.iter().any(of_body) {
                    s.view.selected.retain(|p| !of_body(p));
                } else {
                    s.view
                        .selected
                        .extend(faces.iter().map(|f| to_pick(f, SubshapeKind::Face)));
                }
            });
        self.sync_field(cx);
    }

    /// The model the edges of the drafted Fillet, Chamfer or Hole are picked on, `None` until it lands.
    pub(crate) fn edges_picked_on(&self, cx: &ViewCx<'_>) -> Option<std::sync::Arc<BuiltModel>> {
        if Self::draft(cx).is_some_and(|d| d.preview) {
            return self
                .cache
                .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx));
        }
        Self::shown_model(cx)
    }

    /// Drops the picks of faces, edges, sketch curves, regions and bodies the model they were
    /// picked on no longer holds. Those of a field with a list stay until the view draws the
    /// model, see [`Self::reshow_held_picks`].
    pub(crate) fn drop_vanished_picks(&mut self, cx: &ViewCx<'_>) {
        let Some(shown) = self.shown_ready(cx) else {
            return;
        };
        let model = shown.model();
        self.recheck_picks = self.cache.building(cx.data);
        let listed =
            self.active_field.is_some_and(PickField::holds_list) && Self::draft(cx).is_some();
        let sketch = |id: Uuid| {
            model
                .sketches
                .iter()
                .find(|(s, _)| *s == id)
                .map(|(_, s)| s)
        };
        let steps: Vec<Uuid> = Self::steps(cx).iter().map(|s| s.id).collect();
        let picks_snaps = self.active_field.is_some_and(PickField::picks_snaps);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if picks_snaps {
                    s.view
                        .picked_snaps
                        .retain(|p| !model.names.resolve_or_twins(&p.pick.name).is_empty());
                }
                if !listed {
                    s.view
                        .selected
                        .retain(|p| !model.names.resolve_or_twins(&p.name).is_empty());
                    let mut profiles: HashMap<Uuid, Option<Profile>> = HashMap::new();
                    for (id, _) in &s.view.picked_regions {
                        (profiles.entry(*id)).or_insert_with(|| {
                            sketch(*id).and_then(|s| shown_profile(*id, s, &**cx.view))
                        });
                    }
                    let mut lookups: HashMap<Uuid, RegionLookup> = (profiles.iter())
                        .filter_map(|(id, p)| {
                            Some((*id, RegionLookup::new(p.as_ref()?, sketch(*id)?)))
                        })
                        .collect();
                    s.view.picked_regions.retain(|(id, region)| {
                        let found = |lookup: &mut RegionLookup| {
                            (lookup.pick(region)).is_some_and(|picked| !picked.regions.is_empty())
                        };
                        sketch(*id).is_some() && lookups.get_mut(id).is_none_or(found)
                    });
                    s.view.picked_curves.retain(|(id, curve)| {
                        sketch(*id)
                            .is_some_and(|sketch| sketch.entities.iter().any(|(e, _)| e == curve))
                    });
                }
                s.view.selected_sketch = s
                    .view
                    .selected_sketch
                    .filter(|sketch| steps.contains(sketch));
            });
        if self
            .body_selected
            .as_ref()
            .is_some_and(|body| model.bodies.iter().all(|b| b.id != *body))
        {
            self.body_selected = None;
        }
    }

    /// Accepts the pieces projected edges cut the region into that the new step picked by itself,
    /// once the model holds its sketch as walked. A pick the user changed stays.
    pub(crate) fn settle_only_region(&mut self, cx: &mut Cx<'_>) {
        let Some((step, region)) = self.only_region.clone() else {
            return;
        };
        if Self::draft(&cx.read()).is_none_or(|draft| {
            draft.item.id != step || !matches!(draft.origin, DraftOrigin::New(_))
        }) {
            return;
        }
        let Some(shown) = self.shown_ready(&cx.read()) else {
            return;
        };
        let sketch_id = region.key.sketch;
        let model = std::sync::Arc::clone(shown.model());
        let walked = model.sketches.iter().find(|(id, _)| *id == sketch_id);
        let Some((_, walked)) = walked.filter(|_| !self.cache.building(cx.data)) else {
            return;
        };
        self.only_region = None;
        // Picks made since the last refresh belong to the draft before its region settles.
        self.sync_field(cx);
        let writes = StepTool::settle_only_region(&region, walked, &**cx.view);
        if writes.is_empty() {
            return;
        }
        Self::commit_writes(cx, writes);
        let mut operation = Self::draft(&cx.read()).map(|draft| draft.item.operation.clone());
        let regions = operation.as_mut().and_then(ModelingOperation::regions_mut);
        let (Some(PickField::Profiles), Some(RegionSelection::Regions(regions))) =
            (self.active_field, regions)
        else {
            return;
        };
        if regions.iter().any(|r| r.key.sketch != sketch_id) {
            return;
        }
        let shown = shown_profile(sketch_id, walked, &**cx.view).map(|profile| (walked, profile));
        let picks = regions_in(shown, sketch_id, regions);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.picked_regions = picks;
            });
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Seeds the active field from the model without the draft's preview once it landed, unless a pick came first.
    pub(crate) fn seed_landed_field(&mut self, cx: &ViewCx<'_>) {
        let Some(shown) = self.shown_ready(cx) else {
            return;
        };
        let model = std::sync::Arc::clone(shown.model());
        if model.preview.is_some() {
            return;
        }
        self.seed_on_land = false;
        let (Some(field), Some(draft)) = (self.active_field, Self::draft(cx).cloned()) else {
            return;
        };
        let steps = Self::steps(cx);
        let model = match field {
            PickField::Centers => self.model_picked_on(cx, field),
            _ => model,
        };
        let built = || &*model;
        let read = self.read_picks.clone();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if read.as_ref() == Some(&pick_snapshot(s)) {
                    field.seed(
                        &draft.item.operation,
                        &draft.item.piece_marks,
                        s,
                        &steps,
                        &**cx.view,
                        &built,
                    );
                }
            });
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Stops picking into the draft, keeping what is picked.
    pub(crate) fn deactivate_field(&mut self, cx: &mut Cx<'_>) {
        self.active_field = None;
        self.picks_again = false;
        self.seed_on_land = false;
        self.dialog.batch.end();
        self.read_picks = None;
        if !Self::preview_held(&cx.read()) && Self::draft(&cx.read()).is_some_and(|d| !d.preview) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Off;
                s.inbox.thread_faces = false;
                s.inbox.single_edges = false;
                clear_picks(s);
            });
    }

    pub(crate) fn preview_held(cx: &ViewCx<'_>) -> bool {
        cx.shared.preview_guards.is_held(cx.path, cx.data)
    }

    /// Where the model cache finds the overrides of the part edited in place, `None` in its own tab.
    pub(crate) fn placed(cx: &ViewCx<'_>) -> Option<model_cache::Placed> {
        cx.in_place.map(|in_place| model_cache::Placed {
            host: in_place.host,
            instance: in_place.instance,
        })
    }

    /// The model as the view shows it once built, with the overrides of its instance in place.
    pub(crate) fn shown_ready(&self, cx: &ViewCx<'_>) -> Option<model_cache::Shown> {
        Self::placed(cx).map_or_else(
            || self.cache.shown_ready(cx.view, cx.data),
            |placed| self.cache.placed_ready(cx.view, cx.data, placed),
        )
    }

    /// The model the viewport drew last.
    pub(crate) fn shown_model(
        cx: &ViewCx<'_>,
    ) -> Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.model.as_ref().map(|m| std::sync::Arc::clone(&m.0)))
    }

    /// The model the view shows, which picks name, else an empty one before the first draw.
    pub(crate) fn model_in_view(cx: &ViewCx<'_>) -> std::sync::Arc<BuiltModel> {
        Self::shown_model(cx).unwrap_or_else(|| {
            std::sync::Arc::new(modeling_module::persistent_data::PersistentData::default().build())
        })
    }

    /// `reference`, just picked in the view, holding its later repair to where it lies.
    pub(crate) fn place_pick(&self, cx: &ViewCx<'_>, reference: &TopoRef) -> Option<TopoRef> {
        (self.model_before_draft(cx))
            .and_then(|model| model.placing()(reference))
            .or_else(|| Self::model_in_view(cx).placing()(reference))
    }

    /// Has the picks of `operation` that `before` lacks, just made in the view, hold their later
    /// repair to where they lie.
    pub(crate) fn place_new_picks(
        &self,
        cx: &ViewCx<'_>,
        operation: &mut ModelingOperation,
        before: Option<&ModelingOperation>,
    ) {
        // A field that keeps the preview on picks on the body before the draft.
        let base = self.model_before_draft(cx);
        let shown = Self::model_in_view(cx);
        let (on_base, on_shown) = (base.as_ref().map(|m| m.placing()), shown.placing());
        operation.place_new_picks(before, |r| {
            let on_base = on_base.as_ref().and_then(|place| place(r));
            on_base.or_else(|| on_shown(r))
        });
    }

    /// The model the picks of `field` lie on: before the draft for a hole's placement, whose own
    /// cut may take the edges it is placed on away, and for the bodies of a Scale, whose marks hold
    /// where they lie before it, else the one in view.
    pub(crate) fn model_picked_on(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
    ) -> std::sync::Arc<BuiltModel> {
        let changed_in_view = || {
            Self::draft(cx).is_some_and(|d| match d.item.operation {
                // The thread in the view has cut up the wall its field holds.
                ModelingOperation::Thread(_) => true,
                ModelingOperation::Scale(_) => field.picks_bodies(),
                ModelingOperation::Sketch(_)
                | ModelingOperation::Extrude(_)
                | ModelingOperation::Fillet(_)
                | ModelingOperation::Chamfer(_)
                | ModelingOperation::Datum(_)
                | ModelingOperation::Hole(_)
                | ModelingOperation::Shell(_)
                | ModelingOperation::Revolve(_)
                | ModelingOperation::Sweep(_)
                | ModelingOperation::Loft(_)
                | ModelingOperation::Pattern(_)
                | ModelingOperation::Move(_)
                | ModelingOperation::ReferenceImage(_)
                | ModelingOperation::Import(_)
                | ModelingOperation::Combine(_)
                | ModelingOperation::Coil(_)
                | ModelingOperation::Split(_)
                | ModelingOperation::Gear(_)
                | ModelingOperation::Rib(_)
                | ModelingOperation::Draft(_)
                | ModelingOperation::DeleteFace(_)
                | ModelingOperation::OffsetFace(_)
                | ModelingOperation::MoveFace(_)
                | ModelingOperation::Thicken(_)
                | ModelingOperation::Lid(_)
                | ModelingOperation::ContourFlange(_)
                | ModelingOperation::Flange(_)
                | ModelingOperation::ConvertToSheet(_) => false,
            })
        };
        let before = (matches!(field, PickField::Centers | PickField::References)
            || changed_in_view())
        .then(|| self.model_before_draft(cx))
        .flatten();
        before.unwrap_or_else(|| Self::model_in_view(cx))
    }

    /// The model before the open draft, once it is built.
    fn model_before_draft(&self, cx: &ViewCx<'_>) -> Option<std::sync::Arc<BuiltModel>> {
        self.cache
            .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx))
    }

    /// Ends the preview hold of the open draft and drops its notice, `true` when it had one.
    pub(crate) fn end_preview_hold(cx: &mut Cx<'_>) -> bool {
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        if !cx
            .shared
            .preview_guards
            .release(folder, cx.data, shown.as_ref())
        {
            return false;
        }
        let notice = Self::session(&cx.read()).draft_notice.clone();
        let kept = workspace_kit::ui::recovery::notice_without_hold(notice.as_deref());
        if kept != notice {
            Self::commit_session(cx, SessionChange::NoteDraft(kept));
        }
        true
    }

    /// Guards the preview of the shown draft until a build of it is drawn.
    pub(crate) fn arm_preview_guard(cx: &mut Cx<'_>) {
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        // A background tab's draft cannot change, so its cached preview build stays safe.
        if shown.as_ref().is_some_and(|m| m.preview.is_some()) {
            return;
        }
        cx.shared
            .preview_guards
            .arm(folder, cx.data, shown.as_ref());
    }

    /// Drops the guard of the shown draft as it leaves the screen, keeping a hold.
    pub(crate) fn disarm_preview_guard(cx: &mut Cx<'_>) {
        cx.shared.preview_guards.disarm(cx.path, cx.data);
    }

    /// Ends the guard of the shown draft once the viewport drew a build of it.
    pub(crate) fn sync_preview_guard(cx: &mut Cx<'_>) {
        // A build missing attachments still to arrive did not run the draft on its real input.
        if cx.loading {
            return;
        }
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        let draft_open = Self::draft(&cx.read()).is_some();
        cx.shared
            .preview_guards
            .drawn(folder, cx.data, shown.as_ref(), draft_open);
    }

    /// Returns the viewport to plain model selection after a dialog closes.
    pub(crate) fn release_fields(&mut self, cx: &ViewCx<'_>) {
        self.active_field = None;
        self.read_picks = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Normal;
                s.inbox.thread_faces = false;
                s.inbox.single_edges = false;
                s.inbox.picks_pieces = false;
                clear_picks(s);
            });
    }

    /// Puts `plane` into the draft's Plane or Second plane `field`, ending picking into it like the sketch plane picker.
    /// A Draft that has its faces then also stops picking them, so its preview shows.
    pub(crate) fn set_plane_field(
        &mut self,
        cx: &mut Cx<'_>,
        field: PickField,
        plane: SketchPlane,
    ) {
        let model = Self::model_in_view(&cx.read());
        let saved = Self::saved_step(&cx.read());
        self.edit_draft(cx, |op| {
            let before = op.clone();
            put_plane(field, op, plane, &model);
            settle_datum(op, &before, saved.as_ref(), &model);
        });
        let filled = self.active_field == Some(PickField::Faces)
            && Self::draft(&cx.read())
                .is_some_and(|d| PickField::opening(&d.item.operation).is_none());
        if self.active_field == Some(field) || filled {
            self.deactivate_field(cx);
        }
    }

    /// The step the open draft edits as last accepted, `None` for a new one.
    pub(crate) fn saved_step(cx: &ViewCx<'_>) -> Option<Step> {
        let id = Self::draft(cx)?.item.id;
        Self::steps(cx).into_iter().find(|step| step.id == id)
    }

    /// Settles `operation`, the draft's with other picks, by the draft and the step it edits.
    fn settle_draft(cx: &ViewCx<'_>, operation: &mut ModelingOperation, model: &BuiltModel) {
        let Some(draft) = Self::draft(cx) else {
            return;
        };
        let saved = Self::saved_step(cx);
        settle_datum(operation, &draft.item.operation, saved.as_ref(), model);
    }

    /// Puts `reference` into the draft's Axis or Second line `field`, ending picking into it like the Plane field.
    pub(crate) fn set_axis_field(&mut self, cx: &mut Cx<'_>, field: PickField, reference: AxisRef) {
        let Some(mut operation) = Self::draft(&cx.read()).map(|d| d.item.operation.clone()) else {
            return;
        };
        put_axis(
            field,
            &mut operation,
            reference,
            &Self::model_in_view(&cx.read()),
        );
        self.dialog.chosen_axis = axis_of(&operation).cloned();
        let wraps = self.wraps_coil(&cx.read());
        Self::settle_draft(&cx.read(), &mut operation, &Self::model_in_view(&cx.read()));
        let next = PickField::fields(&operation)
            .into_iter()
            .find(|f| matches!(f, PickField::Point | PickField::SecondAxis) && f.waits(&operation));
        if wraps {
            let model = Self::model_in_view(&cx.read());
            Self::size_to_first_pick(&cx.read(), &model, &mut operation);
        }
        let parted = self.pick_direction(&cx.read(), field, &mut operation);
        self.edit_draft(cx, |op| *op = operation);
        if wraps || parted {
            self.load_numbers();
        }
        if self.active_field == Some(field) {
            self.deactivate_field(cx);
            if let Some(next) = next {
                self.activate_field(cx, next);
            }
        }
    }

    /// Whether the draft is a new Coil whose numbers still follow the circle or cylinder its axis takes.
    pub(crate) fn wraps_coil(&self, cx: &ViewCx<'_>) -> bool {
        self.numbers_edited.is_empty()
            && Self::draft(cx).is_some_and(|d| {
                matches!(d.origin, DraftOrigin::New(_))
                    && matches!(d.item.operation, ModelingOperation::Coil(_))
            })
    }

    /// Applies an axis clicked in the view to the active Axis field.
    pub(crate) fn apply_axis_pick(&mut self, cx: &mut Cx<'_>) {
        let Some(candidate) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::AxisPicked(axis) => Some(axis.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return;
        };
        let Some(draft) = Self::draft(&cx.read()).map(|d| d.item.id) else {
            return;
        };
        let Some(field) = self.active_field.filter(|field| field.mode_is_axis()) else {
            return;
        };
        // A previewed draft shows its own faces and edges, which cannot be its inputs.
        if let AxisCandidate::Edge(pick) | AxisCandidate::Face(pick) = &candidate {
            if pick.name.step == draft {
                return;
            }
        }
        self.set_axis_field(cx, field, candidate.reference());
    }

    /// What an axis is called in tips and the dialog.
    pub(crate) fn axis_label(cx: &ViewCx<'_>, axis: &AxisRef) -> String {
        let step_name = |id, deleted: &str| {
            Self::step(cx, id).map_or_else(|| format!("a deleted {deleted}"), |s| s.name)
        };
        match axis {
            AxisRef::World(axis) => format!("{axis:?} axis"),
            AxisRef::Datum(id) | AxisRef::DatumAxis(id) => {
                Self::step(cx, *id).map_or_else(|| "Deleted datum".into(), |s| s.name)
            }
            AxisRef::SketchLine { sketch, .. } => {
                format!("Line of {}", step_name(*sketch, "sketch"))
            }
            AxisRef::Edge(edge) => format!("Edge of {}", step_name(edge.name.step, "step")),
            AxisRef::Face(face) => {
                let flank = face.name.flank_on(&face.adjacency);
                Self::thread_label(cx, flank.and_then(TopoName::thread_step))
                    .unwrap_or_else(|| format!("Face of {}", step_name(face.name.step, "step")))
            }
        }
    }

    /// What the Center field of a gear shows.
    pub(crate) fn center_label(cx: &ViewCx<'_>, operation: &ModelingOperation) -> String {
        let ModelingOperation::Gear(Gear { center, .. }) = operation else {
            return String::new();
        };
        let (what, step) = match center {
            GearCenter::Origin => return "Origin".into(),
            GearCenter::Face(face) => ("Face", face.name.step),
            GearCenter::Edge(edge) => ("Edge", edge.name.step),
            GearCenter::Point { sketch, .. } => ("Point", *sketch),
        };
        let step = Self::step(cx, step).map_or_else(|| "a deleted step".into(), |s| s.name);
        format!("{what} of {step}")
    }

    /// What a thread the step `thread` made is called.
    pub(crate) fn thread_label(cx: &ViewCx<'_>, thread: Option<Uuid>) -> Option<String> {
        let step = Self::step(cx, thread?)?;
        let ModelingOperation::Thread(thread) = step.operation else {
            return None;
        };
        Some(match thread.kind {
            ThreadKind::Screw => format!("Thread {}", thread.label()),
            ThreadKind::JarLid => thread.label(),
        })
    }

    /// Whether the step holding `axis` is gone.
    pub(crate) fn axis_deleted(cx: &ViewCx<'_>, axis: &AxisRef) -> bool {
        let step = match axis {
            AxisRef::World(_) => return false,
            AxisRef::Datum(id)
            | AxisRef::DatumAxis(id)
            | AxisRef::SketchLine { sketch: id, .. } => *id,
            AxisRef::Edge(pick) | AxisRef::Face(pick) => pick.name.step,
        };
        Self::step(cx, step).is_none()
    }

    /// `operation` without the sketch points of a hole its sketch no longer has.
    pub(crate) fn without_lost_points(
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> ModelingOperation {
        let mut operation = operation.clone();
        if let ModelingOperation::Hole(hole) = &mut operation {
            if let Some(points) = &mut hole.points {
                let sketch = Self::step(cx, points.sketch).and_then(|s| match s.operation {
                    ModelingOperation::Sketch(sketch) => {
                        Some(Self::shown_sketch(cx, points.sketch, &sketch))
                    }
                    _ => None,
                });
                points.points.retain(|id| {
                    sketch
                        .as_ref()
                        .is_some_and(|s| s.points.iter().any(|(point, _)| point == id))
                });
            }
        }
        operation
    }

    /// Shows the axes or pull direction of the open draft in the view, where the model resolves them.
    pub(crate) fn sync_shown_axes(cx: &ViewCx<'_>) {
        let vector = |v: [f64; 3]| {
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
        };
        let model = Self::shown_model(cx);
        let shown: Vec<ShownAxis> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .zip(model.as_ref())
            .map_or_else(Vec::new, |(draft, model)| {
                let operation = &draft.item.operation;
                let line = |axis: &Axis| match operation {
                    ModelingOperation::Datum(datum) => {
                        let line = datum::line_in(&datum.kind, axis, model)?;
                        Some((line.origin.into(), line.direction.into()))
                    }
                    _ => model.axis_line(axis),
                };
                let made = match operation {
                    ModelingOperation::Datum(datum) => datum::made_axis(datum, model)
                        .map(|line| (line.origin.into(), line.direction.into())),
                    ModelingOperation::Draft(draft) => model.pull_line(draft),
                    _ => None,
                };
                [PickField::Axis, PickField::SecondAxis]
                    .into_iter()
                    .filter_map(|field| axis_in(field, operation))
                    .filter_map(line)
                    .chain(made)
                    .map(|(origin, direction)| ShownAxis {
                        origin: vector(origin),
                        direction: vector(direction),
                    })
                    .collect()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.shown_axes != shown {
                    s.inbox.shown_axes = shown;
                }
            });
    }

    /// Draws a line from each reference edge of the open Hole to the center it holds.
    pub(crate) fn sync_hole_guides(&self, cx: &ViewCx<'_>) {
        let steps = Self::steps(cx);
        let hole = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .and_then(|d| match &d.item.operation {
                ModelingOperation::Hole(hole) if hole.points.is_none() => Some(hole.clone()),
                _ => None,
            });
        let guides = hole
            .zip(
                self.model_before_draft(cx)
                    .or_else(|| Self::shown_model(cx)),
            )
            .map_or_else(Vec::new, |(hole, model)| hole_guides(&hole, &model, &steps));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.guide_lines != guides {
                    s.inbox.guide_lines = guides;
                }
            });
    }

    /// Marks the points of the open Datum or Align in the view.
    pub(crate) fn sync_held_points(&self, cx: &ViewCx<'_>) {
        let model = Self::shown_model(cx);
        let held: Vec<glam::Vec3> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .zip(model.as_ref())
            .map_or_else(Vec::new, |(draft, model)| {
                if let Some(align) = align_of(&draft.item.operation) {
                    return self.align_points(cx, align);
                }
                let ModelingOperation::Datum(datum) = &draft.item.operation else {
                    return Vec::new();
                };
                let points = datum.kind.points();
                let at = points.iter().filter_map(|point| model.point_at(point));
                #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
                at.map(|p| glam::Vec3::new(p.x as f32, p.y as f32, p.z as f32))
                    .collect()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.held_points != held {
                    s.inbox.held_points = held;
                }
            });
    }

    /// What a point is called in tips.
    pub(crate) fn point_label(cx: &ViewCx<'_>, point: &PointRef) -> String {
        let step = Self::step(cx, point.step()).map_or_else(|| "a deleted step".into(), |s| s.name);
        match point {
            PointRef::Vertex(_) => format!("Corner of {step}"),
            PointRef::SketchPoint { .. } => format!("Point of {step}"),
            PointRef::CircleCenter(_) => format!("Circle center of {step}"),
            PointRef::Datum(_) => step,
        }
    }

    /// Draws the edges of the open Fillet, Chamfer, Flange or Convert to sheet as picked while the
    /// field holding them does not pick, the round edge the open Hole follows and its reference edges,
    /// and the bodies and picks of a step by what they are to it,
    /// and tells the view which pieces of cut edges stay with other picks.
    pub(crate) fn sync_held_picks(&self, cx: &ViewCx<'_>) {
        let held: Vec<SelectedPick> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .map_or_else(Vec::new, |d| match &d.item.operation {
                ModelingOperation::Fillet(f) => crate::fillet_sets::fields(f)
                    .into_iter()
                    .enumerate()
                    .filter(|(_, field)| self.active_field != Some(*field))
                    .flat_map(|(place, _)| f.edges_of_set(place).unwrap_or_default().to_vec())
                    .collect(),
                ModelingOperation::Chamfer(c) if self.active_field != Some(PickField::Edges) => {
                    let ChamferTarget::Edges(edges) = &c.target;
                    edges.clone()
                }
                ModelingOperation::Hole(hole) => {
                    let followed = hole.followed_among(&Self::steps(cx)).ok().flatten();
                    let references = hole.references.iter().filter(|_| hole.points.is_none());
                    let edges = followed.into_iter().chain(references.map(|r| &r.edge));
                    edges.cloned().collect()
                }
                ModelingOperation::Flange(f) => f.edges.clone(),
                ModelingOperation::ConvertToSheet(c) => c.bends.clone(),
                _ => Vec::new(),
            })
            .iter()
            .map(|r| to_pick(r, SubshapeKind::Edge))
            .collect();
        // The picks that keep pieces of a cut edge, `None` for a step that takes the edge it finds.
        let later = Self::draft(cx).and_then(|d| match &d.item.operation {
            ModelingOperation::Fillet(f) => {
                let mut later = d.later_picks(Self::steps(cx));
                if let Some(place) =
                    (self.active_field).and_then(|field| crate::fillet_sets::place_of(f, field))
                {
                    later.extend(f.picks_beside(place).cloned());
                }
                Some(later)
            }
            ModelingOperation::Chamfer(_) => Some(d.later_picks(Self::steps(cx))),
            _ => None,
        });
        let holds_pieces = later.is_some();
        let later = later.unwrap_or_default();
        let (step_bodies, step_picks) = (self.step_bodies(cx), self.step_picks(cx));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.holds_pieces = holds_pieces;
                if s.inbox.later_picks != later {
                    s.inbox.later_picks = later;
                }
                if s.inbox.held_picks != held {
                    s.inbox.held_picks = held;
                }
                if s.inbox.step_bodies != step_bodies {
                    s.inbox.step_bodies = step_bodies;
                }
                if s.inbox.step_picks != step_picks {
                    s.inbox.step_picks = step_picks;
                }
            });
    }

    /// Empties `field` of the draft and picks into it.
    pub(crate) fn clear_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let built = Self::model_in_view(&cx.read());
        let chosen = self.dialog.chosen_axis.clone();
        let start = self.cleared_direction(&cx.read(), field);
        self.edit_draft(cx, |op| {
            let before = op.clone();
            field.clear(op);
            if let (Some(start), ModelingOperation::Pattern(pattern)) = (start, &mut *op) {
                if let Some(axis) = pattern.direction_mut(field == PickField::SecondAxis) {
                    *axis = start;
                }
            }
            if let (PickField::Faces, ModelingOperation::MoveFace(m)) = (field, &mut *op) {
                move_face::start_direction(m, &built, chosen.as_ref(), faces_of(&before));
            }
        });
        // A cleared Center holds the origin, and picking on would hide the gear there.
        if field == PickField::Center {
            self.deactivate_field(cx);
        } else {
            self.activate_field(cx, field);
        }
    }

    /// Reads the picks in `state` into `field` of `operation`, the step of `draft`, against the
    /// model they lie on.
    pub(crate) fn read_picks_into(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
        draft: &Draft,
        operation: &mut ModelingOperation,
        state: &mut ModelingViewportState,
    ) {
        let steps = Self::steps(cx);
        let later = draft.steps_from(&steps);
        let built = self.model_picked_on(cx, field);
        let is_round = |edge: &TopoRef| {
            built
                .names
                .resolve_single(edge)
                .and_then(|shape| shape.as_edge()?.circle_axis())
                .is_some()
        };
        let circle_center =
            |edge: &TopoRef, face: Option<&TopoRef>| circle_center(&built, &steps, edge, face);
        let round = |pick: &SelectedPick| {
            pick.kind == SubshapeKind::Face
                && !pick.planar
                && built.round_wall(&pick.reference()).is_some()
        };
        let body_of = |face: &TopoName| built.body_of_face(face).cloned();
        let body_faces = |id: &BodyId| built.body_faces(id);
        let vertex_of = |corner: &SnapPick| corner.vertex(&built);
        // The picks lie on the body before the draft, which may have cut the chain apart.
        let before = draft.preview.then(|| self.model_before_draft(cx)).flatten();
        let below = before.as_ref().unwrap_or(&built);
        let holds_edge = |edge: &TopoRef| below.holds_edge(edge);
        let edge_chain = |edge: &TopoRef| {
            below.names.resolve_single(edge)?;
            let mut chain = below.edge_chain(edge);
            chain.retain(|e| !later.contains(&e.name.step));
            Some(chain)
        };
        let gives_axis =
            |reference: &AxisRef| built.axis_line(&Axis::picked(reference.clone())).is_some();
        field.read(
            operation,
            state,
            &ReadContext {
                steps: &steps,
                sketches: &built.sketches,
                inputs: &**cx.view,
                draft_id: draft.item.id,
                rounding: Self::rounding(cx),
                model: &built,
                gives_axis: &gives_axis,
                is_round: &is_round,
                circle_center: &circle_center,
                round: &round,
                body_of: &body_of,
                body_faces: &body_faces,
                edge_chain: &edge_chain,
                holds_edge: &holds_edge,
                vertex_of: &vertex_of,
            },
        );
    }

    /// Copies the active field's viewport picks into the draft.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn sync_field(&mut self, cx: &mut Cx<'_>) {
        let Some(field) = self.active_field else {
            return;
        };
        let Some(draft) = Self::session(&cx.read()).placed_draft() else {
            self.release_fields(&cx.read());
            return;
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let picks = pick_snapshot(&state);
        if self.read_picks.as_ref() == Some(&picks) {
            return;
        }
        let mut read = (*state).clone();
        let faces = read.outbox.take(|request| match request {
            ViewRequest::FaceEdgesPicked(face, edges) => Some((face.clone(), edges.clone())),
            _ => None,
        });
        let steps = Self::steps(&cx.read());
        // The preview and the steps after the draft show faces and edges that cannot be its inputs.
        let later = draft.steps_from(&steps);
        let names_steps = !field.picks_bodies();
        let picked = read.view.selected.len() + read.view.picked_snaps.len();
        let made_before = |p: &SelectedPick| {
            p.name.step != draft.item.id && !(names_steps && later.contains(&p.name.step))
        };
        read.view.selected.retain(&made_before);
        if field.picks_snaps() {
            read.view
                .picked_snaps
                .retain(|s| made_before(&s.pick) && s.on.as_ref().is_none_or(made_before));
        }
        if read.view.selected.len() + read.view.picked_snaps.len() < picked {
            cx.request(workspace::Request::Notice(format!(
                "{} can only use what the steps before it made.",
                draft.item.name
            )));
        }
        if field.mode_is_points() {
            read.view.picked_points.retain(|p| {
                p.reference().is_none_or(|point| {
                    point.step() != draft.item.id && !later.contains(&point.step())
                })
            });
        }
        let mut operation = draft.item.operation.clone();
        let built = self.model_picked_on(&cx.read(), field);
        let not_round = field == PickField::Cylinder
            && read
                .view
                .selected
                .iter()
                .any(|p| !datum::is_cylinder(&built, &p.reference()));
        let refused = match read.view.picked_points.last() {
            Some(PointPick::Face { face, at, .. })
                if field == PickField::Centers && !face.planar =>
            {
                let cylinder = built.place_on_cylinder(&face.reference(), *at).is_some();
                let pocket =
                    matches!(&operation, ModelingOperation::Hole(hole) if hole.is_pocket());
                hole::refused_face(cylinder, pocket)
            }
            _ => None,
        };
        // A body its mark finds under another id is held by that id, so a click on either is told apart.
        let marks = &draft.item.piece_marks;
        let mut found = Vec::new();
        if field.picks_bodies() {
            for id in draft.item.operation.bodies() {
                let body = built.marked_body(id, marks);
                found.extend(body.filter(|b| b.id != *id).map(|b| b.id.clone()));
            }
            operation.replace_bodies(|id| built.marked_body(id, marks).map(|b| b.id.clone()));
        }
        let held: Vec<BodyId> = operation
            .bodies()
            .into_iter()
            .map(|id| built.body(id).map_or_else(|| id.clone(), |b| b.id.clone()))
            .collect();
        let before = operation.clone();
        self.read_picks_into(&cx.read(), field, &draft, &mut operation, &mut read);
        let lost = self.lost_picks(&cx.read(), draft.item.id);
        let mut shown_as = before.clone();
        crate::lost_picks::hold_found_ids(&mut shown_as, &built, &draft);
        field.fill_lost_places(&shown_as, &mut operation, &lost, &self.unshown_picks);
        if bring_faces(
            &built,
            self.dialog.single_faces,
            Some(&draft.item.operation),
            &mut operation,
        ) {
            read.view.selected = faces_of(&operation)
                .iter()
                .map(|face| to_pick(face, SubshapeKind::Face))
                .collect();
        }
        self.place_new_picks(&cx.read(), &mut operation, Some(&draft.item.operation));
        let picked_on = self.edges_picked_on(&cx.read());
        crate::fillet_sets::follow_picks(
            &mut operation,
            &draft.item.operation,
            field,
            picked_on.as_deref(),
        );
        self.follow_clicked_faces(&draft, &mut operation, &faces, picked_on.as_deref());
        if self.picks_again && field.picks_bodies() {
            // The first click on a held piece whose mark is old marks it anew instead of taking it out.
            let (was, now) = (field.bodies(&before), field.bodies(&operation));
            let confirmed: Vec<BodyId> = was
                .iter()
                .filter(|id| !now.contains(id))
                .filter_map(|id| Some(&built.body(id)?.id))
                .filter(|id| {
                    // A piece whose cut is gone is whole and has none any more.
                    let mark = built.piece_mark(id);
                    mark.as_ref() != marks.iter().find(|mark| mark.body == **id)
                })
                .cloned()
                .collect();
            if !confirmed.is_empty() && was.len() == now.len() + confirmed.len() {
                operation = before;
                for id in confirmed {
                    let faces = built.body_faces(&id);
                    let picks = faces.iter().map(|face| to_pick(face, SubshapeKind::Face));
                    read.view.selected.extend(picks);
                    found.push(id);
                }
            }
        }
        if let (PickField::Faces, ModelingOperation::MoveFace(m)) = (field, &mut operation) {
            let chosen = self.dialog.chosen_axis.as_ref();
            move_face::start_direction(m, &built, chosen, faces_of(&draft.item.operation));
        }
        if field == PickField::Axis {
            self.dialog.chosen_axis = axis_of(&operation).cloned();
        }
        field.unshow_replaced(&operation, &mut read, &lost);
        if not_round {
            cx.request(workspace::Request::Notice(
                "A Tangent datum touches a cylinder. Pick a round face, like the wall of a hole."
                    .into(),
            ));
        }
        if let Some(notice) = refused {
            cx.request(workspace::Request::Notice(notice.into()));
        }
        Self::settle_draft(&cx.read(), &mut operation, &built);
        self.read_picks = Some(pick_snapshot(&read));
        if read != *state {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| *s = read);
        }
        // A face takes one hole, so its click ends picking like a field taking one pick.
        let face_hole = field == PickField::Centers
            && matches!(&operation, ModelingOperation::Hole(h) if h.points.is_none());
        // A pick of what the field holds ends picking too, like Plane and Axis, a refused one doesn't.
        let ends = (field.takes_one() || face_hole || field == PickField::Points)
            && refused.is_none()
            && !field.waits(&operation);
        // The Target's pick moves picking on to Tools while they are empty, the Face's to the Edges it brings, From's on to To.
        let next = match (field, &operation) {
            _ if !ends => None,
            (_, ModelingOperation::Move(m)) => crate::align::next_field(field, m, &built),
            (PickField::Target, _) if PickField::Tools.summary(&operation).is_none() => {
                Some(PickField::Tools)
            }
            (PickField::Face, _) => Some(PickField::Edges),
            (_, ModelingOperation::Hole(hole)) if face_hole => edges_next(hole),
            _ => None,
        };
        self.place_new_picks(&cx.read(), &mut operation, Some(&draft.item.operation));
        let bodies = field.bodies(&operation);
        // A click in a field taking one body confirms the body it holds.
        found.extend(
            bodies
                .iter()
                .filter(|id| field.takes_one() || !held.contains(id))
                .cloned(),
        );
        if Self::tool(&cx.read())
            .marked_edits(&operation, &built, &found)
            .is_empty()
        {
            if let (Some(next), PickField::Face) = (next, field) {
                self.activate_field(cx, next);
            } else if ends {
                self.deactivate_field(cx);
            }
            return;
        }
        // Fillet and chamfer keep the size their dialog shows, like Fusion. The steps of a sheet
        // size the numbers nobody typed yet.
        let first_pick = ((field.summary(&draft.item.operation).is_none()
            || match &draft.item.operation {
                ModelingOperation::Flange(f) => {
                    flange::sheet_thickness(f, &Self::model_in_view(&cx.read())).is_none()
                }
                ModelingOperation::ConvertToSheet(c) => {
                    field == PickField::Face
                        && c.face
                            .as_ref()
                            .is_none_or(|face| built.hollow_sheet(face).is_none())
                }
                _ => false,
            })
            && matches!(draft.origin, DraftOrigin::New(_))
            && (self.numbers_edited.is_empty()
                || matches!(
                    operation,
                    ModelingOperation::ContourFlange(_)
                        | ModelingOperation::Flange(_)
                        | ModelingOperation::ConvertToSheet(_)
                        | ModelingOperation::Thread(_)
                ))
            && !matches!(
                operation,
                ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_)
            ))
            || self.wraps_coil(&cx.read());
        if first_pick {
            if let ModelingOperation::Thread(thread) = &mut operation {
                thread::fit(
                    thread,
                    &built,
                    self.thread_by_hand(&cx.read()),
                    cx.shared.last_sizes.of(Self::rounding(&cx.read())),
                );
            } else {
                self.fit_directions(&cx.read(), &built, &mut operation);
                for number in &self.numbers_edited {
                    if let Some(typed) = number.get(&draft.item.operation) {
                        number.set(&mut operation, typed);
                    }
                }
            }
        }
        Self::settle_curve(&cx.read(), Some(&draft.item.operation), &mut operation);
        self.settle_sheet(cx, Some(&draft.item.operation), &mut operation);
        if let (PickField::Edges, ModelingOperation::ConvertToSheet(c)) = (field, &operation) {
            self.read_picks =
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.selected.clear();
                        show_edges(s, &c.bends);
                        pick_snapshot(s)
                    });
        }
        let parted = self.pick_direction(&cx.read(), field, &mut operation);
        let edits = Self::tool(&cx.read()).picked_edits(&operation, &built, &found);
        self.write_draft_edits(cx, None, edits);
        if first_pick || parted {
            self.load_numbers();
        }
        if let Some(next) = next {
            self.activate_field(cx, next);
        } else if ends {
            self.deactivate_field(cx);
        }
    }

    /// Scales a new draft's default size to what was picked first on `model`.
    pub(crate) fn size_to_first_pick(
        cx: &ViewCx<'_>,
        model: &BuiltModel,
        operation: &mut ModelingOperation,
    ) {
        Self::with_first_pick(cx, model, |pick| {
            inputs::size_to_first_pick(operation, pick);
        });
    }

    /// Calls `take` with what a new draft sizes itself to once it holds picks on `model`.
    pub(crate) fn with_first_pick(
        cx: &ViewCx<'_>,
        model: &BuiltModel,
        take: impl FnOnce(&FirstPick),
    ) {
        let rounding = Self::rounding(cx);
        take(&FirstPick {
            model,
            shown: &Self::model_in_view(cx),
            steps: &Self::steps(cx),
            inputs: &**cx.view,
            last: cx.shared.last_sizes.of(rounding),
            sheet: Self::last_sheet(cx),
            rounding,
        });
    }

    /// Settles the side of a rib or contour flange that took another curve than `before` held.
    pub(crate) fn settle_curve(
        cx: &ViewCx<'_>,
        before: Option<&ModelingOperation>,
        operation: &mut ModelingOperation,
    ) {
        match operation {
            ModelingOperation::Rib(rib) => {
                let before = match before {
                    Some(ModelingOperation::Rib(before)) => Some(before),
                    _ => None,
                };
                rib::take_curve(rib, before, &Self::model_in_view(cx));
            }
            ModelingOperation::ContourFlange(flange) => {
                let before = match before {
                    Some(ModelingOperation::ContourFlange(before)) => Some(before),
                    _ => None,
                };
                contour_flange::settle(flange, before, &Self::model_in_view(cx));
            }
            _ => {}
        }
    }

    /// Settles the edges a Convert to sheet bends: a face other than `before` held brings its own, and an edge
    /// picked by hand takes the place of the one its walls hung on.
    pub(crate) fn settle_sheet(
        &self,
        cx: &mut Cx<'_>,
        before: Option<&ModelingOperation>,
        operation: &mut ModelingOperation,
    ) {
        let ModelingOperation::ConvertToSheet(convert) = operation else {
            return;
        };
        let Some(face) = &convert.face else {
            return;
        };
        let model = {
            let read = cx.read();
            // The preview made a sheet of the walls already.
            if Self::draft(&read).is_some_and(|d| d.preview) {
                let placed = Self::placed(&read);
                self.cache
                    .before_draft_placed_ready(read.view, read.data, placed)
            } else {
                Some(Self::model_in_view(&read))
            }
        };
        let Some(sheet) = model.as_ref().and_then(|model| model.hollow_sheet(face)) else {
            return;
        };
        let before = match before {
            Some(ModelingOperation::ConvertToSheet(before)) => Some(before),
            _ => None,
        };
        if convert_to_sheet::settle(convert, before, &sheet) {
            cx.request(workspace::Request::Notice(
                "Pick an edge where two walls meet.".into(),
            ));
        }
    }
}
