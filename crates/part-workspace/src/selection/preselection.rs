//! The selection made before a tool opens and how it fills the pick fields of the new step.

use super::{
    axis_of,
    read::{centers_of, curve_center, drop_centers, is_straight, read_axis, ReadContext},
    to_pick, PickField,
};
use modeling_module::body::BodyId;
use modeling_module::operation::{
    chamfer::ChamferSide,
    coil::CoilSection,
    datum::{DatumKind, DatumPlane, POINTS},
    datum_axis::AXIS_POINTS,
    ModelingOperation,
};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::RegionRef;
use modeling_module::tool::{coil, datum, extrude};
use modeling_module::topo::name::{Fingerprint, NameTag, SubshapeKind, TopoName, TopoRef};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, PointPick, SelectedPick,
};
use uuid::Uuid;

/// The selection made before a tool opens, which seeds the tool's pick fields.
#[derive(Debug, Default)]
pub struct Preselection {
    /// The viewport picks, with the walked sketches regions are read against.
    pub(super) picks: ModelingViewportState,
    /// The body whose Parts row is selected.
    pub(super) body: Option<BodyId>,
    /// The steps whose Design tree rows are selected.
    pub(super) rows: Vec<Uuid>,
}

impl Preselection {
    /// The selected faces that stand for edges of `operation`, one for each of those edges.
    pub(super) fn faces_of_edges(
        &self,
        operation: &ModelingOperation,
        model: &BuiltModel,
    ) -> Vec<ChamferSide> {
        let faces: Vec<(SelectedPick, Vec<SelectedPick>)> = self
            .picks
            .view
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .map(|face| {
                let edges = model.face_boundary_edges(&[face.fingerprint]).concat();
                let edges = edges.iter().map(|e| to_pick(e, SubshapeKind::Edge));
                (face.clone(), edges.collect())
            })
            .collect();
        crate::chamfer_sizes::faces_of_edges(operation, &faces)
    }

    /// The picks of plain selection in `state` and the selected body row.
    pub fn of(state: &ModelingViewportState, body: Option<BodyId>) -> Self {
        Self {
            picks: ModelingViewportState {
                view: modeling_workspace::viewport::state::ViewState {
                    // Features build on the own part only.
                    selected: state
                        .view
                        .selected
                        .iter()
                        .filter(|p| p.name.tag != NameTag::Inserted)
                        .cloned()
                        .collect(),
                    pick_order: state.view.pick_order.clone(),
                    selected_datums: state.view.selected_datums.clone(),
                    picked_regions: state.view.picked_regions.clone(),
                    picked_curves: state.view.picked_curves.clone(),
                    picked_points: state.view.picked_points.clone(),
                    picked_snaps: state.view.picked_snaps.clone(),
                    ..Default::default()
                }
                .into(),
                tools: modeling_workspace::viewport::state::Tools {
                    walked_sketches: state.tools.walked_sketches.clone(),
                    ..Default::default()
                }
                .into(),
                ..ModelingViewportState::default()
            },
            body,
            rows: Vec::new(),
        }
    }

    /// Whether the view holds no picks, whatever body row is selected.
    pub fn no_picks(&self) -> bool {
        no_picks(&self.picks)
    }

    pub fn has_faces(&self) -> bool {
        self.picks
            .view
            .selected
            .iter()
            .any(|p| p.kind == SubshapeKind::Face)
    }

    pub const fn body(&self) -> Option<&BodyId> {
        self.body.as_ref()
    }

