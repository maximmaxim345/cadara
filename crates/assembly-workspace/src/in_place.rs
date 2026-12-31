//! Editing the part of an instance in place, inside the Assembly's tab, also by a double click on
//! it in the view.

use crate::boundary::RowMessage;
use crate::{words, AssemblyWorkspace, Cx, Message, ViewCx};
use assembly_module::build::SourceError;
use assembly_module::AssemblyModule;
use icara::menu_item;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::DataId;
use uuid::Uuid;
use workspace::Read;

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
            return Some(format!(
                "Open {} to edit its parts in place",
                Self::source_name(cx, source)
            ));
        }
        Self::placed_part(cx, source)
            .is_none()
            .then(|| SourceError::Missing.to_string())
    }

    /// `Edit in place` and `Open` for the source of the instance `id`, in a menu of the instance,
    /// or of a `copy` a pattern places of it.
    pub(crate) fn source_items(
        cx: &ViewCx<'_>,
        id: Uuid,
        copy: bool,
    ) -> [icara::MenuItem<Message>; 2] {
        let busy = || Self::draft(cx).is_some().then(words::assembly_dialog_first);
        let blocker = Self::in_place_blocker(cx, &[id]).or_else(|| busy().map(Into::into));
        let edits = (blocker.is_none()).then_some(Message::Row(RowMessage::EditInPlace(vec![id])));
        let original = || words::assembly_edits_original(Self::instance_name(cx, id));
        let mut edit = menu_item(words::assembly_edit_in_place(), edits);
        if let Some(detail) = blocker.or_else(|| copy.then(original)) {
            edit = edit.detail(detail);
        }
        let open = Some(Message::Row(RowMessage::Open(id)));
        [edit, menu_item(words::assembly_open(), open)]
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

    /// Edits the part double clicked in the view in place, for a copy of a pattern its original,
    /// or opens the assembly around a part inside a placed one with that part selected.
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
        let [placed] = path[..] else {
            Self::open_around(cx, &path);
            return;
        };
        if cx.refuses(false) {
            return;
        }
        let read = cx.read();
        let copied = self
            .built(&read)
            .and_then(|built| Some(built.copies.iter().find(|c| c.id == placed)?.of));
        let original = copied.unwrap_or(placed);
        let notice = Self::in_place_blocker(&read, &[original]).or_else(|| {
            copied?;
            Some(words::assembly_edits_original_of(
                Self::instance_name(&read, placed),
                Self::instance_name(&read, original),
            ))
        });
        Self::edit_in_place(cx, vec![original]);
        if let Some(notice) = notice {
            cx.request(workspace::Request::Notice(notice));
        }
    }
}
