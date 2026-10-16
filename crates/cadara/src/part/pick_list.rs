//! The pick list a held press opens over the view, to choose one of the
//! overlapping faces, edges, regions, curves and planes under it.

use crate::part::{Message, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::SubshapeKind;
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
                let open = s.pick_list.is_some();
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
            .pick_list?;
        let items: Vec<icara::MenuItem<Message>> = list
            .candidates
            .iter()
            .enumerate()
            .map(|(i, candidate)| {
                icara::menu_item(
                    Self::candidate_label(cx, candidate),
                    Some(Message::PickList(PickListMessage::Choose(i))),
                )
                .on_enter(Message::PickList(PickListMessage::Hover(Some(i))))
            })
            .collect();
        let window = cx.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            (list.at.x + 8.0).clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            (list.at.y + 8.0).clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| Message::PickList(PickListMessage::Hover(None)),
            Message::PickList(PickListMessage::Close),
        ))
    }

    /// What a pick list entry shows: the kind of thing and the step it comes from.
    pub(crate) fn candidate_label(cx: &ViewCx<'_>, candidate: &PickCandidate) -> String {
        let steps = Self::steps(cx);
        let name = |id: Uuid| steps.iter().find(|s| s.id == id).map(|s| s.name.clone());
        let of = |kind: &str, step: Uuid| {
            name(step).map_or_else(|| kind.to_string(), |step| format!("{kind} of {step}"))
        };
        match candidate {
            PickCandidate::Pick(hit) if hit.kind == SubshapeKind::Face => of("Face", hit.name.step),
            PickCandidate::Pick(hit) => of("Edge", hit.name.step),
            PickCandidate::Region(sketch, _) => of("Region", *sketch),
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
                        SketchEntity::ProjectedEdge { .. } => "Projected edge",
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