    /// The Datum kind the picks ask for: a plane through three circles' centers or a line and a
    /// circle's center, Angle when the Axis field takes a picked edge or sketch line, Midway with
    /// two planes, flat faces or datums, Tangent with one cylinder.
    pub(super) fn datum_kind(&self, context: &ReadContext) -> Option<DatumKind> {
        let view = &self.picks.view;
        let centers = centers_of(view, context).len();
        let lines = view
            .selected
            .iter()
            .filter(|p| is_straight(p, context))
            .count()
            + view
                .picked_curves
                .iter()
                .filter(|(sketch, curve)| curve_center(context, *sketch, *curve).is_none())
                .count();
        let cylinders = view
            .selected
            .iter()
            .filter(|p| datum::is_cylinder(context.model, &p.reference()))
            .count();
        match (lines, centers, cylinders) {
            (0, POINTS, _) => return Some(datum::DatumType::Points.start()),
            (0, AXIS_POINTS, _) => return Some(datum::DatumType::AxisPoints.start()),
            (1, 1, _) => return Some(datum::DatumType::EdgeAndPoint.start()),
            (0, 0, 1) => return Some(datum::DatumType::Tangent.start()),
            _ => {}
        }
        let mut picks = self.picks.clone();
        picks.view.selected.retain(|p| p.kind == SubshapeKind::Edge);
        picks.view.selected_datums.clear();
        let mut angle = ModelingOperation::Datum(DatumPlane {
            kind: datum::DatumType::Angle.start(),
            ..DatumPlane::default()
        });
        read_axis(PickField::Axis, &mut angle, &mut picks, context);
        if axis_of(&angle).is_some() {
            Some(datum::DatumType::Angle.start())
        } else if self
            .picks
            .view
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face && p.planar)
            .count()
            + self.picks.view.selected_datums.len()
            >= 2
        {
            Some(datum::DatumType::Midway.start())
        } else {
            None
        }
    }

    /// Adds the steps of the selected Design tree rows, whose features seed the Features field.
    #[must_use]
    pub fn with_rows(mut self, rows: Vec<Uuid>) -> Self {
        self.rows = rows;
        self
    }

    /// The picks with the step of each picked thread beside the step of its wall, so a pattern repeats a
    /// hole together with its thread.
    pub(super) fn with_threads(&self, model: &BuiltModel) -> Self {
        let mut picks = self.picks.clone();
        let threads: Vec<Uuid> = picks
            .view
            .selected
            .iter()
            .filter_map(|pick| {
                // A copy of the thread already comes with the step that copied it.
                let own = |name: &&TopoName| {
                    name.thread_face().is_some() && Some(name.step) == pick.thread
                };
                pick.adjacency.iter().find(own)
            })
            .map(|flank| flank.step)
            .collect();
        for step in threads {
            if picks.view.selected.iter().all(|p| p.name.step != step) {
                let face = model.face_of_step(step);
                (picks.view.selected).extend(face.map(|face| to_pick(&face, SubshapeKind::Face)));
            }
        }
        Self {
            picks,
            body: self.body.clone(),
            rows: self.rows.clone(),
        }
    }

    /// Fills the pick fields of `operation` in dialog order, each with the picks
    /// it holds that no earlier field took. `row_faces` holds a face of the step of each selected
    /// Design tree row. `true` when a field took one. A Datum without a `typed` type first
    /// takes the one its picks ask for, an Extrude with profiles ends on a picked datum.
    #[allow(clippy::too_many_lines)]
    pub(super) fn fill(
        &self,
        operation: &mut ModelingOperation,
        typed: bool,
        context: &ReadContext,
        boundary_edges: &dyn Fn(&[Fingerprint]) -> Vec<Vec<TopoRef>>,
        mut row_faces: &[TopoRef],
    ) -> Filled {
        if let ModelingOperation::Datum(datum) = operation {
            if let Some(kind) = self.datum_kind(context).filter(|_| !typed) {
                datum.kind = kind;
            }
        }
        if let ModelingOperation::Coil(coil) = operation {
            if !self.picks.view.picked_regions.is_empty() {
                coil::set_section(coil, CoilSection::Sketch, None);
            }
        }
        if let ModelingOperation::Extrude(e) = &mut *operation {
            let flat_face = self
                .picks
                .view
                .selected
                .iter()
                .any(|p| p.kind == SubshapeKind::Face && p.planar);
            let profiles = !self.picks.view.picked_regions.is_empty() || flat_face;
            extrude::end_on_selected_datum(e, &self.picks.view.selected_datums, profiles);
        }
        let mut left = self.picks.clone();
        let mut body = self.body.clone();
        let mut took = false;
        for field in PickField::fields(operation) {
            let mut picks = left.clone();
            // Faces picked beside a body row, or while the only body is taken, are what a Split cuts with.
            let faces_cut = field == PickField::Bodies
                && matches!(&*operation, ModelingOperation::Split(split)
                    if body.is_some() || !split.bodies.is_empty());
            if faces_cut {
                picks.view.selected.clear();
            }
            field.admit(
                operation,
                &mut picks,
                body.as_ref(),
                row_faces,
                context,
                boundary_edges,
            );
            if no_picks(&picks) {
                continue;
            }
            // A face of the only body a new Scale starts with would take that body out again.
            if let (PickField::Bodies, ModelingOperation::Scale(scale)) = (field, &mut *operation) {
                scale.bodies.clear();
            }
            let before = operation.clone();
            field.read(operation, &mut picks, context);
            // A pick of what the field already holds, like the only body for Move, counts as taken.
            let kept = !no_picks(&picks) && field.summary(operation).is_some();
            if *operation == before && !kept {
                continue;
            }
            took = true;
            // Faces stand for their edges in an edge field.
            if field.mode(operation) == PickMode::Edges
                && !matches!(operation, ModelingOperation::ConvertToSheet(_))
            {
                left.view.selected.retain(|p| p.kind != SubshapeKind::Face);
            }
            if !faces_cut {
                left.view
                    .selected
                    .retain(|p| picks.view.selected.iter().all(|q| q.name != p.name));
            }
            left.view.picked_regions.retain(|(sketch, region)| {
                picks
                    .view
                    .picked_regions
                    .iter()
                    .all(|(s, r)| s != sketch || r.key != region.key)
            });
            left.view
                .selected_datums
                .retain(|d| !picks.view.selected_datums.contains(d));
            left.view
                .picked_curves
                .retain(|c| !picks.view.picked_curves.contains(c));
            left.view
                .picked_points
                .retain(|p| !picks.view.picked_points.contains(p));
            left.view
                .picked_snaps
                .retain(|p| !picks.view.picked_snaps.contains(p));
            if field == PickField::Center {
                left.view.picked_curves.retain(|&(sketch, curve)| {
                    curve_center(context, sketch, curve).is_none_or(|point| {
                        !picks
                            .view
                            .picked_points
                            .contains(&PointPick::Sketch { sketch, point })
                    })
                });
            }
            if field == PickField::Centers {
                let faces = &picks.view.picked_points;
                left.view.selected.retain(|p| {
                    !faces.iter().any(
                        |point| matches!(point, PointPick::Face { face, .. } if face.name == p.name),
                    )
                });
                left.view.selected.retain(|p| {
                    p.kind != SubshapeKind::Edge
                        || (context.circle_center)(&p.reference(), None).is_none()
                });
                left.view
                    .picked_curves
                    .retain(|&(sketch, curve)| curve_center(context, sketch, curve).is_none());
            }
            if let (true, ModelingOperation::Datum(datum)) = (field.mode_is_points(), &*operation) {
                drop_centers(&mut left.view, datum.kind.points(), context);
            }
            if field.picks_bodies() {
                body = None;
            }
            if field == PickField::Features {
                row_faces = &[];
            }
        }
        Filled {
            took,
            dropped: describe(&left, body.is_some()),
            only_region: None,
            faces: Vec::new(),
        }
    }

    /// The picks no tool field takes when `face` or `datum` alone is used, as [`Filled::dropped`] says them.
    pub fn dropped_besides(&self, face: Option<&TopoName>, datum: Option<Uuid>) -> Option<String> {
        let mut left = self.picks.clone();
        left.view.selected.retain(|p| Some(&p.name) != face);
        left.view.selected_datums.retain(|d| Some(*d) != datum);
        describe(&left, self.body.is_some())
    }

    /// The datum picked first in the view.
    pub fn first_datum(&self) -> Option<Uuid> {
        self.picks.view.selected_datums.first().copied()
    }
}

