//! Dialog inputs filled by picking in the viewport.

use crate::App;
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, RegionSelection},
    fillet::FilletTarget,
    pattern::AxisRef,
    sketch::{Plane, PlaneFrame, ResolvedFrame, SketchEntity, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::Step;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_module::topo::name::{RefSelector, SubshapeKind, TopoRef};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, PointPick, SelectedPick,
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
}

impl PickField {
    const fn mode(self) -> PickMode {
        match self {
            Self::Profiles => PickMode::Regions,
            Self::EndFace | Self::OpenFaces | Self::BasePlane => PickMode::Faces,
            Self::Edges => PickMode::Edges,
            Self::Axis => PickMode::Curves,
            Self::Centers => PickMode::Points,
        }
    }

    /// Picks on model topology need the model without the draft's own changes.
    pub const fn picks_model(self) -> bool {
        !matches!(self, Self::Profiles | Self::Axis)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Profiles => "Profiles",
            Self::EndFace => "End face",
            Self::Edges => "Edges",
            Self::OpenFaces => "Faces to remove",
            Self::Axis => "Axis",
            Self::Centers => "Centers",
            Self::BasePlane => "Base plane",
        }
    }

    pub const fn placeholder(self) -> &'static str {
        match self {
            Self::Profiles => "Pick regions",
            Self::EndFace | Self::BasePlane => "Pick a flat face",
            Self::Edges => "Pick edges",
            Self::OpenFaces => "Pick faces",
            Self::Axis => "Pick a sketch line",
            Self::Centers => "Pick points",
        }
    }

    /// The field a new draft of this operation starts picking into.
    pub const fn first(operation: &ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Extrude(_) | ModelingOperation::Revolve(_) => Some(Self::Profiles),
            ModelingOperation::Hole(_) => Some(Self::Centers),
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_) => Some(Self::Edges),
            ModelingOperation::Shell(_) => Some(Self::OpenFaces),
            _ => None,
        }
    }

    /// What the field holds, `None` when nothing is picked.
    pub fn summary(self, operation: &ModelingOperation) -> Option<String> {
        let count = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => profile_summary(&e.regions),
            (Self::Profiles, ModelingOperation::Revolve(r)) => profile_summary(&r.regions),
            (Self::Axis, ModelingOperation::Revolve(r)) => match &r.axis {
                Some(AxisRef::World(axis)) => Some(format!("{axis:?} axis")),
                Some(AxisRef::SketchLine { .. }) => Some("1 line".into()),
                Some(AxisRef::Edge(_)) => Some("1 edge".into()),
                Some(AxisRef::Datum(_)) => Some("Datum normal".into()),
                None => (!r.axis_entity.is_nil()).then(|| "1 line".into()),
            },
            (Self::Centers, ModelingOperation::Hole(h)) => {
                count(h.centers.len(), "point", "points")
            }
            (Self::BasePlane, ModelingOperation::Datum(d)) => Some(match &d.base {
                SketchPlane::World(plane) | SketchPlane::Offset { base: plane, .. } => {
                    format!("{plane:?} plane")
                }
                SketchPlane::Datum(_) => "Datum plane".into(),
                SketchPlane::Face { .. } => "1 face".into(),
            }),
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
            _ => None,
        }
    }

    /// Empties the field.
    pub fn clear(self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                e.regions = RegionSelection::Regions(vec![]);
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                    e.extent = ExtrudeExtent::ThroughAll;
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
            (Self::Axis, ModelingOperation::Revolve(r)) => {
                r.axis = None;
                r.axis_entity = Uuid::nil();
            }
            (Self::Centers, ModelingOperation::Hole(h)) => h.centers.clear(),
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                d.base = SketchPlane::World(Plane::XY);
            }
            _ => {}
        }
    }

    /// Shows the field's current value as viewport picks.
    fn seed(self, operation: &ModelingOperation, state: &mut ModelingViewportState) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                if let RegionSelection::Regions(list) = &e.regions {
                    state.picked_regions = list.iter().map(|r| (e.sketch_id, r.clone())).collect();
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
                    state.picked_regions = list.iter().map(|x| (r.sketch_id, x.clone())).collect();
                }
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => match &r.axis {
                Some(AxisRef::SketchLine { sketch, entity }) => {
                    state.picked_curves = vec![(*sketch, *entity)];
                }
                None if !r.axis_entity.is_nil() => {
                    state.picked_curves = vec![(r.sketch_id, r.axis_entity)];
                }
                _ => {}
            },
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                if let SketchPlane::Face { reference, .. } = &d.base {
                    state
                        .selected
                        .insert(to_pick(reference, SubshapeKind::Face));
                }
            }
            _ => {}
        }
    }

    /// Writes the viewport picks into the operation, dropping picks the
    /// field cannot hold from `state`.
    fn read(
        self,
        operation: &mut ModelingOperation,
        state: &mut ModelingViewportState,
        context: &ReadContext,
    ) {
        let steps = context.steps;
        let refs = |state: &ModelingViewportState, kind| -> Vec<TopoRef> {
            state
                .selected
                .iter()
                .filter(|p| p.kind == kind)
                .map(to_ref)
                .collect()
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                (e.sketch_id, e.regions) = read_profiles(state, e.sketch_id);
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                (r.sketch_id, r.regions) = read_profiles(state, r.sketch_id);
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => {
                state.picked_curves.retain(|(sketch, entity)| {
                    sketch_of(steps, *sketch).is_some_and(|s| {
                        s.entities
                            .iter()
                            .any(|(id, e)| id == entity && matches!(e, SketchEntity::Line { .. }))
                    })
                });
                if let Some(&(sketch, entity)) = state.picked_curves.last() {
                    state.picked_curves = vec![(sketch, entity)];
                    r.axis = Some(AxisRef::SketchLine { sketch, entity });
                }
            }
            (Self::Centers, ModelingOperation::Hole(h)) => read_centers(h, state, context),
            (Self::BasePlane, ModelingOperation::Datum(d)) => {
                state.selected.retain(|p| p.planar);
                let current = match &d.base {
                    SketchPlane::Face { reference, .. } => Some(reference.name.clone()),
                    _ => None,
                };
                if state.selected.len() > 1 {
                    state.selected.retain(|p| Some(&p.name) != current.as_ref());
                }
                if let Some(pick) = state.selected.first() {
                    d.base = SketchPlane::Face {
                        reference: Box::new(to_ref(pick)),
                        frame_hint: PlaneFrame {
                            origin_hint: pick.fingerprint.centroid,
                            x_hint: [1.0, 0.0, 0.0],
                        },
                    };
                }
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                state.selected.retain(|p| p.planar);
                let current = match &e.extent {
                    ExtrudeExtent::UpToFace(face) => Some(face.name.clone()),
                    _ => None,
                };
                if state.selected.len() > 1 {
                    state.selected.retain(|p| Some(&p.name) != current.as_ref());
                }
                if let Some(pick) = state.selected.first() {
                    e.extent = ExtrudeExtent::UpToFace(Box::new(to_ref(pick)));
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                f.target = FilletTarget::Edges(refs(state, SubshapeKind::Edge));
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                c.target = ChamferTarget::Edges(refs(state, SubshapeKind::Edge));
            }
            (Self::OpenFaces, ModelingOperation::Shell(s)) => {
                s.faces = refs(state, SubshapeKind::Face);
            }
            _ => {}
        }
    }
}

