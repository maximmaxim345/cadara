//! The open Export dialog: which parts it writes, into which files, and what it says of them.

use super::files::{self, Replace};
use super::job::{current, failed_line, made_line, Job, Making};
use super::{Choices, ExportError, Files, Format, Outline, OutlineError, Picked};
use model_io::mesh_export::Refinement;
use occara::step::Product;

/// A part the Export dialog can write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed<Id> {
    pub id: Id,
    /// The name its row in the Parts panel shows.
    pub name: String,
    pub hidden: bool,
}

/// The choices of an open Export dialog. With one part it lists none and writes that part.
#[derive(Debug)]
pub struct ExportDialog<Id> {
    pub choices: Choices,
    /// The parts selected before it opened, which alone start checked while the model has one
    /// of them, else the shown ones do.
    selected: Vec<Id>,
    /// The face or sketch selected before it opened, which DXF writes, else what to select.
    picked: Result<Picked, OutlineError>,
    /// The parts checked or unchecked by hand.
    toggled: Vec<(Id, bool)>,
    /// The part whose row the pointer rests on.
    hovered: Option<Id>,
    /// Files of the last chosen folder waiting for the user to let them go.
    replace: Option<Replace>,
    /// Why the last export made no file, until the next one or a changed choice.
    failed: Option<String>,
    /// What file names end in, the date and time of an earlier state shown in History.
    stamp: Option<String>,
    /// The export it started, until that lands or Cancel stops it.
    job: Option<Job>,
}

#[derive(Debug, Clone)]
pub enum DialogMessage<Id> {
    Choose(Choices),
    Check(Vec<Id>, bool),
    /// The pointer entered or left the row of a part.
    Hover(Id, bool),
    /// Leaves the files the chosen folder has alone.
    KeepExisting,
}

/// What an export writes.
pub enum Output {
    /// The file `name` holding `product`.
    One { name: String, product: Product },
    /// A file per part of the document `name`.
    PerPart { name: String, parts: Vec<Product> },
    /// A DXF file.
    Outline(Outline),
}

/// What the open dialog can write.
pub struct Exportable<'a, Id> {
    /// The name of the document.
    pub document: &'a str,
    pub parts: &'a [Listed<Id>],
    /// What [`ExportDialog::picked`] looks like, read while DXF is chosen.
    pub outline: Option<Result<Outline, ExportError>>,
}

