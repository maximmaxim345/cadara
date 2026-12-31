//! The parts of an assembly a view leaves out: picked in the list of the View dialog or by their
//! lines on the sheet, and back the same way.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, Dialog, List};
use crate::layout::subject;
use crate::lines::leaves_nothing;
use crate::panels::note;
use crate::sheet_view::{Place, Sheet};
use crate::view_dialog::{Showing, ViewDialog, ViewMessage};
use crate::{says, DrawingWorkspace, Message, ViewCx};
use assembly_module::AssemblyModule;
use drawing_module::{Drawing, View};
use iced::widget::{column, container};
use iced::Element;
use model_cache::Soon;
use modeling_module::persistent_data::BuiltModel;
use project::DataId;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;
use view_lines::Source;
use workspace_kit::documents::occurrence_name;

impl DrawingWorkspace {
    fn built(&self, cx: &ViewCx<'_>, source: DataId) -> Option<Arc<BuiltModel>> {
        cx.view.module_of(source)?;
        match self.cache.built_now(cx.view, source) {
            Soon::Built(Ok(model)) => Some(model),
            _ => None,
        }
    }

    /// The parts and assemblies the assembly `source` places with their names, none for a part or
    /// until it is built.
    pub(crate) fn parts_of(&self, cx: &ViewCx<'_>, source: DataId) -> Vec<(Uuid, String)> {
        let assembly = cx.view.open_data_by_id::<AssemblyModule>(source);
        let Some((assembly, model)) = assembly.zip(self.built(cx, source)) else {
            return Vec::new();
        };
        let instances = assembly.persistent.instances();
        let name = |part| occurrence_name(cx.view, instances, part);
        (model.occurrences.iter())
            .map(|part| (part.id, name(part)))
            .collect()
    }

    /// Whether the view of `dialog` would show none of the parts of its assembly.
    pub(crate) fn leaves_nothing(&self, cx: &ViewCx<'_>, dialog: &ViewDialog) -> bool {
        let Showing::Model {
            source: Some(source),
            left_out,
            ..
        } = &dialog.choices.now.showing
        else {
            return false;
        };
        !left_out.is_empty()
            && (self.built(cx, *source)).is_some_and(|model| leaves_nothing(&model, left_out))
    }

    /// The Parts row of a view of `source` that leaves out `left_out`, `None` for one of a part.
    pub(crate) fn parts_field<'a>(
        &self,
        cx: &ViewCx<'a>,
        open: Option<List>,
        source: DataId,
        left_out: &BTreeSet<Uuid>,
    ) -> Option<Element<'a, Message>> {
        let parts = self.parts_of(cx, source);
        if parts.is_empty() && left_out.is_empty() {
            return None;
        }
        // One that the assembly lost meanwhile is no part to count.
        let known = |id: &&Uuid| parts.iter().any(|(part, _)| part == *id);
        let label = match left_out.iter().filter(known).count() {
            0 => says::drawing_parts_all().to_owned(),
            count => says::drawing_parts_left_out(count),
        };
        let send = |message| Message::Dialog(DialogMessage::View(message));
        let any = !left_out.is_empty();
        let foot = column![
            container(note(says::drawing_parts_hint())).padding([2, 6]),
            icara::pill_button(
                says::drawing_show_all_parts(),
                any.then(|| send(ViewMessage::AllParts))
            ),
        ]
        .spacing(4);
        let rows = || {
            let row = |(id, name): (Uuid, String)| {
                let out = left_out.contains(&id);
                let toggle = send(ViewMessage::Part(id));
                let state = if out {
                    icara::RowState::RolledBack
                } else {
                    icara::RowState::Normal
                };
                icara::tree_row(icara::RowIcon::Icon(icara::Icon::Part), name)
                    .state(state)
                    .trailing(icara::eye_toggle(out, Some(toggle.clone())))
                    .toggles(true)
                    .on_press(toggle)
                    .into()
            };
            parts.into_iter().map(row).collect()
        };
        let field = icara::selection_field(says::drawing_parts(), Some(label), "");
        Some(drop_list(field, List::Parts, open, rows, Some(foot.into())))
    }

    /// Whether a click on the sheet leaves a part out of the view of the open dialog.
    pub(crate) fn picks_parts(&self) -> bool {
        matches!(&self.dialog, Some(Dialog::View(dialog)) if dialog.dropped.list == Some(List::Parts))
    }

    /// The parts by the number their lines have in the view `id` of `drawing`, `None` while its
    /// lines are worked out and for a view that is neither the one of the dialog nor a side of it.
    fn owners(&self, drawing: &Drawing, id: Uuid) -> Option<Vec<Option<Uuid>>> {
        let edited = self.dialog.as_ref()?.view_id()?;
        let mut base = id;
        while base != edited {
            base = drawing.view(base)?.1.side_of()?;
        }
        let (model, _) = self.shown_in(drawing, id)?;
        let view: &View = drawing.view(id)?.1;
        Some(subject(drawing, view)?.parts().owners(&model))
    }

    /// Leaves out the part whose `line` was clicked.
    pub(crate) fn pick_part(&mut self, cx: &ViewCx<'_>, line: Option<(Uuid, Source)>) {
        let part = line.and_then(|(view, line)| {
            let owners = self.owners(&self.preview(cx), view)?;
            *owners.get(usize::try_from(line.solid).ok()?)?
        });
        if let Some((part, Dialog::View(dialog))) = part.zip(self.dialog.as_mut()) {
            dialog.update(ViewMessage::Part(part));
        }
    }

    /// The lines on `sheet` of the part a click would leave out.
    pub(crate) fn marked_part(
        &self,
        cx: &ViewCx<'_>,
        sheet: &Sheet,
    ) -> Option<(Uuid, Vec<Vec<Place>>)> {
        let (id, line) = Self::state(cx)?.hovered_line?;
        let owners = self.owners(&self.preview(cx), id)?;
        let owner = |line: Source| *owners.get(usize::try_from(line.solid).ok()?)?;
        let part = owner(line)?;
        let view = sheet.views.iter().find(|view| view.id == id)?;
        let strokes = &view.picture.0.as_ref()?.strokes;
        let own = strokes
            .iter()
            .filter(|stroke| stroke.from.and_then(owner) == Some(part));
        let lines = own.map(|stroke| stroke.ends.map(|end| end.map(f64::from)).to_vec());
        Some((id, lines.collect()))
    }
}
