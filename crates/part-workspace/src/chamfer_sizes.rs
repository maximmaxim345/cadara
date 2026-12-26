//! What sizes a Chamfer: one distance, two of them or a distance and an angle, and the faces the distance lies on.

use crate::numbers::Number;
use crate::params::{ChamferType, DraftMessage};
use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::chamfer::{
    Chamfer, ChamferSide, ChamferTarget, SecondSize, Uneven,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Draft;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::SelectedPick;
use std::f64::consts::FRAC_PI_4;
use workspace::Read;

const fn type_of(chamfer: &Chamfer) -> ChamferType {
    match &chamfer.uneven {
        None => ChamferType::Equal,
        Some(uneven) => match uneven.size {
            SecondSize::Distance(_) => ChamferType::Two,
            SecondSize::Angle(_) => ChamferType::Angle,
        },
    }
}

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

/// Gives every edge of a chamfer with a second size the face its distance lies on, keeping those that have one.
/// An edge without one takes the face `clicked` for it, also with the flip on.
fn follow_sides(
    operation: &mut ModelingOperation,
    clicked: &[ChamferSide],
    model: Option<&BuiltModel>,
) {
    let (ModelingOperation::Chamfer(chamfer), Some(model)) = (operation, model) else {
        return;
    };
    let ChamferTarget::Edges(edges) = &chamfer.target;
    if let Some(uneven) = &mut chamfer.uneven {
        let stored = |side: &&ChamferSide| uneven.sides.iter().any(|s| s.edge == side.edge);
        // The faces clicked last come first, so they decide for the chains they lie on.
        let mut known: Vec<ChamferSide> = clicked.iter().filter(|s| !stored(s)).cloned().collect();
        if uneven.flip && !known.is_empty() {
            known = model.chamfer_sides_across(&known);
        }
        known.extend(uneven.sides.iter().cloned());
        uneven.sides = model.chamfer_sides(edges, &known);
    }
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
        let current = type_of(chamfer);
        let segment = |label, of| {
            icara::segment_button(
                label,
                current == of,
                Some(Message::Draft(DraftMessage::SetChamferType(of))),
            )
        };
        let as_fillet = match current {
            ChamferType::Equal => None,
            ChamferType::Two => {
                Some("A fillet takes the Distance as its radius and drops Distance 2.")
            }
            ChamferType::Angle => {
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
                    segment("Equal", ChamferType::Equal),
                    segment("Two sizes", ChamferType::Two),
                    segment("Size + angle", ChamferType::Angle),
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
        if let ModelingOperation::Chamfer(Chamfer {
            uneven: Some(uneven),
            ..
        }) = operation
        {
            uneven
                .sides
                .retain(|side| clicked.iter().all(|c| c.edge != side.edge));
        }
        let mut known = clicked.clone();
        known.extend(faces_clicked(&self.face_clicks, draft, 0));
        follow_sides(operation, &known, model);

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
    pub(crate) fn set_chamfer_type(&mut self, cx: &mut Cx<'_>, of: ChamferType) {
        let Some(ModelingOperation::Chamfer(chamfer)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        Self::keep_edge_kind(&cx.read());
        if type_of(&chamfer) == of {
            return;
        }
        self.end_typing(cx);
        let size = match of {
            ChamferType::Equal => None,
            ChamferType::Two => Some(SecondSize::Distance(chamfer.distance)),
            ChamferType::Angle => Some(SecondSize::Angle(FRAC_PI_4)),
        };
        let model = self.edges_picked_on(&cx.read());
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let (since, mut sides, flip) = uneven_before(&draft)
            .map_or_else(Default::default, |(at, uneven)| {
                (at + 1, uneven.sides.clone(), uneven.flip)
            });
        let clicked = faces_clicked(&self.face_clicks, &draft, since);
        sides.retain(|side| clicked.iter().all(|c| c.edge != side.edge));
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Chamfer(c) = op {
                c.uneven = size.map(|size| Box::new(Uneven { size, sides, flip }));
            }
            follow_sides(op, &clicked, model.as_deref());
        });
        self.dialog.batch.end();
        self.load_numbers();
        self.number_target = match of {
            ChamferType::Equal => None,
            ChamferType::Two => Some(Number::SecondDistance),
            ChamferType::Angle => Some(Number::ChamferAngle),
        };
    }

    /// Puts the distance of the drafted chamfer on the other face of every edge.
    pub(crate) fn flip_chamfer(&mut self, cx: &mut Cx<'_>) {
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Chamfer(Chamfer {
                uneven: Some(uneven),
                ..
            }) = op
            {
                uneven.flip = !uneven.flip;
            }
        });
    }

    /// Stores the side of every edge picked before the model it lies on was built.
    pub(crate) fn settle_chamfer_sides(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let mut operation = draft.item.operation.clone();
        let missing = matches!(&operation, ModelingOperation::Chamfer(c) if c.uneven.is_some() && {
            let ChamferTarget::Edges(edges) = &c.target;
            edges.iter().any(|edge| c.sides().iter().all(|side| side.edge != *edge))
        });
        if missing {
            let model = self.edges_picked_on(&cx.read());
            let clicked = faces_clicked(&self.face_clicks, &draft, 0);
            follow_sides(&mut operation, &clicked, model.as_deref());
            self.edit_draft(cx, |op| *op = operation);
        }
    }
}
