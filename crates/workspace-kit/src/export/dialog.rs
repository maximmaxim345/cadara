//! The open Export dialog: which parts it writes, into which files, and what it says of them.

use super::drawing::{side_name, DrawingCache, SIDES};
use super::files::{self, Replace};
#[cfg(not(target_arch = "wasm32"))]
use super::job::Making;
use super::job::{current, failed_line, made_line, Job};
use super::outline::size_line;
use super::print::{Print, PrintMessage, Solids};
use super::printer::PrinterList;
use super::{
    Choices, Contents, DrawingChoices, ExportError, Files, Format, Outline, OutlineError, Picked,
};
use crate::ui::library;
use model_cache::{ModelCache, ViewParts};
use model_io::mesh_export::Refinement;
use model_io::view::ViewDrawing;
use modeling_module::expression::LengthUnit;
use occara::step::Product;
use project::{DataId, ProjectView};
use std::sync::Arc;
use std::time::Duration;

/// A part the Export dialog can write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed<Id> {
    pub id: Id,
    /// The name its row in the Parts panel shows.
    pub name: String,
    pub hidden: bool,
}

/// What an open Export dialog can write and what it warns of.
pub struct Exportable<'a, Id> {
    pub document: &'a str,
    pub parts: &'a [Listed<Id>],
    /// What the files will lack of the picked parts because these fail, one line each.
    pub lacking: &'a [String],
    /// Why the view shows something else than the files get.
    pub note: Option<String>,
    /// The rollback marker leaves steps out.
    pub rolled_back: bool,
    /// What a DXF file holds, read while DXF is chosen.
    pub dxf: Option<Dxf>,
    /// The unit the size of the outline reads in.
    pub unit: LengthUnit,
}

/// What a DXF file of the open dialog holds.
pub enum Dxf {
    /// What [`ExportDialog::picked`] looks like.
    Outline(Result<Outline, ExportError>),
    /// The picked parts from a side, `None` while their lines are worked out.
    View(Result<Option<Arc<ViewDrawing>>, ExportError>),
}

/// The choices of an open Export dialog. With one part it lists none and writes that part.
#[derive(Debug)]
pub struct ExportDialog<Id> {
    pub choices: Choices,
    /// The user chose the format, so the next dialog opens on it once this one exports.
    chose_format: bool,
    /// The exportable parts selected at opening. Only an empty list defaults to shown parts.
    selected: Vec<Id>,
    /// The face or sketch selected before it opened, which DXF writes, else what to select.
    picked: Result<Picked, OutlineError>,
    /// The parts picked or dropped since.
    toggled: Vec<(Id, bool)>,
    /// The list that is open.
    open: Option<List>,
    /// Files of the last chosen folder waiting for the user to let them go.
    replace: Option<Replace>,
    /// Why the last export made no file, until the next one or a changed choice.
    failed: Option<String>,
    /// What file names end in, the date and time of an earlier state shown in History.
    stamp: Option<String>,
    drawing: DrawingCache,
    /// The export it started, until that lands or Cancel stops it.
    job: Option<Job>,
    /// It is the Print dialog, which lays the parts on the plate and always writes 3MF.
    print: Option<Print<Id>>,
}

/// A list one of its rows opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Formats,
    /// The sides a view is drawn from.
    Sides,
    /// The sizes of printers or the slicers.
    Printer(PrinterList),
}

#[derive(Debug, Clone)]
pub enum DialogMessage<Id> {
    Choose(Choices),
    /// Picks the parts, or drops them.
    Pick(Vec<Id>, bool),
    /// Opens the list, or closes it.
    Toggle(List),
    /// Leaves the files the chosen folder has alone.
    KeepExisting,
    Print(PrintMessage),
}

/// What an export writes.
pub enum Output {
    /// The file `name` holding `product`.
    One { name: String, product: Product },
    /// A file per part of the document `name`.
    PerPart { name: String, parts: Vec<Product> },
    /// The DXF file `name` holding `text`.
    Dxf { name: String, text: String },
    /// The file `name` of bodies standing on the `plate`, for the slicer.
    Plate {
        name: String,
        plate: Product,
        folder: std::path::PathBuf,
        slicer: Option<std::path::PathBuf>,
    },
}

/// What the dialog says while [`Exportable::rolled_back`].
const ROLLED_BACK: &str = "The model is rolled back. Steps below the marker are not in the file.";
/// What a program opening an STL file has to be told, since the file cannot say it.
const STL_NOTE: &str = "STL has no unit. The numbers are millimeters.";
/// What the options of both dialogs do, for the words a label can't explain.
const HELP: &[icara::OptionHelp] = &[icara::OptionHelp::new(
    "Quality",
    "How finely round faces are cut into triangles. High prints smoother and makes a larger file.",
)];
/// What a program opening an OBJ file has to be told, since the file cannot say it.
const OBJ_NOTE: &str = "OBJ has no unit. The numbers are millimeters, with Z up.";
/// How long an export without a dialog, as the debug driver asks for, waits for the lines of a view.
const LINES_WAIT: Duration = Duration::from_secs(5);
/// What Print does, over its rows.
const PRINTS: &str = "Lays parts flat on the plate of your 3D printer.";
const BUILDING: &str = "The model is still building.";
/// What Export does with a file.
const WRITES: &str = if cfg!(target_arch = "wasm32") {
    "Downloads"
} else {
    "Writes"
};
/// Files a line names before it counts the rest.
const NAMED_FILES: usize = 3;

