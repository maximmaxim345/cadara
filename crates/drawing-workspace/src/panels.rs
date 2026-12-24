//! The Sheets panel, the menu of a view and what the sheet says in place of missing lines.

use crate::lines::Trouble;
use crate::sheet_view::SheetState;
use crate::view_dialog::direction_name;
use crate::{DrawingWorkspace, Message, ViewCx};
use drawing_module::{Paper, Scale, Shows, View};
use iced::widget::{column, container, pin, scrollable, text};
use iced::{Element, Length};
use uuid::Uuid;
use workspace::{Panels, Read, Suggestion, SuggestionBar, Workspace};

/// Side of the square around what the sheet says in place of missing lines.
const NOTE_SIDE: f32 = 110.0;

/// A small grey line.
pub fn note<'a, Message: 'a>(words: &'a str) -> Element<'a, Message> {
    text(words)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DISABLED_INK)
        .into()
}

const fn paper_name(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
        Paper::AnsiA => "ANSI A",
        Paper::AnsiB => "ANSI B",
        Paper::AnsiC => "ANSI C",
        Paper::AnsiD => "ANSI D",
        Paper::AnsiE => "ANSI E",
        Paper::Custom { .. } => "Custom",
    }
}

pub fn scale_name(scale: Scale) -> String {
    format!("{}:{}", scale.paper, scale.model)
}

/// What the row of `view` calls it.
pub fn view_name(view: &View) -> &'static str {
    match view.shows {
        Shows::Model { direction, .. } => direction_name(direction),
        Shows::Side { .. } => "Side view",
    }
}

