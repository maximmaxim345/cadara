//! The Sheet dialog: the scale of a sheet, and on which side of a view its side views lie.

use crate::boundary::DialogMessage;
use crate::dialog::{scale_field, segments, Dialog, List, Steps};
use crate::panels::note;
use crate::{Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{DrawingTransaction, ProjectionAngle, Scale, SheetChange};
use iced::widget::column;
use iced::Element;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub scale: Scale,
    /// Of every sheet of the drawing.
    pub angle: ProjectionAngle,
}

#[derive(Debug)]
pub struct SheetDialog {
    pub id: Uuid,
    pub choices: Steps<Choice>,
    pub list: Option<List>,
    /// The scale being typed.
    pub typed: String,
}

impl SheetDialog {
    /// What Accept writes.
    pub fn changes(&self) -> Vec<DrawingTransaction> {
        let Steps { now, opened, .. } = &self.choices;
        let scale = (now.scale != opened.scale).then_some(DrawingTransaction::EditSheet {
            id: self.id,
            change: SheetChange::SetScale(now.scale),
        });
        let angle = (now.angle != opened.angle).then_some(DrawingTransaction::SetAngle(now.angle));
        scale.into_iter().chain(angle).collect()
    }
}

impl DrawingWorkspace {
    /// Opens the dialog of the sheet `id` and shows the sheet.
    pub(crate) fn edit_sheet(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.dialog.is_some() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let Some(sheet) = drawing.sheet(id) else {
            return;
        };
        let choice = Choice {
            scale: sheet.scale,
            angle: drawing.angle(),
        };
        self.show_sheet(cx, id);
        self.dialog = Some(Dialog::Sheet(SheetDialog {
            id,
            choices: Steps::new(choice),
            list: None,
            typed: String::new(),
        }));
        cx.request(workspace::Request::ShowView);
    }

    pub(crate) fn sheet_body<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &'a SheetDialog,
    ) -> Element<'a, Message> {
        let Choice { scale, angle } = dialog.choices.now;
        let angles = [
            ("First angle", ProjectionAngle::First),
            ("Third angle", ProjectionAngle::Third),
        ];
        let means = match angle {
            ProjectionAngle::First => "The view from the right lies on the left.",
            ProjectionAngle::Third => "The view from the right lies on the right.",
        };
        let several = Self::drawing(cx.view, self.data).sheets().len() > 1;
        column![
            scale_field(Some(scale), None, dialog.list, &dialog.typed),
            segments("Side views", angle, angles, |angle| Some(
                DialogMessage::Angle(angle)
            )),
            note(means),
        ]
        .push(several.then(|| note("The angle is the same on every sheet.")))
        .spacing(8)
        .into()
    }
}