/// Most rows of the part list a floating dialog shows before it scrolls.
const MOST_ROWS: f32 = 10.0;
/// Fewest rows a part list scrolls in, below which all inputs of a floating dialog scroll.
const FEWEST_ROWS: f32 = 3.0;
/// What a program opening an OBJ file has to be told, since the file cannot say it.
const OBJ_NOTE: &str = "OBJ has no unit. The numbers are millimeters, with Z up.";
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
            choices: Choices::default(),
            selected,
            picked,
            toggled: Vec::new(),
            hovered: None,
            replace: None,
            failed: None,
            job: None,
        }
    }

    /// Takes a choice, none while an export runs.
    pub fn update(&mut self, message: DialogMessage<Id>) {
        if self.job.is_some() && !matches!(message, DialogMessage::Hover(..)) {
            return;
        }
        if !matches!(message, DialogMessage::Hover(..)) {
            self.failed = None;
        }
        match message {
            DialogMessage::Choose(choices) => {
                self.choices = choices;
                self.replace = None;
            }
            DialogMessage::Check(ids, checked) => {
                self.toggled.retain(|(id, _)| !ids.contains(id));
                self.toggled.extend(ids.into_iter().map(|id| (id, checked)));
                self.replace = None;
            }
            DialogMessage::Hover(id, true) => self.hovered = Some(id),
            DialogMessage::Hover(id, false) => {
                self.hovered.take_if(|hovered| *hovered == id);
            }
            DialogMessage::KeepExisting => self.replace = None,
        }
    }

    /// The face or sketch a DXF file holds.
    ///
    /// # Errors
    /// Returns the [`OutlineError`] saying what to select when the selection held none.
    pub fn picked(&self) -> Result<&Picked, OutlineError> {
        self.picked.as_ref().map_err(Clone::clone)
    }

    /// Whether an export it started runs.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.job.is_some()
    }

    /// The part whose row the pointer rests on.
    #[must_use]
    pub const fn hovered(&self) -> Option<&Id> {
        self.hovered.as_ref()
    }

    /// For each of `parts`, whether the export writes it.
    #[must_use]
    pub fn checks(&self, parts: &[Listed<Id>]) -> Vec<bool> {
        if parts.len() == 1 {
            return vec![true];
        }
        let selected = parts.iter().any(|part| self.selected.contains(&part.id));
        parts
            .iter()
            .map(|part| {
                self.toggled
                    .iter()
                    .find(|(id, _)| *id == part.id)
                    .map_or_else(
                        || {
                            if selected {
                                self.selected.contains(&part.id)
                            } else {
                                !part.hidden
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
        let mut checked = parts.iter().zip(checks).filter(|(_, checked)| *checked);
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
            && self
                .checks(parts)
                .into_iter()
                .filter(|checked| *checked)
                .count()
                > 1
    }

    /// Cancel: stops the export that runs, else closes the dialog.
    pub fn cancel(open: &mut Option<Self>) {
        let Some(dialog) = open else {
            return;
        };
        match &dialog.job {
            Some(job) if job.stop() => dialog.job = None,
            Some(_) => {}
            None => *open = None,
        }
    }

    /// Esc: answers the question about files a folder already has like `Back`, else does what
    /// Cancel does. Returns whether `open` held one.
    pub fn escape(open: &mut Option<Self>) -> bool {
        let Some(dialog) = open else {
            return false;
        };
        if dialog.replace.take().is_none() {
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
        self.failed = None;
        self.job = match current().map_or(output, |files| Err(ExportError::Busy(files))) {
            Ok(output) => start(output, self.stamp.as_deref(), self.choices, to, replace),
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

    /// The modal dialog over what is `exportable`, laid out as `layout` says in a window of the
    /// size `window`.
    pub fn view<'a, M: Clone + 'a>(
        &self,
        exportable: &Exportable<'_, Id>,
        layout: &workspace::Layout,
        window: iced::Size,
        send: impl Fn(DialogMessage<Id>) -> M + Copy + 'a,
        (save, close): (M, M),
    ) -> workspace::Dialog<'a, M>
    where
        Id: 'a,
    {
        let Exportable {
            document,
            parts,
            ref outline,
        } = *exportable;
        let line = self.job.as_ref().and_then(Job::line);
        let runs = line.is_some();
        let save = (!runs && self.busy().is_none()).then_some(save);
        let line = line.or_else(|| self.failed.clone().or_else(|| self.busy()));
        let choose = |choices| (!runs).then(|| send(DialogMessage::Choose(choices)));
        let mut body = format_rows(self.choices, choose);
        let ink = self.failed.as_ref().map(|_| icara::theme::DANGER);
        let hint = |line: String| {
            let line = iced::widget::text(line)
                .size(icara::theme::TEXT_SMALL)
                .color_maybe(ink);
            iced::widget::container(line).padding(iced::Padding::ZERO.top(8))
        };
        let floating = match layout.dialog {
            workspace::DialogPlace::Float { at, .. } => Some(window.height - at.y),
            _ => None,
        };
        // The inputs give up height first, so the hint stays in view.
        let over_hint = |inputs: iced::Element<'a, M>, hint: iced::Element<'a, M>| {
            icara::share_column(vec![inputs, hint], 0, 0.0, 0.0, 0.0)
        };
        if let Some(outline) = outline {
            let save = save.filter(|_| outline.is_ok());
            let line = line.unwrap_or_else(|| match outline {
                Ok(outline) => outline_line(outline, self.stamp.as_deref()),
                Err(ExportError::Building) => "The model is still building.".into(),
                Err(e) => e.to_string(),
            });
            if let Ok(outline) = outline {
                body = body.push(outline_rows(outline));
            }
            let content = if floating.is_some() {
                let inputs = iced::widget::scrollable(body).spacing(4).into();
                icara::Dialog::new("Export", over_hint(inputs, hint(line).into()))
            } else {
                icara::Dialog::new("Export", body).hint(Some(hint(line)))
            };
            let footer = icara::dialog_footer(("Cancel", Some(close)), ("Export", save));
            return workspace::Dialog::unmeasured(content.footer(footer)).modal();
        }
        if parts.len() < 2 {
            let line = line.or_else(|| {
                let format = self.choices.format.label();
                let missing = format!("Make a body first to export it as {format}.");
                parts.is_empty().then_some(missing)
            });
            let save = save.filter(|_| !parts.is_empty());
            let footer = icara::dialog_footer(("Cancel", Some(close)), ("Export", save));
            return workspace::Dialog::unmeasured(
                icara::Dialog::new("Export", body)
                    .hint(line.map(hint))
                    .footer(footer),
            )
            .modal();
        }
        let list_height = floating.and_then(|room| self.list_height(room, parts.len()));
        let files = |label, files| {
            icara::segment_button(
                label,
                self.choices.files == files,
                choose(Choices {
                    files,
                    ..self.choices
                }),
            )
        };
        body = body
            .push(icara::caption(
                "Save as",
                iced::widget::row![
                    files("One file", Files::One),
                    files("One file per part", Files::PerPart),
                ],
            ))
            .push(self.part_list(parts, !runs, send, list_height));
        let hint = hint(line.unwrap_or_else(|| self.summary(document, parts)));
        let save = save.filter(|_| self.checks(parts).contains(&true));
        let footer = if self.replace.is_some() {
            icara::dialog_footer(
                ("Back", Some(send(DialogMessage::KeepExisting))),
                ("Replace", save),
            )
        } else {
            icara::dialog_footer(("Cancel", Some(close)), ("Export", save))
        };
        let content = if floating.is_some() {
            let inputs: iced::Element<'a, M> = if list_height.is_some() {
                body.into()
            } else {
                iced::widget::scrollable(body).spacing(4).into()
            };
            icara::Dialog::new("Export", over_hint(inputs, hint.into()))
        } else {
            icara::Dialog::new("Export", body).hint(Some(hint))
        };
        workspace::Dialog::unmeasured(content.footer(footer)).modal()
    }

    /// Why no export starts while another one runs.
    fn busy(&self) -> Option<String> {
        if self.job.is_some() {
            return None;
        }
        current().map(|files| ExportError::Busy(files).to_string())
    }

    /// The caption over the list with how many of `parts` are checked, and a row for each, which
    /// scroll past `height`.
    fn part_list<'a, M: Clone + 'a>(
        &self,
        parts: &[Listed<Id>],
        takes_checks: bool,
        send: impl Fn(DialogMessage<Id>) -> M + Copy + 'a,
        height: Option<f32>,
    ) -> iced::Element<'a, M>
    where
        Id: 'a,
    {
        use iced::widget::{column, container, mouse_area, row, scrollable, space, text};
        let checks = self.checks(parts);
        let count = checks.iter().filter(|checked| **checked).count();
        let check = |ids, checked| takes_checks.then(|| send(DialogMessage::Check(ids, checked)));
        let all = |label, checked, on: bool| {
            let ids = parts.iter().map(|part| part.id.clone()).collect();
            icara::link_button(label, check(ids, checked).filter(|_| on))
        };
        let head = row![
            text(format!("Parts, {count} of {}", parts.len())).size(icara::theme::TEXT_SMALL),
            space().width(iced::Length::Fill),
            all("All", true, count < parts.len()),
            all("None", false, count > 0),
        ]
        .align_y(iced::Alignment::Center);
        let rows = column(parts.iter().zip(checks).map(|(part, checked)| {
            let row = icara::check_row(
                part.name.clone(),
                checked,
                part.hidden.then_some("hidden"),
                check(vec![part.id.clone()], !checked),
            );
            mouse_area(row)
                .on_enter(send(DialogMessage::Hover(part.id.clone(), true)))
                .on_exit(send(DialogMessage::Hover(part.id.clone(), false)))
                .into()
        }));
        let rows: iced::Element<'a, M> = match height {
            Some(height) => container(scrollable(rows).spacing(4))
                .max_height(height)
                .into(),
            None => rows.into(),
        };
        column![head, rows].spacing(2).into()
    }

    /// Most height of the list of `parts` parts in a floating dialog with `room` from its top to
    /// the bottom of the window, in whole rows. `None` when too few rows fit.
    fn list_height(&self, room: f32, parts: usize) -> Option<f32> {
        let row = icara::density::height(icara::CHECK_ROW_HEIGHT);
        let controls: f32 = if self.choices.format == Format::Step {
            2.0
        } else {
            3.0
        };
        let controls = controls * (icara::density::height(25.0) + 28.0);
        let note = if self.choices.format == Format::Obj {
            icara::density::line(icara::theme::TEXT_SMALL) + 10.0
        } else {
            0.0
        };
        let caption = icara::density::height(24.0) + 2.0;
        let hint = if self.replace.is_some() || self.failed.is_some() || self.busy().is_some() {
            42.0
        } else {
            25.0
        };
        // The title, the footer and the margins.
        let frame = icara::density::height(32.0) + 71.0;
        let rows = ((room - controls - note - caption - hint - frame) / row).floor();
        let needed = f32::from(u16::try_from(parts).unwrap_or(u16::MAX)).min(FEWEST_ROWS);
        (rows >= needed).then(|| rows.min(MOST_ROWS) * row)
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
        let checks = self.checks(parts);
        let count = checks.iter().filter(|checked| **checked).count();
        let verb = if cfg!(target_arch = "wasm32") {
            "Downloads"
        } else {
            "Writes"
        };
        let format = self.choices.format;
        let stamp = self.stamp.as_deref();
        if count == 0 {
            return "Check at least one part to export.".into();
        }
        if self.per_part(parts) {
            if cfg!(target_arch = "wasm32") {
                let zip = files::stamped(document, stamp);
                return format!("{verb} {zip}.zip with {count} {} files.", format.label());
            }
            let checked = parts.iter().zip(checks).filter(|(_, checked)| *checked);
            let stems = files::stems(checked.map(|(part, _)| part.name.as_str()), stamp);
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
        let choices = self.choices;
        let all = || parts.iter().map(|part| part.id.clone()).collect();
        Some(match (head, arg) {
            ("exportformat", format) => DialogMessage::Choose(Choices {
                format: Format::from_extension(format)?,
                ..choices
            }),
            ("exportfiles", "one") => DialogMessage::Choose(Choices {
                files: Files::One,
                ..choices
            }),
            ("exportfiles", "each") => DialogMessage::Choose(Choices {
                files: Files::PerPart,
                ..choices
            }),
            ("exportparts", "all") => DialogMessage::Check(all(), true),
            ("exportparts", "none") => DialogMessage::Check(all(), false),
            ("exportpart", n) => {
                let n: usize = n.parse().ok()?;
                let checked = *self.checks(parts).get(n)?;
                DialogMessage::Check(vec![parts[n].id.clone()], !checked)
            }
            _ => return None,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Output {
    /// How many of what an export in `format` makes one after another.
    fn steps(&self, format: Format) -> (usize, &'static str) {
        let products = match self {
            Self::One { product, .. } => std::slice::from_ref(product),
            Self::PerPart { parts, .. } => parts,
            Self::Outline(_) => return (1, "file"),
        };
        if format == Format::Step {
            return (products.len(), "file");
        }
        let bodies = products.iter().map(|product| product.parts().len()).sum();
        (bodies, "body")
    }
}

/// What an export made.
#[derive(Debug)]
pub(super) enum Saved {
    /// What was made, after "Exported" or "Downloading".
    Made(String),
    #[cfg(not(target_arch = "wasm32"))]
    Exists(Replace),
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
                to.or_else(|| super::ask_file(&files::stamped(&name, stamp), choices.format))?;
            let job = Job::start(Making::one(file_label(&path)), steps, move |progress| {
                super::write(&product, choices, &path, progress).map(Saved::Made)
            });
            job.asked();
            Some(job)
        }
        Output::Outline(outline) => {
            let stem = files::stamped(&outline.file, stamp);
            let path = to.or_else(|| super::ask_file(&stem, Format::Dxf))?;
            let job = Job::start(Making::one(file_label(&path)), steps, move |progress| {
                super::write_file(&path, &dxf(&outline), progress).map(Saved::Made)
            });
            job.asked();
            Some(job)
        }
        Output::PerPart { parts, .. } => {
            let (asked, agreed) = replace.map(|r| (r.folder, r.existing)).unzip();
            let folder = to
                .or(asked)
                .or_else(|| rfd::FileDialog::new().pick_folder())?;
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
    let (file, made, request) = match output {
        Output::One { name, product } => {
            let file = format!(
                "{}.{}",
                files::stamped(&name, stamp),
                choices.format.extension()
            );
            let request = request(&[product], false, stamp, choices);
            (file.clone(), file, request)
        }
        // Made here, since it only writes down the curves the dialog already read.
        Output::Outline(outline) => {
            let file = format!("{}.dxf", files::stamped(&outline.file, stamp));
            let offered = crate::ui::download::offer(&file, &dxf(&outline));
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
        Ok(Saved::Made(made))
    }))
}

fn dxf(outline: &Outline) -> Vec<u8> {
    outline.flat.dxf().into_bytes()
}

/// What Export writes of `outline`, its file name ending in `stamp`.
fn outline_line(outline: &Outline, stamp: Option<&str>) -> String {
    let verb = if cfg!(target_arch = "wasm32") {
        "Downloads"
    } else {
        "Writes"
    };
    let file = files::stamped(&outline.file, stamp);
    format!("{verb} {file}.dxf in millimeters at full size.")
}

/// The face or sketch a DXF file holds, with what its lines don't show.
fn outline_rows<'a, M: Clone + 'a>(outline: &Outline) -> iced::Element<'a, M> {
    let label = if outline.sketch.is_some() {
        "Sketch"
    } else {
        "Face"
    };
    let summary = iced::widget::text(outline.summary())
        .size(icara::theme::TEXT_BODY)
        .width(iced::Length::Fill);
    iced::widget::column![
        icara::caption(label, summary),
        icara::status_block(outline.notes())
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

/// The format and, for a mesh, the refinement.
fn format_rows<'a, M: Clone + 'a>(
    choices: Choices,
    choose: impl Fn(Choices) -> Option<M>,
) -> iced::widget::Column<'a, M> {
    use icara::caption;
    use iced::widget::{column, row};
    let format = |format: Format| {
        icara::segment_button(
            format.label(),
            choices.format == format,
            choose(Choices { format, ..choices }),
        )
    };
    let mut body = column![caption(
        "Format",
        row![
            format(Format::Step),
            format(Format::Stl),
            format(Format::ThreeMf),
            format(Format::Obj),
            format(Format::Dxf)
        ]
    )]
    .spacing(10);
    if !matches!(choices.format, Format::Step | Format::Dxf) {
        let refinement = |label, refinement: Refinement| {
            icara::segment_button(
                label,
                choices.refinement == refinement,
                choose(Choices {
                    refinement,
                    ..choices
                }),
            )
        };
        body = body.push(caption(
            "Refinement",
            row![
                refinement("Low", Refinement::Low),
                refinement("Medium", Refinement::Medium),
                refinement("High", Refinement::High),
            ],
        ));
    }
    if choices.format == Format::Obj {
        body = body.push(
            iced::widget::text(OBJ_NOTE)
                .size(icara::theme::TEXT_SMALL)
                .width(iced::Length::Fill),
        );
    }
    body
}