impl<Id: Clone + PartialEq> ExportDialog<Id> {
    /// The dialog opened with the parts `selected` and the face or sketch `picked` selected. File names
    /// end in `stamp`, the date and time of an earlier state shown in History.
    #[must_use]
    pub fn new(
        selected: Vec<Id>,
        picked: Result<Picked, OutlineError>,
        stamp: Option<&str>,
    ) -> Self {
        Self {
            stamp: stamp.map(str::to_owned),
            choices: Choices {
                format: library::load_state(&storage::layout::projects_root()).export_format,
                ..Choices::default()
            },
            chose_format: false,
            selected,
            picked,
            toggled: Vec::new(),
            open: None,
            replace: None,
            failed: None,
            drawing: DrawingCache::default(),
            job: None,
            print: None,
        }
    }

    /// The Print dialog of a document whose project lies in `project`, opened like [`Self::new`].
    #[must_use]
    pub fn print(selected: Vec<Id>, stamp: Option<&str>, project: &std::path::Path) -> Self {
        let nothing = Err(OutlineError::Selection("Print takes parts."));
        Self {
            choices: Choices {
                format: Format::ThreeMf,
                ..Choices::default()
            },
            print: Some(Print::new(project)),
            ..Self::new(selected, nothing, stamp)
        }
    }

    /// Whether it is the Print dialog.
    #[must_use]
    pub const fn prints(&self) -> bool {
        self.print.is_some()
    }

    /// Has the Print dialog show the document `view`, whose `listed` parts hold their solids in
    /// place in `parts`, asked once per change of it, and again while it builds.
    pub fn follow(
        &mut self,
        view: &std::sync::Arc<project::ProjectView>,
        listed: impl FnOnce() -> Vec<Listed<Id>>,
        parts: impl FnOnce() -> Result<Solids<Id>, ExportError>,
    ) {
        if self.print.is_none() {
            return;
        }
        let listed = listed();
        let checked = self.checked(&listed);
        if let Some(print) = &mut self.print {
            print.follow(view, checked, parts);
        }
    }

    /// What Print makes of the checked ones of `listed` in the document `view`.
    ///
    /// # Errors
    /// Returns [`ExportError`] while the model builds, or when nothing is checked.
    pub fn plate(
        &self,
        document: &str,
        view: &std::sync::Arc<project::ProjectView>,
        listed: &[Listed<Id>],
    ) -> Result<Output, ExportError> {
        let print = self.print.as_ref().ok_or(ExportError::Empty)?;
        Ok(Output::Plate {
            name: self.file_name(document, listed),
            plate: print.plate(view, self.checked(listed))?,
            folder: print.folder().into(),
            slicer: print.slicer().map(Into::into),
        })
    }

