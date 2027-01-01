//! The Export dialog: the sheets as PDF, or one as DXF, and one of its views as DXF at full size.

use crate::dialog::{drop_down, lines, segments};
use crate::explosion::gone_text;
use crate::lines::{Subject, Trouble};
use crate::panels::{misfit_text, name_of, paper_name, view_icon};
use crate::title_dialog::missing_letters;
use crate::view_dialog::misplaced_on;
use crate::{says, sheet_view, Cx, DrawingWorkspace, Message, SheetLines, ViewCx};
use drawing_module::{view_name, Dimension, DimensionText, Drawing, Finite, Scale, Sheet, View};
use iced::widget::column;
use model_io::balloons::Balloon;
use model_io::dimension::{Mark, Trust};
use model_io::dxf::NotFinite;
use model_io::page::{self, Line, Pen, TextAs};
use model_io::parts_table::Table;
use model_io::sheet::{label_below, seen, CutMark, Frame};
use model_io::view::ViewDrawing;
use std::borrow::Cow;
use uuid::Uuid;
use workspace::Read;
use workspace_kit::export::files::stamped;
use workspace_kit::export::first_lines;
use workspace_kit::save::{self, SaveError};
use workspace_kit::ui::numbers::format_value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Pdf,
    Dxf,
}

impl Format {
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Dxf => "dxf",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Dxf => "DXF",
        }
    }
}

/// The open Export dialog.
#[derive(Debug, Default)]
pub struct ExportDialog {
    pub format: Format,
    /// A PDF file holds only the sheet on screen, instead of all of them.
    shown_only: bool,
    /// The view a DXF file holds at full size, `None` for the sheet.
    pub view: Option<Uuid>,
    text: TextAs,
    /// Whether the list of views is open.
    listing: bool,
    /// Why the last export made no file, until a choice changes.
    failed: Option<String>,
    /// What the file name ends in, the date and time of an earlier state shown in History.
    stamp: Option<String>,
    /// Where `Export` writes without asking.
    #[cfg(debug_driver)]
    to: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone)]
pub enum ExportMessage {
    Open,
    Format(Format),
    /// Whether a PDF file holds all sheets.
    All(bool),
    /// Opens the list of views, or closes it.
    List,
    /// `None` for the sheet.
    View(Option<Uuid>),
    Text(TextAs),
    Save,
    /// Writes to `path` without asking, with the other choices of the open dialog.
    #[cfg(debug_driver)]
    SaveTo(Format, std::path::PathBuf),
    /// Sets where `Save` writes without asking.
    #[cfg(debug_driver)]
    To(std::path::PathBuf),
    Close,
}

#[derive(Debug, thiserror::Error)]
enum ExportError {
    #[error("Add a view first.")]
    NoSheet,
    #[error("The lines are still being worked out.")]
    Working,
    /// A view that shows nothing, with what is wrong with it.
    #[error("{view} shows no lines. {why}")]
    View {
        view: Cow<'static, str>,
        why: String,
    },
    /// A parts list without rows, with what is wrong with it.
    #[error("{0}")]
    List(String),
    /// What is wrong on one of several sheets.
    #[error("{}", says::drawing_sheet_warning(sheet, error.to_string()))]
    OnSheet { sheet: String, error: Box<Self> },
    #[error(transparent)]
    Number(#[from] NotFinite),
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// What is written onto the sheet beside its views.
#[derive(Default)]
pub struct Written {
    /// By view, from its middle.
    pub marks: Vec<(Uuid, Mark)>,
    pub notes: Vec<page::Text>,
    pub tables: Vec<Table>,
    /// By view, from its middle.
    pub balloons: Vec<(Uuid, Balloon)>,
}

/// What a file is made of.
struct Contents<'a> {
    pages: Vec<Contained<'a>>,
    /// What to know before it is used.
    warnings: Vec<String>,
}

/// What a file holds of one sheet.
struct Contained<'a> {
    sheet: &'a Sheet,
    /// The views it holds with their lines.
    views: Vec<(&'a View, SheetLines)>,
    /// The dimensions of the views, without those that lost what they measured, and the notes.
    written: Written,
}

impl ExportDialog {
    /// Closes the open list of views, `false` without one.
    pub(crate) const fn close_list(&mut self) -> bool {
        std::mem::replace(&mut self.listing, false)
    }

