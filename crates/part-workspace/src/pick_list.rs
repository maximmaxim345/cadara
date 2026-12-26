//! The pick list a held press opens over the view, to choose one of the
//! overlapping faces, edges, regions, curves and planes under it.

use crate::{Message, PartWorkspace, ViewCx};
use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_workspace::viewport::pick_list::PickCandidate;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl PartWorkspace {
    /// The open pick list as a menu at the held press.
    pub(crate) fn pick_list_layer<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        workspace_kit::pick_list::layer(
            cx.viewport,
            |candidates| Self::candidate_labels(cx, candidates),
            Message::PickList,
        )
    }

    /// The body `face` belongs to in the built model.
    pub(crate) fn body_of(cx: &ViewCx<'_>, face: &TopoName) -> Option<BodyId> {
        let model = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .view
            .model
            .clone()?;
        Some(model.0.body_of_face(face)?.id.clone())
    }

    /// What the entries of a pick list show, numbering entries that would read the same
    /// in list order, like `Edge 2 of Extrude 1`.
    pub(crate) fn candidate_labels(cx: &ViewCx<'_>, candidates: &[PickCandidate]) -> Vec<String> {
        let labels: Vec<String> = candidates
            .iter()
            .map(|c| Self::candidate_label(cx, c))
            .collect();
        workspace_kit::pick_list::numbered(&labels)
    }

    /// What a pick list entry shows: the kind of thing and the step it comes from.
    fn candidate_label(cx: &ViewCx<'_>, candidate: &PickCandidate) -> String {
        let steps = Self::steps(cx);
        let name = |id: Uuid| steps.iter().find(|s| s.id == id).map(|s| s.name.clone());
        let of = |kind: &str, step: Uuid| {
            name(step).map_or_else(|| kind.to_string(), |step| format!("{kind} of {step}"))
        };
        match candidate {
            PickCandidate::Pick(hit) if hit.kind == SubshapeKind::Face => {
                Self::thread_label(cx, hit.thread).unwrap_or_else(|| of("Face", hit.name.step))
            }
            PickCandidate::FaceEdges(face, _) => of("Face", face.name.step),
            PickCandidate::Pick(hit) => of("Edge", hit.name.step),
            PickCandidate::Body(face) => Self::body_of(cx, &face.name).map_or_else(
                || "Body".into(),
                |body| Self::part_title(cx, &PartId::Body(body)),
            ),
            PickCandidate::Placed(_) => "Part".into(),
            PickCandidate::Region(sketch, _) => of("Region", *sketch),
            PickCandidate::Point(sketch, _) => of("Point", *sketch),
            PickCandidate::Curve(sketch, entity) => {
                let kind = steps
                    .iter()
                    .find(|s| s.id == *sketch)
                    .and_then(|s| match &s.operation {
                        ModelingOperation::Sketch(sk) => sk
                            .entities
                            .iter()
                            .find(|(id, _)| id == entity)
                            .map(|(_, e)| e),
                        _ => None,
                    })
                    .map_or("Curve", |entity| match entity {
                        SketchEntity::Line { .. } => "Line",
                        SketchEntity::Circle { .. } => "Circle",
                        SketchEntity::Arc { .. } => "Arc",
                        SketchEntity::Ellipse { .. } => "Ellipse",
                        SketchEntity::EllipticalArc { .. } => "Elliptical arc",
                        SketchEntity::Spline { .. } => "Spline",
                        SketchEntity::Curve(_) => "Curve",
                        SketchEntity::Text(_) => "Text",
                        SketchEntity::Projected { .. } => "Projected edge",
                    });
                of(kind, *sketch)
            }
            PickCandidate::Plane(PlaneCandidate::World(plane)) => format!("{plane:?} plane"),
            PickCandidate::Plane(PlaneCandidate::Datum(id)) => {
                name(*id).unwrap_or_else(|| "Datum".into())
            }
            PickCandidate::Plane(PlaneCandidate::Face(face)) => of("Face", face.name.step),
        }
    }
}
