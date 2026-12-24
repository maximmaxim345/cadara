//! The Sheets panel, the menu of a view and what the sheet says in place of missing lines.

use crate::lines::Trouble;
use crate::sheet_view::SheetState;
use crate::view_dialog::direction_name;
use crate::words::words;
use crate::{DrawingWorkspace, Message, ViewCx};
use drawing_module::{Drawing, Paper, Seen, Sheet, Shows, Side, View};
use iced::widget::{column, container, pin, scrollable, text};
use iced::{Element, Length};
use model_io::dimension::{Trust, Unmeasured};
use model_io::sheet::scale_name;
use uuid::Uuid;
use workspace::{Panels, Read, Suggestion, SuggestionBar, Workspace};

/// Side of the square around what the sheet says in place of missing lines.
const NOTE_SIDE: f32 = 110.0;

/// A small grey line.
pub fn note<'a, Message: 'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DISABLED_INK)
        .into()
}

/// Why a number can't be trusted, in the few words the bar has room for.
const fn short(trust: Trust) -> Option<&'static str> {
    match trust {
        Trust::Sure => None,
        Trust::Repaired => Some("May be of another edge now."),
        Trust::Lost(Unmeasured::Gone) => Some("What it measured is gone."),
        Trust::Lost(Unmeasured::Turned) => Some("What it measures turned."),
        Trust::Lost(Unmeasured::Shortened) => Some("Iso views shorten it."),
    }
}

/// What `paper` is called, a size of its own by it.
pub fn paper_name(paper: Paper) -> String {
    model_io::sheet::paper_name(paper).map_or_else(
        || {
            let [width, height] = paper.size().map(workspace_kit::ui::numbers::format_value);
            format!("{width} x {height} mm")
        },
        str::to_owned,
    )
}

/// What `view` of `drawing` is called: the direction it shows, or the side when that turns the
/// model in a way no direction does.
pub fn view_name(drawing: &Drawing, view: &View) -> &'static str {
    let seen = drawing.seen(view.id);
    match (
        seen.and_then(|(_, seen)| Seen::direction(seen)),
        &view.shows,
    ) {
        (Some(direction), _) | (None, &Shows::Model { direction, .. }) => direction_name(direction),
        (None, Shows::Side { side, .. }) => match side {
            Side::Left => "Left side",
            Side::Right => "Right side",
            Side::Above => "From above",
            Side::Below => "From below",
        },
    }
}

/// The views of `sheet` with each side view after the one it belongs to, and how deep it lies.
fn tree(sheet: &Sheet) -> Vec<(&View, u8)> {
    fn below<'a>(sheet: &'a Sheet, of: Option<Uuid>, depth: u8, rows: &mut Vec<(&'a View, u8)>) {
        for view in sheet.views().iter().filter(|view| view.side_of() == of) {
            rows.push((view, depth));
            below(sheet, Some(view.id), depth.saturating_add(1), rows);
        }
    }
    let mut rows = Vec::new();
    below(sheet, None, 1, &mut rows);
    rows
}

