//! What sizes a Chamfer: one distance, two of them or a distance and an angle, and the faces the distance lies on.

use crate::numbers::Number;
use crate::params::DraftMessage;
use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::chamfer::{Chamfer, ChamferSide, ChamferTarget, Uneven};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Draft;
use modeling_module::tool::chamfer::{self, SizeKind};
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::SelectedPick;
use workspace::Read;

/// The edges `operation` rounds or cuts with one size.
pub fn edges_of(operation: &ModelingOperation) -> &[TopoRef] {
    match operation {
        ModelingOperation::Chamfer(Chamfer {
            target: ChamferTarget::Edges(edges),
            ..
        })
        | ModelingOperation::Fillet(Fillet {
            target: FilletTarget::Edges(edges),
            ..
        }) => edges,
        _ => &[],
    }
}

/// The face clicked last for each edge of `operation` among `clicked`, faces with the edges they stand for.
pub fn faces_of_edges(
    operation: &ModelingOperation,
    clicked: &[(SelectedPick, Vec<SelectedPick>)],
) -> Vec<ChamferSide> {
    edges_of(operation)
        .iter()
        .filter_map(|edge| {
            let stands_for = |picks: &[SelectedPick]| {
                picks
                    .iter()
                    .any(|p| p.name == edge.name && p.fingerprint == edge.fingerprint)
            };
            let (face, _) = clicked.iter().rev().find(|(_, edges)| stands_for(edges))?;
            Some(ChamferSide {
                edge: edge.clone(),
                face: face.reference(),
            })
        })
        .collect()
}

/// A click on faces for their edges, kept to put the distance of a chamfer on them when it gets a second size later.
#[derive(Debug, Clone)]
pub struct FaceClick {
    /// How many undo steps the draft had after the click.
    at: usize,
    /// The edges the draft held then.
    held: Vec<TopoRef>,
    /// The face clicked for each of its edges.
    faces: Vec<ChamferSide>,
}

impl FaceClick {
    /// The faces a new step with `operation` was opened with.
    pub fn at_first(operation: &ModelingOperation, faces: Vec<ChamferSide>) -> Self {
        let held = edges_of(operation).to_vec();
        // The step's own edges hold where they were picked, `faces` were found before that.
        let own = |side: ChamferSide| {
            let is_same =
                |e: &&TopoRef| e.name == side.edge.name && e.fingerprint == side.edge.fingerprint;
            let edge = held.iter().find(is_same)?.clone();
            Some(ChamferSide { edge, ..side })
        };
        let faces = faces.into_iter().filter_map(own).collect();
        Self { at: 0, held, faces }
    }
}

/// The operation of `draft` after each of its undo steps, the first as it opened.
fn states(draft: &Draft) -> Vec<&ModelingOperation> {
    let before = draft.history.iter().map(|c| &c.snapshot.operation);
    before
        .chain(std::iter::once(&draft.item.operation))
        .collect()
}

/// The faces of `clicks` made after `since` undo steps, the last clicked first, for the edges `draft` held ever since.
/// An undone click doesn't count until it is redone.
fn faces_clicked(clicks: &[FaceClick], draft: &Draft, since: usize) -> Vec<ChamferSide> {
    let states = states(draft);
    let mut found: Vec<ChamferSide> = Vec::new();
    for click in clicks.iter().rev().filter(|click| click.at >= since) {
        let after = states.get(click.at..).unwrap_or_default();
        // Another edit can have taken the place of an undone click.
        if after.first().is_none_or(|op| edges_of(op) != click.held) {
            continue;
        }
        for side in &click.faces {
            let is_held = after.iter().all(|op| edges_of(op).contains(&side.edge));
            if is_held && found.iter().all(|f| f.edge != side.edge) {
                found.push(side.clone());
            }
        }
    }
    found
}

/// The second size `draft` had last, with the undo steps before that state.
fn uneven_before(draft: &Draft) -> Option<(usize, &Uneven)> {
    let mut states = states(draft).into_iter().enumerate().rev();
    states.find_map(|(at, op)| match op {
        ModelingOperation::Chamfer(c) => Some((at, c.uneven.as_deref()?)),
        _ => None,
    })
}

