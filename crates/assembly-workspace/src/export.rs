//! The Export dialog of an assembly: its instances in place, DXF of a face of one.
//! The Print dialog, which lays their parts on the plate of a printer.

use crate::boundary::Message;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use model_cache::{Shown, Soon};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;
use workspace_kit::export::{
    DialogMessage, ExportError, Exportable, Format, Listed, Outline, OutlineError, Output, Picked,
    Solids,
};

/// The open Export dialog over the assembly's instances.
pub type ExportDialog = workspace_kit::export::ExportDialog<Uuid>;

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog with the selected instances checked.
    Open,
    /// Opens the Print dialog with the selected instances checked.
    Print,
    Dialog(DialogMessage<Uuid>),
    Save,
    /// Writes to the file or folder `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(Format, std::path::PathBuf),
    Close,
}

impl AssemblyWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open | ExportMessage::Print if self.exporting() => {}
            ExportMessage::Print => {
                self.menu = None;
                self.picker = None;
                let selected = self.selected_to_export(&cx.read());
                self.export = Some(ExportDialog::print(selected, cx.export_stamp, cx.path));
                cx.request(workspace::Request::ShowView);
            }
            ExportMessage::Open => {
                self.menu = None;
                self.picker = None;
                self.export = Some(ExportDialog::new(
                    self.selected_to_export(&cx.read()),
                    self.picked_face(&cx.read()),
                    cx.export_stamp,
                ));
                cx.request(workspace::Request::ShowView);
            }
            ExportMessage::Dialog(message) => {
                if let Some(dialog) = &mut self.export {
                    dialog.update(message);
                }
            }
            ExportMessage::Save => self.save_export(cx, None, false),
            #[cfg(debug_driver)]
            ExportMessage::SaveTo(..) if self.exporting() => {}
            #[cfg(debug_driver)]
            ExportMessage::SaveTo(format, path) => {
                let alone = self.export.is_none();
                let mut dialog = self.export.take().unwrap_or_else(|| {
                    ExportDialog::new(Vec::new(), self.picked_face(&cx.read()), cx.export_stamp)
                });
                dialog.choices.format = format;
                self.export = Some(dialog);
                self.save_export(cx, Some(path), alone);
            }
            ExportMessage::Close => ExportDialog::cancel(&mut self.export),
        }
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

    /// The one flat face of an instance selected.
    fn picked_face(&self, cx: &ViewCx<'_>) -> Result<Picked, OutlineError> {
        let refused = |why| Err(OutlineError::Selection(why));
        // The first click on a part selects it as a whole.
        let nothing = "Click a part, then a flat face of it, and open Export again.";
        if self.analysis.measuring() {
            return refused(nothing);
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return refused(nothing);
        };
        let mut faces = (state.view.selected.iter()).filter(|pick| pick.kind == SubshapeKind::Face);
        match (faces.next(), faces.next()) {
            (Some(face), None) if face.planar => Ok(Picked::Face(Box::new(face.reference()))),
            (Some(_), None) => refused(
                "This face is not flat. Select a flat face of a part, then open Export again.",
            ),
            (Some(_), Some(_)) => {
                refused("Select only one flat face of a part, then open Export again.")
            }
            (None, _) => refused(nothing),
        }
    }

    /// The face a DXF file of `dialog` holds, as its part is modeled, in the model `built`.
    fn outline(
        &self,
        cx: &ViewCx<'_>,
        dialog: &ExportDialog,
        built: Option<Soon<Shown>>,
    ) -> Result<Outline, ExportError> {
        let picked = dialog.picked()?;
        let built = workspace_kit::export::landed(built)?;
        let file = match picked {
            Picked::Face(face) => Self::instance_name(cx, face.name.step),
            Picked::Sketch(_) => Self::exported_document(cx),
        };
        Ok(Outline {
            file,
            sketch: None,
            projected: 0,
            flat: self.outlines.flat(built.model(), picked)?,
        })
    }

    /// Starts to write the instances the open dialog checks to `to`, or where the user says, or to
    /// download them in the browser.
    fn save_export(&mut self, cx: &Cx<'_>, to: Option<std::path::PathBuf>, alone: bool) {
        if let Some(mut dialog) = self.export.take_if(|dialog| !dialog.running()) {
            dialog.save(self.export_output(&cx.read(), &dialog), to, alone);
            self.export = Some(dialog);
        }
    }

    /// Takes the end of an export that ran, and closes the dialog once nothing is left to export.
    pub(crate) fn land_export(&mut self, cx: &mut Cx<'_>) {
        if let Some(request) = ExportDialog::land(&mut self.export) {
            cx.request(request);
        }
        if let Some(mut dialog) = self.export.take() {
            let listed = || self.listed(&cx.read());
            dialog.follow(cx.view, listed, || {
                let built = self.cache.shown_now(cx.view, self.data);
                let built = workspace_kit::export::landed(built)?;
                let instances = workspace_kit::export::built_instances(&built, cx.view, self.data)?;
                let solids = instances.into_iter().map(|instance| {
                    let product = instance.product.placed(&instance.location);
                    (instance.listed.id, product)
                });
                Ok(Solids {
                    parts: solids.collect(),
                    one_part: false,
                    snapped: built.model().snapped(),
                })
            });
            self.export = Some(dialog);
        }
        if self.export.is_some() && !self.exporting() && self.nothing_to_export(&cx.read()) {
            self.export = None;
        }
    }

    /// Whether the open dialog runs an export.
    fn exporting(&self) -> bool {
        self.export.as_ref().is_some_and(ExportDialog::running)
    }

    /// The checked instances where the assembly places them, named as the Parts panel names them.
    fn export_output(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Output, ExportError> {
        if dialog.prints() {
            return dialog.plate(&Self::exported_document(cx), cx.view, &self.listed(cx));
        }
        if dialog.choices.format == Format::Dxf {
            let built = self.cache.shown_soon(cx.view, self.data);
            return self.outline(cx, dialog, built).map(Output::Outline);
        }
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
        Self::assembly(cx).instances().is_empty()
            || self
                .built(cx)
                .is_some_and(|built| !built.model.occurrences.iter().any(|o| has_body(&o.source)))
    }

    /// Why the assembly has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if Self::assembly(cx).instances().is_empty() {
            return Some("Insert a part first");
        }
        self.nothing_to_export(cx)
            .then_some("Model a placed part first")
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let dxf = dialog.choices.format == Format::Dxf;
        let exportable = Exportable {
            document: &Self::exported_document(cx),
            parts: &self.listed(cx),
            // Drawing never waits for a build, it draws again once that lands.
            outline: dxf.then(|| {
                let built = self.cache.shown_now(cx.view, self.data);
                self.outline(cx, dialog, built)
            }),
        };
        Some(dialog.view(
            &exportable,
            &cx.layout,
            cx.viewport.bounds().size(),
            |message| Message::Export(ExportMessage::Dialog(message)),
            (
                Message::Export(ExportMessage::Save),
                Message::Export(ExportMessage::Close),
            ),
        ))
    }
}

pub fn has_body(built: &modeling_module::persistent_data::BuiltModel) -> bool {
    !built.bodies.is_empty() || built.occurrences.iter().any(|o| has_body(&o.source))
}