    /// Whether an id is of a checked one of `parts`.
    fn checked<'a>(&self, parts: &'a [Listed<Id>]) -> impl Fn(&Id) -> bool + use<'a, Id> {
        let checks = self.checks(parts);
        move |id| {
            let mut found = parts.iter().zip(&checks);
            found.any(|(part, checked)| *checked && part.id == *id)
        }
    }

    /// Takes a choice, none while an export runs.
    pub fn update(&mut self, message: DialogMessage<Id>) {
        if self.job.is_some() {
            return;
        }
        if !matches!(message, DialogMessage::Toggle(_)) {
            self.failed = None;
        }
        let open = self.open.take();
        match message {
            DialogMessage::Choose(choices) => {
                // Hidden lines are worked out with the others, so showing them starts nothing over.
                let mut before = self.choices;
                before.drawing.hidden = choices.drawing.hidden;
                if choices != before || self.drawing.failed() {
                    self.drawing.clear();
                }
                self.chose_format |= choices.format != self.choices.format;
                self.choices = choices;
                self.replace = None;
            }
            DialogMessage::Pick(ids, picked) => {
                self.toggled.retain(|(id, _)| !ids.contains(id));
                self.toggled.extend(ids.into_iter().map(|id| (id, picked)));
                self.drawing.clear();
                self.replace = None;
            }
            DialogMessage::Toggle(list) => {
                self.open = (open != Some(list)).then_some(list);
            }
            DialogMessage::KeepExisting => self.replace = None,
            DialogMessage::Print(message) => {
                self.failed = self.print.as_mut().and_then(|print| print.update(message));
            }
        }
    }

    /// The face or sketch a DXF file holds.
    ///
    /// # Errors
    /// Returns the [`OutlineError`] saying what to select when the selection held none.
    pub fn picked(&self) -> Result<&Picked, OutlineError> {
        self.picked.as_ref().map_err(Clone::clone)
    }

    /// Whether an export of `parts` writes a view of them: unless a face or sketch was selected
    /// or there is no part, DXF starts on one.
    #[must_use]
    pub fn writes_view(&self, parts: &[Listed<Id>]) -> bool {
        self.choices.format == Format::Dxf
            && !parts.is_empty()
            && (self.choices.drawing.contents).map_or_else(
                || self.picked.is_err(),
                |contents| contents == Contents::View,
            )
    }

    /// The view of `parts` a DXF file holds, `None` while its lines are worked out.
    ///
    /// # Errors
    /// Returns [`ExportError`] without parts, while the model builds or when the kernel fails.
    pub fn view_drawing(
        &self,
        source: (&Arc<ModelCache>, &Arc<ProjectView>, DataId),
        parts: ViewParts,
    ) -> Result<Option<Arc<ViewDrawing>>, ExportError> {
        let from = self.choices.drawing.from;
        self.drawing.drawing(source, parts, from, Duration::ZERO)
    }

    /// The file of the view of `parts`, which are among the `listed` ones of the `document`. To
    /// `wait` is for lines still worked out, up to `LINES_WAIT`.
    ///
    /// # Errors
    /// Returns [`ExportError`] when [`Self::view_drawing`] does or the lines are not there.
    pub fn view_output(
        &self,
        source: (&Arc<ModelCache>, &Arc<ProjectView>, DataId),
        parts: ViewParts,
        (document, listed): (&str, &[Listed<Id>]),
        wait: bool,
    ) -> Result<Output, ExportError> {
        let wait = if wait { LINES_WAIT } else { Duration::ZERO };
        let from = self.choices.drawing.from;
        let drawing = self
            .drawing
            .drawing(source, parts, from, wait)?
            .ok_or(ExportError::Drawing)?;
        Ok(Output::Dxf {
            name: self.view_name(document, listed),
            text: drawing.dxf(self.choices.drawing.hidden)?,
        })
    }

    /// The name of the file with the view of `parts`.
    fn view_name(&self, document: &str, parts: &[Listed<Id>]) -> String {
        let name = self.file_name(document, parts);
        format!("{name} {}", side_name(self.choices.drawing.from))
    }

    /// Whether the user picks what the export writes out of `parts`. The outline in a DXF is the
    /// one face or sketch selected before, and a document with one part always exports it.
    #[must_use]
    pub fn picks_parts(&self, parts: &[Listed<Id>]) -> bool {
        parts.len() > 1 && (self.choices.format != Format::Dxf || self.writes_view(parts))
    }

    /// Picks `id` out of `parts`, or drops it when it is picked, while the export
    /// [picks parts](Self::picks_parts).
    pub fn toggle(&mut self, id: Id, parts: &[Listed<Id>]) {
        let picked = parts
            .iter()
            .zip(self.checks(parts))
            .find_map(|(part, picked)| (part.id == id).then_some(picked));
        if let Some(picked) = picked.filter(|_| self.picks_parts(parts)) {
            self.update(DialogMessage::Pick(vec![id], !picked));
        }
    }

    /// The ones of `parts` the export writes.
    #[must_use]
    pub fn picked_parts(&self, parts: &[Listed<Id>]) -> Vec<Id> {
        if self.choices.format == Format::Dxf && !self.writes_view(parts) {
            return Vec::new();
        }
        parts
            .iter()
            .zip(self.checks(parts))
            .filter(|(_, picked)| *picked)
            .map(|(part, _)| part.id.clone())
            .collect()
    }

    /// Whether an export it started runs.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.job.is_some()
    }

    /// For each of `parts`, whether the export writes it.
    #[must_use]
    pub fn checks(&self, parts: &[Listed<Id>]) -> Vec<bool> {
        if parts.len() == 1 {
            return vec![true];
        }
        parts
            .iter()
            .map(|part| {
                self.toggled
                    .iter()
                    .find(|(id, _)| *id == part.id)
                    .map_or_else(
                        || {
                            if self.selected.is_empty() {
                                !part.hidden
                            } else {
                                self.selected.contains(&part.id)
                            }
                        },
                        |(_, checked)| *checked,
                    )
            })
            .collect()
    }

    /// The file name an export of `parts` into one file starts from: the part's when it writes
    /// one of several or the one selected, else the name of the `document`.
    #[must_use]
    pub fn file_name(&self, document: &str, parts: &[Listed<Id>]) -> String {
        let checks = self.checks(parts);
        let mut checked = parts.iter().zip(checks).filter(|(_, picked)| *picked);
        match (checked.next(), checked.next()) {
            (Some((part, _)), None) if parts.len() > 1 || self.selected.contains(&part.id) => {
                part.name.clone()
            }
            _ => document.to_owned(),
        }
    }

    /// Whether an export of `parts` writes a file for each.
    #[must_use]
    pub fn per_part(&self, parts: &[Listed<Id>]) -> bool {
        self.choices.files == Files::PerPart
            && self.choices.format != Format::Dxf
            && self.picked_parts(parts).len() > 1
    }

    /// Cancel: stops the export that runs, else closes the dialog.
    pub fn cancel(open: &mut Option<Self>) {
        let Some(dialog) = open else {
            return;
        };
        match &dialog.job {
            Some(job) if job.stop() => dialog.job = None,
            Some(_) => {}
            None => {
                if let Some(print) = &mut dialog.print {
                    // Closing with a size typed keeps it like leaving its field. Without one
                    // the next press closes.
                    if let Some(failed) = print.commit_size() {
                        dialog.failed = Some(failed);
                        return;
                    }
                }
                *open = None;
            }
        }
    }

    /// Esc: closes an open list, answers the question about files a folder already has like
    /// `Back`, else does what Cancel does. Returns whether `open` held one.
    pub fn escape(open: &mut Option<Self>) -> bool {
        let Some(dialog) = open else {
            return false;
        };
        if dialog.open.take().is_none() && dialog.replace.take().is_none() {
            Self::cancel(open);
        }
        true
    }

    /// Starts to write `output`, asking where to unless `to` says, or to download it in the
    /// browser. [`Self::land`] says how it ended. An export `alone` had no open dialog before.
    pub fn save(
        &mut self,
        output: Result<Output, ExportError>,
        to: Option<std::path::PathBuf>,
        alone: bool,
    ) {
        let replace = self.replace.take();
        // The dialog may close with it.
        self.failed = self.print.as_mut().and_then(Print::commit_size);
        self.job = match current().map_or(output, |files| Err(ExportError::Busy(files))) {
            Ok(output) => {
                let job = start(output, self.stamp.as_deref(), self.choices, to, replace);
                if job.is_some() && std::mem::take(&mut self.chose_format) {
                    let root = storage::layout::projects_root();
                    let kept = library::set_export_format(&root, self.choices.format);
                    self.failed = kept.err().map(|e| e.to_string());
                }
                job
            }
            Err(e) => Some(Job::ended(Err(e))),
        };
        if let Some(job) = &mut self.job {
            job.alone = alone;
        }
    }

    /// Takes the end of the export `open` runs: closes the dialog once it made its files, else
    /// has it say why it made none. Returns what the shell shows.
    pub fn land(open: &mut Option<Self>) -> Option<workspace::Request> {
        let dialog = open.as_mut()?;
        let result = dialog.job.as_ref()?.landed()?;
        let alone = dialog.job.take().is_some_and(|job| job.alone);
        match result {
            Ok(Saved::Made(made)) => {
                *open = None;
                Some(workspace::Request::Notice(made_line(&made)))
            }
            Ok(Saved::Handed(line)) => {
                *open = None;
                Some(workspace::Request::Notice(line))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Saved::Exists(replace)) => {
                dialog.replace = Some(replace);
                open.take_if(|_| alone);
                None
            }
            Err(ExportError::Stopped) => None,
            // The dialog says so by itself.
            Err(ExportError::Busy(_)) if !alone => None,
            Err(e) => {
                let failed = failed_line(&e);
                if alone {
                    *open = None;
                    return Some(workspace::Request::FileError(failed));
                }
                dialog.failed = Some(failed);
                None
            }
        }
    }

    /// Closes `open` and gives its export away once that runs long enough to go on without a
    /// dialog, or at once when the dialog goes `now`.
    pub fn take_export(open: &mut Option<Self>, now: bool) -> Option<Job> {
        let runs = |dialog: &mut Self| {
            dialog
                .job
                .as_ref()
                .is_some_and(|job| job.leaves_dialog(now))
        };
        open.take_if(runs)?.job
    }

    /// The dialog over what is `exportable`.
    #[allow(clippy::too_many_lines)]
    pub fn view<'a, M: Clone + 'a>(
        &self,
        exportable: &Exportable<'_, Id>,
        send: impl Fn(DialogMessage<Id>) -> M + Copy + 'a,
        (save, close): (M, M),
    ) -> icara::Dialog<'a, M>
    where
        Id: 'a,
    {
        let Exportable {
            document,
            parts,
            lacking,
            ref note,
            ref dxf,
            rolled_back,
            unit,
        } = *exportable;
        let (outline, drawing) = match dxf {
            Some(Dxf::Outline(outline)) => (Some(outline), None),
            Some(Dxf::View(drawing)) => (None, Some(drawing)),
            None => (None, None),
        };
        let picked = outline.map_or_else(
            || self.picked_parts(parts).len(),
            |outline| usize::from(outline.is_ok()),
        );
        let ready = picked > 0 && drawing.is_none_or(|drawing| matches!(drawing, Ok(Some(_))));
        let choices = self.choices;
        let progress = self.job.as_ref().and_then(Job::line);
        let runs = progress.is_some();
        let busy = self.busy();
        let save = (!runs && busy.is_none()).then_some(save);
        let said = progress.or_else(|| self.failed.clone()).or(busy);
        let choose = move |choices| (!runs).then(|| send(DialogMessage::Choose(choices)));
        let lacking = if outline.is_some() { &[] } else { lacking };
        let mut body = self
            .first_rows(None, (parts, lacking, rolled_back), runs, send)
            .push(icara::menu_row(
                "Format",
                Format::ALL
                    .map(|format| icara::RowChoice {
                        label: format.label(),
                        detail: Some(format.purpose()),
                        active: choices.format == format,
                        on_press: choose(Choices { format, ..choices }),
                    })
                    .into(),
                self.open == Some(List::Formats) && !runs,
                send(DialogMessage::Toggle(List::Formats)),
            ))
            .push(
                iced::widget::text(choices.format.explained())
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
                    .width(iced::Length::Fill),
            );
        // The options of one format come right below it.
        if dxf.is_some() && !parts.is_empty() {
            body = body.extend(self.drawing_rows(drawing.is_some(), runs, send));
        }
        if let Some(Ok(outline)) = outline {
            body = body.push(outline_rows(outline, unit));
        }
        if !matches!(choices.format, Format::Step | Format::Dxf) {
            let quality = |refinement| icara::RowChoice {
                label: quality_name(refinement),
                detail: None,
                active: choices.refinement == refinement,
                on_press: choose(Choices {
                    refinement,
                    ..choices
                }),
            };
            body = body.push(icara::choice_row(
                "Quality",
                [
                    quality(Refinement::Low),
                    quality(Refinement::Medium),
                    quality(Refinement::High),
                ],
            ));
        }
        let units_note = match choices.format {
            Format::Stl => Some(STL_NOTE),
            Format::Obj => Some(OBJ_NOTE),
            _ => None,
        };
        if let Some(note) = units_note {
            body = body.push(
                iced::widget::text(note)
                    .size(icara::theme::TEXT_SMALL)
                    .width(iced::Length::Fill),
            );
        }
        if picked > 1 && choices.format != Format::Dxf {
            let files = |label, files| icara::RowChoice {
                label,
                detail: None,
                active: choices.files == files,
                on_press: choose(Choices { files, ..choices }),
            };
            body = body.push(icara::choice_row(
                "Files",
                [
                    files("One file", Files::One),
                    files("One per part", Files::PerPart),
                ],
            ));
        }
        let writes = ready && self.replace.is_none();
        let mut line = match (outline, drawing) {
            (Some(outline), _) => outline_line(outline.as_ref(), self.stamp.as_deref()),
            (_, Some(drawing)) if picked > 0 => {
                self.view_line(drawing.as_ref(), document, parts, unit)
            }
            _ => self.summary(document, parts),
        };
        if let Some(note) = note.as_ref().filter(|_| writes && outline.is_none()) {
            line = format!("{line} {note}");
        }
        let footer = if self.replace.is_some() {
            icara::action_footer(
                ("Back", Some(send(DialogMessage::KeepExisting))),
                ("Replace", save),
            )
        } else {
            let action: std::borrow::Cow<'a, str> = match picked {
                0 => "Export".into(),
                files if self.per_part(parts) => format!("Export {files} files").into(),
                _ => "Export 1 file".into(),
            };
            icara::action_footer(("Cancel", Some(close)), (action, save.filter(|_| ready)))
        };
        self.framed("Export", body, said.unwrap_or(line), footer)
    }

    /// The rows both dialogs start with: what the dialog `does`, what the file will lack and the
    /// picked parts.
    fn first_rows<'a, M: Clone + 'a>(
        &self,
        does: Option<&'a str>,
        (parts, lacking, rolled_back): (&[Listed<Id>], &[String], bool),
        runs: bool,
        send: impl Fn(DialogMessage<Id>) -> M + 'a,
    ) -> iced::widget::Column<'a, M>
    where
        Id: 'a,
    {
        let status: Vec<_> = (lacking.iter().cloned().map(icara::StatusLine::warning))
            .chain(rolled_back.then(|| icara::StatusLine::info(ROLLED_BACK)))
            .collect();
        let does = does.map(|does| {
            iced::widget::text(does)
                .size(icara::theme::TEXT_SMALL)
                .width(iced::Length::Fill)
        });
        iced::widget::Column::new()
            .spacing(8)
            .push(does)
            .push((!status.is_empty()).then(|| icara::status_block(status)))
            .push(
                self.picks_parts(parts)
                    .then(|| self.part_field(parts, runs, send)),
            )
    }

    /// The dialog `title` around `body`, with what it writes or why it can't in the `line` over the
    /// `footer`.
    fn framed<'a, M: Clone + 'a>(
        &self,
        title: &'a str,
        body: iced::widget::Column<'a, M>,
        line: String,
        footer: iced::Element<'a, M>,
    ) -> icara::Dialog<'a, M> {
        let ink = if self.failed.is_some() {
            icara::theme::DANGER
        } else {
            icara::theme::DIMMED_INK
        };
        let line = iced::widget::text(line)
            .size(icara::theme::TEXT_SMALL)
            .color(ink);
        let line = iced::widget::container(line).padding(iced::Padding::ZERO.top(8));
        icara::Dialog::new(title, icara::option_help(icara::short_end(body), HELP))
            .hint(Some(line))
            .footer(footer)
    }

    /// The Print dialog over what is `exportable`, laid out at `place`, `None` when it is the Export
    /// dialog.
    pub fn print_view<'a, M: Clone + 'a>(
        &'a self,
        exportable: &Exportable<'_, Id>,
        place: workspace::DialogPlace,
        send: impl Fn(DialogMessage<Id>) -> M + Copy + 'a,
        (save, close): (M, M),
    ) -> Option<icara::Dialog<'a, M>>
    where
        Id: 'a,
    {
        let print = self.print.as_ref()?;
        let Exportable {
            document,
            parts,
            lacking,
            ref note,
            rolled_back,
            ..
        } = *exportable;
        let line = self.job.as_ref().and_then(Job::line);
        let runs = line.is_some();
        let choose = (!runs).then_some(move |message| send(DialogMessage::Print(message)));
        let ready = print.ready(self.checked(parts));
        let toggle = move |list| send(DialogMessage::Toggle(List::Printer(list)));
        let open = match self.open {
            Some(List::Printer(list)) if !runs => Some(list),
            _ => None,
        };
        let body = self
            .first_rows(Some(PRINTS), (parts, lacking, rolled_back), runs, send)
            .push(print.plate_view(self.checked(parts), place, choose))
            .push(print.settings_view(open, toggle, choose));
        let picked = !self.picked_parts(parts).is_empty();
        let line = line
            .or_else(|| self.failed.clone())
            .or_else(|| self.busy())
            .unwrap_or_else(|| {
                if !picked {
                    return "Pick at least one part to print.".into();
                }
                if let Err(Some(why)) = ready {
                    return why.into();
                }
                let file = files::stamped(&self.file_name(document, parts), self.stamp.as_deref());
                #[cfg(target_arch = "wasm32")]
                let line = format!("Downloads {file}.3mf. Open it in your slicer.");
                #[cfg(not(target_arch = "wasm32"))]
                let line = {
                    let slicer = print
                        .slicer()
                        .map_or_else(|| "your slicer".into(), super::slicer::name);
                    format!("Opens {file}.3mf in {slicer}.")
                };
                (note.as_ref()).map_or_else(|| line.clone(), |note| format!("{line} {note}"))
            });
        let go = !runs && self.busy().is_none() && ready.is_ok() && picked;
        let label = if cfg!(target_arch = "wasm32") {
            "Download 3MF"
        } else {
            "Open in slicer"
        };
        let footer = icara::action_footer(("Cancel", Some(close)), (label, go.then_some(save)));
        Some(self.framed("3D print", body, line, footer))
    }

    /// Why no export starts while another one runs.
    fn busy(&self) -> Option<String> {
        if self.job.is_some() {
            return None;
        }
        current().map(|files| ExportError::Busy(files).to_string())
    }

    /// What a DXF file holds and, for a `view`, its side and hidden lines, grey while an export
    /// `runs`.
    fn drawing_rows<'a, M: Clone + 'a>(
        &self,
        view: bool,
        runs: bool,
        send: impl Fn(DialogMessage<Id>) -> M,
    ) -> Vec<iced::Element<'a, M>> {
        let drawing = self.choices.drawing;
        let choice = |label, active, drawing| icara::RowChoice {
            label,
            detail: None,
            active,
            on_press: (!runs).then(|| {
                send(DialogMessage::Choose(Choices {
                    drawing,
                    ..self.choices
                }))
            }),
        };
        let contents = |label, contents, active| {
            let contents = Some(contents);
            let drawing = DrawingChoices {
                contents,
                ..drawing
            };
            choice(label, active, drawing)
        };
        let mut rows = vec![icara::choice_row(
            "Contents",
            [
                contents("Selection", Contents::Selection, !view),
                contents("View", Contents::View, view),
            ],
        )];
        if view {
            let sides = SIDES.map(|(label, from)| {
                let active = drawing.from == from;
                choice(label, active, DrawingChoices { from, ..drawing })
            });
            rows.push(icara::menu_row(
                "View from",
                sides.into(),
                self.open == Some(List::Sides) && !runs,
                send(DialogMessage::Toggle(List::Sides)),
            ));
            let other = DrawingChoices {
                hidden: !drawing.hidden,
                ..drawing
            };
            let toggle = choice("Hidden lines", drawing.hidden, other).on_press;
            rows.push(icara::checkbox_maybe(
                "Hidden lines",
                drawing.hidden,
                toggle.map(|message| move |_| message.clone()),
            ));
        }
        rows
    }

    /// What Export writes of the view `drawing` of `parts`, or what it waits for.
    fn view_line(
        &self,
        drawing: Result<&Option<Arc<ViewDrawing>>, &ExportError>,
        document: &str,
        parts: &[Listed<Id>],
        unit: LengthUnit,
    ) -> String {
        match drawing {
            Err(ExportError::Building) => BUILDING.into(),
            Err(e) => e.to_string(),
            Ok(None) => "Working out the lines…".into(),
            Ok(Some(drawing)) => format!(
                "{WRITES} {}.dxf, {} at full size.",
                files::stamped(&self.view_name(document, parts), self.stamp.as_deref()),
                size_line(drawing.size(), unit)
            ),
        }
    }

    /// The field the picks go into, with a link for the parts no click in the view reaches.
    fn part_field<'a, M: Clone + 'a>(
        &self,
        parts: &[Listed<Id>],
        runs: bool,
        send: impl Fn(DialogMessage<Id>) -> M + 'a,
    ) -> iced::Element<'a, M>
    where
        Id: 'a,
    {
        let picked = self.picked_parts(parts);
        let (count, total) = (picked.len(), parts.len());
        let summary = match picked.as_slice() {
            [] => None,
            [one] => parts
                .iter()
                .find(|part| part.id == *one)
                .map(|part| part.name.clone()),
            _ if count == total => Some(format!("All {total} parts")),
            _ => Some(format!("{count} of {total} parts")),
        };
        let left_out = |hidden: bool| -> Vec<Id> {
            parts
                .iter()
                .filter(|part| part.hidden == hidden && !picked.contains(&part.id))
                .map(|part| part.id.clone())
                .collect()
        };
        let (shown, hidden) = (left_out(false), left_out(true));
        let (label, add) = if count == 0 && !shown.is_empty() {
            (format!("Add all {}", shown.len()), shown)
        } else {
            let noun = if hidden.len() == 1 { "part" } else { "parts" };
            (format!("Add {} hidden {noun}", hidden.len()), hidden)
        };
        let more = (!add.is_empty()).then(|| {
            let add = (!runs).then(|| send(DialogMessage::Pick(add, true)));
            icara::link_button(label, add)
        });
        let clickable = parts.iter().any(|part| !part.hidden);
        let hint = if clickable {
            "Click parts to add or remove them"
        } else {
            ""
        };
        let field = icara::selection_field("Parts", summary, "Pick parts").active(!runs);
        let field = if runs {
            field
        } else {
            field.on_clear(send(DialogMessage::Pick(picked, false)))
        };
        iced::widget::column![
            iced::Element::from(field),
            hint_row(hint, icara::theme::DIMMED_INK, more)
        ]
        .spacing(2)
        .into()
    }

    /// What Export writes or what it needs first.
    fn summary(&self, document: &str, parts: &[Listed<Id>]) -> String {
        if let Some(replace) = &self.replace {
            let them = if replace.existing.len() == 1 {
                "it"
            } else {
                "them"
            };
            return format!(
                "The folder {} already has {}. Replace {them}?",
                file_label(&replace.folder),
                some_files(&replace.existing)
            );
        }
        let count = self.picked_parts(parts).len();
        let verb = WRITES;
        let format = self.choices.format;
        let stamp = self.stamp.as_deref();
        if parts.is_empty() {
            return format!("Make a body first to export it as {}.", format.label());
        }
        if count == 0 {
            return "Pick at least one part to export.".into();
        }
        if self.per_part(parts) {
            if cfg!(target_arch = "wasm32") {
                let zip = files::stamped(document, stamp);
                return format!("{verb} {zip}.zip with {count} {} files.", format.label());
            }
            let picked = parts
                .iter()
                .zip(self.checks(parts))
                .filter(|(_, picked)| *picked);
            let stems = files::stems(picked.map(|(part, _)| part.name.as_str()), stamp);
            let first = stems.first().map_or("", String::as_str);
            return format!(
                "{verb} {count} files into a folder, such as {first}.{}.",
                format.extension()
            );
        }
        let file = format!(
            "{}.{}",
            files::stamped(&self.file_name(document, parts), stamp),
            format.extension()
        );
        match (count, format) {
            (1, _) => format!("{verb} {file}."),
            (_, Format::Stl) => format!("{verb} {file}, its {count} parts in one mesh."),
            _ => format!("{verb} {file} with {count} separate parts."),
        }
    }

    /// The message of `msg exportpart:<n>` and the other debug commands of the open dialog.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn debug_message(
        &self,
        head: &str,
        arg: &str,
        parts: &[Listed<Id>],
    ) -> Option<DialogMessage<Id>> {
        #[cfg(debug_driver)]
        if let Some(message) = Print::<Id>::debug_message(head, arg) {
            return self.print.as_ref().map(|_| DialogMessage::Print(message));
        }
        let choices = self.choices;
        let all = || parts.iter().map(|part| part.id.clone()).collect();
        let draw = |drawing| DialogMessage::Choose(Choices { drawing, ..choices });
        Some(match (head, arg) {
            ("exportformat", format) => DialogMessage::Choose(Choices {
                format: Format::from_extension(format)?,
                ..choices
            }),
            ("exportcontents", contents) => {
                let contents = Some(match contents {
                    "selection" => Contents::Selection,
                    "view" => Contents::View,
                    _ => return None,
                });
                draw(DrawingChoices {
                    contents,
                    ..choices.drawing
                })
            }
            ("exportview", side) => {
                let (_, from) = *SIDES
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(side))?;
                draw(DrawingChoices {
                    from,
                    ..choices.drawing
                })
            }
            ("exporthidden", on @ ("on" | "off")) => draw(DrawingChoices {
                hidden: on == "on",
                ..choices.drawing
            }),
            ("exportfiles", "one") => DialogMessage::Choose(Choices {
                files: Files::One,
                ..choices
            }),
            ("exportfiles", "each") => DialogMessage::Choose(Choices {
                files: Files::PerPart,
                ..choices
            }),
            ("exportformats", _) => DialogMessage::Toggle(List::Formats),
            ("exportviews", _) => DialogMessage::Toggle(List::Sides),
            ("printsizes", _) => DialogMessage::Toggle(List::Printer(PrinterList::Sizes)),
            ("printslicers", _) => DialogMessage::Toggle(List::Printer(PrinterList::Slicers)),
            ("exportparts", "all") => DialogMessage::Pick(all(), true),
            ("exportparts", "none") => DialogMessage::Pick(all(), false),
            ("exportpart", n) => {
                let n: usize = n.parse().ok()?;
                let checked = *self.checks(parts).get(n)?;
                DialogMessage::Pick(vec![parts[n].id.clone()], !checked)
            }
            _ => return None,
        })
    }

    /// What the debug driver's `dump` says of an open Print dialog over `parts`.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn print_dump(&self, parts: &[Listed<Id>]) -> Vec<String> {
        (self.print.as_ref()).map_or_default(|print| print.debug_lines(self.checked(parts)))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Output {
    /// How many of what an export in `format` makes one after another.
    fn steps(&self, format: Format) -> (usize, &'static str) {
        let products = match self {
            Self::One { product, .. } => std::slice::from_ref(product),
            Self::PerPart { parts, .. } => parts,
            Self::Plate { plate, .. } => std::slice::from_ref(plate),
            Self::Dxf { .. } => return (1, "file"),
        };
        if format == Format::Step {
            return (products.len(), "file");
        }
        let bodies = products.iter().map(|product| product.parts().len()).sum();
        (bodies, "body")
    }
}