/// What reading picks into a field may look up.
struct ReadContext<'a> {
    steps: &'a [Step],
    face_frame: &'a dyn Fn(&TopoRef, &PlaneFrame) -> Option<ResolvedFrame>,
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

/// The picked regions and their sketch. One step takes the regions of one
/// sketch: the latest pick's.
fn read_profiles(state: &mut ModelingViewportState, sketch_id: Uuid) -> (Uuid, RegionSelection) {
    let sketch = state
        .picked_regions
        .last()
        .map_or(sketch_id, |(sketch, _)| *sketch);
    state.picked_regions.retain(|(s, _)| *s == sketch);
    (
        sketch,
        RegionSelection::Regions(
            state
                .picked_regions
                .iter()
                .map(|(_, r)| r.clone())
                .collect::<Vec<RegionRef>>(),
        ),
    )
}

fn sketch_of(steps: &[Step], id: Uuid) -> Option<&modeling_module::operation::sketch::Sketch> {
    steps.iter().find_map(|s| match &s.operation {
        ModelingOperation::Sketch(sketch) if s.id == id => Some(sketch),
        _ => None,
    })
}

/// Hole centers from the picked points. The latest pick's sketch or face
/// sets the plane, and picks elsewhere drop out.
fn read_centers(
    hole: &mut modeling_module::operation::hole::Hole,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    let Some(last) = state.picked_points.last().cloned() else {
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
            let reference = to_ref(&face);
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
                    PointPick::Face { at, .. } => Some(frame.project(*at)),
                    PointPick::Sketch { .. } => None,
                })
                .collect();
        }
    }
}