    /// Whether the file holds every sheet.
    pub(crate) fn holds_all(&self) -> bool {
        self.format == Format::Pdf && !self.shown_only
    }

    /// The view the file holds at full size.
    fn alone(&self) -> Option<Uuid> {
        self.view.filter(|_| self.format == Format::Dxf)
    }

    // A tangent can cover a hidden edge. Leave it out before resolving visibility.
    fn subject(&self, drawing: &Drawing, view: &View) -> Option<Subject> {
        let mut subject = Subject::of(drawing, view)?;
        if self.alone() == Some(view.id) {
            subject.smooth = false;
        }
        Some(subject)
    }

    /// The extra projection a full-size DXF needs while the sheet still shows tangents.
    pub(crate) fn extra_lines(&self, drawing: &Drawing) -> Option<(Uuid, Subject)> {
        let id = self.alone()?;
        let (_, view) = drawing.view(id)?;
        if !view.smooth {
            return None;
        }
        Some((id, self.subject(drawing, view)?))
    }
}

/// What the Export dialog says below its fields.
#[derive(Default)]
pub struct ExportNotes<'a> {
    pub refused: Option<icara::StatusLine<'a, Message>>,
    warnings: Vec<String>,
    says: Option<String>,
}

impl DrawingWorkspace {
    /// Why there is nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if self.busy() {
            return Some(workspace_kit::views::open_dialog_tip());
        }
        let sheets = Self::drawing(cx.view, self.data).sheets();
        let blank = sheets.iter().all(|sheet| sheet.views().is_empty());
        blank.then_some("Add a view first")
    }

    // Only the message the debug driver adds is consumed.
    #[cfg_attr(
        not(debug_driver),
        allow(
            clippy::needless_pass_by_value,
            clippy::match_wildcard_for_single_variants
        )
    )]
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        let read = cx.read();
        if matches!(message, ExportMessage::Open) {
            if self.export_blocker(&read).is_none() {
                self.dialog = None;
                self.export = Some(ExportDialog {
                    stamp: cx.export_stamp.map(str::to_owned),
                    ..ExportDialog::default()
                });
                cx.request(workspace::Request::ShowView);
            }
            return;
        }
        #[cfg(debug_driver)]
        if let ExportMessage::SaveTo(format, path) = message {
            let mut dialog = self.export.take().unwrap_or_default();
            dialog.format = format;
            self.save(cx, dialog, |_, bytes| Ok(Some(save::write(&path, bytes)?)));
            return;
        }
        let Some(dialog) = &mut self.export else {
            return;
        };
        dialog.failed = None;
        let listing = std::mem::take(&mut dialog.listing);
        match message {
            ExportMessage::Format(format) => dialog.format = format,
            ExportMessage::All(all) => dialog.shown_only = !all,
            ExportMessage::List => dialog.listing = !listing,
            ExportMessage::View(view) => dialog.view = view,
            ExportMessage::Text(text) => dialog.text = text,
            ExportMessage::Save => {
                if let Some(dialog) = self.export.take() {
                    let format = dialog.format;
                    let kind = (format.label(), format.extension());
                    #[cfg(debug_driver)]
                    if let Some(path) = dialog.to.clone() {
                        self.save(cx, dialog, |_, bytes| Ok(Some(save::write(&path, bytes)?)));
                        return;
                    }
                    self.save(cx, dialog, |stem, bytes| save::save(stem, kind, bytes));
                }
            }
            #[cfg(debug_driver)]
            ExportMessage::To(path) => dialog.to = Some(path),
            ExportMessage::Close => self.export = None,
            _ => {}
        }
    }

    /// Hands the file of `dialog` and its name without the extension to `write`. The dialog stays
    /// open with what went wrong, or when the user chose no place.
    fn save(
        &mut self,
        cx: &mut Cx<'_>,
        mut dialog: ExportDialog,
        write: impl FnOnce(&str, &[u8]) -> Result<Option<String>, SaveError>,
    ) {
        let read = cx.read();
        let written = self.file(&read, &dialog).and_then(|bytes| {
            let stem = self.file_stem(&read, &dialog);
            Ok(write(&stem, &bytes)?)
        });
        match written {
            Ok(Some(name)) => {
                // What is printed has to stay true, whatever becomes of the assembly.
                if dialog.alone().is_none() {
                    let sheets: Vec<_> = if dialog.holds_all() {
                        let sheets = Self::drawing(cx.view, self.data).sheets();
                        sheets.iter().map(|sheet| sheet.id).collect()
                    } else {
                        self.sheet(&read)
                            .map(|sheet| sheet.id)
                            .into_iter()
                            .collect()
                    };
                    self.save_numbers(cx, &sheets);
                }
                let verb = if cfg!(target_arch = "wasm32") {
                    "Downloading"
                } else {
                    "Exported"
                };
                cx.request(workspace::Request::Notice(format!("{verb} {name}")));
            }
            // The dialog says that itself as long as it is so.
            Ok(None) | Err(ExportError::Working) => self.export = Some(dialog),
            Err(error) => {
                dialog.failed = Some(format!("Export failed. {error}"));
                self.export = Some(dialog);
            }
        }
    }

    /// What `dialog` writes, a refused view of it by name.
    fn contents<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ExportDialog,
    ) -> Result<Contents<'a>, ExportError> {
        let sheets: Vec<_> = if dialog.holds_all() {
            Self::drawing(cx.view, self.data).sheets().iter().collect()
        } else {
            self.sheet(cx).into_iter().collect()
        };
        let several = sheets.len() > 1;
        let mut pages = Vec::new();
        let mut warnings = Vec::new();
        let mut words = String::new();
        for sheet in sheets {
            let mut said = Vec::new();
            let page = self.contained(cx, dialog, sheet, &mut said, &mut words);
            pages.push(page.map_err(|error| match error {
                ExportError::View { .. } | ExportError::List(_) if several => {
                    ExportError::OnSheet {
                        sheet: sheet.name.clone(),
                        error: Box::new(error),
                    }
                }
                error => error,
            })?);
            said.dedup();
            warnings.extend(said.into_iter().map(|warning| {
                if several {
                    says::drawing_sheet_warning(&sheet.name, &warning)
                } else {
                    warning
                }
            }));
        }
        if pages.iter().all(|page| page.views.is_empty()) {
            return Err(ExportError::NoSheet);
        }
        if dialog.format == Format::Pdf || dialog.text == TextAs::Lines {
            warnings.extend(missing_letters(&words));
        }
        Ok(Contents { pages, warnings })
    }

    /// What `dialog` writes of `sheet`, with what to know about it in `warnings` and the texts on
    /// it in `words`.
    fn contained<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ExportDialog,
        sheet: &'a Sheet,
        warnings: &mut Vec<String>,
        words: &mut String,
    ) -> Result<Contained<'a>, ExportError> {
        let drawing = Self::drawing(cx.view, self.data);
        let alone = dialog.alone();
        let mut views = Vec::new();
        let mut gaps = Vec::new();
        for view in sheet.views() {
            if alone.is_some_and(|alone| alone != view.id) {
                continue;
            }
            let name = view_name(drawing, view);
            let Some(subject) = dialog.subject(drawing, view) else {
                continue;
            };
            let why = |trouble: Trouble| {
                let source = workspace_kit::documents::source_name(cx.view, subject.source);
                trouble.text(&source, cx.view)
            };
            let (shown, wrongs) =
                (self.lines.settled(&subject)).map_err(|trouble| ExportError::View {
                    view: name,
                    why: why(trouble),
                })?;
            // Another view on the sheet leaves it to the one it belongs to.
            let says = alone.is_some() || view.parent().is_none();
            if says && Self::misses_explosion(cx.view, drawing, view.id) {
                warnings.push(gone_text(drawing, view.id));
            }
            for line in wrongs.iter().flat_map(|wrong| wrong.lines(cx.view)) {
                // Views of the same part say it once.
                if !gaps.contains(&line) {
                    gaps.push(line);
                }
            }
            views.push((view, shown.ok_or(ExportError::Working)?));
        }
        warnings.extend(first_lines(gaps, says::drawing_more_gaps));
        let mut written = Written::default();
        if alone.is_some() {
            return Ok(Contained {
                sheet,
                views,
                written,
            });
        }
        let dimensions = sheet.dimensions();
        for dimension in dimensions {
            // Refused rather than left out unsaid.
            let measured = (self.dimensions.last(dimension.id)).ok_or(ExportError::Working)?;
            if !matches!(measured.trust, Trust::Lost(_)) {
                let mark = measured.mark(dimension.at.map(Finite::get));
                written.marks.push((dimension.view, mark));
            }
        }
        for note in sheet.notes() {
            let lines = model_io::sheet::note(note, note.at.map(Finite::get));
            written.notes.extend(lines);
        }
        let says = [
            ", so the file has no number there.",
            ". Check before you export.",
        ];
        let doubts = self.dimensions.doubts(dimensions.iter());
        warnings.extend(doubts.text(says));
        let typed = |dimension: &&Dimension| match &dimension.text {
            Some(DimensionText::Instead(text)) => text.contains(char::is_numeric),
            _ => false,
        };
        let typed = dimensions.iter().filter(typed).count();
        warnings.extend((typed > 0).then(|| says::drawing_typed_numbers(typed)));
        let state = Self::state(cx);
        let on_screen = state.iter().map(|state| &state.sheet);
        let laid = (on_screen.filter(|shown| shown.id == Some(sheet.id)))
            .chain(
                (self.others.iter())
                    .filter_map(|laid| (laid.id == sheet.id).then_some(&laid.sheet)),
            )
            .next()
            .ok_or(ExportError::Working)?;
        // The file cuts such a view off at the edge of the paper.
        let misfits: Vec<_> = (laid.views.iter())
            .filter_map(|view| misfit_text(drawing, view))
            .collect();
        // It names the first of those again.
        let misplaced = (misfits.is_empty())
            .then(|| misplaced_on(drawing, sheet, &laid.views, None))
            .flatten();
        warnings.extend(misfits.into_iter().chain(misplaced));
        self.write_lists(drawing, laid, warnings, &mut written)?;
        let texts = laid.texts.iter().chain(&written.notes);
        let texts = texts.chain(written.tables.iter().flat_map(|table| &table.texts));
        words.extend(texts.map(page::Text::words));
        Ok(Contained {
            sheet,
            views,
            written,
        })
    }

    /// Adds the parts lists of `laid` with their numbers to `written`.
    fn write_lists(
        &self,
        drawing: &Drawing,
        laid: &sheet_view::Sheet,
        warnings: &mut Vec<String>,
        written: &mut Written,
    ) -> Result<(), ExportError> {
        if self.lists.waits() && !laid.lists.is_empty() {
            return Err(ExportError::Working);
        }
        for list in &laid.lists {
            if let Some(why) = &list.why {
                return Err(ExportError::List(why.clone()));
            }
            let left_over = list.table.left_over;
            warnings.extend((left_over > 0).then(|| says::drawing_list_left_over(left_over)));
            warnings.extend(laid.covered(list.id).map(|view| {
                let view = name_of(drawing, view);
                says::drawing_list_on_view(view)
            }));
            written.tables.push(list.table.clone());
        }
        for view in &laid.views {
            let numbers = view.balloons.iter().map(|placed| (view.id, placed.balloon));
            written.balloons.extend(numbers);
        }
        Ok(())
    }

    fn file(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Vec<u8>, ExportError> {
        let Contents { pages, .. } = self.contents(cx, dialog)?;
        let drawing = Self::drawing(cx.view, self.data);
        let document = self.document_name(cx);
        let mut made = Vec::new();
        for page in pages {
            if let (Some(_), [(view, shown)]) = (dialog.alone(), page.views.as_slice()) {
                return Ok(ViewDrawing::of(shown).dxf(view.hidden)?.into_bytes());
            }
            let size_of = |view: &View| self.lines.size_on_paper(drawing, view);
            made.push(page_of(
                drawing,
                page.sheet,
                &page.views,
                page.written,
                &document,
                size_of,
            ));
        }
        Ok(match (dialog.format, made.as_slice()) {
            (Format::Pdf, pages) => page::pdf(pages, &document)?,
            (Format::Dxf, [page, ..]) => page.dxf(dialog.text)?.into_bytes(),
            (Format::Dxf, []) => return Err(ExportError::NoSheet),
        })
    }

    fn file_stem(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> String {
        let drawing = Self::drawing(cx.view, self.data);
        let mut name = self.document_name(cx);
        if let Some((_, view)) = dialog.alone().and_then(|id| drawing.view(id)) {
            name = format!("{name} {}", view_name(drawing, view));
        }
        stamped(&name, dialog.stamp.as_deref())
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let formats = [Format::Pdf, Format::Dxf].map(|format| (format.label(), format));
        let mut body = column![segments("Format", dialog.format, formats, |format| {
            Some(ExportMessage::Format(format))
        })]
        .spacing(8);
        let several = Self::drawing(cx.view, self.data).sheets().len() > 1;
        if dialog.format == Format::Pdf && several {
            let ways = [
                (says::drawing_export_all(), true),
                (says::drawing_export_shown(), false),
            ];
            let label = says::drawing_export_sheets();
            body = body.push(segments(label, !dialog.shown_only, ways, |all| {
                Some(ExportMessage::All(all))
            }));
        }
        if dialog.format == Format::Dxf {
            body = body.push(self.contents_field(cx, dialog));
            if dialog.alone().is_none() {
                let ways = [("As text", TextAs::Text), ("As lines", TextAs::Lines)];
                body = body.push(segments("Text", dialog.text, ways, |text| {
                    Some(ExportMessage::Text(text))
                }));
            }
        }
        let ready = self.contents(cx, dialog).is_ok();
        let ExportNotes {
            refused,
            warnings,
            says,
        } = self.export_notes(cx, dialog);
        let mut status: Vec<_> = refused.into_iter().collect();
        status.extend(warnings.into_iter().map(icara::StatusLine::warning));
        let below = (!status.is_empty()).then(|| icara::status_block(status));
        let below = column![].push(below).push(lines(says)).spacing(4);
        let save = ready.then_some(Message::from(ExportMessage::Save));
        let content = icara::Dialog::new("Export", body)
            .hint(Some(below))
            .actions(
                ("Cancel", Some(ExportMessage::Close.into())),
                ("Export", save.clone()),
            );
        let dialog = workspace::Dialog::unmeasured(content);
        Some(dialog.modal().on_enter(save))
    }

    /// Why `dialog` makes no file, else what to know before and what it writes, or that it waits.
    pub(crate) fn export_notes<'a>(
        &self,
        cx: &ViewCx<'_>,
        dialog: &ExportDialog,
    ) -> ExportNotes<'a> {
        let refused = |why: String| ExportNotes {
            refused: Some(icara::StatusLine::error(why)),
            ..ExportNotes::default()
        };
        if let Some(failed) = &dialog.failed {
            return refused(failed.clone());
        }
        match self.contents(cx, dialog) {
            Err(error @ ExportError::Working) => ExportNotes {
                says: Some(error.to_string()),
                ..ExportNotes::default()
            },
            Err(error) => refused(error.to_string()),
            Ok(contents) => {
                let stem = self.file_stem(cx, dialog);
                let file = format!("{stem}.{}", dialog.format.extension());
                let sizes: Vec<_> = (contents.pages.iter())
                    .map(|page| self.measured(cx, page, dialog))
                    .collect();
                let file = match sizes.as_slice() {
                    [size] => format!("{file}, {size}."),
                    [size, others @ ..] if others.iter().all(|other| other == size) => {
                        says::drawing_export_file_sized(&file, sizes.len(), size)
                    }
                    _ => says::drawing_export_file(&file, sizes.len()),
                };
                ExportNotes {
                    refused: None,
                    warnings: contents.warnings,
                    says: Some(file),
                }
            }
        }
    }

    /// How large what `dialog` writes of a sheet is.
    fn measured(&self, cx: &ViewCx<'_>, page: &Contained<'_>, dialog: &ExportDialog) -> String {
        let across = |size: [f64; 2]| {
            let [width, height] = size.map(format_value);
            format!("{width} x {height} mm")
        };
        if let (Some(_), [(view, _)]) = (dialog.alone(), page.views.as_slice()) {
            let subject = dialog.subject(Self::drawing(cx.view, self.data), view);
            let size = subject.and_then(|subject| self.lines.size_of(&subject, Scale::FULL));
            return format!("{} at full size", across(size.unwrap_or_default()));
        }
        let (name, size) = (paper_name(page.sheet.paper), across(page.sheet.size()));
        if name == size {
            size
        } else {
            format!("{name}, {size}")
        }
    }

    /// The row picking the sheet or one of its views.
    fn contents_field<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ExportDialog,
    ) -> iced::Element<'a, Message> {
        let drawing = Self::drawing(cx.view, self.data);
        let name = |view: &View| format!("{}, full size", view_name(drawing, view));
        let row = |icon, name: String, view: Option<Uuid>| {
            icara::tree_row(icara::RowIcon::Icon(icon), name)
                .selected(dialog.view == view)
                .on_press(ExportMessage::View(view).into())
                .into()
        };
        let rows = || {
            let views = self.sheet(cx).into_iter().flat_map(Sheet::views);
            let views = views.map(|view| row(view_icon(view), name(view), Some(view.id)));
            std::iter::once(row(icara::Icon::Drawing, "Sheet".into(), None))
                .chain(views)
                .collect()
        };
        let now = dialog.view.and_then(|id| drawing.view(id));
        let now = now.map_or_else(|| "Sheet".into(), |(_, view)| name(view));
        let field = icara::selection_field("Contents", Some(now), "");
        drop_down(
            field,
            ExportMessage::List.into(),
            dialog.listing,
            rows,
            None,
        )
    }
}