/// What the dialog calls `quality`.
pub(super) const fn quality_name(quality: Refinement) -> &'static str {
    match quality {
        Refinement::Low => "Low",
        Refinement::Medium => "Medium",
        Refinement::High => "High",
    }
}

/// What an export made.
#[derive(Debug)]
pub(super) enum Saved {
    /// What was made, after "Exported" or "Downloading".
    Made(String),
    /// A printed file and what the shell says of it.
    Handed(String),
    #[cfg(not(target_arch = "wasm32"))]
    Exists(Replace),
}

/// Asks for one file or, with no file name, a folder for a file per part.
#[cfg(not(target_arch = "wasm32"))]
fn pick(file: Option<(&str, Format)>) -> Option<std::path::PathBuf> {
    #[cfg(debug_driver)]
    if let Some(picker) = super::NEXT_PICKER.take() {
        return picker(if file.is_some() {
            Files::One
        } else {
            Files::PerPart
        });
    }
    match file {
        Some((stem, format)) => super::ask_file(stem, format),
        None => rfd::FileDialog::new().pick_folder(),
    }
}

/// Starts to write `output` to `to` or where the user says, `None` when they close the picker.
#[cfg(not(target_arch = "wasm32"))]
fn start(
    output: Output,
    stamp: Option<&str>,
    choices: Choices,
    to: Option<std::path::PathBuf>,
    replace: Option<Replace>,
) -> Option<Job> {
    use super::files::Written;
    let steps = output.steps(choices.format);
    match output {
        Output::One { name, product } => {
            let path =
                to.or_else(|| pick(Some((&files::stamped(&name, stamp), choices.format))))?;
            let job = Job::start(Making::one(file_label(&path)), steps, move |progress| {
                super::write(&product, choices, &path, progress).map(Saved::Made)
            });
            job.asked();
            Some(job)
        }
        Output::Dxf { name, text } => {
            let stem = files::stamped(&name, stamp);
            let path = to.or_else(|| pick(Some((&stem, Format::Dxf))))?;
            let job = Job::start(Making::one(file_label(&path)), steps, move |progress| {
                super::write_file(&path, text.as_bytes(), progress).map(Saved::Made)
            });
            job.asked();
            Some(job)
        }
        Output::Plate {
            name,
            plate,
            folder,
            slicer,
        } => {
            let path =
                to.unwrap_or_else(|| folder.join(format!("{}.3mf", files::stamped(&name, stamp))));
            let job = Job::start(Making::one(file_label(&path)), steps, move |progress| {
                let opener = super::slicer::known(slicer.as_deref())?;
                let written = super::write_print(&plate, choices, &path, progress)?;
                let started = || progress.handed();
                let program = super::slicer::open(&written, slicer.as_deref(), &opener, started)?;
                let mut line = format!("Opened {} in {program}.", file_label(&written));
                if written != path {
                    line.push_str(
                        " The project's folder takes no files, so it lies in the system's \
                         temporary folder.",
                    );
                }
                Ok(Saved::Handed(line))
            });
            job.asked();
            Some(job)
        }
        Output::PerPart { parts, .. } => {
            let (asked, agreed) = replace.map(|r| (r.folder, r.existing)).unzip();
            let folder = to.or(asked).or_else(|| pick(None))?;
            let files = Making::several(parts.len(), file_label(&folder));
            let stamp = stamp.map(str::to_owned);
            Some(Job::start(files, steps, move |progress| {
                let agreed = agreed.unwrap_or_default();
                let written = files::write_each(
                    parts,
                    stamp.as_deref(),
                    choices,
                    &folder,
                    &agreed,
                    progress,
                )?;
                Ok(match written {
                    Written::Exists(replace) => Saved::Exists(replace),
                    Written::Files(files) => {
                        Saved::Made(format!("{} to {}", some_files(&files), file_label(&folder)))
                    }
                })
            }))
        }
    }
}

