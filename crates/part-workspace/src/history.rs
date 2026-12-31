//! Undo and redo of the part on screen and of its open draft.

use crate::{Cx, PartWorkspace, ViewCx};
use workspace::{ChangeName, ItemChange, Read};

use crate::selection::PickField;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::tool::StepTool;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::ProjectView;
use uuid::Uuid;

/// Why Undo does nothing in a sketch without edits of its own.
pub const SKETCH_UNDO_TIP: &str =
    "Nothing to undo in this sketch. Finish it to undo earlier changes.";

const fn suppressed_step(transaction: &ModelingTransaction) -> Option<uuid::Uuid> {
    match transaction {
        ModelingTransaction::Suppress { step_id, .. } => Some(*step_id),
        _ => None,
    }
}

/// The name of the folder holding exactly `steps`.
fn whole_folder<'a>(data: &'a PersistentData, steps: &[uuid::Uuid]) -> Option<&'a str> {
    data.folders()
        .iter()
        .find(|f| f.steps.len() == steps.len() && f.steps.iter().all(|s| steps.contains(s)))
        .map(|f| f.name.as_str())
}

impl PartWorkspace {
    /// Steps the change log one entry back or forward, naming what changed.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn undo_redo(&mut self, cx: &mut Cx<'_>, undo: bool) -> Option<String> {
        Self::hover_named(&cx.read(), None);
        if Self::draft(&cx.read()).is_some() {
            if undo && self.new_file.take().is_some() {
                return Some("Undid the new file".into());
            }
            if undo && Self::sketch_undo_empty(&cx.read()) {
                self.notify(SKETCH_UNDO_TIP.into());
                return None;
            }
            self.drop_ruler_edit(&cx.read());
            if Self::armed_constraint(&cx.read()).is_some() {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
            let before = Self::draft(&cx.read()).map(|d| d.item.clone());
            Self::commit_writes(cx, StepTool::undo(&mut self.dialog, !undo));
            let changed = Self::draft(&cx.read()).map(|d| &d.item) != before.as_ref();
            if changed
                && Self::end_preview_hold(cx)
                && !Self::draft(&cx.read()).is_some_and(|d| {
                    self.active_field
                        .is_some_and(|f| f.hides_preview(&d.item.operation))
                })
            {
                Self::commit_session(cx, SessionChange::SetDraftPreview(true));
            }
            let name = Self::draft(&cx.read()).map(|d| d.item.name.clone());
            if let Some(name) = name.clone() {
                self.rename_draft = name;
            }
            self.load_numbers();
            self.sync_offset_input(&cx.read());
            let after = Self::draft(&cx.read()).map(|d| d.item.clone());
            let held = |field: PickField, step: Option<&Step>| {
                step.and_then(|s| field.summary(&s.operation))
            };
            let fields: Vec<PickField> = after.as_ref().map_or_else(Vec::new, |s| {
                PickField::fields(&s.operation)
                    .into_iter()
                    .chain(self.dialog.end_face_pending.then_some(PickField::EndFace))
                    .collect()
            });
            // The last one, as a pick of an Align's From also fills its Body.
            let one_pick = fields
                .iter()
                .copied()
                .rfind(|&f| f.takes_one() && held(f, before.as_ref()) != held(f, after.as_ref()));
            // An undo or redo that empties a one-pick field picks into it again, one that fills it ends picking.
            match one_pick {
                Some(field) if held(field, after.as_ref()).is_none() => {
                    self.activate_field(cx, field);
                }
                Some(field) if self.active_field == Some(field) => self.deactivate_field(cx),
                _ => match self.active_field {
                    // An undo of a type switch can take away the field that was picking.
                    Some(field) if after.is_some() && !fields.contains(&field) => {
                        self.deactivate_field(cx);
                        if let Some(field) = after
                            .as_ref()
                            .and_then(|s| PickField::opening(&s.operation))
                        {
                            self.activate_field(cx, field);
                        }
                    }
                    Some(field) => self.activate_field(cx, field),
                    None => {}
                },
            }
            return name
                .filter(|_| changed)
                .map(|name| workspace_kit::history::draft_notice(undo, &name));
        }
        if undo {
            if let Some(notice) = self.reopen_cancelled(cx) {
                return Some(notice);
            }
        }
        let before = Self::steps(&cx.read());
        let data_before = Self::persistent(&cx.read()).clone();
        let view_before = std::sync::Arc::clone(cx.view);
        let reached = self.history_name(&cx.read(), !undo);
        let units = Self::units(&cx.read());
        let of_material =
            Self::material_change_name(&cx.read(), cx.project.history_changes_in(cx.data, !undo))
                .is_some();
        let setup_before = Self::views_setup(&cx.read()).cloned();
        cx.step_history(!undo);
        let after = Self::steps(&cx.read());
        // Only a step that makes a body counts, so the flag never waits for one the user makes next.
        let brings_body = after.iter().any(|s| {
            !s.suppressed
                && !matches!(
                    s.operation,
                    ModelingOperation::Sketch(_)
                        | ModelingOperation::Datum(_)
                        | ModelingOperation::ReferenceImage(_)
                )
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.body_from_history = brings_body;
            });
        let named = |steps: &[modeling_module::persistent_data::Step]| -> Vec<_> {
            steps
                .iter()
                .map(|s| (s.id, s.name.clone(), s.clone()))
                .collect()
        };
        let (was, now) = (named(&before), named(&after));
        let suppressed = before.iter().any(|b| {
            after
                .iter()
                .any(|a| a.id == b.id && a.suppressed != b.suppressed)
        });
        let several = before.len().abs_diff(after.len()) > 1;
        let notice = reached
            .clone()
            .filter(|_| suppressed || of_material || several)
            .map(|name| workspace_kit::history::reached_notice(undo, &name))
            .or_else(|| workspace_kit::history::change_notice(undo, &was, &now))
            .or_else(|| workspace_kit::history::rename_notice(undo, &view_before, cx.view, cx.data))
            .or_else(|| {
                workspace_kit::views::Views::undo_notice(
                    undo,
                    reached.as_deref(),
                    setup_before.as_ref(),
                    Self::views_setup(&cx.read()),
                )
            })
            .or_else(|| workspace_kit::history::moved_notice(undo, &was, &now, reached.clone()))
            .or_else(|| {
                reached
                    .filter(|_| {
                        let read = cx.read();
                        let data = Self::persistent(&read);
                        data.parameters() != data_before.parameters()
                            || data.folders() != data_before.folders()
                            || Self::units(&read) != units
                    })
                    .map(|name| workspace_kit::history::reached_notice(undo, &name))
            })
            .or_else(|| {
                (*Self::persistent(&cx.read()) != data_before)
                    .then(|| workspace_kit::history::last_change_notice(undo))
            });
        Self::carry_rollback_over(cx, &before);
        // Undo can remove the sketch being edited: leave sketch mode
        // instead of editing a step that no longer exists.
        if let Some(active) = Self::session(&cx.read()).active_sketch {
            if !Self::steps(&cx.read()).iter().any(|s| s.id == active) {
                Self::commit_session(cx, SessionChange::LeaveSketch);
            }
        }
        // The selected step can vanish the same way, taking its dialog.
        if let Some(selected) = self.selected_step {
            if !Self::steps(&cx.read()).iter().any(|s| s.id == selected) {
                self.selected_step = None;
            }
        }
        self.drop_vanished_picks(&cx.read());
        notice
    }

