//! Folders of the Design tree: their rows, grouping steps and moving rows
//! (`docs/specs/design-panel.md`, Folders).

use crate::design_panel::{
    held_press, name_editor, picked_steps, MenuTarget, RenameTarget, RowTip, StepMessage,
};
use crate::row_selection::RowSelection;
#[cfg(debug_driver)]
use crate::tree_rows::TreeRow;
use crate::tree_rows::{RowMove, ShownFolder, TreeRows};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::{menu_item, DropLine, RailMark, RowState};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Reorder, Step};
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::{Rollback, SessionChange, StepDraft};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::borrow::Cow;
use std::ops::Range;
use uuid::Uuid;
use workspace::Read;

/// What grouping the selected steps does.
enum Grouping {
    /// Puts the steps at these places into a new folder.
    New(Range<usize>),
    /// Adds the steps around a folder, up to these places, to it.
    Join(Uuid, Range<usize>),
}

/// The first error among `steps`, else the first warning, each naming its step, `None` for an
/// open folder, whose steps show their own.
pub fn folder_signs(
    steps: &[Step],
    open: bool,
    signs: impl Fn(&Step) -> (Option<String>, Option<String>),
) -> (Option<String>, Option<String>) {
    if open {
        return (None, None);
    }
    let mut warning = None;
    for step in steps {
        let named = |text: String| format!("{}: {text}", step.name);
        let (error, warned) = signs(step);
        if error.is_some() {
            return (error.map(named), None);
        }
        warning = warning.or_else(|| warned.map(named));
    }
    (None, warning)
}