/// Starts to make `output` as one download, a zip of the files of several parts, since a browser
/// asks before it lets a page start several.
#[cfg(target_arch = "wasm32")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the desktop asks for a place first"
)]
fn start(
    output: Output,
    stamp: Option<&str>,
    choices: Choices,
    _to: Option<std::path::PathBuf>,
    _replace: Option<Replace>,
) -> Option<Job> {
    use super::remote::request;
    let mut line = None;
    let (file, made, request) = match output {
        Output::Plate { name, plate, .. } => {
            let file = format!("{}.3mf", files::stamped(&name, stamp));
            line = Some(format!("Downloading {file}. Open it in your slicer."));
            let request = request(&[plate], false, stamp, choices);
            (file.clone(), file, request)
        }
        Output::One { name, product } => {
            let file = format!(
                "{}.{}",
                files::stamped(&name, stamp),
                choices.format.extension()
            );
            let request = request(&[product], false, stamp, choices);
            (file.clone(), file, request)
        }
        Output::Dxf { name, text } => {
            let file = format!("{}.dxf", files::stamped(&name, stamp));
            let offered = crate::ui::download::offer(&file, text.as_bytes());
            return Some(Job::ended(
                offered.map(|()| Saved::Made(file)).map_err(Into::into),
            ));
        }
        Output::PerPart { name, parts } => {
            let file = format!("{}.zip", files::stamped(&name, stamp));
            let made = format!(
                "{file} with {} {} files",
                parts.len(),
                choices.format.label()
            );
            (file, made, request(&parts, true, stamp, choices))
        }
    };
    let offered = file.clone();
    Some(Job::start(file, request, move |bytes| {
        crate::ui::download::offer_array(&offered, bytes)?;
        Ok(line.map_or(Saved::Made(made), Saved::Handed))
    }))
}

