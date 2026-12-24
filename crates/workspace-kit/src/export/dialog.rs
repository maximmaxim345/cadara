//! The open Export dialog: which parts it writes, into which files, and what it says of them.

use super::files::{self, Replace};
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
    /// What [`ExportDialog::picked`] looks like, read while DXF is chosen.
    pub outline: Option<Result<Outline, ExportError>>,
}

/// The choices of an open Export dialog. With one part it lists none and writes that part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog<Id> {
    pub choices: Choices,
    /// The parts selected before it opened, which alone start picked while the model has one
    /// of them, else the shown ones do.
    selected: Vec<Id>,
    /// The face or sketch selected before it opened, which DXF writes, else what to select.
    picked: Result<Picked, OutlineError>,
    /// The parts picked or dropped since.
    toggled: Vec<(Id, bool)>,
    /// The list of formats is open.
    formats: bool,
    /// Files of the last chosen folder waiting for the user to let them go.
    replace: Option<Replace>,
    /// Why the last export made no file, until the next one or a changed choice.
    failed: Option<String>,
    /// What file names end in, the date and time of an earlier state shown in History.
    stamp: Option<String>,
}

#[derive(Debug, Clone)]
pub enum DialogMessage<Id> {
    Choose(Choices),
    /// Picks the parts, or drops them.
    Pick(Vec<Id>, bool),
    /// Opens or closes the list of formats.
    ToggleFormats,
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

/// What the dialog says while [`Exportable::rolled_back`].
const ROLLED_BACK: &str = "The model is rolled back. Steps below the marker are not in the file.";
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
            formats: false,
            replace: None,
            failed: None,
        }
    }

    pub fn update(&mut self, message: DialogMessage<Id>) {
        if !matches!(message, DialogMessage::ToggleFormats) {
            self.failed = None;
        }
        let formats = std::mem::take(&mut self.formats);
        match message {
            DialogMessage::Choose(choices) => {
                self.choices = choices;
                self.replace = None;
            }
            DialogMessage::Pick(ids, picked) => {
                self.toggled.retain(|(id, _)| !ids.contains(id));
                self.toggled.extend(ids.into_iter().map(|id| (id, picked)));
                self.replace = None;
            }
            DialogMessage::ToggleFormats => self.formats = !formats,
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

    /// Whether the user picks what the export writes out of `parts`. DXF writes the one face or
    /// sketch selected before, and a document with one part always exports it.
    #[must_use]
    pub fn picks_parts(&self, parts: &[Listed<Id>]) -> bool {
        parts.len() > 1 && self.choices.format != Format::Dxf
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
        if self.choices.format == Format::Dxf {
            return Vec::new();
        }
        parts
            .iter()
            .zip(self.checks(parts))
            .filter(|(_, picked)| *picked)
            .map(|(part, _)| part.id.clone())
            .collect()
    }

    /// Why the last export made no file.
    #[must_use]
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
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
        self.choices.files == Files::PerPart && self.picked_parts(parts).len() > 1
    }

    /// Esc: closes the list of formats, answers the question about files a folder already has like
    /// `Back`, else closes the dialog. Returns whether `open` held one.
    pub fn escape(open: &mut Option<Self>) -> bool {
        let Some(dialog) = open else {
            return false;
        };
        let formats = std::mem::take(&mut dialog.formats);
        if !formats && dialog.replace.take().is_none() {
            *open = None;
        }
        true
    }

    /// Writes `output`, asking where to unless `to` says, or downloads it in the browser. Gives
    /// back the dialog unless it made a file, saying why it made none, and the notice to show.
    #[must_use]
    pub fn save(
        mut self,
        output: Result<Output, ExportError>,
        to: Option<std::path::PathBuf>,
    ) -> (Option<Self>, Option<workspace::Request>) {
        let replace = self.replace.take();
        self.failed = None;
        let stamp = self.stamp.as_deref();
        let written = output
            .and_then(|output| write_output(output, stamp, self.choices, to, replace.as_ref()));
        match written {
            Ok(Saved::Cancelled) => (Some(self), None),
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Saved::Exists(replace)) => {
                self.replace = Some(replace);
                (Some(self), None)
            }
            Ok(Saved::Made(made)) => {
                let verb = if cfg!(target_arch = "wasm32") {
                    "Downloading"
                } else {
                    "Exported"
                };
                (
                    None,
                    Some(workspace::Request::Notice(format!("{verb} {made}"))),
                )
            }
            Err(e) => {
                self.failed = Some(format!("Export failed. {e}"));
                (Some(self), None)
            }
        }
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
            ref outline,
            rolled_back,
        } = *exportable;
        let picked = outline.as_ref().map_or_else(
            || self.picked_parts(parts).len(),
            |outline| usize::from(outline.is_ok()),
        );
        let choices = self.choices;
        let choose = move |choices| send(DialogMessage::Choose(choices));
        let lacking = lacking.iter().filter(|_| outline.is_none()).cloned();
        let status: Vec<_> = (lacking.map(icara::StatusLine::warning))
            .chain(rolled_back.then(|| icara::StatusLine::info(ROLLED_BACK)))
            .collect();
        let mut body = iced::widget::Column::new()
            .spacing(8)
            .push((!status.is_empty()).then(|| icara::status_block(status)))
            .push(
                self.picks_parts(parts)
                    .then(|| self.part_field(parts, send)),
            )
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
                self.formats,
                send(DialogMessage::ToggleFormats),
            ));
        // The options of one format come right below it.
        if let Some(Ok(outline)) = outline {
            body = body.push(outline_rows(outline));
        }
        if !matches!(choices.format, Format::Step | Format::Dxf) {
            let quality = |label, refinement| icara::RowChoice {
                label,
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
                    quality("Low", Refinement::Low),
                    quality("Medium", Refinement::Medium),
                    quality("High", Refinement::High),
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
        if picked > 1 {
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
        let writes = picked > 0 && self.failed.is_none() && self.replace.is_none();
        let mut summary = match outline {
            Some(outline) if self.failed.is_none() => {
                outline_line(outline.as_ref(), self.stamp.as_deref())
            }
            _ => self.summary(document, parts),
        };
        if let Some(note) = note.as_ref().filter(|_| writes && outline.is_none()) {
            summary = format!("{summary} {note}");
        }
        let line = iced::widget::text(summary)
            .size(icara::theme::TEXT_SMALL)
            .color(if self.failed.is_some() {
                icara::theme::DANGER
            } else {
                icara::theme::DIMMED_INK
            });
        let footer = if self.replace.is_some() {
            icara::action_footer(
                ("Back", Some(send(DialogMessage::KeepExisting))),
                ("Replace", Some(save)),
            )
        } else {
            let action: std::borrow::Cow<'a, str> = match picked {
                0 => "Export".into(),
                files if self.per_part(parts) => format!("Export {files} files").into(),
                _ => "Export 1 file".into(),
            };
            icara::action_footer(
                ("Cancel", Some(close)),
                (action, (picked > 0).then_some(save)),
            )
        };
        let line = iced::widget::container(line).padding(iced::Padding::ZERO.top(8));
        icara::Dialog::new("Export", icara::short_end(body))
            .hint(Some(line))
            .footer(footer)
    }

    /// The field the picks go into, with a link for the parts no click in the view reaches.
    fn part_field<'a, M: Clone + 'a>(
        &self,
        parts: &[Listed<Id>],
        send: impl Fn(DialogMessage<Id>) -> M + 'a,
    ) -> iced::Element<'a, M>
    where
        Id: 'a,
    {
        use iced::widget::{column, row, text};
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
        let more = (!add.is_empty())
            .then(|| icara::link_button(label, Some(send(DialogMessage::Pick(add, true)))));
        let clickable = parts.iter().any(|part| !part.hidden);
        let hint = if clickable {
            "Click parts to add or remove them"
        } else {
            ""
        };
        let hint = text(icara::pointer::tap_word(hint))
            .size(icara::theme::TEXT_CAPTION)
            .color(icara::theme::DIMMED_INK)
            .width(iced::Length::Fill);
        let field = icara::selection_field("Parts", summary, "Pick parts")
            .active(true)
            .on_clear(send(DialogMessage::Pick(picked, false)));
        column![
            iced::Element::from(field),
            row![hint].push(more).align_y(iced::Alignment::Center)
        ]
        .spacing(2)
        .into()
    }

    /// What Export writes, what it needs first or why it just failed.
    fn summary(&self, document: &str, parts: &[Listed<Id>]) -> String {
        if let Some(failed) = &self.failed {
            return failed.clone();
        }
        if let Some(replace) = &self.replace {
            let them = if replace.existing.len() == 1 {
                "it"
            } else {
                "them"
            };
            return format!(
                "The folder {} already has {}. Replace {them}?",
                folder_name(&replace.folder),
                some_files(&replace.existing)
            );
        }
        let count = self.picked_parts(parts).len();
        let verb = if cfg!(target_arch = "wasm32") {
            "Downloads"
        } else {
            "Writes"
        };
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
            ("exportformats", _) => DialogMessage::ToggleFormats,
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
}

/// How writing an export ended.
enum Saved {
    /// The user closed the file or folder picker.
    Cancelled,
    /// What was made, after "Exported" or "Downloading".
    Made(String),
    #[cfg(not(target_arch = "wasm32"))]
    Exists(Replace),
}

#[cfg(not(target_arch = "wasm32"))]
fn write_output(
    output: Output,
    stamp: Option<&str>,
    choices: Choices,
    to: Option<std::path::PathBuf>,
    replace: Option<&Replace>,
) -> Result<Saved, ExportError> {
    use super::files::Written;
    match output {
        Output::One { name, product } => {
            let file = match to {
                Some(path) => Some(super::write(&product, choices, &path)?),
                None => super::save(&files::stamped(&name, stamp), choices.format, || {
                    super::bytes(&product, choices)
                })?,
            };
            Ok(file.map_or(Saved::Cancelled, Saved::Made))
        }
        Output::Outline(outline) => {
            let file = match to {
                Some(path) => Some(super::write_file(&path, &dxf(&outline))?),
                None => super::save(&files::stamped(&outline.file, stamp), Format::Dxf, || {
                    Ok(dxf(&outline))
                })?,
            };
            Ok(file.map_or(Saved::Cancelled, Saved::Made))
        }
        Output::PerPart { parts, .. } => {
            let agreed = replace.map_or(&[][..], |r| &r.existing);
            let folder = to
                .or_else(|| replace.map(|r| r.folder.clone()))
                .or_else(|| rfd::FileDialog::new().pick_folder());
            let Some(folder) = folder else {
                return Ok(Saved::Cancelled);
            };
            Ok(
                match files::write_each(parts, stamp, choices, &folder, agreed)? {
                    Written::Exists(replace) => Saved::Exists(replace),
                    Written::Files(files) => Saved::Made(format!(
                        "{} to {}",
                        some_files(&files),
                        folder_name(&folder)
                    )),
                },
            )
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn write_output(
    output: Output,
    stamp: Option<&str>,
    choices: Choices,
    _to: Option<std::path::PathBuf>,
    _replace: Option<&Replace>,
) -> Result<Saved, ExportError> {
    match output {
        Output::One { name, product } => {
            let make = || super::bytes(&product, choices);
            Ok(
                super::save(&files::stamped(&name, stamp), choices.format, make)?
                    .map_or(Saved::Cancelled, Saved::Made),
            )
        }
        Output::Outline(outline) => {
            let make = || Ok(dxf(&outline));
            Ok(
                super::save(&files::stamped(&outline.file, stamp), Format::Dxf, make)?
                    .map_or(Saved::Cancelled, Saved::Made),
            )
        }
        // One download, since a browser asks before it lets a page start several.
        Output::PerPart { name, parts } => {
            let count = parts.len();
            let file = format!("{}.zip", files::stamped(&name, stamp));
            crate::ui::download::offer(&file, &files::archive(parts, stamp, choices)?)?;
            Ok(Saved::Made(format!(
                "{file} with {count} {} files",
                choices.format.label()
            )))
        }
    }
}

fn dxf(outline: &Outline) -> Vec<u8> {
    outline.flat.dxf().into_bytes()
}

/// What Export writes of `outline`, its file name ending in `stamp`, or what it needs first.
fn outline_line(outline: Result<&Outline, &ExportError>, stamp: Option<&str>) -> String {
    let outline = match outline {
        Ok(outline) => outline,
        Err(ExportError::Building) => return "The model is still building.".into(),
        Err(e) => return e.to_string(),
    };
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

fn folder_name(folder: &std::path::Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
