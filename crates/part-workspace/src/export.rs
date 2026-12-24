//! The Export dialog: STEP, STL, 3MF and OBJ of the document's parts, DXF of a face or sketch.
//! The Print dialog, which lays the parts on the plate of a printer.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;
use workspace_kit::export::{
    DialogMessage, ExportError, Exportable, Format, Listed, Outline, OutlineError, Output, Picked,
    Solids,
};

use modeling_module::body::PartId;
use modeling_module::operation::sketch::SketchEntity;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::state::{ModelingViewportState, PointPick};
use uuid::Uuid;

/// The open Export dialog over the document's parts.
pub type ExportDialog = workspace_kit::export::ExportDialog<PartId>;

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog with the selected parts checked, or with one part from its row menu.
    Open(Option<PartId>),
    /// Opens the dialog on DXF with the selected face or sketch, or with a sketch from its row menu.
    OpenDxf(Option<Uuid>),
    /// Opens the Print dialog with the selected parts checked.
    Print,
    Dialog(DialogMessage<PartId>),
    Save,
    /// Writes to the file or folder `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(Format, std::path::PathBuf),
    Close,
}

impl PartWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open(_) | ExportMessage::OpenDxf(_) | ExportMessage::Print
                if self.exporting() => {}
            ExportMessage::Print => {
                let selected = self.selected_parts(&cx.read());
                self.open_export(cx, ExportDialog::print(selected, cx.export_stamp, cx.path));
            }
            ExportMessage::Open(part) => {
                let selected =
                    part.map_or_else(|| self.selected_parts(&cx.read()), |part| vec![part]);
                let picked = self.picked_outline(&cx.read());
                let mut dialog = ExportDialog::new(selected, picked, cx.export_stamp);
                if self.no_bodies(&cx.read()) {
                    dialog.choices.format = Format::Dxf;
                }
                self.open_export(cx, dialog);
            }
            ExportMessage::OpenDxf(sketch) => {
                let picked = sketch.map_or_else(
                    || self.picked_outline(&cx.read()),
                    |sketch| Ok(Picked::Sketch(sketch)),
                );
                let mut dialog =
                    ExportDialog::new(self.selected_parts(&cx.read()), picked, cx.export_stamp);
                dialog.choices.format = Format::Dxf;
                self.open_export(cx, dialog);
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
                    ExportDialog::new(Vec::new(), self.picked_outline(&cx.read()), cx.export_stamp)
                });
                dialog.choices.format = format;
                self.export = Some(dialog);
                self.save_export(cx, Some(path), alone);
            }
            ExportMessage::Close => ExportDialog::cancel(&mut self.export),
        }
    }

    fn open_export(&mut self, cx: &mut Cx<'_>, dialog: ExportDialog) {
        self.menu = None;
        self.export = Some(dialog);
        cx.request(workspace::Request::ShowView);
    }

    /// The one flat face or the one sketch selected, as its row or by what the view shows of it.
    pub(crate) fn picked_outline(&self, cx: &ViewCx<'_>) -> Result<Picked, OutlineError> {
        let nothing = || {
            Err(OutlineError::Selection(
                "Select a flat face or a sketch, then open Export again.",
            ))
        };
        if Self::draft(cx).is_some() || self.analysis.measuring() {
            return nothing();
        }
        if let Some(row) = self.tree_selected.and_then(|id| Self::step(cx, id)) {
            return match row.operation {
                ModelingOperation::Sketch(_) => Ok(Picked::Sketch(row.id)),
                _ => nothing(),
            };
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return nothing();
        };
        let view = &state.view;
        let mut sketches: Vec<Uuid> = (view.picked_regions.iter().map(|(sketch, _)| *sketch))
            .chain(view.picked_curves.iter().map(|(sketch, _)| *sketch))
            .chain(view.picked_points.iter().filter_map(|point| match point {
                PointPick::Sketch { sketch, .. } => Some(*sketch),
                PointPick::Face { .. } => None,
            }))
            .collect();
        sketches.sort_unstable();
        sketches.dedup();
        let faces: Vec<_> = (view.selected.iter())
            .filter(|pick| pick.kind == SubshapeKind::Face)
            .collect();
        match (faces.as_slice(), sketches.as_slice()) {
            ([], []) => nothing(),
            ([], [sketch]) => Ok(Picked::Sketch(*sketch)),
            ([face], []) if face.planar => Ok(Picked::Face(Box::new(face.reference()))),
            ([_], []) => Err(OutlineError::Selection(
                "This face is not flat. Select a flat face or a sketch, then open Export again.",
            )),
            _ => Err(OutlineError::Selection(
                "Select only one flat face or one sketch, then open Export again.",
            )),
        }
    }

    /// The face or sketch a DXF file of `dialog` holds, in the model `built`.
    fn outline(
        &self,
        cx: &ViewCx<'_>,
        dialog: &ExportDialog,
        built: model_cache::Soon,
    ) -> Result<Outline, ExportError> {
        let picked = dialog.picked()?;
        let step = match picked {
            Picked::Sketch(id) => Some(Self::step(cx, *id).ok_or(OutlineError::SketchGone)?),
            Picked::Face(_) => None,
        };
        if step.as_ref().is_some_and(|step| step.suppressed) {
            return Err(OutlineError::SketchSuppressed.into());
        }
        let built = workspace_kit::export::landed(Some(built))?;
        let flat = self.outlines.flat(&built, picked)?;
        let document = Self::document_name(cx);
        let projected = step
            .as_ref()
            .map_or(0, |step| projected_edges(step, &built));
        let (file, sketch) = match picked {
            Picked::Sketch(_) => {
                let sketch = step.map_or_default(|step| step.name);
                (format!("{document} {sketch}"), Some(sketch))
            }
            Picked::Face(face) => {
                let several = built.bodies.len() > 1;
                let body = several.then(|| built.body_of_face(&face.name)).flatten();
                let part = body.map(|body| {
                    Self::persistent(cx)
                        .body_name_in(&built, &body.id)
                        .map_or_else(|| body.default_name(), str::to_owned)
                });
                (part.unwrap_or(document), None)
            }
        };
        Ok(Outline {
            file,
            sketch,
            projected,
            flat,
        })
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

    /// Starts to write the parts the open dialog checks to `to`, or where the user says, or to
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
            dialog.follow(cx.view, listed, || self.solids(&cx.read()));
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

    /// Every part with its solid, for the Print dialog.
    fn solids(&self, cx: &ViewCx<'_>) -> Result<Solids<PartId>, ExportError> {
        let built = workspace_kit::export::landed(Some(self.cache.built_now(cx.view, cx.data)))?;
        let products = workspace_kit::export::named_bodies(cx.view, cx.data, &built, &built.bodies);
        let ids = built
            .bodies
            .iter()
            .map(|body| PartId::Body(body.id.clone()));
        Ok(Solids {
            parts: ids.zip(products).collect(),
            one_part: true,
            snapped: built.snapped(),
        })
    }

    /// The checked parts, named as the Parts panel names them.
    fn export_output(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Output, ExportError> {
        if dialog.prints() {
            return dialog.plate(&Self::document_name(cx), cx.view, &self.listed(cx));
        }
        if dialog.choices.format == Format::Dxf {
            let built = self.cache.built_soon(cx.view, cx.data);
            return self.outline(cx, dialog, built).map(Output::Outline);
        }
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
        if listed.len() == 1 && dialog.choices.format == Format::Step {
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

    /// Whether the open dialog has nothing left to write.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        let sketch = |dialog: &ExportDialog| matches!(dialog.picked(), Ok(Picked::Sketch(_)));
        self.no_bodies(cx) && !self.export.as_ref().is_some_and(sketch)
    }

    /// Whether the part has no body, hidden ones counted.
    fn no_bodies(&self, cx: &ViewCx<'_>) -> bool {
        self.cache
            .built_ready(cx.view, cx.data)
            .is_some_and(|built| built.bodies.is_empty())
    }

    /// Why the part has nothing to print.
    pub(crate) fn print_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        self.export_blocker(cx)
            .or_else(|| self.no_bodies(cx).then_some("Make a body first"))
    }

    /// Why the part has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let built = self.cache.built_ready(cx.view, cx.data);
        if built.is_some_and(|built| !built.bodies.is_empty()) {
            return None;
        }
        if self.cache.first_building(cx.data) {
            return Some("The model is building");
        }
        let sketch = matches!(self.picked_outline(cx), Ok(Picked::Sketch(_)));
        (!sketch).then_some("Make a body first")
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let dxf = dialog.choices.format == Format::Dxf;
        let exportable = Exportable {
            document: &Self::document_name(cx),
            parts: &self.listed(cx),
            // Drawing never waits for a build, it draws again once that lands.
            outline: dxf.then(|| {
                let built = self.cache.built_now(cx.view, cx.data);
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

/// How many curves `built` has for the projected edges of the sketch `step`, guides left out.
fn projected_edges(step: &Step, built: &BuiltModel) -> usize {
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        return 0;
    };
    let Some((_, resolved)) = built.sketches.iter().find(|(id, _)| *id == step.id) else {
        return 0;
    };
    let projected = |entity: &SketchEntity| matches!(entity, SketchEntity::Projected { .. });
    let edges = (sketch.entities.iter())
        .filter(|(id, entity)| projected(entity) && !sketch.construction.contains(id));
    edges
        .filter(|(id, _)| {
            let mut found = resolved.entities.iter().filter(|(other, _)| other == id);
            // A projected point stays one.
            found.any(|(_, entity)| !projected(entity))
        })
        .count()
}
