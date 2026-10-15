//! Names of inserted documents, and the placement manipulator of drafted
//! moves and reference images.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::draft::DraftBatch;
use crate::part::numbers::{Input, Number, Unit};

use modeling_module::body::BodyId;
use modeling_module::expression::AngleUnit;
use modeling_module::operation::insert::{Insert, InsertTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_workspace::viewport::manipulator::{Handle, Manipulator};
use modeling_workspace::viewport::state::ModelingViewportState;
use std::cell::RefCell;
use std::collections::HashMap;
use uuid::Uuid;

/// The name a step shows, which for an unnamed insert follows its source.
pub fn step_title(
    view: &project::ProjectView,
    bodies: &SourceBodies,
    steps: &[Step],
    step: &Step,
) -> String {
    match &step.operation {
        ModelingOperation::Insert(insert) if step.name.is_empty() => {
            let mut name = source_name(view, insert);
            if let InsertTarget::Body(id) = &insert.target {
                let body = modeling_workspace::inserts::design_of(view, insert.source)
                    .and_then(|design| design.body_name(id))
                    .map(str::to_string)
                    .or_else(|| {
                        bodies
                            .of(view, insert.source)
                            .into_iter()
                            .find(|(b, _)| b == id)
                            .map(|(_, name)| name)
                    })
                    .unwrap_or_else(|| "Missing part".into());
                name = format!("{name} / {body}");
            }
            let instances: Vec<Uuid> = steps
                .iter()
                .filter(|s| {
                    matches!(&s.operation, ModelingOperation::Insert(other)
                        if other.source == insert.source && other.target == insert.target)
                })
                .map(|s| s.id)
                .collect();
            match instances.iter().position(|id| *id == step.id) {
                Some(index)
                    if instances.len() > 1 && name.ends_with(|c: char| c.is_ascii_digit()) =>
                {
                    format!("{name} ({})", index + 1)
                }
                Some(index) if instances.len() > 1 => format!("{name} {}", index + 1),
                _ => name,
            }
        }
        _ => step.name.clone(),
    }
}

fn source_name(view: &project::ProjectView, insert: &Insert) -> String {
    view.open_document(insert.source)
        .map_or_else(|| "Missing document".into(), |d| d.name().into_owned())
}

/// The bodies of each document built to its end, kept until a design the build read changes.
#[derive(Debug, Default)]
pub struct SourceBodies(RefCell<HashMap<project::DocumentId, Listing>>);

#[derive(Debug)]
struct Listing {
    read: Vec<(project::DocumentId, Option<PersistentData>)>,
    bodies: Vec<(BodyId, String)>,
}

impl SourceBodies {
    /// The bodies of `document` in `view`, oldest first, with their default names.
    pub fn of(
        &self,
        view: &project::ProjectView,
        document: project::DocumentId,
    ) -> Vec<(BodyId, String)> {
        use modeling_workspace::inserts::design_of;
        if let Some(listing) = self.0.borrow().get(&document) {
            if listing
                .read
                .iter()
                .all(|(d, design)| design_of(view, *d) == design.as_ref())
            {
                return listing.bodies.clone();
            }
        }
        let root = design_of(view, document);
        let read = RefCell::new(vec![(document, root.cloned())]);
        let inserts = modeling_workspace::inserts::ViewInputs::new(
            document,
            |d| {
                let design = design_of(view, d).cloned();
                read.borrow_mut().push((d, design.clone()));
                design
            },
            |id| view.attachment(id).cloned(),
        );
        let built = root.map(|design| design.build_with(&inserts).bodies);
        drop(inserts);
        let built = built.unwrap_or_default();
        let bodies: Vec<(BodyId, String)> = built
            .iter()
            .map(|b| (b.id.clone(), b.default_name()))
            .collect();
        self.0.borrow_mut().insert(
            document,
            Listing {
                read: read.into_inner(),
                bodies: bodies.clone(),
            },
        );
        bodies
    }
}

impl PartWorkspace {
    pub(crate) fn step_title(cx: &ViewCx<'_>, step: &Step) -> String {
        let mut steps = Vec::new();
        if matches!(step.operation, ModelingOperation::Insert(_)) {
            steps = Self::steps(cx);
            if let Some(draft) = Self::draft(cx) {
                draft.splice_into(&mut steps);
            }
        }
        step_title(cx.view, &cx.shared.source_bodies, &steps, step)
    }

    pub(crate) fn insert_source_name(cx: &ViewCx<'_>, insert: &Insert) -> String {
        source_name(cx.view, insert)
    }

    /// Shows the manipulator on the drafted insert unless it is grounded, the moved body or image.
    pub(crate) fn sync_manipulator(cx: &ViewCx<'_>) {
        let resolved = Self::draft(cx).and_then(|d| Self::persistent(cx).resolve(&d.step).ok());
        let drafted = resolved.and_then(|step| match step.operation {
            ModelingOperation::Insert(insert) if !insert.grounded => Some(Manipulator {
                step: step.id,
                placement: insert.placement,
                pivot: [0.0; 3],
                plane: None,
            }),
            ModelingOperation::Move(m) if m.body.is_some() => Some(Manipulator {
                step: step.id,
                placement: m.placement,
                pivot: m.pivot,
                plane: None,
            }),
            ModelingOperation::ReferenceImage(image) => {
                Self::image_manipulator(cx, step.id, &image)
            }
            _ => None,
        });
        let dialog = Self::dialog_cover(cx);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if drafted.is_none() {
                    s.manipulator_drag = None;
                    s.manipulator_hover = None;
                }
                // An image appears once its plane is picked, so it is framed then.
                if let Some(image) = drafted.filter(|m| {
                    m.plane.is_some() && s.manipulator.is_none_or(|old| old.step != m.step)
                }) {
                    s.fit_if_covered = Some((image.step, dialog));
                }
                s.manipulator = drafted;
            });
    }

    /// Moves the drafted insert where the manipulator was dragged, one draft undo step per drag.
    pub(crate) fn apply_manipulator_moves(&mut self, cx: &mut Cx<'_>) {
        let Some(moved) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.manipulator_moved.take())
            .flatten()
        else {
            return;
        };
        if Self::draft(&cx.read()).map(|d| d.step.id) != Some(moved.step) {
            return;
        }
        if moved.first {
            self.draft_batch = None;
            self.load_numbers();
        }
        let before = Self::draft(&cx.read())
            .and_then(|d| Self::persistent(&cx.read()).resolve(&d.step).ok())
            .map(|step| step.operation);
        self.edit_draft_in(cx, Some(DraftBatch::Placement), |op| match op {
            ModelingOperation::Insert(insert) => insert.placement = moved.placement,
            ModelingOperation::Move(m) => m.placement = moved.placement,
            ModelingOperation::ReferenceImage(image) => {
                let [x, y, _] = moved.placement.translation;
                image.center = [x, y];
                image.rotation_deg = moved.placement.rotation_deg[2];
            }
            _ => {}
        });
        // The dragged value replaces the expression of each placement number it changes.
        let after = Self::draft(&cx.read()).map(|d| d.step.operation.clone());
        if let (Some(before), Some(after)) = (before, after) {
            for number in Number::of(&after) {
                if number.get(&before) != number.get(&after) {
                    Self::set_step_expression(cx, moved.step, Input::Number(*number), None);
                }
            }
        }
    }

    /// The value of the manipulator or value handle drag next to the cursor.
    pub(crate) fn drag_label<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        // The manipulator shows how far it moved, a value handle the value itself.
        let (unit, value, signed) = if let Some(drag) = &state.manipulator_drag {
            let unit = match drag.handle {
                Handle::Ring(_) => Unit::Degree,
                Handle::Arrow(_) | Handle::Center => Unit::Millimeter,
            };
            (unit, drag.value, true)
        } else {
            let drag = state.value_drag.as_ref()?;
            (drag.handle.number.unit(), drag.value, false)
        };
        let sign = if signed && value > 0.0 { "+" } else { "" };
        let value = Self::value_text(cx, unit, value);
        let units = Self::units(cx);
        let label = match (unit, units.angle) {
            (Unit::Degree, AngleUnit::Degree) => format!("{sign}{value}\u{b0}"),
            (Unit::Degree, AngleUnit::Radian) => format!("{sign}{value} rad"),
            _ => format!("{sign}{value} {}", units.length.suffix()),
        };
        let bounds = cx.viewport.bounds();
        let at = state.cursor_position;
        Some(
            iced::widget::container(icara::tip(label))
                .padding(iced::Padding {
                    top: bounds.y + at.y + 18.0,
                    left: bounds.x + at.x + 14.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }
}