impl DrawingWorkspace {
    pub(crate) fn layers<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        let state = Self::state(cx);
        let blank = Self::drawing(cx.view, self.data).sheets().is_empty() && self.dialog.is_none();
        Panels {
            annotations: state.map_or_default(|state| self.notes(&state)),
            empty_state: blank.then(|| {
                icara::empty_state(
                    "Add a view of a part or an assembly.",
                    (!cx.read_only).then_some(("Base view", Message::AddView)),
                )
            }),
            side: vec![self.sheets_panel(cx)],
            side_folded: None,
            view_controls: None,
            dialog: self.view_dialog(cx),
            overlays: self.menu_layer(cx).into_iter().collect(),
            title_menu: Vec::new(),
            bar: self.dialog.is_none().then(|| self.bar(cx)),
            strip: Vec::new(),
            controls: None,
            notice: None,
        }
    }

    /// What stands on the sheet in place of lines that are missing.
    fn notes<'a>(&self, state: &SheetState) -> Vec<Element<'a, Message>> {
        (state.sheet.views.iter())
            .filter(|view| view.picture.0.is_none())
            .map(|view| {
                let words = (self.status(view.id)).map_or("Working out the lines", Trouble::short);
                let words = text(words)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::INK)
                    .align_x(iced::alignment::Horizontal::Center);
                let at = state.on_screen(view.at);
                pin(container(words).center(NOTE_SIDE))
                    .x(at.x - NOTE_SIDE / 2.0)
                    .y(at.y - NOTE_SIDE / 2.0)
                    .into()
            })
            .collect()
    }

    fn sheets_panel<'a>(&'a self, cx: &ViewCx<'a>) -> Element<'a, Message> {
        let shown = self.sheet(cx).map(|sheet| sheet.id);
        let selected = Self::selected(cx);
        let mut rows = column![];
        let sheets = Self::drawing(cx.view, self.data).sheets();
        if sheets.is_empty() {
            rows = rows.push(
                container(
                    text("No sheets yet")
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding(6),
            );
        }
        for sheet in sheets {
            let name = icara::NameCell::Noted(
                sheet.name.clone(),
                format!("{} {}", paper_name(sheet.paper), scale_name(sheet.scale)),
            );
            rows = rows.push(
                icara::tree_row(icara::RowIcon::Icon(icara::Icon::Drawing), name)
                    .selected(sheets.len() > 1 && shown == Some(sheet.id))
                    .on_press(Message::ShowSheet(sheet.id)),
            );
            let views = (sheet.views().iter()).map(|view| self.view_row(cx, view, selected));
            rows = rows.push(container(column(views)).padding(iced::Padding::ZERO.left(16)));
        }
        rows = rows.push(icara::link_button(
            "+ Base view",
            (self.dialog.is_none() && !cx.read_only).then_some(Message::AddView),
        ));
        icara::collapsible_panel(
            "Sheets",
            cx.shared.sheets_collapsed,
            Message::ToggleSheets,
            None,
            scrollable(rows),
        )
        .style(icara::theme::panel_translucent_style)
        .width(Length::Fill)
        .into()
    }

    fn view_row<'a>(
        &self,
        cx: &ViewCx<'a>,
        view: &View,
        selected: Option<Uuid>,
    ) -> Element<'a, Message> {
        let id = view.id;
        let shown = match view.shows {
            Shows::Model { source, .. } => workspace_kit::documents::source_name(cx.view, source),
            Shows::Side { .. } => String::new(),
        };
        let trouble = self.status(id).map(|trouble| trouble.text(&shown, cx.view));
        let name = icara::NameCell::Noted(view_name(view).into(), shown);
        let row = icara::tree_row(icara::RowIcon::Icon(icara::Icon::BaseView), name)
            .error(trouble.is_some())
            .selected(selected == Some(id))
            .on_press(Message::SelectView(id))
            .on_double_click(Message::EditView(id))
            .on_right_press(move |at| Message::OpenMenu(id, at));
        match trouble {
            Some(trouble) => icara::tooltip(row, trouble),
            None => row.into(),
        }
    }

    fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<Element<'a, Message>> {
        let (id, at) = self.menu?;
        let when = |message| self.dialog.is_none().then_some(message);
        let items = vec![
            icara::menu_item("Edit", when(Message::EditView(id))),
            icara::menu_item("Open what it shows", Some(Message::OpenSource(id))),
            icara::menu_separator(),
            icara::menu_item("Delete", when(Message::DeleteView(id))),
        ];
        let items = cx
            .read()
            .guard_menu(items, |message| self.reads_only(message));
        let window = cx.viewport.bounds();
        let room = [
            window.width - icara::menu::MENU_WIDTH,
            window.height - icara::menu::menu_height(&items),
        ];
        let at = iced::Point::new(at.x.min(room[0]).max(0.0), at.y.min(room[1]).max(0.0));
        Some(icara::context_menu(
            at,
            &items,
            None,
            |_| Message::Poll,
            Message::CloseMenu,
        ))
    }

    fn bar(&self, cx: &ViewCx<'_>) -> SuggestionBar<Message> {
        let state = Self::state(cx);
        let selected = (state.as_ref().and_then(|s| s.selected))
            .and_then(|id| Some(Self::drawing(cx.view, self.data).view(id)?.1));
        let tile = |label: &str, icon, message| {
            let refused = cx.read_only && !self.reads_only(&message);
            Suggestion {
                label: label.into(),
                icon,
                message: (!refused).then_some(message),
                reason: refused.then(|| workspace::READ_ONLY_SHORT.into()),
            }
        };
        let (label, suggestions) = selected.map_or_else(
            || {
                let add = tile("Base view", icara::Icon::BaseView, Message::AddView);
                ("Nothing selected".to_owned(), vec![add])
            },
            |view| {
                (
                    view_name(view).to_owned(),
                    vec![
                        tile("Edit", icara::Icon::BaseView, Message::EditView(view.id)),
                        tile("Open", icara::Icon::Part, Message::OpenSource(view.id)),
                        tile("Delete", icara::Icon::Delete, Message::DeleteView(view.id)),
                    ],
                )
            },
        );
        SuggestionBar {
            label,
            detail: None,
            suggestions,
            done: None,
            picks: Vec::new(),
            busy: state.is_some_and(|s| s.drag.is_some()),
        }
    }
}