fn to_ref(pick: &SelectedPick) -> TopoRef {
    TopoRef {
        name: pick.name.clone(),
        selector: RefSelector::Single,
        fingerprint: pick.fingerprint,
        adjacency: vec![],
    }
}

fn to_pick(reference: &TopoRef, kind: SubshapeKind) -> SelectedPick {
    SelectedPick {
        name: reference.name.clone(),
        kind,
        fingerprint: reference.fingerprint,
        planar: true,
    }
}

/// The picks of a viewport state, compared to skip unchanged reads.
pub type PickSnapshot = (
    Vec<SelectedPick>,
    Vec<(Uuid, RegionRef)>,
    Vec<(Uuid, Uuid)>,
    Vec<PointPick>,
);

fn pick_snapshot(state: &ModelingViewportState) -> PickSnapshot {
    (
        state.selected.iter().cloned().collect(),
        state.picked_regions.clone(),
        state.picked_curves.clone(),
        state.picked_points.clone(),
    )
}

fn clear_picks(state: &mut ModelingViewportState) {
    state.selected.clear();
    state.picked_regions.clear();
    state.picked_curves.clear();
    state.picked_points.clear();
}

impl App {
    /// Sends viewport picks to `field` of the open draft.
    pub(crate) fn activate_field(&mut self, field: PickField) {
        let Some(draft) = self.draft() else {
            return;
        };
        self.active_field = Some(field);
        self.read_picks = None;
        if draft.preview == field.picks_model() {
            self.commit_session(SessionChange::SetDraftPreview(!field.picks_model()));
        }
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = field.mode();
                clear_picks(s);
                field.seed(&draft.step.operation, s);
            });
    }

    /// Stops picking into the draft, keeping what is picked.
    pub(crate) fn deactivate_field(&mut self) {
        self.active_field = None;
        self.read_picks = None;
        if self.draft().is_some_and(|d| !d.preview) {
            self.commit_session(SessionChange::SetDraftPreview(true));
        }
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Off;
                clear_picks(s);
            });
    }

    /// Returns the viewport to plain model selection after a dialog closes.
    pub(crate) fn release_fields(&mut self) {
        self.active_field = None;
        self.read_picks = None;
        self.viewport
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
        let Some(field) = self.active_field else {
            return;
        };
        let Some(draft) = self.draft() else {
            self.release_fields();
            return;
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let picks = pick_snapshot(&state);
        if self.read_picks.as_ref() == Some(&picks) {
            return;
        }
        let mut read = state.clone();
        let mut operation = draft.step.operation.clone();
        let steps = self.steps();
        let face_frame = |reference: &TopoRef, hint: &PlaneFrame| {
            self.project_view
                .open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
                .expect("the open document holds its modeling data")
                .persistent
                .build_session(&self.session())
                .face_frame(reference, hint)
        };
        field.read(
            &mut operation,
            &mut read,
            &ReadContext {
                steps: &steps,
                face_frame: &face_frame,
            },
        );
        self.read_picks = Some(pick_snapshot(&read));
        if read != state {
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| *s = read);
        }
        if operation == draft.step.operation {
            return;
        }
        let first_pick = field.summary(&draft.step.operation).is_none()
            && matches!(draft.origin, DraftOrigin::New { .. })
            && !self.numbers_edited;
        if first_pick {
            self.size_to_first_pick(&mut operation);
        }
        self.edit_draft(|op| *op = operation);
        if first_pick {
            self.load_numbers();
        }
    }

    /// Scales a new draft's default size to what was picked first.
    fn size_to_first_pick(&self, operation: &mut ModelingOperation) {
        match operation {
            ModelingOperation::Extrude(e) => {
                if let (
                    ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth },
                    Some(ModelingOperation::Sketch(sketch)),
                ) = (&mut e.extent, self.step(e.sketch_id).map(|s| s.operation))
                {
                    *depth = crate::draft::default_depth(&sketch);
                }
            }
            ModelingOperation::Fillet(f) => {
                if let FilletTarget::Edges(edges) = &f.target {
                    f.radius = crate::draft::default_radius(edges);
                }
            }
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                c.distance = crate::draft::default_radius(edges);
            }
            _ => {}
        }
    }
}
