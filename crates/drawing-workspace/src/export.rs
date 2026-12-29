//! The Export dialog: a sheet as PDF or DXF, and one of its views as DXF at full size.

use crate::dialog::{drop_down, lines, segments};
use crate::explosion::gone_text;
use crate::layout::subject;
use crate::lines::Trouble;
use crate::panels::{paper_name, view_name};
use crate::title_dialog::missing_letters;
use crate::{Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{Drawing, Finite, Scale, Sheet, Shows, View};
use iced::widget::column;
use model_io::dimension::{Mark, Trust};
use model_io::dxf::NotFinite;
use model_io::page::{self, Line, Pen, TextAs};
use model_io::sheet::{scale_below, Frame};
use model_io::view::ViewDrawing;
use std::sync::Arc;
use uuid::Uuid;
use view_lines::{LineKind, ViewLine};
use workspace::Read;
use workspace_kit::export::files::stamped;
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
    View { view: &'static str, why: String },
    #[error(transparent)]
    Number(#[from] NotFinite),
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// Projected lines shared by the sheet preview and file builder.
pub type SheetLines = Arc<Vec<ViewLine>>;

/// What is written onto the sheet beside its views.
#[derive(Default)]
pub struct Written {
    /// By view, from its middle.
    pub marks: Vec<(Uuid, Mark)>,
    pub notes: Vec<page::Text>,
}

/// What a file is made of.
struct Contents<'a> {
    sheet: &'a Sheet,
    /// The views it holds with their lines.
    views: Vec<(&'a View, Arc<Vec<ViewLine>>)>,
    /// The dimensions of the views, without those that lost what they measured, and the notes.
    written: Written,
    /// What to know before it is used.
    warnings: Vec<String>,
}

impl ExportDialog {
    /// Closes the open list of views, `false` without one.
    pub(crate) const fn close_list(&mut self) -> bool {
        std::mem::replace(&mut self.listing, false)
    }

    /// The view the file holds at full size.
    fn alone(&self) -> Option<Uuid> {
        self.view.filter(|_| self.format == Format::Dxf)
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
        let views = self.sheet(cx).map_or(&[][..], Sheet::views);
        views.is_empty().then_some("Add a view first")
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
        let drawing = Self::drawing(cx.view, self.data);
        let sheet = self.sheet(cx).ok_or(ExportError::NoSheet)?;
        let alone = dialog.alone();
        let mut views = Vec::new();
        let mut warnings = Vec::new();
        for view in sheet.views() {
            if alone.is_some_and(|alone| alone != view.id) {
                continue;
            }
            let name = view_name(drawing, view);
            let Some(subject) = subject(drawing, view) else {
                continue;
            };
            let why = |trouble: Trouble| {
                let source = workspace_kit::documents::source_name(cx.view, subject.source);
                trouble.text(&source, cx.view)
            };
            let (shown, failure) =
                (self.lines.settled(subject)).map_err(|trouble| ExportError::View {
                    view: name,
                    why: why(trouble),
                })?;
            // A side view on the sheet leaves it to the view it belongs to.
            let says = alone.is_some() || view.side_of().is_none();
            if says && Self::misses_explosion(cx.view, drawing, view.id) {
                warnings.push(gone_text(drawing, view.id));
            }
            warnings.extend(failure.map(|failure| why(Trouble::Part(failure))));
            views.push((view, shown.ok_or(ExportError::Working)?));
        }
        if views.is_empty() {
            return Err(ExportError::NoSheet);
        }
        warnings.dedup();
        let mut written = Written::default();
        if alone.is_none() {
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
            // The file cuts such a view off at the edge of the paper.
            let misfits = self.misfits(cx);
            // It names the first of those again.
            let misplaced = misfits.is_empty().then(|| self.misplaced(cx, None));
            warnings.extend(misfits.into_iter().chain(misplaced.flatten()));
            let as_lines = |dialog: &ExportDialog| {
                dialog.format == Format::Pdf || dialog.text == TextAs::Lines
            };
            let words = self.frame.texts().iter();
            let words = words.chain(&written.notes);
            let words: String = words.map(page::Text::words).collect();
            warnings.extend(missing_letters(&words).filter(|_| as_lines(dialog)));
        }
        Ok(Contents {
            sheet,
            views,
            written,
            warnings,
        })
    }

    fn file(&self, cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Vec<u8>, ExportError> {
        let Contents {
            sheet,
            views,
            written,
            ..
        } = self.contents(cx, dialog)?;
        if let (Some(_), [(view, shown)]) = (dialog.alone(), views.as_slice()) {
            // Edges between smooth faces are none a cutter should follow.
            let sharp: Vec<_> = (shown.iter())
                .filter(|line| line.kind != LineKind::Smooth)
                .cloned()
                .collect();
            return Ok(ViewDrawing::of(&sharp).dxf(view.hidden)?.into_bytes());
        }
        let drawing = Self::drawing(cx.view, self.data);
        let document = self.document_name(cx);
        let page = page_of(drawing, sheet, &views, written, &document, |view| {
            self.lines.size_on_paper(drawing, view)
        });
        Ok(match dialog.format {
            Format::Pdf => page::pdf(&[page], &document)?,
            Format::Dxf => page.dxf(dialog.text)?.into_bytes(),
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
                let file = format!(
                    "{}.{}, {}.",
                    self.file_stem(cx, dialog),
                    dialog.format.extension(),
                    self.measured(cx, &contents, dialog)
                );
                ExportNotes {
                    refused: None,
                    warnings: contents.warnings,
                    says: Some(file),
                }
            }
        }
    }

    /// How large what `dialog` writes is.
    fn measured(&self, cx: &ViewCx<'_>, contents: &Contents<'_>, dialog: &ExportDialog) -> String {
        let across = |size: [f64; 2]| {
            let [width, height] = size.map(format_value);
            format!("{width} x {height} mm")
        };
        if let (Some(_), [(view, _)]) = (dialog.alone(), contents.views.as_slice()) {
            let subject = subject(Self::drawing(cx.view, self.data), view);
            let size = subject.and_then(|subject| self.lines.size_of(subject, Scale::FULL));
            return format!("{} at full size", across(size.unwrap_or_default()));
        }
        let (name, size) = (
            paper_name(contents.sheet.paper),
            across(contents.sheet.size()),
        );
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
            let views = views.map(|view| {
                let icon = match view.shows {
                    Shows::Model { .. } => icara::Icon::BaseView,
                    Shows::Side { .. } => icara::Icon::SideView,
                };
                row(icon, name(view), Some(view.id))
            });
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
        let below = scale_below(scale, sheet.scale, size_of(view));
        page.texts.extend(below.map(|text| text.moved(at)));
        if view.centers {
            (page.lines).extend(model_io::sheet::centers(lines, factor, at, view.hidden));
        }
        let own = written.marks.iter().filter(|(of, _)| *of == id);
        for (_, mark) in own {
            let mark = mark.clone().moved(at);
            let pen = Pen::Dimension;
            page.lines
                .extend(mark.lines.into_iter().map(|curve| Line { pen, curve }));
            page.arrows.extend(mark.arrows);
            page.texts.push(mark.text);
        }
    }
    page.texts.extend(written.notes);
    page
}
