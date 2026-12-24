//! Debug driver messages and dumps of the Drawing workspace.

use crate::boundary::DialogMessage;
use crate::panels::{scale_name, view_name};
use crate::view_dialog::DIRECTIONS;
use crate::{DrawingWorkspace, Message, ViewCx};
use uuid::Uuid;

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
        Some(match name {
            "baseview" => Message::AddView,
            "viewsource" if arg.is_empty() => Message::Dialog(DialogMessage::List),
            "viewsource" => {
                let documents = Self::drawable(cx);
                let (_, data, _) = documents.get(arg.parse::<usize>().ok()?)?;
                Message::Dialog(DialogMessage::Show(*data))
            }
            "viewfrom" => {
                let (_, direction) =
                    (DIRECTIONS.iter()).find(|(name, _)| name.eq_ignore_ascii_case(arg))?;
                Message::Dialog(DialogMessage::From(*direction))
            }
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
        let drawing = Self::drawing(cx.view, self.data);
        let mut out = vec![format!(
            "sheets={} shown={:?} zoom={:.3} line asks={}",
            drawing.sheets().len(),
            state.sheet.size,
            state.looking().zoom,
            self.lines.asks,
        )];
        for view in &state.sheet.views {
            let saved = drawing.view(view.id);
            let middle = state.on_screen(view.at);
            let lines = view.picture.0.as_ref();
            out.push(format!(
                "view {} scale={} at=({:.2}, {:.2}) size=({:.2}, {:.2}) strokes={} screen=({:.1}, {:.1}){}{}",
                saved.map_or("draft", |(_, saved)| view_name(saved)),
                drawing.scale_of(view.id).map_or_else(|| "sheet".into(), scale_name),
                view.at[0],
                view.at[1],
                view.size()[0],
                view.size()[1],
                lines.map_or(0, |picture| picture.strokes.len()),
                middle.x,
                middle.y,
                if state.selected == Some(view.id) { " selected" } else { "" },
                self.status(view.id)
                    .map_or_else(String::new, |trouble| format!(" trouble={trouble:?}")),
            ));
        }
        out
    }
}