impl PartWorkspace {
    /// The rows of the tree as it draws, the open draft's among them.
    pub(crate) fn tree_rows(&self, cx: &ViewCx<'_>) -> TreeRows {
        let mut steps = Cow::Borrowed(Self::persistent(cx).steps());
        let draft = Self::draft(cx);
        if let Some(draft) = draft {
            draft.splice_into(steps.to_mut());
        }
        let drafted = draft.and_then(|d| steps.iter().position(|s| s.id == d.item.id));
        let cursor = Self::cursor(cx, &steps);
        let picked: Vec<usize> = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| picked_steps(&s))
            .iter()
            .filter_map(|id| steps.iter().position(|s| s.id == *id))
            .collect();
        let named = match self.renaming.as_ref().map(|r| &r.target) {
            Some(RenameTarget::Folder(id)) => Some(*id),
            _ => None,
        };
        let collapsed = &Self::user(cx).collapsed_folders;
        TreeRows::new(
            &steps,
            Self::persistent(cx).folders(),
            |id| collapsed.contains(&id),
            |id, places| {
                (places.start < cursor && cursor < places.end)
                    || drafted.is_some_and(|at| places.contains(&at))
                    || picked.iter().any(|at| places.contains(at))
                    || named == Some(id)
                    || self.kept_open.as_ref().is_some_and(|k| k.contains(&id))
                    || (self.rows.holds(id)
                        && steps[places.clone()]
                            .iter()
                            .any(|s| self.rows.contains(s.id)))
            },
        )
    }

    /// The folders that show their steps whatever the user chose.
    pub(crate) fn held_folders(&self, cx: &ViewCx<'_>) -> Vec<Uuid> {
        let rows = self.tree_rows(cx);
        let held = rows.folders().iter().filter(|f| f.held);
        held.map(|f| f.id).collect()
    }

    /// The steps the row of the step or folder `id` stands for, in timeline order.
    pub(crate) fn row_steps(cx: &ViewCx<'_>, id: Uuid) -> Vec<Uuid> {
        let data = Self::persistent(cx);
        if data.steps().iter().any(|s| s.id == id) {
            return vec![id];
        }
        data.folder(id).map_or_default(|f| f.steps.clone())
    }

    /// The places of the steps the row of the step or folder `id` stands for.
    fn row_places(data: &PersistentData, id: Uuid) -> Option<Range<usize>> {
        let step = data.steps().iter().position(|s| s.id == id);
        step.map(|at| at..at + 1).or_else(|| data.folder_places(id))
    }

    /// The folder whose row is selected alone.
    pub(crate) fn selected_folder(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let data = Self::persistent(cx);
        let folder = data.folder(self.rows.lead()?)?;
        let exact = !folder.steps.is_empty() && self.rows.ids(data.steps()) == folder.steps;
        exact.then_some(folder.id)
    }

    /// Selects from the last row clicked to the one of `id`.
    pub(crate) fn select_rows_to(&mut self, cx: &ViewCx<'_>, id: Uuid) {
        let data = Self::persistent(cx);
        self.rows
            .extend(data.steps(), |row| Self::row_places(data, row), id);
    }

    /// Takes the steps of collapsed folders out of the selection unless all of a folder are
    /// selected, so nothing acts on a row that shows nowhere.
    pub(crate) fn drop_hidden_rows(&mut self, cx: &ViewCx<'_>) {
        let rows = self.tree_rows(cx);
        for folder in rows.folders().iter().filter(|f| !f.open) {
            let steps = Self::row_steps(cx, folder.id);
            if !self.rows.contains_all(&steps) {
                self.rows.drop_steps(&steps);
            }
        }
    }

    /// Up or Down in the tree, with Shift for `grow`, which passes the row of an open folder.
    pub(crate) fn move_selection(&mut self, cx: &ViewCx<'_>, up: bool, grow: bool) {
        let data = Self::persistent(cx);
        let tree = self.tree_rows(cx);
        let rows = tree.rows();
        let Some(last) = rows.len().checked_sub(1) else {
            self.rows = RowSelection::default();
            return;
        };
        let lead = self
            .rows
            .lead()
            .and_then(|id| Some((id, Self::row_places(data, id)?)));
        let at = lead.as_ref().and_then(|(id, places)| {
            let row = rows.iter().position(|row| tree.id(*row) == *id);
            row.or_else(|| tree.showing(places.start))
        });
        let next = match (lead, at) {
            (Some((_, places)), Some(_)) if grow => {
                let next = if up {
                    places.start.saturating_sub(1)
                } else {
                    places.end.min(data.steps().len() - 1)
                };
                tree.showing(next)
            }
            (_, Some(at)) if up => Some(at.saturating_sub(1)),
            (_, Some(at)) => Some((at + 1).min(last)),
            (_, None) => Some(if up { last } else { 0 }),
        };
        let Some(id) = next.map(|row| tree.id(rows[row])) else {
            return;
        };
        if grow {
            self.select_rows_to(cx, id);
        } else {
            self.rows = RowSelection::row(id, &Self::row_steps(cx, id));
        }
    }

    fn grouping(&self, cx: &ViewCx<'_>) -> Option<Grouping> {
        let data = Self::persistent(cx);
        let selected = self.rows.ids(data.steps());
        let place = |id: &Uuid| data.steps().iter().position(|s| s.id == *id);
        let places = place(selected.first()?)?..place(selected.last()?)? + 1;
        if data.folder_around(places.start, places.end).is_some() {
            return None;
        }
        let whole: Vec<(Uuid, Range<usize>)> = data
            .folders()
            .iter()
            .filter_map(|f| Some((f.id, data.folder_places(f.id)?)))
            .filter(|(_, held)| places.start <= held.start && held.end <= places.end)
            .collect();
        match &whole[..] {
            [(_, held)] if *held == places => None,
            [(folder, _)] => Some(Grouping::Join(*folder, places)),
            _ => Some(Grouping::New(places)),
        }
    }

    pub(crate) fn can_group(&self, cx: &ViewCx<'_>) -> bool {
        self.grouping(cx).is_some()
    }

    /// Puts the selected steps and those between them into a new folder and opens its name for
    /// typing, or adds them to the one folder they hold all steps of.
    pub(crate) fn group_selected(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.menu = None;
        let read = cx.read();
        let Some(grouping) = self.grouping(&read) else {
            return iced::Task::none();
        };
        let data = Self::persistent(&read);
        let steps: Vec<Uuid> = data.steps().iter().map(|s| s.id).collect();
        let (folder, changes) = match grouping {
            Grouping::New(places) => {
                let id = Uuid::new_v4();
                let group = ModelingTransaction::Group {
                    id,
                    name: Self::next_folder_name(data),
                    steps: steps[places].to_vec(),
                };
                (id, vec![group])
            }
            Grouping::Join(folder, places) => {
                let held = data
                    .folder_places(folder)
                    .expect("the selection holds steps of the folder");
                // The nearest first, so each lands beside a step of the folder.
                let joining = (places.start..held.start).rev().chain(held.end..places.end);
                let join = |at: usize| {
                    ModelingTransaction::Reorder(Reorder {
                        id: steps[at],
                        before: steps.get(at + 1).copied(),
                        folder: Some(folder),
                    })
                };
                (folder, joining.map(join).collect())
            }
        };
        let new = matches!(changes[..], [ModelingTransaction::Group { .. }]);
        Self::commit(cx, |data, cb| {
            for change in changes {
                data.apply_persistent(change, cb);
            }
        });
        self.rows = RowSelection::row(folder, &Self::row_steps(&cx.read(), folder));
        self.select_row_sketch(&cx.read());
        if new {
            return self.start_rename(&cx.read(), RenameTarget::Folder(folder));
        }
        iced::Task::none()
    }

    /// "Folder N" with the lowest number no folder shown has.
    fn next_folder_name(data: &PersistentData) -> String {
        (1..=data.folders().len() + 1)
            .map(|n| format!("Folder {n}"))
            .find(|name| {
                let mut shown = data.folders().iter().filter(|f| !f.steps.is_empty());
                !shown.any(|f| f.name == *name)
            })
            .expect("one more number than there are folders")
    }

    /// Removes the folder `id`, whose steps stay where they are and selected.
    pub(crate) fn ungroup(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        self.menu = None;
        let name = Self::persistent(&cx.read())
            .folder(id)
            .map(|f| f.name.clone());
        if let Some(name) = name {
            Self::commit_tx(cx, ModelingTransaction::Ungroup { id, name });
        }
    }

    /// Collapses the folder `id` or opens it, for this user and outside undo.
    pub(crate) fn toggle_folder(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        self.menu = None;
        let collapsed = Self::user(&cx.read()).collapsed_folders.contains(&id);
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_persistent_user(UserChange::SetFolderCollapsed(id, !collapsed), &mut cb);
        cx.commit_user_state(cb);
    }

    /// Why `moved` can't go where it drops.
    pub(crate) fn move_refusal(data: &PersistentData, moved: RowMove) -> Option<String> {
        let places = Self::row_places(data, moved.row)?;
        let whole_folder = data.folder(moved.row).is_some();
        if whole_folder && moved.folder.is_some_and(|f| f != moved.row) {
            return Some("A folder can't go inside another folder.".into());
        }
        let (later, earlier) = data.order_blocker(places, moved.to)?;
        let steps = data.steps();
        Some(format!(
            "{} uses {}, so it must stay after it.",
            steps[later].name, steps[earlier].name
        ))
    }

    /// The insertion line of a row dragged to `moved`.
    pub(crate) fn drop_line(data: &PersistentData, moved: Option<RowMove>) -> DropLine {
        let inside = moved.is_some_and(|m| m.folder.is_some_and(|f| f != m.row));
        DropLine {
            allowed: moved.is_none_or(|m| Self::move_refusal(data, m).is_none()),
            indent: if inside {
                icara::tree_row::FOLDER_INDENT
            } else {
                0.0
            },
        }
    }

    /// Moves a step, or all steps of a folder, to where its row dropped.
    pub(crate) fn move_row(cx: &mut Cx<'_>, moved: RowMove) {
        let read = cx.read();
        let data = Self::persistent(&read);
        let Some(places) = Self::row_places(data, moved.row) else {
            return;
        };
        let steps = data.steps();
        let stays = (places.start..=places.end).contains(&moved.to);
        let folder = data.folder(moved.row);
        let same_folder =
            folder.is_some() || data.folder_of(moved.row).map(|f| f.id) == moved.folder;
        if stays && same_folder {
            return;
        }
        // A step that only changes its folder goes before the one after it.
        let to = if stays { places.end } else { moved.to };
        let before = steps.get(to).map(|s| s.id);
        let change = folder.map_or_else(
            || {
                ModelingTransaction::Reorder(Reorder {
                    id: moved.row,
                    before,
                    folder: moved.folder,
                })
            },
            |folder| ModelingTransaction::MoveFolder {
                id: folder.id,
                before,
                steps: folder.steps.clone(),
            },
        );
        // The cursor stays in its gap when the step it follows moves away.
        let followed = Rollback::After(steps[places.end - 1].id);
        let rollback = (!stays && Self::session(&read).rollback == followed).then(|| {
            places
                .start
                .checked_sub(1)
                .map_or(Rollback::Start, |i| Rollback::After(steps[i].id))
        });
        Self::commit(cx, |data, cb| {
            data.apply_persistent(change, cb);
            if let Some(rollback) = rollback {
                data.apply_session(SessionChange::SetRollback(rollback), cb);
            }
        });
    }

    /// The items the menu of a folder starts with.
    pub(crate) fn folder_menu_items(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
    ) -> Vec<icara::MenuItem<Message>> {
        let rows = self.tree_rows(cx);
        let folder = rows.folder(id);
        let open = folder.is_some_and(|f| f.open);
        let held = folder.is_some_and(|f| f.held);
        vec![
            menu_item(
                "Rename",
                Some(Message::Step(StepMessage::StartRename(
                    RenameTarget::Folder(id),
                ))),
            )
            .shortcut("F2"),
            menu_item(
                if open { "Collapse" } else { "Open" },
                (!held).then_some(Message::Step(StepMessage::ToggleFolder(id))),
            )
            .shortcut(if open { "Left" } else { "Right" }),
        ]
    }

    /// The row of a folder over its `steps`: triangle, icon, name and how many steps it holds.
    pub(crate) fn folder_row(
        &self,
        folder: &ShownFolder,
        steps: &[Step],
        mark: RailMark,
        drafting: bool,
        (error, warning): (Option<String>, Option<String>),
        tip: RowTip,
    ) -> iced::Element<'_, Message> {
        let id = folder.id;
        let name: icara::NameCell<'_, Message> = match &self.renaming {
            Some(renaming) if renaming.target == RenameTarget::Folder(id) => name_editor(renaming),
            _ if steps.iter().all(|s| s.suppressed) => icara::NameCell::Struck(folder.name.clone()),
            _ => folder.name.clone().into(),
        };
        let count = iced::widget::text(steps.len().to_string())
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DISABLED_INK);
        let selected = steps.iter().all(|s| self.rows.contains(s.id))
            || (!folder.open && steps.iter().any(|s| self.params.shown_uses.contains(&s.id)));
        let toggle = Message::Step(StepMessage::ToggleFolder(id));
        let mut row = icara::tree_row(icara::RowIcon::Icon(icara::Icon::Folder), name)
            .disclosure(folder.open, (!folder.held).then_some(toggle))
            .trailing(iced::Element::from(
                // As wide as an eye, so the count stands in their column.
                iced::widget::container(count).center_x(20),
            ))
            .state(match mark {
                RailMark::RolledBack | RailMark::Cursor => RowState::RolledBack,
                _ if drafting => RowState::Disabled,
                _ => RowState::Normal,
            })
            .says((steps.iter().all(|s| s.suppressed)).then_some("suppressed"))
            .says((mark == RailMark::RolledBack).then_some("rolled back"))
            .error(error.is_some())
            .warning(warning.is_some())
            .selected(!drafting && selected);
        if !drafting {
            row = row
                .on_press(Message::Step(StepMessage::SelectRow(id)))
                .on_held_press(move |modifiers| held_press(modifiers, id))
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Folder(id), at))
                .picks(self.rows.more())
                .leaves_keys();
            if !self.rows.more() {
                let rename = StepMessage::StartRename(RenameTarget::Folder(id));
                row = row.on_double_click(Message::Step(rename));
            }
        }
        match tip {
            RowTip::Own => match error.or(warning) {
                Some(notice) => icara::tooltip(row, notice),
                None => row.into(),
            },
            RowTip::Finish(tip) => icara::tooltip(row, tip),
            RowTip::None => row.into(),
        }
    }

    /// The tree as `dump` lists it: each row, folders with their count, steps in one indented.
    #[cfg(debug_driver)]
    pub(crate) fn tree_dump(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let mut steps = Self::steps(cx);
        if let Some(draft) = Self::draft(cx) {
            draft.splice_into(&mut steps);
        }
        let tree = self.tree_rows(cx);
        let named = |row: &TreeRow| match *row {
            TreeRow::Folder(index) => {
                let folder = &tree.folders()[index];
                let state = match (folder.open, folder.held) {
                    (false, _) => "collapsed",
                    (true, false) => "open",
                    (true, true) => "held open",
                };
                let held = &steps[folder.places.clone()];
                let sign = match folder_signs(held, folder.open, |s| self.step_signs(cx, s)) {
                    (Some(error), _) => format!(" error: {error}"),
                    (None, Some(warning)) => format!(" warning: {warning}"),
                    (None, None) => String::new(),
                };
                format!("{} ({}) {state}{sign}", folder.name, folder.places.len())
            }
            TreeRow::Step(place) => {
                let indent = if tree.folder_at(place).is_some() {
                    "  "
                } else {
                    ""
                };
                format!("{indent}{}", steps[place].name)
            }
        };
        tree.rows().iter().map(named).collect()
    }
}
