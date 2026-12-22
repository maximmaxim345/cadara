//! The open Export dialog: which parts it writes, into which files, and what it says of them.

use super::drawing::{side_name, DrawingCache, SIDES};
use super::files::{self, Replace};
use super::outline::size_line;
use super::{
    Choices, Contents, DrawingChoices, ExportError, Files, Format, Outline, OutlineError, Picked,
};
use model_cache::{ModelCache, ViewParts};
use model_io::mesh_export::Refinement;
use model_io::view::ViewDrawing;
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
    drawing: DrawingCache,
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
    /// The DXF file `name` holding `text`.
    Dxf { name: String, text: String },
}

/// What the open dialog can write.
pub struct Exportable<'a, Id> {
    /// The name of the document.
    pub document: &'a str,
    pub parts: &'a [Listed<Id>],
    /// What a DXF file holds, read while DXF is chosen.
    pub dxf: Option<Dxf>,
}

/// What a DXF file of the open dialog holds.
pub enum Dxf {
    /// What [`ExportDialog::picked`] looks like.
    Outline(Result<Outline, ExportError>),
    /// The checked parts from a side, `None` while their lines are worked out.
    View(Result<Option<Arc<ViewDrawing>>, ExportError>),
}

/// Most rows of the part list a floating dialog shows before it scrolls.
const MOST_ROWS: f32 = 10.0;
/// Fewest rows a part list scrolls in, below which all inputs of a floating dialog scroll.
const FEWEST_ROWS: f32 = 3.0;
/// What a program opening an OBJ file has to be told, since the file cannot say it.
const OBJ_NOTE: &str = "OBJ has no unit. The numbers are millimeters, with Z up.";
/// How long an export without a dialog, as the debug driver asks for, waits for the lines of a view.
const LINES_WAIT: Duration = Duration::from_secs(5);
const BUILDING: &str = "The model is still building.";
const NONE_CHECKED: &str = "Check at least one part to export.";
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
            choices: Choices::default(),
            selected,
            picked,
            toggled: Vec::new(),
            hovered: None,
            replace: None,
            failed: None,
            drawing: DrawingCache::default(),
        }
    }

    pub fn update(&mut self, message: DialogMessage<Id>) {
        if !matches!(message, DialogMessage::Hover(..)) {
            self.failed = None;
        }
        match message {
            DialogMessage::Choose(choices) => {
                // Hidden lines are worked out with the others, so showing them starts nothing over.
                let mut before = self.choices;
                before.drawing.hidden = choices.drawing.hidden;
                if choices != before || self.drawing.failed() {
                    self.drawing.clear();
                }
                self.choices = choices;
                self.replace = None;
            }
            DialogMessage::Check(ids, checked) => {
                self.toggled.retain(|(id, _)| !ids.contains(id));
                self.toggled.extend(ids.into_iter().map(|id| (id, checked)));
                self.drawing.clear();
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

    /// Why the last export made no file.
    #[must_use]
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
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
            && self.choices.format != Format::Dxf
            && self
                .checks(parts)
                .into_iter()
                .filter(|checked| *checked)
                .count()
                > 1
    }

    /// Esc: answers the question about files a folder already has like `Back`, else closes the
    /// dialog. Returns whether `open` held one.
    pub fn escape(open: &mut Option<Self>) -> bool {
        let Some(dialog) = open else {
            return false;
        };
        if dialog.replace.take().is_none() {
            *open = None;
        }
        true
    }

    /// Writes `output`, asking where to unless `to` says, or downloads it in the browser. Gives
    /// back the dialog unless it made a file, saying why it made none, and the notice to show.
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
            ref dxf,
        } = *exportable;
        let choose = |choices| send(DialogMessage::Choose(choices));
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
        let scrolled = |body: iced::widget::Column<'a, M>, line, save| {
            let content = if floating.is_some() {
                let inputs = iced::widget::scrollable(body).spacing(4).into();
                icara::Dialog::new("Export", over_hint(inputs, hint(line).into()))
            } else {
                icara::Dialog::new("Export", body).hint(Some(hint(line)))
            };
            let footer = icara::dialog_footer(("Cancel", Some(close.clone())), ("Export", save));
            workspace::Dialog::unmeasured(content.footer(footer)).modal()
        };
        if dxf.is_some() && !parts.is_empty() {
            let view = matches!(dxf, Some(Dxf::View(_)));
            body = body.extend(self.drawing_rows(view, choose));
        }
        if let Some(Dxf::Outline(outline)) = dxf {
            if let Ok(outline) = outline {
                body = body.push(outline_rows(outline));
            }
            let save = outline.is_ok().then_some(save);
            return scrolled(body, self.outline_line(outline), save);
        }
        if let (Some(Dxf::View(drawing)), true) = (dxf, parts.len() < 2) {
            let (line, ready) = self.view_line(drawing, document, parts);
            return scrolled(body, line, ready.then_some(save));
        }
        if parts.len() < 2 {
            let line = self.failed.clone().or_else(|| {
                let format = self.choices.format.label();
                let missing = format!("Make a body first to export it as {format}.");
                parts.is_empty().then_some(missing)
            });
            let save = (!parts.is_empty()).then_some(save);
            let footer = icara::dialog_footer(("Cancel", Some(close)), ("Export", save));
            return workspace::Dialog::unmeasured(
                icara::Dialog::new("Export", body)
                    .hint(line.map(hint))
                    .footer(footer),
            )
            .modal();
        }
        let view = match dxf {
            Some(Dxf::View(drawing)) => Some(self.view_line(drawing, document, parts)),
            _ => None,
        };
        let list_height = floating.and_then(|room| self.list_height(room, parts));
        if view.is_none() {
            body = body.push(files_row(self.choices, choose));
        }
        body = body.push(self.part_list(parts, send, list_height));
        let (line, writes) = view.unwrap_or_else(|| {
            let writes = self.checks(parts).contains(&true);
            (self.summary(document, parts), writes)
        });
        let hint = hint(line);
        let footer = if self.replace.is_some() {
            icara::dialog_footer(
                ("Back", Some(send(DialogMessage::KeepExisting))),
                ("Replace", Some(save)),
            )
        } else {
            icara::dialog_footer(("Cancel", Some(close)), ("Export", writes.then_some(save)))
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

    /// What Export writes of `outline`, what it needs first or why it just failed.
    fn outline_line(&self, outline: &Result<Outline, ExportError>) -> String {
        match (&self.failed, outline) {
            (Some(failed), _) => failed.clone(),
            (None, Ok(outline)) => {
                let file = files::stamped(&outline.file, self.stamp.as_deref());
                format!("{WRITES} {file}.dxf in millimeters at full size.")
            }
            (None, Err(ExportError::Building)) => BUILDING.into(),
            (None, Err(e)) => e.to_string(),
        }
    }

    /// What a DXF file holds and, for a `view`, its side and hidden lines.
    fn drawing_rows<'a, M: Clone + 'a>(
        &self,
        view: bool,
        choose: impl Fn(Choices) -> M,
    ) -> Vec<iced::Element<'a, M>> {
        let drawing = self.choices.drawing;
        let segment = |label, active, drawing| {
            let choices = Choices {
                drawing,
                ..self.choices
            };
            icara::segment_button(label, active, Some(choose(choices))).into()
        };
        let row = |caption, segments: Vec<iced::Element<'a, M>>| {
            icara::caption(caption, iced::widget::Row::from_vec(segments))
        };
        let contents = |label, contents, active| {
            let contents = Some(contents);
            segment(
                label,
                active,
                DrawingChoices {
                    contents,
                    ..drawing
                },
            )
        };
        let mut rows = vec![row(
            "Contents",
            vec![
                contents("Selection", Contents::Selection, !view),
                contents("View", Contents::View, view),
            ],
        )];
        if view {
            let sides = SIDES.map(|(label, from)| {
                segment(
                    label,
                    drawing.from == from,
                    DrawingChoices { from, ..drawing },
                )
            });
            rows.push(row("View from", sides.into()));
            let hidden = [("Off", false), ("On", true)].map(|(label, hidden)| {
                let active = drawing.hidden == hidden;
                segment(label, active, DrawingChoices { hidden, ..drawing })
            });
            rows.push(row("Hidden lines", hidden.into()));
        }
        rows
    }

    /// What Export writes of the view `drawing`, what it waits for or why it just failed, and
    /// whether it can write now.
    fn view_line(
        &self,
        drawing: &Result<Option<Arc<ViewDrawing>>, ExportError>,
        document: &str,
        parts: &[Listed<Id>],
    ) -> (String, bool) {
        if !self.checks(parts).contains(&true) {
            return (NONE_CHECKED.into(), false);
        }
        let ready = matches!(drawing, Ok(Some(_)));
        let line = match (&self.failed, drawing) {
            (Some(failed), _) => failed.clone(),
            (None, Err(ExportError::Building)) => BUILDING.into(),
            (None, Err(e)) => e.to_string(),
            (None, Ok(None)) => "Working out the lines…".into(),
            (None, Ok(Some(drawing))) => format!(
                "{WRITES} {}.dxf, {} at full size.",
                files::stamped(&self.view_name(document, parts), self.stamp.as_deref()),
                size_line(drawing.size())
            ),
        };
        (line, ready)
    }

    /// The caption over the list with how many of `parts` are checked, and a row for each, which
    /// scroll past `height`.
    fn part_list<'a, M: Clone + 'a>(
        &self,
        parts: &[Listed<Id>],
        send: impl Fn(DialogMessage<Id>) -> M + Copy + 'a,
        height: Option<f32>,
    ) -> iced::Element<'a, M>
    where
        Id: 'a,
    {
        use iced::widget::{column, container, mouse_area, row, scrollable, space, text};
        let checks = self.checks(parts);
        let count = checks.iter().filter(|checked| **checked).count();
        let all = |label, checked, on: bool| {
            let ids = parts.iter().map(|part| part.id.clone()).collect();
            icara::link_button(label, on.then(|| send(DialogMessage::Check(ids, checked))))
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
                send(DialogMessage::Check(vec![part.id.clone()], !checked)),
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

    /// Most height of the list of `parts` in a floating dialog with `room` from its top to
    /// the bottom of the window, in whole rows. `None` when too few rows fit.
    fn list_height(&self, room: f32, parts: &[Listed<Id>]) -> Option<f32> {
        let row = icara::density::height(icara::CHECK_ROW_HEIGHT);
        let controls: f32 = match self.choices.format {
            Format::Step => 2.0,
            Format::Dxf => 4.0,
            Format::Stl | Format::ThreeMf | Format::Obj => 3.0,
        };
        let controls = controls * (icara::density::height(25.0) + 28.0);
        let note = if self.choices.format == Format::Obj {
            icara::density::line(icara::theme::TEXT_SMALL) + 10.0
        } else {
            0.0
        };
        let caption = icara::density::height(24.0) + 2.0;
        let hint = if self.replace.is_some() || self.failed.is_some() {
            42.0
        } else {
            25.0
        };
        // The title, the footer and the margins.
        let frame = icara::density::height(32.0) + 71.0;
        let rows = ((room - controls - note - caption - hint - frame) / row).floor();
        let needed = f32::from(u16::try_from(parts.len()).unwrap_or(u16::MAX)).min(FEWEST_ROWS);
        (rows >= needed).then(|| rows.min(MOST_ROWS) * row)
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
        let checks = self.checks(parts);
        let count = checks.iter().filter(|checked| **checked).count();
        let verb = WRITES;
        let format = self.choices.format;
        let stamp = self.stamp.as_deref();
        if count == 0 {
            return NONE_CHECKED.into();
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
        Output::Dxf { name, text } => {
            let file = match to {
                Some(path) => Some(super::write_file(&path, text.as_bytes())?),
                None => super::save(&files::stamped(&name, stamp), Format::Dxf, || {
                    Ok(text.into_bytes())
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
        Output::Dxf { name, text } => {
            let make = || Ok(text.into_bytes());
            Ok(
                super::save(&files::stamped(&name, stamp), Format::Dxf, make)?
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

fn files_row<'a, M: Clone + 'a>(
    choices: Choices,
    choose: impl Fn(Choices) -> M,
) -> iced::Element<'a, M> {
    let files = |label, files| {
        let chosen = Some(choose(Choices { files, ..choices }));
        icara::segment_button(label, choices.files == files, chosen)
    };
    icara::caption(
        "Save as",
        iced::widget::row![
            files("One file", Files::One),
            files("One file per part", Files::PerPart),
        ],
    )
}

/// The format and, for a mesh, the refinement.
fn format_rows<'a, M: Clone + 'a>(
    choices: Choices,
    choose: impl Fn(Choices) -> M,
) -> iced::widget::Column<'a, M> {
    use icara::caption;
    use iced::widget::{column, row};
    let format = |format: Format| {
        icara::segment_button(
            format.label(),
            choices.format == format,
            Some(choose(Choices { format, ..choices })),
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
                Some(choose(Choices {
                    refinement,
                    ..choices
                })),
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
