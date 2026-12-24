//! The Export dialog of an assembly: its instances in place.

use crate::boundary::{Message, RowMessage};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use modeling_workspace::viewport::part_picks::PartPicks;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;
use workspace_kit::export::{DialogMessage, ExportError, Listed, Output};

/// The open Export dialog over the assembly's instances.
pub type ExportDialog = workspace_kit::export::ExportDialog<Uuid>;

/// Why Export waits while no model with a body is built yet.
const BUILDING: &str = "The model is building";

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog with the selected instances checked.
    Open,
    Dialog(DialogMessage<Uuid>),
    Save,
    /// Writes to the file or folder `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(workspace_kit::export::Format, std::path::PathBuf),
    Close,
}

impl AssemblyWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open => {
                if self.export_blocker(&cx.read()).is_some() {
                    return;
                }
                self.menu = None;
                self.picker = None;
                self.analysis.close_view_menu();
                self.export = Some(ExportDialog::new(
                    self.selected_to_export(&cx.read()),
                    cx.export_stamp,
                ));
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
    /// a menu, a tab or an editor behind it.
    pub(crate) fn export_takes(&mut self, cx: &ViewCx<'_>, message: &Message) -> bool {
        if self.export.is_none() {
            return false;
        }
        match message {
            Message::Row(RowMessage::Select(id)) => {
                self.toggle_exported(cx, *id);
                true
            }
            Message::Row(
                RowMessage::ToggleHidden(_)
                | RowMessage::HoverJoint(_)
                | RowMessage::RenameInput(_)
                | RowMessage::CommitRename,
            ) => false,
            Message::Row(_) | Message::OpenMenu(..) => true,
            _ => false,
        }
    }

    fn toggle_exported(&mut self, cx: &ViewCx<'_>, instance: Uuid) {
        let listed = self.listed(cx);
        if let Some(dialog) = &mut self.export {
            dialog.toggle(instance, &listed);
        }
    }

    /// Takes the instances clicked in the view into the open dialog and tells the view which it
    /// holds.
    pub(crate) fn sync_export(&mut self, cx: &ViewCx<'_>) {
        let clicked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.outbox.take_clicked_parts())
            .unwrap_or_default();
        for name in clicked {
            self.toggle_exported(cx, name.step);
        }
        let picks = self.export.as_ref().map(|dialog| {
            let listed = self.listed(cx);
            PartPicks {
                bodies: Vec::new(),
                instances: dialog.picked_parts(&listed),
                open: listed.len() > 1,
            }
        });
        PartPicks::show(cx.viewport, picks);
    }

    /// The instances selected as whole parts or by a face or edge, none while Measure takes the
    /// picks or the assembly has one instance.
    fn selected_to_export(&self, cx: &ViewCx<'_>) -> Vec<Uuid> {
        if self.analysis.measuring() || self.listed(cx).len() == 1 {
            return Vec::new();
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let faces = state
            .view
            .selected
            .iter()
            .filter(|pick| pick.name.tag == modeling_module::topo::name::NameTag::Inserted)
            .map(|pick| pick.name.step);
        state
            .view
            .selected_parts
            .iter()
            .copied()
            .chain(faces)
            .collect()
    }

    /// Writes the instances `dialog` checks to `to`, or where the user says, or downloads them
    /// in the browser.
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

    /// The checked instances where the assembly places them, named as the Parts panel names them.
    fn export_output(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Output, ExportError> {
        let (listed, placed): (Vec<_>, Vec<_>) =
            workspace_kit::export::assembly_instances(&self.cache, cx.view, self.data)?
                .into_iter()
                .map(|instance| (instance.listed, (instance.location, instance.product)))
                .unzip();
        let mut parts = placed
            .into_iter()
            .zip(dialog.checks(&listed))
            .filter_map(|(placed, checked)| checked.then_some(placed))
            .collect::<Vec<_>>();
        let document = Self::exported_document(cx);
        if dialog.per_part(&listed) {
            return Ok(Output::PerPart {
                name: document,
                parts: parts
                    .into_iter()
                    .map(|(location, product)| product.placed(&location))
                    .collect(),
            });
        }
        let name = dialog.file_name(&document, &listed);
        let one_of_several = listed.len() > 1 && parts.len() == 1;
        let product = match parts.pop_if(|_| one_of_several) {
            Some((location, product)) => product.placed(&location),
            None => workspace_kit::export::assembled(document, parts)?,
        };
        Ok(Output::One { name, product })
    }

    fn exported_document(cx: &ViewCx<'_>) -> String {
        cx.view
            .open_document(cx.document)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }

    /// The instances an export can write, none while the assembly has not been built yet.
    pub(crate) fn listed(&self, cx: &ViewCx<'_>) -> Vec<Listed<Uuid>> {
        let hidden = &Self::session(cx).hidden;
        let instances = Self::instances(cx);
        self.built(cx).map_or_default(|built| {
            built
                .model
                .occurrences
                .iter()
                .filter(|o| has_body(&o.source) && instances.iter().any(|i| i.id == o.id))
                .map(|o| Listed {
                    id: o.id,
                    name: workspace_kit::documents::instance_name(cx.view, &instances, o.id),
                    hidden: hidden.contains(&o.id),
                })
                .collect()
        })
    }

    /// Whether no placed part has a body to export, hidden ones counted.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        !matches!(self.export_blocker(cx), None | Some(BUILDING))
    }

    /// Why the assembly has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if Self::assembly(cx).instances().is_empty() {
            return Some("Insert a part first");
        }
        let built = self.built(cx)?;
        if built.model.occurrences.iter().any(|o| has_body(&o.source)) {
            return None;
        }
        // The model without a body may stand in for the one that builds.
        Some(if self.cache.building(cx.data) {
            BUILDING
        } else {
            "Model a placed part first"
        })
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let content = self.export.as_ref()?.view(
            &Self::exported_document(cx),
            &self.listed(cx),
            None,
            &cx.layout,
            |message| Message::Export(ExportMessage::Dialog(message)),
            (
                Message::Export(ExportMessage::Save),
                Message::Export(ExportMessage::Close),
            ),
        );
        let resized = |size| Message::DialogResized(size, None);
        Some(workspace::Dialog::measured(content, &"export", resized).picking())
    }
}

pub fn has_body(built: &modeling_module::persistent_data::BuiltModel) -> bool {
    !built.bodies.is_empty() || built.occurrences.iter().any(|o| has_body(&o.source))
}
