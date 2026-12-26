//! The pick list a held press opens over the view, to choose one of the
//! overlapping faces, edges, regions, curves and planes under it.

use crate::{Message, PartWorkspace, ViewCx};
use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_workspace::viewport::pick_list::{self, PickCandidate};
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum PickListMessage {
    /// The pointer entered an entry, `None` for no entry.
    Hover(Option<usize>),
    Choose(usize),
    Close,
}

impl PartWorkspace {
    pub(crate) fn update_pick_list(viewport: &viewport::Viewport, message: &PickListMessage) {
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| match message {
                PickListMessage::Hover(index) => pick_list::hover(s, *index),
                PickListMessage::Choose(index) => pick_list::choose(s, *index),
                PickListMessage::Close => pick_list::close(s),
            });
    }

    /// Closes the open pick list, returning whether one was open.
    pub(crate) fn close_pick_list(viewport: &viewport::Viewport) -> bool {
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let open = s.tools.pick_list.is_some();
                pick_list::close(s);
                open
            })
            .unwrap_or_default()
    }

    /// The open pick list as a menu at the held press.
    pub(crate) fn pick_list_layer<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let list = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .tools
            .pick_list
            .clone()?;
        let items: Vec<icara::MenuItem<Message>> = Self::candidate_labels(cx, &list.candidates)
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                icara::menu_item(label, Some(Message::PickList(PickListMessage::Choose(i))))
                    .on_enter(Message::PickList(PickListMessage::Hover(Some(i))))
            })
            .collect();
        let size = iced::Size::new(icara::menu::MENU_WIDTH, icara::menu::menu_height(&items));
        let position = list_position(list.at, list.touch, size, cx.viewport.bounds().size());
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| Message::PickList(PickListMessage::Hover(None)),
            Message::PickList(PickListMessage::Close),
        ))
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
        labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                if labels.iter().filter(|l| *l == label).count() < 2 {
                    return label.clone();
                }
                let n = labels[..i].iter().filter(|l| *l == label).count() + 1;
                match label.split_once(" of ") {
                    Some((kind, step)) => format!("{kind} {n} of {step}"),
                    None => format!("{label} {n}"),
                }
            })
            .collect()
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

/// How far a pick list keeps from the finger that held it, so the finger and the
/// picks the list names stay in sight.
const FINGER_CLEARANCE: f32 = 56.0;

/// Where a pick list of `size` opens for a press held at `at`: beside the cursor, or for a
/// finger above it, else below, right or left of it, inside `window`.
fn list_position(
    at: iced::Point,
    touch: bool,
    size: iced::Size,
    window: iced::Size,
) -> iced::Point {
    let clamp = |x: f32, y: f32| {
        iced::Point::new(
            x.clamp(0.0, (window.width - size.width).max(0.0)),
            y.clamp(0.0, (window.height - size.height).max(0.0)),
        )
    };
    if !touch {
        return clamp(at.x + 8.0, at.y + 8.0);
    }
    let centered_x = at.x - size.width / 2.0;
    let centered_y = at.y - size.height / 2.0;
    let above = at.y - FINGER_CLEARANCE - size.height;
    let below = at.y + FINGER_CLEARANCE;
    let right = at.x + FINGER_CLEARANCE;
    let left = at.x - FINGER_CLEARANCE - size.width;
    if above >= 0.0 {
        clamp(centered_x, above)
    } else if below + size.height <= window.height {
        clamp(centered_x, below)
    } else if right + size.width <= window.width {
        clamp(right, centered_y)
    } else if left >= 0.0 {
        clamp(left, centered_y)
    } else {
        clamp(at.x + 8.0, at.y + 8.0)
    }
}
