//! Debug driver messages and dumps of the Drawing workspace.

use crate::boundary::DialogMessage;
use crate::dialog::List;
use crate::export::{ExportMessage, Format};
use crate::panels::view_name;
use crate::sheet_dialog::{SheetMessage, PAPERS};
use crate::title_dialog::FIELDS;
use crate::view_dialog::{ViewMessage, DIRECTIONS, SIDES};
use crate::{DrawingWorkspace, Message, ViewCx};
use drawing_module::{ProjectionAngle, Scale, TitleField};
use model_io::page::TextAs;
use model_io::sheet::scale_name;
use uuid::Uuid;

fn format_named(extension: &str) -> Option<Format> {
    [Format::Pdf, Format::Dxf]
        .into_iter()
        .find(|format| format.extension() == extension)
}

impl DrawingWorkspace {
    /// Maps a debug command name to a message of the drawing. Views count from 0 over all sheets.
    pub(crate) fn debug_drawing_message(
        &self,
        cx: &ViewCx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<Message> {
        let nth = || -> Option<Uuid> {
            let sheets = Self::drawing(cx.view, self.data).sheets().iter();
            Some(
                sheets
                    .flat_map(drawing_module::Sheet::views)
                    .nth(arg.parse().ok()?)?
                    .id,
            )
        };
        let view = |message| Message::Dialog(DialogMessage::View(message));
        let sheet = |message| Message::Dialog(DialogMessage::Sheet(message));
        let on = || match arg {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        let named = |name: &str| name.eq_ignore_ascii_case(arg);
        Some(match name {
            "baseview" => Message::AddView,
            "sideview" => Message::AddSide,
            "editsheet" => Message::EditSheet(self.sheet(cx)?.id),
            "edittitle" => Message::EditTitle,
            "viewlist" => Message::Dialog(DialogMessage::List(match arg {
                "sources" => List::Sources,
                "views" => List::Views,
                "scales" => List::Scales,
                "papers" => List::Papers,
                _ => return None,
            })),
            "viewsource" => {
                let documents = Self::drawable(cx);
                let (_, data, _) = documents.get(arg.parse::<usize>().ok()?)?;
                view(ViewMessage::Show(*data))
            }
            "viewfrom" => {
                let (_, direction) = DIRECTIONS.iter().find(|(name, _)| named(name))?;
                view(ViewMessage::From(*direction))
            }
            "viewside" => {
                let (_, side) = SIDES.iter().find(|(name, _)| named(name))?;
                view(ViewMessage::Side(*side))
            }
            "viewof" => view(ViewMessage::Of(nth()?)),
            "hidden" => view(ViewMessage::Hidden(on()?)),
            "tangent" => view(ViewMessage::Smooth(on()?)),
            "scale" if arg.is_empty() => Message::Dialog(DialogMessage::Scale(None)),
            "scale" => {
                let (paper, model) = arg.split_once(':')?;
                let scale = Scale::new(paper.parse().ok()?, model.parse().ok()?)?;
                Message::Dialog(DialogMessage::Scale(Some(scale)))
            }
            "typescale" => Message::Dialog(DialogMessage::TypeScale(arg.into())),
            "submitscale" => Message::Dialog(DialogMessage::SubmitScale),
            "angle" => sheet(SheetMessage::Angle(match arg {
                "first" => ProjectionAngle::First,
                "third" => ProjectionAngle::Third,
                _ => return None,
            })),
            "paper" if named("custom") => sheet(SheetMessage::Custom),
            "paper" => {
                let paper = PAPERS
                    .into_iter()
                    .find(|paper| model_io::sheet::paper_name(*paper).is_some_and(named))?;
                sheet(SheetMessage::Paper(paper))
            }
            "landscape" => sheet(SheetMessage::Landscape(on()?)),
            "typetitle" => {
                let (name, text) = arg.split_once('=')?;
                let known = |(known, _): &&(&str, TitleField)| known.eq_ignore_ascii_case(name);
                let (_, field) = FIELDS.iter().find(known)?;
                Message::Dialog(DialogMessage::Title(*field, text.into()))
            }
            "typewidth" => sheet(SheetMessage::TypeSide(0, arg.into())),
            "typeheight" => sheet(SheetMessage::TypeSide(1, arg.into())),
            "export" => Message::Export(match arg.split_once(':') {
                None => ExportMessage::Open,
                Some((format, path)) => ExportMessage::SaveTo(format_named(format)?, path.into()),
            }),
            "exportformat" => Message::Export(ExportMessage::Format(format_named(arg)?)),
            "exportcontents" if arg == "sheet" => Message::Export(ExportMessage::View(None)),
            "exportcontents" => Message::Export(ExportMessage::View(Some(nth()?))),
            "exportlist" => Message::Export(ExportMessage::List),
            "exporttext" => Message::Export(ExportMessage::Text(match arg {
                "text" => TextAs::Text,
                "lines" => TextAs::Lines,
                _ => return None,
            })),
            "cancel" if self.export.is_some() => Message::Export(ExportMessage::Close),
            "accept" => Message::Dialog(DialogMessage::Accept),
            "cancel" => Message::Dialog(DialogMessage::Cancel),
            "selectview" => Message::SelectView(nth()?),
            "editview" => Message::EditView(nth()?),
            "deleteview" => Message::DeleteView(nth()?),
            "opensource" => Message::OpenSource(nth()?),
            "fit" => Message::Fit,
            _ => return None,
        })
    }

    pub(crate) fn debug_lines(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let Some(state) = Self::state(cx) else {
            return Vec::new();
        };
        let saved = Self::drawing(cx.view, self.data);
        let drawing = self.preview(cx);
        let mut out = vec![format!(
            "sheets={} shown={:?} zoom={:.3} line asks={} pictures={}",
            drawing.sheets().len(),
            state.sheet.size,
            state.looking().zoom,
            self.lines.asks,
            self.lines.pictures(),
        )];
        if state.sheet.id.is_some() {
            let texts = state.sheet.texts.iter().map(model_io::page::Text::words);
            out.push(format!("texts={:?}", texts.collect::<Vec<_>>()));
        }
        if let Some((Some(refused), _)) = (self.export.as_ref()).map(|e| self.export_notes(cx, e)) {
            out.push(format!("export error={:?}", refused.message()));
        }
        for view in &state.sheet.views {
            let of =
                (view.rail).and_then(|rail| Some(view_name(&drawing, drawing.view(rail.of)?.1)));
            let middle = state.on_screen(view.at);
            let lines = view.picture.0.as_ref();
            out.push(format!(
                "view {} scale={} at=({:.2}, {:.2}) size=({:.2}, {:.2}) strokes={} screen=({:.1}, {:.1}){}{}{}{}",
                (saved.view(view.id)).map_or("draft", |(_, view)| view_name(saved, view)),
                drawing.scale_of(view.id).map_or_else(|| "sheet".into(), scale_name),
                view.at[0],
                view.at[1],
                view.size[0],
                view.size[1],
                lines.map_or(0, |picture| picture.strokes.len()),
                middle.x,
                middle.y,
                (view.label.as_ref())
                    .map_or_else(String::new, |label| format!(" label={}", label.words())),
                of.map_or_else(String::new, |of| format!(" side of {of}")),
                if state.selected == Some(view.id) { " selected" } else { "" },
                self.status(view.id)
                    .map_or_else(String::new, |trouble| format!(" trouble={trouble:?}")),
            ));
        }
        out
    }
}