/// The small line under what clicks go into, saying what they do, with a link at its `end`.
pub(super) fn hint_row<'a, M: Clone + 'a>(
    hint: &'a str,
    ink: iced::Color,
    end: Option<icara::Button<'a, M>>,
) -> iced::Element<'a, M> {
    let hint = iced::widget::text(icara::pointer::tap_word(hint))
        .size(icara::theme::TEXT_CAPTION)
        .color(ink)
        .width(iced::Length::Fill);
    iced::widget::row![hint]
        .push(end)
        .align_y(iced::Alignment::Center)
        .into()
}

/// What Export writes of `outline`, its file name ending in `stamp`, or what it needs first.
fn outline_line(outline: Result<&Outline, &ExportError>, stamp: Option<&str>) -> String {
    let outline = match outline {
        Ok(outline) => outline,
        Err(ExportError::Building) => return BUILDING.into(),
        Err(e) => return e.to_string(),
    };
    let file = files::stamped(&outline.file, stamp);
    format!("{WRITES} {file}.dxf in millimeters at full size.")
}

/// The face or sketch a DXF file holds, with what its lines don't show.
fn outline_rows<'a, M: Clone + 'a>(outline: &Outline, unit: LengthUnit) -> iced::Element<'a, M> {
    let label = if outline.sketch.is_some() {
        "Sketch"
    } else {
        "Face"
    };
    let summary = iced::widget::text(outline.summary(unit))
        .size(icara::theme::TEXT_BODY)
        .width(iced::Length::Fill);
    iced::widget::column![
        icara::caption(label, summary),
        icara::status_block(outline.notes(unit))
    ]
    .spacing(6)
    .into()
}

/// `a`, `a, b and c`, or `a, b and 12 more files`.
fn some_files(names: &[String]) -> String {
    if names.len() <= NAMED_FILES {
        return crate::documents::and_list(names);
    }
    let (first, rest) = names.split_at(NAMED_FILES - 1);
    format!("{} and {} more files", first.join(", "), rest.len())
}

/// The last part of `path`, as the dialog names a file or folder.
fn file_label(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