/// `sheet` of `drawing` with the lines of its `views`, whose size `size_of` gives, and what is
/// `written` beside them.
pub fn page_of(
    drawing: &Drawing,
    sheet: &Sheet,
    views: &[(&View, SheetLines)],
    written: Written,
    document: &str,
    size_of: impl Fn(&View) -> [f64; 2],
) -> page::Page {
    let mut page = Frame::of(drawing, sheet, document).page();
    for (id, at) in drawing.places(sheet.id, &size_of) {
        let Some((view, lines)) = views.iter().find(|(view, _)| view.id == id) else {
            continue;
        };
        let scale = drawing.scale_of(id).unwrap_or(sheet.scale);
        let factor = scale.factor();
        let drawn = model_io::sheet::view(lines, factor, at, view.hidden);
        page.lines.extend(drawn.map(|(_, line)| line));
        let size = size_of(view);
        let letter = view.section().map(|(letter, _)| letter);
        let below = label_below(letter, scale, sheet.scale, size);
        page.texts.extend(below.map(|text| text.moved(at)));
        for (_, cut) in CutMark::on(sheet, id, seen(lines).middle(), factor, size) {
            let cut = cut.moved(at);
            page.lines.extend(cut.lines);
            (page.arrows).extend(cut.arrows.into_iter().map(|arrow| (Pen::CutEnd, arrow)));
            page.texts.extend(cut.letters);
        }
        (page.lines).extend(model_io::sheet::axes(lines, factor, at));
        if view.centers {
            (page.lines).extend(model_io::sheet::centers(lines, factor, at, view.hidden));
        }
        let own = written.marks.iter().filter(|(of, _)| *of == id);
        for (_, mark) in own {
            let mark = mark.clone().moved(at);
            let pen = Pen::Dimension;
            page.lines
                .extend(mark.lines.into_iter().map(|curve| Line { pen, curve }));
            (page.arrows).extend(mark.arrows.into_iter().map(|arrow| (pen, arrow)));
            page.texts.push(mark.text);
        }
        let own = written.balloons.iter().filter(|(of, _)| *of == id);
        for (_, balloon) in own {
            let (lines, arrow, number) = balloon.drawn(at);
            let pen = Pen::Dimension;
            page.lines
                .extend(lines.into_iter().map(|curve| Line { pen, curve }));
            page.arrows.extend(arrow.map(|arrow| (pen, arrow)));
            page.texts.push(number);
        }
    }
    for table in written.tables {
        page.lines.extend(table.lines);
        page.texts.extend(table.texts);
    }
    page.texts.extend(written.notes);
    page
}