impl DrawingWorkspace {
    pub(crate) fn layers<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        let state = Self::state(cx);
        let blank = Self::drawing(cx.view, self.data).sheets().is_empty() && self.dialog.is_none();
        Panels {
            annotations: state.map_or_default(|state| {
                let mut layers = vec![words(&state)];
                layers.extend(self.notes(&state));
                layers
            }),
            empty_state: blank.then(|| {
                icara::empty_state(
                    "Add a view of a part or an assembly.",
                    (!cx.read_only).then_some(("Base view", Message::AddView)),
                )
            }),
            side: vec![self.sheets_panel(cx)],
            side_folded: None,
            view_controls: None,
            dialog: self.export_dialog(cx).or_else(|| self.dialog_panel(cx)),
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
                    .on_press(Message::ShowSheet(sheet.id))
                    .on_double_click(Message::EditSheet(sheet.id)),
            );
            for (view, depth) in tree(sheet) {
                let row = self.view_row(cx, view, selected);
                let indent = f32::from(depth.min(4)) * 16.0;
                rows = rows.push(container(row).padding(iced::Padding::ZERO.left(indent)));
            }
        }
        rows = rows.push(icara::link_button(
            "+ Base view",
            (!self.busy() && !cx.read_only).then_some(Message::AddView),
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
        let drawing = Self::drawing(cx.view, self.data);
        let shown = (drawing.seen(id)).map_or_else(String::new, |(source, _)| {
            workspace_kit::documents::source_name(cx.view, source)
        });
        let trouble = self.status(id).map(|trouble| trouble.text(&shown, cx.view));
        let sheet = drawing.view(id).map(|(sheet, _)| sheet);
        let dimensions = sheet.into_iter().flat_map(Sheet::dimensions);
        let doubts = (self.dimensions).doubts(dimensions.filter(|d| d.view == id));
        let doubtful = doubts.text([". Look for the red ones.", ". Look for the amber ones."]);
        let warning = (!doubtful.is_empty()).then(|| doubtful.join(" "));
        let name = icara::NameCell::Noted(view_name(drawing, view).into(), shown);
        let icon = match view.shows {
            Shows::Model { .. } => icara::Icon::BaseView,
            Shows::Side { .. } => icara::Icon::SideView,
        };
        let row = icara::tree_row(icara::RowIcon::Icon(icon), name)
            .error(trouble.is_some())
            .warning(trouble.is_none() && warning.is_some())
            .selected(selected == Some(id))
            .on_press(Message::Select(id))
            .on_double_click(Message::EditView(id))
            .on_right_press(move |at| Message::OpenMenu(id, at));
        match trouble.or(warning) {
            Some(trouble) => icara::tooltip(row, trouble),
            None => row.into(),
        }
    }

    fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<Element<'a, Message>> {
        let (id, at) = self.menu?;
        let when = |message| (!self.busy()).then_some(message);
        let items = vec![
            icara::menu_item("Edit", when(Message::EditView(id))),
            icara::menu_item("Open what it shows", Some(Message::OpenSource(id))),
            icara::menu_separator(),
            icara::menu_item("Delete", when(Message::Delete(id))),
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
        let drawing = Self::drawing(cx.view, self.data);
        let id = state.as_ref().and_then(|state| state.selected);
        let selected = id.and_then(|id| Some(drawing.view(id)?.1));
        let has_sides = self.side_parent(cx).is_some();
        let tile = |label: &str, icon, message| {
            let refused = cx.read_only && !self.reads_only(&message);
            Suggestion {
                label: label.into(),
                icon,
                message: (!refused).then_some(message),
                reason: refused.then(|| workspace::READ_ONLY_SHORT.into()),
            }
        };
        let edit = |icon, message, id| {
            let delete = tile("Delete", icara::Icon::Delete, Message::Delete(id));
            vec![tile("Edit", icon, message), delete]
        };
        let mut detail = None;
        let written = id.and_then(|id| {
            if drawing.note(id).is_some() {
                return Some((
                    "Note".to_owned(),
                    edit(icara::Icon::Note, Message::EditNote(id), id),
                ));
            }
            drawing.dimension(id)?;
            let mut tiles = edit(icara::Icon::Dimension, Message::EditDimension(id), id);
            let trust = self.dimensions.last(id).map(|measured| measured.trust);
            if let Some((trust, says)) = trust.and_then(|trust| Some((trust, short(trust)?))) {
                let again = tile("Pick again", icara::Icon::Select, Message::PickAgain(id));
                tiles.insert(0, again);
                if trust == Trust::Repaired {
                    let keep = tile("Looks right", icara::Icon::Linked, Message::LooksRight(id));
                    tiles.insert(0, keep);
                }
                detail = Some(says.to_owned());
            }
            let words = self.dimensions.words(id).unwrap_or_default();
            Some((format!("Dimension {words}"), tiles))
        });
        let (label, suggestions) = selected.map_or_else(
            || {
                if let Some((label, tiles)) = written {
                    return (label, tiles);
                }
                let mut tiles = vec![tile("Base view", icara::Icon::BaseView, Message::AddView)];
                if self.no_view_tip(cx).is_none() {
                    let icon = icara::Icon::Dimension;
                    tiles.push(tile("Dimension", icon, Message::AddDimension));
                }
                ("Nothing selected".to_owned(), tiles)
            },
            |view| {
                let side = tile("Side view", icara::Icon::SideView, Message::AddSide);
                let mut tiles = vec![
                    tile("Edit", icara::Icon::BaseView, Message::EditView(view.id)),
                    tile("Open", icara::Icon::Part, Message::OpenSource(view.id)),
                    tile("Delete", icara::Icon::Delete, Message::Delete(view.id)),
                ];
                if has_sides {
                    tiles.insert(1, side);
                }
                (view_name(drawing, view).to_owned(), tiles)
            },
        );
        SuggestionBar {
            label,
            detail,
            suggestions,
            done: None,
            picks: Vec::new(),
            busy: state.is_some_and(|s| s.drag.is_some()),
        }
    }
}
