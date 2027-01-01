//! The Export dialog of an assembly: its instances in place, DXF of a face of one or of a view.
//! The Print dialog, which lays their parts on the plate of a printer.

use crate::boundary::{Message, RowMessage};
use crate::{words, AssemblyWorkspace, Cx, ViewCx};
use model_cache::{Shown, Soon, ViewParts};
use modeling_module::occurrence::Occurrence;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::part_picks::PartPicks;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::HashMap;
use uuid::Uuid;
use workspace::Read;
use workspace_kit::export::{
    first_lines, DialogMessage, Dxf, ExportError, Exportable, Format, Listed, Outline,
    OutlineError, Output, Picked, Solids,
};

/// The open Export dialog over the assembly's instances.
pub type ExportDialog = workspace_kit::export::ExportDialog<Uuid>;

/// Why Export and Move wait while the model they need is not built yet.
pub const BUILDING: &str = "The model is building";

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
    #[cfg_attr(not(debug_driver), allow(clippy::needless_pass_by_value))]
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open | ExportMessage::Print if self.exporting() => {}
            ExportMessage::Print => {
                if self.export_blocker(&cx.read()).is_some() {
                    return;
                }
                self.menu = None;
                self.picker = None;
                self.analysis.close_view_menu();
                let selected = self.selected_to_export(&cx.read());
                self.export = Some(ExportDialog::print(selected, cx.export_stamp, cx.path));
                cx.request(workspace::Request::ShowView);
            }
            ExportMessage::Open => {
                if self.export_blocker(&cx.read()).is_some() {
                    return;
                }
                self.menu = None;
                self.picker = None;
                self.analysis.close_view_menu();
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
            Message::Row(RowMessage::SelectInside(path)) => {
                if let Some(&instance) = path.first() {
                    self.toggle_exported(cx, instance);
                }
                true
            }
            Message::Row(RowMessage::SelectPattern(id)) => {
                self.toggle_exported_copies(cx, *id);
                true
            }
            Message::Row(
                RowMessage::ToggleHidden(_)
                | RowMessage::ToggleCopies(_)
                | RowMessage::TogglePattern(_)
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

    /// Picks every copy of the pattern `id`, or takes them out when all are picked.
    fn toggle_exported_copies(&mut self, cx: &ViewCx<'_>, id: Uuid) {
        let listed = self.listed(cx);
        let mut copies = self.copies_of(cx, id);
        copies.retain(|copy| listed.iter().any(|part| part.id == *copy));
        if let Some(dialog) = &mut self.export {
            let picked = dialog.picked_parts(&listed);
            let whole = copies.iter().all(|copy| picked.contains(copy));
            dialog.update(DialogMessage::Pick(copies, !whole));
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
                open: dialog.picks_parts(&listed) && !dialog.running(),
            }
        });
        PartPicks::show(cx.viewport, picks);
    }

    /// The instances selected directly, through an inner part or by a face or edge, none while
    /// Measure takes the picks or the assembly has one instance.
    fn selected_to_export(&self, cx: &ViewCx<'_>) -> Vec<Uuid> {
        let listed = self.listed(cx);
        if self.analysis.measuring() || listed.len() == 1 {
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
            .chain(
                state
                    .view
                    .selected_inside
                    .iter()
                    .filter_map(|path| path.first().copied()),
            )
            .chain(faces)
            .filter(|id| listed.iter().any(|part| part.id == *id))
            .collect()
    }

    /// The one flat face of an instance selected.
    fn picked_face(&self, cx: &ViewCx<'_>) -> Result<Picked, OutlineError> {
        let refused = |why| Err(OutlineError::Selection(why));
        // The first click on a part selects it as a whole.
        let nothing = "Select a part, then a flat face of it, and open Export again.";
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
        let placed = match picked {
            Picked::Face(face) => {
                let placed = |o: &&Occurrence| o.id == face.name.step;
                built.model().occurrences.iter().find(placed)
            }
            Picked::Sketch(_) => None,
        };
        let file = placed.map_or_else(
            || Self::exported_document(cx),
            |o| workspace_kit::documents::occurrence_name(cx.view, &Self::instances(cx), o),
        );
        Ok(Outline {
            file,
            sketch: None,
            projected: 0,
            flat: self.outlines.flat(built.model(), picked, &**cx.view)?,
        })
    }

    /// Starts to write the instances the open dialog checks to `to`, or where the user says, or to
    /// download them in the browser.
    fn save_export(&mut self, cx: &Cx<'_>, to: Option<std::path::PathBuf>, alone: bool) {
        if let Some(mut dialog) = self.export.take_if(|dialog| !dialog.running()) {
            dialog.save(
                self.export_output(&cx.read(), &dialog, to.is_some()),
                to,
                alone,
            );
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

    /// The checked instances of `listed` a view shows.
    fn view_parts(dialog: &ExportDialog, listed: &[Listed<Uuid>]) -> ViewParts {
        let checked = listed.iter().zip(dialog.checks(listed));
        ViewParts::Instances(
            checked
                .filter_map(|(part, checked)| checked.then_some(part.id))
                .collect(),
        )
    }

    /// The checked instances where the assembly places them, named as the Parts panel names them.
    /// To `wait` is for a view whose lines are still worked out.
    fn export_output(
        &self,
        cx: &ViewCx<'_>,
        dialog: &ExportDialog,
        wait: bool,
    ) -> Result<Output, ExportError> {
        if dialog.prints() {
            return dialog.plate(&Self::exported_document(cx), cx.view, &self.listed(cx));
        }
        if dialog.choices.format == Format::Dxf {
            let listed = self.listed(cx);
            if dialog.writes_view(&listed) {
                return dialog.view_output(
                    (&self.cache, cx.view, self.data),
                    Self::view_parts(dialog, &listed),
                    (&Self::exported_document(cx), &listed),
                    wait,
                );
            }
            let built = self.cache.shown_soon(cx.view, self.data);
            return self.outline(cx, dialog, built)?.try_into();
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
                .filter(|o| {
                    let placed = o.copy.map_or(o.id, |copy| copy.instance);
                    exports_body(o) && instances.iter().any(|i| i.id == placed)
                })
                .map(|o| Listed {
                    id: o.id,
                    name: workspace_kit::documents::occurrence_name(cx.view, &instances, o),
                    hidden: hidden.contains(&o.id),
                })
                .collect()
        })
    }

    /// Whether no placed part has a body to export, hidden ones counted.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        !matches!(self.no_body(cx), None | Some(BUILDING))
    }

    /// Why Export and Print can't open: an open dialog, or nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if Self::draft(cx).is_some() {
            return Some(workspace_kit::views::open_dialog_tip());
        }
        self.no_body(cx)
    }

    /// Why the assembly has nothing to export.
    fn no_body(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if Self::assembly(cx).instances().is_empty() {
            return Some("Insert a part first");
        }
        let built = self.built(cx)?;
        if built.model.occurrences.iter().any(exports_body) {
            return None;
        }
        // The model without a body may stand in for the one that builds.
        Some(if self.cache.building(cx.data) {
            BUILDING
        } else if built.model.occurrences.iter().any(|o| has_body(&o.source)) {
            crate::words::assembly_show_part_inside()
        } else if built.failures.iter().any(|f| f.missing) {
            "The placed parts don't build, open one to fix it"
        } else {
            "Model a placed part first"
        })
    }

    /// What the exported file will lack or may have wrong of the picked parts and the shown ones it
    /// can't list because they fail, one line each.
    pub(crate) fn export_gaps(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let Some(dialog) = &self.export else {
            return Vec::new();
        };
        let hidden = &Self::session(cx).hidden;
        let listed = self.listed(cx);
        let checks: HashMap<Uuid, bool> = (listed.iter().map(|part| part.id))
            .zip(dialog.checks(&listed))
            .collect();
        let checked = |id: Uuid| {
            let listed = checks.get(&id).copied();
            listed.unwrap_or_else(|| !hidden.contains(&id))
        };
        let outlines = dialog.choices.format == Format::Dxf && !dialog.writes_view(&listed);
        // The outline of a face lacks only what the steps of its own part did to it.
        let of_face = match dialog.picked() {
            Ok(Picked::Face(face)) if outlines => Some(face.name.step),
            _ => None,
        };
        let written = |id: Uuid| {
            if outlines {
                of_face == Some(id)
            } else {
                checked(id)
            }
        };
        let instances = Self::assembly(cx).instances().iter();
        let failing = instances.flat_map(|instance| self.failure_gaps(cx, instance, written));
        let mut lines: Vec<String> = Vec::new();
        for line in failing.chain(self.wrong_gaps(cx, written, !outlines)) {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        first_lines(lines, words::assembly_more_gaps)
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let listed = self.listed(cx);
        let dxf = dialog.choices.format == Format::Dxf;
        let exportable = Exportable {
            document: &Self::exported_document(cx),
            parts: &listed,
            rolled_back: false,
            // Drawing never waits for a build, it draws again once that lands.
            lacking: &self.export_gaps(cx),
            note: None,
            dxf: dxf.then(|| {
                if dialog.writes_view(&listed) {
                    let parts = Self::view_parts(dialog, &listed);
                    let drawing = dialog.view_drawing((&self.cache, cx.view, self.data), parts);
                    Dxf::View(drawing)
                } else {
                    let built = self.cache.shown_now(cx.view, self.data);
                    Dxf::Outline(self.outline(cx, dialog, built))
                }
            }),
            unit: Self::units(cx).length,
        };
        let send = |message| Message::Export(ExportMessage::Dialog(message));
        let ends = (
            Message::Export(ExportMessage::Save),
            Message::Export(ExportMessage::Close),
        );
        let content = dialog
            .print_view(&exportable, cx.layout.dialog, send, ends.clone())
            .unwrap_or_else(|| dialog.view(&exportable, send, ends));
        let resized = |size| Message::DialogResized(size, None);
        Some(workspace::Dialog::measured(content, &"export", resized).picking())
    }
}

/// Whether `placed` shows a body, itself or in a part it places.
pub fn shows_body(placed: &Occurrence) -> bool {
    placed.shown && exports_body(placed)
}

/// Whether an export of `placed` holds a body: a hidden one can be checked, what is hidden inside
/// is left out.
fn exports_body(placed: &Occurrence) -> bool {
    let source = placed.shown_source();
    !source.bodies.is_empty() || source.occurrences.iter().any(shows_body)
}

fn has_body(built: &modeling_module::persistent_data::BuiltModel) -> bool {
    !built.bodies.is_empty() || built.occurrences.iter().any(|o| has_body(&o.source))
}