    /// The step or change Undo, or Redo for `redo`, would reach, as its tip names it.
    pub(crate) fn history_name(&self, cx: &ViewCx<'_>, redo: bool) -> Option<String> {
        self.changes_name(cx, &[], cx.project.history_changes_in(cx.data, redo))
            .map(|change| change.name)
    }

    /// What `changes` did to the part or its views, as the tip of Undo names it, with each step by its name in
    /// the view of `cx`, else in the first of `others` holding it.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn changes_name(
        &self,
        cx: &ViewCx<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        use modeling_module::persistent_data::{
            Delete, ModelingTransaction as T, Rename, RenameBody, Reorder,
        };
        use module::DataSection;
        if let Some(name) = Self::material_change_name(cx, changes) {
            return Some(name.into());
        }
        let step = |id: Uuid| {
            std::iter::once(&**cx.view)
                .chain(others.iter().copied())
                .filter_map(|view| view.open_data_by_id::<ModelingModule>(cx.data))
                .find_map(|part| part.persistent.steps().iter().find(|step| step.id == id))
                .map(|step| step.name.clone())
        };
        let own = || {
            changes
                .iter()
                .filter_map(|c| c.transaction::<ModelingModule>())
                .filter(|(data, _)| *data == cx.data)
                .map(|(_, transaction)| transaction)
        };
        // Several rows changed at once count their steps in place of one name.
        let several = |same: fn(&T) -> bool| {
            let count = own().filter(|t| same(t)).count();
            (count > 1).then(|| format!("{count} steps"))
        };
        let folder_name = |id: &uuid::Uuid, stored: &str| {
            Self::persistent(cx)
                .folder(*id)
                .map_or_else(|| stored.to_owned(), |f| f.name.clone())
        };
        own()
            .next()
            .map(|transaction| {
                let named = match transaction {
                    T::Create(create) => Some(ChangeName {
                        name: create.name.clone(),
                        item: Some(ItemChange::Added),
                    }),
                    T::Rename(Rename { new_name, .. })
                    | T::RenameBody(RenameBody { new_name, .. })
                    | T::RenameFolder { new_name, .. }
                    | T::RenameParameter { to: new_name, .. } => {
                        Some(workspace_kit::history::renaming(new_name).into())
                    }
                    T::Delete(Delete { name, .. }) => {
                        let several = several(|t| matches!(t, T::Delete(_)));
                        let deleted = several.as_deref().unwrap_or(name);
                        Some(workspace_kit::history::deleting(deleted).into())
                    }
                    T::DeleteParameter { name, .. } => {
                        Some(workspace_kit::history::deleting(name).into())
                    }
                    T::SetParameter(parameter) => Some(
                        workspace_kit::history::setting(
                            &parameter.name,
                            &workspace_kit::parameters::shown_expression(
                                &self.parameter_reads(cx),
                                parameter,
                            ),
                        )
                        .into(),
                    ),
                    T::Group { id, name, .. } => {
                        Some(workspace_kit::history::grouping(&folder_name(id, name)).into())
                    }
                    T::Ungroup { name, .. } => {
                        Some(workspace_kit::history::ungrouping(name).into())
                    }
                    T::MoveFolder { id, .. } => {
                        Some(workspace_kit::history::moving(&folder_name(id, "a folder")).into())
                    }
                    // Several at once join one folder.
                    T::Reorder(Reorder {
                        folder: Some(folder),
                        ..
                    }) if several(|t| matches!(t, T::Reorder(_))).is_some() => {
                        Some(workspace_kit::history::grouping(&folder_name(folder, "steps")).into())
                    }
                    T::Reorder(Reorder { id, .. }) => {
                        step(*id).map(|name| workspace_kit::history::moving(&name).into())
                    }
                    T::Suppress {
                        step_id,
                        suppressed,
                    } => several(|t| matches!(t, T::Suppress { .. }))
                        .map(|several| {
                            let ids: Vec<Uuid> = own().filter_map(suppressed_step).collect();
                            whole_folder(Self::persistent(cx), &ids)
                                .map_or(several, ToOwned::to_owned)
                        })
                        .or_else(|| step(*step_id))
                        .map(|name| workspace_kit::history::suppressing(&name, *suppressed).into()),
                    T::Edit { step_id, .. }
                    | T::SetExpression { step_id, .. }
                    | T::ReplaceReferences { step_id, .. }
                    | T::MarkPieces { step_id, .. } => step(*step_id).map(|name| ChangeName {
                        name,
                        item: Some(ItemChange::Edited),
                    }),
                    T::SetUnits(units) => Some(workspace_kit::units::change_name(*units).into()),
                    T::SetBodyMaterial(_) | T::ClearBody(_) | T::SetFlatPattern { .. } => None,
                };
                named.unwrap_or_else(|| {
                    let name = PersistentData::undo_history_name(transaction);
                    workspace_kit::history::change_name(&name).into()
                })
            })
            .or_else(|| workspace_kit::history::rename_name(changes, cx.data).map(ChangeName::from))
            .or_else(|| workspace_kit::history::units_name(changes).map(ChangeName::from))
            .or_else(|| {
                self.views
                    .history_name(changes, Self::views_setup(cx))
                    .map(ChangeName::from)
            })
    }

    /// Whether the sketch being edited has no edits of its own to undo.
    pub(crate) fn sketch_undo_empty(cx: &ViewCx<'_>) -> bool {
        Self::session(cx)
            .active_sketch
            .is_some_and(|id| Self::drafting(cx, id))
            && Self::draft(cx).is_some_and(|d| d.history.is_empty())
    }

    /// Keeps the steps the bar rolled back rolled back after the steps changed from `before`.
    pub(crate) fn carry_rollback_over(
        cx: &mut Cx<'_>,
        before: &[modeling_module::persistent_data::Step],
    ) {
        let (rollback, removed) =
            Self::session(&cx.read()).carried_over(before, &Self::steps(&cx.read()));
        if rollback != Self::session(&cx.read()).rollback {
            Self::commit_session(cx, SessionChange::SetRollback(rollback));
        }
        if removed != Self::session(&cx.read()).removed_rolled_back {
            Self::commit_session(cx, SessionChange::SetRemovedRolledBack(removed));
        }
    }
}
