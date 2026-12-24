//! The Export dialog: STEP, STL, 3MF and OBJ of the document's parts.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;
use workspace_kit::export::{DialogMessage, ExportError, Exportable, Listed, Output};

use crate::design_panel::StepMessage;
use crate::parts_panel::PanelMessage;

use modeling_module::body::PartId;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::DraftOrigin;
use modeling_workspace::viewport::part_picks::PartPicks;
use modeling_workspace::viewport::state::ModelingViewportState;

/// The open Export dialog over the document's parts.
pub type ExportDialog = workspace_kit::export::ExportDialog<PartId>;

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog with the selected parts checked, or with one part from its row menu.
    Open(Option<PartId>),
    Dialog(DialogMessage<PartId>),
    Save,
    /// Writes to the file or folder `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(workspace_kit::export::Format, std::path::PathBuf),
    Close,
}

impl PartWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open(part) => {
                self.menu = None;
                self.analysis.close_view_menu();
                Self::close_pick_list(cx.viewport);
                let selected =
                    part.map_or_else(|| self.selected_parts(&cx.read()), |part| vec![part]);
                self.export = Some(ExportDialog::new(selected, cx.export_stamp));
                cx.request(workspace::Request::ShowView);
            }
            ExportMessage::Dialog(message) => {
                if let Some(dialog) = &mut self.export {
                    dialog.update(message);
                }
            }
            ExportMessage::Save => {
                if let Some(dialog) = self.export.take() {
                    self.save_export(cx, dialog, None);
                }
            }
            #[cfg(debug_driver)]
            ExportMessage::SaveTo(format, path) => {
                let open = self.export.take();
                let was_open = open.is_some();
                let mut dialog =
                    open.unwrap_or_else(|| ExportDialog::new(Vec::new(), cx.export_stamp));
                dialog.choices.format = format;
                self.save_export(cx, dialog, Some(path));
                let closed = self.export.take_if(|_| !was_open);
                if let Some(error) = closed.as_ref().and_then(ExportDialog::failed) {
                    cx.request(workspace::Request::FileError(error.to_owned()));
                }
            }
            ExportMessage::Close => self.export = None,
        }
    }

    /// Whether the open dialog takes `message`: presses in the Parts panel pick, and nothing opens
    /// a menu, renames a part or changes the selection behind it.
    pub(crate) fn export_takes(&mut self, cx: &ViewCx<'_>, message: &Message) -> bool {
        if self.export.is_none() {
            return false;
        }
        match message {
            Message::Panel(PanelMessage::SelectPart(part)) => {
                self.toggle_exported(cx, part.clone());
                true
            }
            Message::OpenMenu(..)
            | Message::Blur
            | Message::Step(StepMessage::StartRename(_) | StepMessage::PressOutside(_)) => true,
            _ => false,
        }
    }

    fn toggle_exported(&mut self, cx: &ViewCx<'_>, part: PartId) {
        let listed = self.listed(cx);
        if let Some(dialog) = &mut self.export {
            dialog.toggle(part, &listed);
        }
    }

    /// Takes the parts clicked in the view into the open dialog and tells the view which it holds.
    pub(crate) fn sync_export(&mut self, cx: &ViewCx<'_>) {
        let clicked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.outbox.take_clicked_parts())
            .unwrap_or_default();
        for face in clicked {
            if let Some(body) = Self::body_of(cx, &face) {
                self.toggle_exported(cx, PartId::Body(body));
            }
        }
        let picks = self.export.as_ref().map(|dialog| {
            let listed = self.listed(cx);
            PartPicks {
                bodies: dialog
                    .picked_parts(&listed)
                    .into_iter()
                    .map(|PartId::Body(body)| body)
                    .collect(),
                instances: Vec::new(),
                open: listed.len() > 1,
            }
        });
        PartPicks::show(cx.viewport, picks);
    }

    /// The parts whose rows show selected, none while a step or Measure takes the picks or the
    /// document has one part.
    fn selected_parts(&self, cx: &ViewCx<'_>) -> Vec<PartId> {
        if Self::draft(cx).is_some() || self.analysis.measuring() || self.listed(cx).len() == 1 {
            return Vec::new();
        }
        let picked = Self::picked_bodies(cx);
        Self::parts(cx)
            .into_iter()
            .map(|(part, _)| part)
            .filter(|part| self.part_row_selected(cx, part, &picked))
            .collect()
    }

    /// Writes the parts `dialog` checks to `to`, or where the user says, or downloads them in
    /// the browser.
    fn save_export(
        &mut self,
        cx: &mut Cx<'_>,
        dialog: ExportDialog,
        to: Option<std::path::PathBuf>,
    ) {
        let output = self.export_output(&cx.read(), &dialog);
        let (dialog, request) = dialog.save(output, to);
        self.export = dialog;
        if let Some(request) = request {
            cx.request(request);
        }
    }

    /// The checked parts, named as the Parts panel names them.
    fn export_output(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Output, ExportError> {
        let built = workspace_kit::export::landed(Some(self.cache.built_soon(cx.view, cx.data)))?;
        let listed = Self::listed_in(cx, &built);
        let bodies = built
            .bodies
            .iter()
            .zip(dialog.checks(&listed))
            .filter_map(|(body, checked)| checked.then_some(body));
        let parts = workspace_kit::export::named_bodies(cx.view, cx.data, &built, bodies);
        let document = Self::document_name(cx);
        if dialog.per_part(&listed) {
            return Ok(Output::PerPart {
                name: document,
                parts,
            });
        }
        let name = dialog.file_name(&document, &listed);
        let mut product =
            workspace_kit::export::bundle(document, parts).ok_or(ExportError::Empty)?;
        if listed.len() == 1 && dialog.choices.format == workspace_kit::export::Format::Step {
            product.name.clone_from(&name);
        }
        Ok(Output::One { name, product })
    }

    /// The parts an export can write, none while the model has not been built yet.
    pub(crate) fn listed(&self, cx: &ViewCx<'_>) -> Vec<Listed<PartId>> {
        self.cache
            .built_ready(cx.view, cx.data)
            .map_or_default(|built| Self::listed_in(cx, &built))
    }

    fn listed_in(cx: &ViewCx<'_>, built: &BuiltModel) -> Vec<Listed<PartId>> {
        let hidden = &Self::session(cx).hidden_parts;
        let persistent = Self::persistent(cx);
        built
            .bodies
            .iter()
            .map(|body| Listed {
                id: PartId::Body(body.id.clone()),
                name: persistent
                    .body_name_in(built, &body.id)
                    .map_or_else(|| body.default_name(), str::to_owned),
                hidden: built.parts_of(hidden, &body.id).next().is_some(),
            })
            .collect()
    }

    /// Whether the part has no body to export, hidden ones counted.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        self.cache
            .built_ready(cx.view, cx.data)
            .is_some_and(|built| built.bodies.is_empty())
    }

    /// Why the part has no body yet.
    pub(crate) fn body_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let built = self.cache.built_ready(cx.view, cx.data);
        if built.is_some_and(|built| !built.bodies.is_empty()) {
            return None;
        }
        Some(if self.cache.first_building(cx.data) {
            "The model is building"
        } else {
            "Make a body first"
        })
    }

    /// Why the part has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        self.body_blocker(cx)
    }

    /// What to do first when the open step makes the view and the export differ: the export has
    /// every step as accepted, the view the open one as it stands and none after an edited one.
    fn open_step_note(cx: &ViewCx<'_>) -> Option<String> {
        let draft = Self::draft(cx)?;
        let name = &draft.item.name;
        if matches!(draft.origin, DraftOrigin::New(_)) {
            return Some(format!("Accept {name} first to export it too."));
        }
        let last = Self::steps(cx).last().map(|step| step.id);
        if last != Some(draft.item.id) {
            return Some(format!(
                "Accept {name} first to see the whole model and export its changes."
            ));
        }
        (!draft.history.is_empty()).then(|| format!("Accept {name} first to export its changes."))
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let exportable = Exportable {
            document: &Self::document_name(cx),
            parts: &self.listed(cx),
            lacking: &[],
            note: Self::open_step_note(cx),
        };
        let content = self.export.as_ref()?.view(
            &exportable,
            |message| Message::Export(ExportMessage::Dialog(message)),
            (
                Message::Export(ExportMessage::Save),
                Message::Export(ExportMessage::Close),
            ),
        );
        let key = self.dialog_key(cx);
        Some(workspace::Dialog::measured(content, &key, Message::DialogResized).picking())
    }
}