/// What filling a new step's fields from a [`Preselection`] did.
#[derive(Debug, Default)]
pub struct Filled {
    /// A field took a pick.
    pub took: bool,
    /// The picks no field took, as "2 edges and 1 region".
    pub dropped: Option<String>,
    /// The only region of a sketch with projections, which the step picked by itself.
    pub only_region: Option<RegionRef>,
    /// The picked faces that stand for edges of a Fillet or Chamfer, one for each of those edges.
    pub faces: Vec<ChamferSide>,
}

/// The picks of `state`, and a selected body row when `body`, counted by kind.
pub fn describe(state: &ModelingViewportState, body: bool) -> Option<String> {
    let count = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let of_kind = |kind| {
        state
            .view
            .selected
            .iter()
            .filter(|p| p.kind == kind)
            .count()
    };
    let parts: Vec<String> = [
        count(of_kind(SubshapeKind::Face), "face", "faces"),
        count(of_kind(SubshapeKind::Edge), "edge", "edges"),
        count(state.view.selected_datums.len(), "plane", "planes"),
        count(state.view.picked_regions.len(), "region", "regions"),
        count(state.view.picked_curves.len(), "curve", "curves"),
        count(state.view.picked_points.len(), "point", "points"),
        count(state.view.picked_snaps.len(), "snap", "snaps"),
        body.then(|| "1 body".into()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| workspace_kit::documents::and_list(&parts))
}

/// The spot the only selected face was clicked at, `None` for one selected without a click on it,
/// like with a box.
pub(super) fn clicked_face(
    view: &modeling_workspace::viewport::state::ViewState,
) -> Option<PointPick> {
    let mut faces = view
        .in_pick_order()
        .filter(|(pick, _)| pick.kind == SubshapeKind::Face);
    let (face, at) = faces.next()?;
    if faces.next().is_some() {
        return None;
    }
    Some(PointPick::Face {
        face: Box::new(face.clone()),
        at: at?.as_dvec3().to_array(),
        round: None,
    })
}

pub(super) fn no_picks(state: &ModelingViewportState) -> bool {
    state.view.selected.is_empty()
        && state.view.selected_datums.is_empty()
        && state.view.picked_regions.is_empty()
        && state.view.picked_curves.is_empty()
        && state.view.picked_points.is_empty()
        && state.view.picked_snaps.is_empty()
}