impl PartWorkspace {
    /// The rows of a drafted chamfer: its type, its edges and its sizes, the distance beside Flip where the sizes differ.
    pub(crate) fn chamfer_rows<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        chamfer: &Chamfer,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, row, text};
        let current = SizeKind::of(chamfer);
        let segment = |label, of| {
            icara::segment_button(
                label,
                current == of,
                Some(Message::Draft(DraftMessage::SetChamferType(of))),
            )
        };
        let as_fillet = match current {
            SizeKind::Equal => None,
            SizeKind::Two => {
                Some("A fillet takes the Distance as its radius and drops Distance 2.")
            }
            SizeKind::Angle => {
                Some("A fillet takes the Distance as its radius and drops the Angle.")
            }
        };
        let mut rows = column![
            as_fillet.map(|note| {
                text(note)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DISABLED_INK)
            }),
            icara::caption(
                "Chamfer type",
                row![
                    segment("Equal", SizeKind::Equal),
                    segment("Two sizes", SizeKind::Two),
                    segment("Size + angle", SizeKind::Angle),
                ],
            ),
            self.pick_field(cx, PickField::Edges, operation),
        ]
        .spacing(3);
        for number in Number::of(operation) {
            let field = self.step_number_field(cx, operation, number);
            rows = rows.push(match &chamfer.uneven {
                Some(uneven) if number == Number::Distance => row![
                    container(field).width(iced::Length::Fill),
                    icara::segment_button(
                        "Flip",
                        uneven.flip,
                        Some(Message::Draft(DraftMessage::FlipChamfer)),
                    ),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Top)
                .into(),
                _ => field,
            });
        }
        rows.into()
    }

    /// Puts the distance of the chamfer `operation`, the next state of `draft`, on each newly clicked one of `faces`
    /// for all its edges, and gives the other edges a side. The clicks are kept for a type with a second size chosen later.
    pub(crate) fn follow_clicked_faces(
        &mut self,
        draft: &Draft,
        operation: &mut ModelingOperation,
        faces: &[(SelectedPick, Vec<SelectedPick>)],
        model: Option<&BuiltModel>,
    ) {
        let clicked = faces_of_edges(operation, faces);
        if let ModelingOperation::Chamfer(chamfer) = operation {
            chamfer::forget_sides(chamfer, &clicked);
            let mut known = clicked.clone();
            known.extend(faces_clicked(&self.face_clicks, draft, 0));
            if let Some(model) = model {
                chamfer::follow_sides(chamfer, &known, model);
            }
        }

        let is_edit = *operation != draft.item.operation;
        let at = draft.history.len() + usize::from(is_edit);
        if is_edit {
            self.face_clicks.retain(|click| click.at < at);
        }
        if !clicked.is_empty() {
            let place = self.face_clicks.partition_point(|click| click.at <= at);
            let click = FaceClick {
                at,
                held: edges_of(operation).to_vec(),
                faces: clicked,
            };
            self.face_clicks.insert(place, click);
        }
    }

    /// Switches what sizes the drafted chamfer. The new size starts so that a square edge keeps its shape, and typing goes to it.
    /// A chamfer that had a second size before gets its faces and its flip back.
    pub(crate) fn set_chamfer_type(&mut self, cx: &mut Cx<'_>, of: SizeKind) {
        let Some(ModelingOperation::Chamfer(chamfer)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        Self::keep_edge_kind(&cx.read());
        if SizeKind::of(&chamfer) == of {
            return;
        }
        self.end_typing(cx);
        let model = self.edges_picked_on(&cx.read());
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let before = uneven_before(&draft);
        let since = before.map_or(0, |(at, _)| at + 1);
        let clicked = faces_clicked(&self.face_clicks, &draft, since);
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Chamfer(c) = op {
                let held = before.map(|(_, uneven)| uneven);
                chamfer::set_size_kind(c, of, chamfer.distance, held, &clicked);
                if let Some(model) = &model {
                    chamfer::follow_sides(c, &clicked, model);
                }
            }
        });
        self.dialog.batch.end();
        self.load_numbers();
        self.number_target = match of {
            SizeKind::Equal => None,
            SizeKind::Two => Some(Number::SecondDistance),
            SizeKind::Angle => Some(Number::ChamferAngle),
        };
    }

    /// Puts the distance of the drafted chamfer on the other face of every edge.
    pub(crate) fn flip_chamfer(&mut self, cx: &mut Cx<'_>) {
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Chamfer(chamfer) = op {
                chamfer::flip(chamfer);
            }
        });
    }

    /// Stores the side of every edge picked before the model it lies on was built.
    pub(crate) fn settle_chamfer_sides(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let ModelingOperation::Chamfer(mut chamfer) = draft.item.operation.clone() else {
            return;
        };
        if chamfer::misses_sides(&chamfer) {
            if let Some(model) = self.edges_picked_on(&cx.read()) {
                let clicked = faces_clicked(&self.face_clicks, &draft, 0);
                chamfer::follow_sides(&mut chamfer, &clicked, &model);
            }
            self.edit_draft(cx, |op| *op = ModelingOperation::Chamfer(chamfer));
        }
    }
}
