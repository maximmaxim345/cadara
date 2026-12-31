//! Editing the part of an instance in place, inside the Assembly's tab, also by a double click on
//! it in the view.

use crate::boundary::RowMessage;
use crate::suggestions::{greyed, tile};
use crate::{words, AssemblyWorkspace, Cx, Message, ViewCx};
use assembly_module::build::SourceError;
use assembly_module::AssemblyModule;
use icara::{menu_item, Icon};
use modeling_module::occurrence::Occurrence;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::DataId;
use uuid::Uuid;
use workspace::{Read, Suggestion};

impl AssemblyWorkspace {
    /// What the instances of `way` lead to, `None` once one of them is gone.
    fn placed_source(cx: &ViewCx<'_>, way: &[Uuid]) -> Option<DataId> {
        way.iter().try_fold(cx.data, |within, id| {
            let assembly = cx.view.open_data_by_id::<AssemblyModule>(within)?;
            Some(assembly.persistent.instance(*id)?.source)
        })
    }

    /// Why what the instances of `way` lead to can't be edited in place, `None` when it can.
    pub(crate) fn in_place_blocker(cx: &ViewCx<'_>, way: &[Uuid]) -> Option<String> {
        let Some(source) = Self::placed_source(cx, way) else {
            return Some(SourceError::Missing.to_string());
        };
        if cx.view.open_data_by_id::<AssemblyModule>(source).is_some() {
            return Some(words::assembly_edit_part_of(Self::source_name(cx, source)));
        }
        Self::placed_part(cx, source)
            .is_none()
            .then(|| SourceError::Missing.to_string())
    }

    /// The instances down to what is edited for what lies at `path`: for a copy of a pattern, in
    /// this assembly or a placed one, the instance it copies.
    fn originals(cx: &ViewCx<'_>, path: &[Uuid]) -> Vec<Uuid> {
        let original = |placed: &&Occurrence| placed.copy.map_or(placed.id, |copy| copy.instance);
        Self::shown_model(cx)
            .and_then(|model| Some(model.placed_at(path)?.path.iter().map(original).collect()))
            .unwrap_or_else(|| path.to_vec())
    }

    /// `Edit in place` in the menu of what lies at `path`.
    pub(crate) fn edit_item(cx: &ViewCx<'_>, path: &[Uuid]) -> icara::MenuItem<Message> {
        let way = Self::originals(cx, path);
        let busy = || Self::draft(cx).is_some().then(words::assembly_dialog_first);
        let blocker = Self::in_place_blocker(cx, &way).or_else(|| busy().map(Into::into));
        let original =
            (way != path).then(|| words::assembly_edits_original(Self::inside_name(cx, &way)));
        let edits = blocker.is_none().then_some(RowMessage::EditInPlace(way));
        let edit = menu_item(words::assembly_edit_in_place(), edits.map(Message::Row));
        match blocker.or(original) {
            Some(detail) => edit.detail(detail),
            None => edit,
        }
    }

    /// `Open` in the menu of the instance `id`, or of a copy of it.
    pub(crate) fn open_item(id: Uuid) -> icara::MenuItem<Message> {
        menu_item(
            words::assembly_open(),
            Some(Message::Row(RowMessage::Open(id))),
        )
    }

    /// `Edit in place` among the actions for what is selected at `path`.
    pub(crate) fn edit_tile(cx: &ViewCx<'_>, path: &[Uuid]) -> Suggestion<Message> {
        let way = Self::originals(cx, path);
        match Self::in_place_blocker(cx, &way) {
            None => tile(
                words::assembly_edit_in_place(),
                Icon::Sketch,
                Message::Row(RowMessage::EditInPlace(way)),
            ),
            reason => Suggestion {
                reason,
                ..greyed(words::assembly_edit_in_place(), Icon::Sketch)
            },
        }
    }

    /// Asks the shell to edit the part the instances of `way` lead to in place, while no draft is
    /// open.
    pub(crate) fn edit_in_place(cx: &mut Cx<'_>, way: Vec<Uuid>) {
        if Self::draft(&cx.read()).is_some() || Self::in_place_blocker(&cx.read(), &way).is_some() {
            return;
        }
        Self::put_together(cx, "edit a part");
        cx.request(workspace::Request::EditInPlace { way });
    }

    /// Edits the part double clicked in the view in place, also one inside a placed assembly, for
    /// a copy of a pattern its original.
    pub(crate) fn open_double_clicked(&self, cx: &mut Cx<'_>) {
        let clicked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox.take(|request| match request {
                    ViewRequest::OpenPlaced(path) => Some(path.clone()),
                    _ => None,
                })
            })
            .and_then(|mut clicked| clicked.pop());
        let Some(path) = clicked.filter(|_| self.bar_shown(&cx.read())) else {
            return;
        };
        if cx.refuses(false) {
            return;
        }
        let read = cx.read();
        let way = Self::originals(&read, &path);
        let notice = Self::in_place_blocker(&read, &way).or_else(|| {
            (way != path).then(|| {
                words::assembly_edits_original_of(
                    Self::inside_name(&read, &path),
                    Self::inside_name(&read, &way),
                )
            })
        });
        Self::edit_in_place(cx, way);
        if let Some(notice) = notice {
            cx.request(workspace::Request::Notice(notice));
        }
    }
}
