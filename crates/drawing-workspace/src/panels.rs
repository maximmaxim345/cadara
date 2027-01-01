//! The Sheets panel, the menu of a view and what the sheet says in place of missing lines.

use crate::explosion::{explosion_of, gone_text};
use crate::lines::Trouble;
use crate::place::Misfit;
use crate::sheet_view::{PlacedView, SheetState};
use crate::view_dialog::direction_name;
use crate::words::words;
use crate::{says, DrawingWorkspace, Message, ViewCx};
use drawing_module::{DimensionText, Drawing, Paper, Seen, Sheet, Shows, Side, View};
use iced::widget::{column, container, pin, row, text};
use iced::{Element, Length, Size};
use model_io::dimension::{Trust, Unmeasured};
use model_io::sheet::scale_name;
use std::borrow::Cow;
use uuid::Uuid;
use workspace::{DialogPlace, Panels, Read, Suggestion, SuggestionBar, Workspace};

/// Pixels between what the sheet says in place of missing lines and the frame of the view.
const NOTE_GAP: f32 = 3.0;
/// The smallest size those words are read at.
const SMALLEST_NOTE: f32 = 7.0;
/// Width of what the sheet warns of about a view, and the height kept for it.
const WARNING_SIZE: [f32; 2] = [270.0, 64.0];
/// Pixels between such a view and what the sheet says about it.
const WARNING_GAP: f32 = 12.0;

/// A small grey line.
pub fn note<'a, Message: 'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DIMMED_INK)
        .into()
}

/// The text size at which `words` fit into `room`, at most that of a small text, `None` where they
/// would be too small to read.
fn size_within(words: &str, room: Size) -> Option<f32> {
    let fits = |&size: &f32| {
        let mut each = words.split_whitespace();
        each.all(|word| icara::text_width(word, size) <= room.width)
            && icara::text_height(words, size, room.width) <= room.height
    };
    let sizes = std::iter::successors(Some(icara::theme::TEXT_SMALL), |size| Some(size - 0.5));
    sizes.take_while(|&size| size >= SMALLEST_NOTE).find(fits)
}

/// Why a number can't be trusted, in the few words the bar has room for.
fn short(trust: Trust) -> Option<&'static str> {
    match trust {
        Trust::Sure => None,
        Trust::Repaired => Some("May be of another edge now."),
        Trust::PartTurned => Some(says::drawing_part_turned()),
        Trust::Lost(Unmeasured::Gone) => Some("What it measured is gone."),
        Trust::Lost(Unmeasured::Turned) => Some("What it measures turned."),
        Trust::Lost(Unmeasured::LeftOut) => Some(says::drawing_part_left_out()),
        Trust::Lost(Unmeasured::CutAway) => Some(says::drawing_cut_away()),
        Trust::Lost(Unmeasured::Apart) => Some("Its parts stand apart here."),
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

/// What `view` of `drawing` is called: the letters of a section, the direction it shows, or the
/// side when that turns the model in a way no direction does.
pub fn view_name(drawing: &Drawing, view: &View) -> Cow<'static, str> {
    let seen = drawing.seen(view.id);
    let name = match (
        seen.and_then(|(_, seen)| Seen::direction(seen)),
        &view.shows,
    ) {
        (_, Shows::Section { letter, .. }) => return says::drawing_section_name(letter).into(),
        (Some(direction), _) | (None, &Shows::Model { direction, .. }) => direction_name(direction),
        (None, Shows::Side { side, .. }) => match side {
            Side::Left => "Left side",
            Side::Right => "Right side",
            Side::Above => "From above",
            Side::Below => "From below",
        },
    };
    name.into()
}

/// What stands before the name of `view`.
pub const fn view_icon(view: &View) -> icara::Icon {
    match view.shows {
        Shows::Model { .. } => icara::Icon::BaseView,
        Shows::Side { .. } => icara::Icon::SideView,
        Shows::Section { .. } => icara::Icon::Section,
    }
}

/// What the view `id` of `drawing` is called.
pub fn name_of(drawing: &Drawing, id: Uuid) -> Cow<'static, str> {
    (drawing.view(id)).map_or(Cow::Borrowed("View"), |(_, view)| view_name(drawing, view))
}

/// Why `view` of `drawing` does not fit on its sheet, and what helps.
pub fn misfit_text(drawing: &Drawing, view: &PlacedView) -> Option<String> {
    let name = name_of(drawing, view.id);
    Some(match view.misfit? {
        Misfit::TooLarge => {
            format!("{name} is too large for the sheet. Choose a smaller scale or a larger sheet.")
        }
        Misfit::OffSheet { root } => {
            let moved = if root == view.id {
                "it".into()
            } else {
                name_of(drawing, root)
            };
            format!("Part of {name} lies off the sheet. Move {moved}, or choose a smaller scale.")
        }
        Misfit::NoRoom { of, root } => {
            let moved = root.map_or_else(String::new, |root| {
                format!(", or move {}", name_of(drawing, root))
            });
            let of = name_of(drawing, of);
            format!("There is no room for {name} next to {of}. Choose a smaller scale or a larger sheet{moved}.")
        }
    })
}

/// What the sheet warns of about `view` of `drawing`, and what helps.
fn warning_text(drawing: &Drawing, view: &PlacedView) -> Option<String> {
    let gone = view.gone.then(|| gone_text(drawing, view.id));
    let texts: Vec<_> = (gone.into_iter())
        .chain(misfit_text(drawing, view))
        .collect();
    (!texts.is_empty()).then(|| texts.join(" "))
}

/// The views of `sheet` with each side view and section after the one it belongs to, and how deep it lies.
fn tree(sheet: &Sheet) -> Vec<(&View, u8)> {
    fn below<'a>(sheet: &'a Sheet, of: Option<Uuid>, depth: u8, rows: &mut Vec<(&'a View, u8)>) {
        for view in sheet.views().iter().filter(|view| view.parent() == of) {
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
                layers.extend(self.warning_note(cx, &state));
                layers
            }),
            empty_state: blank.then(|| {
                icara::empty_state(
                    "Add a view of a part or an assembly.",
                    cx.read_only
                        .is_none()
                        .then_some(("Base view", Message::AddView)),
                )
            }),
            side: vec![self.sheets_panel(cx).into()],
            view_controls: None,
            dialog: self.export_dialog(cx).or_else(|| self.dialog_panel(cx)),
            overlays: self.menu_layer(cx).into_iter().collect(),
            asks: false,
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
            .filter_map(|view| {
                let words = (self.status(view.id)).map_or("Working out the lines", Trouble::short);
                let frame = state.frame_of(view);
                let room = Size::new(
                    2.0f32.mul_add(-NOTE_GAP, frame.width),
                    2.0f32.mul_add(-NOTE_GAP, frame.height),
                );
                let words = text(words)
                    .size(size_within(words, room)?)
                    .color(icara::theme::INK)
                    .align_x(iced::alignment::Horizontal::Center);
                let at = state.on_screen(state.place_of(view));
                let note = container(words).center_x(room.width).center_y(room.height);
                let note = pin(note)
                    .x(at.x - room.width / 2.0)
                    .y(at.y - room.height / 2.0);
                Some(note.into())
            })
            .collect()
    }

    /// What the sheet says below a view it warns about: the selected one, else the first, else below
    /// a parts list without room or on a view. In a window
    /// as narrow as a phone, where it would cover the views, it stands above the suggestion bar. An
    /// open dialog says it itself.
    fn warning_note<'a>(
        &self,
        cx: &ViewCx<'_>,
        state: &SheetState,
    ) -> Option<Element<'a, Message>> {
        if self.dialog.is_some() || state.drag.is_some() {
            return None;
        }
        let warned = || state.sheet.views.iter().filter(|view| view.warns());
        let view = (warned().find(|view| state.selected == Some(view.id)))
            .or_else(|| warned().next())
            .and_then(|view| {
                let words = warning_text(Self::drawing(cx.view, self.data), view)?;
                Some((vec![words], [view.at[0], view.at[1] - view.size[1] / 2.0]))
            });
        let drawing = Self::drawing(cx.view, self.data);
        let list = || {
            let mut lists = state.sheet.lists.iter();
            lists.find_map(|list| {
                let left_over = list.table.left_over;
                // Rows that are missing say nothing themselves.
                let left_over = (left_over > 0).then(|| says::drawing_list_left_over(left_over));
                let covered = (state.sheet.covered(list.id))
                    .map(|view| says::drawing_list_on_view(name_of(drawing, view)));
                let words: Vec<_> = left_over.into_iter().chain(covered).collect();
                let area = list.table.area().filter(|_| !words.is_empty())?;
                Some((words, [area.middle()[0], area.low[1]]))
            })
        };
        let (words, below) = view.or_else(list)?;
        let note = container(icara::status_block(
            words.into_iter().map(icara::StatusLine::warning),
        ))
        .style(icara::theme::panel_style)
        .padding(iced::Padding::from([8, 10]).bottom(0))
        .width(WARNING_SIZE[0]);
        let below = state.on_screen(below);
        let free = state.free;
        if matches!(cx.layout.dialog, DialogPlace::Bottom { .. }) {
            let above_bar = container(note)
                .center_x(free.width)
                .align_bottom(free.height);
            return Some(pin(above_bar).x(free.x).y(free.y).into());
        }
        // Beside a view that leaves the window it stays in sight.
        let within = |at: f32, low: f32, room: f32| at.min(low + room).max(low);
        Some(
            pin(note)
                .x(within(
                    below.x - WARNING_SIZE[0] / 2.0,
                    free.x,
                    free.width - WARNING_SIZE[0],
                ))
                .y(within(
                    below.y + WARNING_GAP,
                    free.y,
                    free.height - WARNING_SIZE[1],
                ))
                .into(),
        )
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
                        .color(icara::theme::DIMMED_INK),
                )
                .padding(6),
            );
        }
        for sheet in sheets {
            let id = sheet.id;
            let name = icara::NameCell::Noted(
                sheet.name.clone(),
                format!("{} {}", paper_name(sheet.paper), scale_name(sheet.scale)),
            );
            rows = rows.push(
                icara::tree_row(icara::RowIcon::Icon(icara::Icon::Drawing), name)
                    .selected(sheets.len() > 1 && shown == Some(id))
                    .on_press(Message::ShowSheet(id))
                    .on_double_click(Message::EditSheet(id))
                    .on_right_press(move |at| Message::OpenMenu(id, at)),
            );
            for (view, depth) in tree(sheet) {
                let row = self.view_row(cx, view, selected);
                let indent = f32::from(depth.min(4)) * 16.0;
                rows = rows.push(container(row).padding(iced::Padding::ZERO.left(indent)));
            }
        }
        let when = |message| (!self.busy() && cx.read_only.is_none()).then_some(message);
        let base = icara::link_button("+ Base view", when(Message::AddView));
        let another = (!sheets.is_empty())
            .then(|| icara::link_button(says::drawing_add_sheet(), when(Message::AddSheet)));
        rows = rows.push(row![base].push(another).spacing(4));
        icara::collapsible_panel(
            "Sheets",
            cx.shared.sheets_collapsed,
            Message::ToggleSheets,
            None,
            icara::scrollable(rows),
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
        let source = drawing.seen(id).map(|(source, _)| source);
        let mut shown = source.map_or_else(String::new, |source| {
            workspace_kit::documents::source_name(cx.view, source)
        });
        let trouble = self.status(id).map(|trouble| trouble.text(&shown, cx.view));
        let explosion = source.zip(drawing.explosion(id));
        if let Some(explosion) = explosion.and_then(|(of, id)| explosion_of(cx.view, of, id)) {
            shown = format!("{shown}, {}", explosion.name);
        }
        let sheet = drawing.view(id).map(|(sheet, _)| sheet);
        let dimensions = sheet.into_iter().flat_map(Sheet::dimensions);
        let doubts = (self.dimensions).doubts(dimensions.filter(|d| d.view == id));
        let doubtful = doubts.text([". Look for the red ones.", ". Look for the amber ones."]);
        let state = Self::state(cx);
        let warning = (state.iter().flat_map(|state| &state.sheet.views))
            .find(|placed| placed.id == id)
            .and_then(|placed| warning_text(drawing, placed));
        let warnings: Vec<_> = warning.into_iter().chain(doubtful).collect();
        let name = icara::NameCell::Noted(view_name(drawing, view).into_owned(), shown);
        let row = icara::tree_row(icara::RowIcon::Icon(view_icon(view)), name)
            .error(trouble.is_some())
            .warning(!warnings.is_empty())
            .selected(selected == Some(id))
            .on_press(Message::Select(id))
            .on_double_click(Message::EditView(id))
            .on_right_press(move |at| Message::OpenMenu(id, at));
        let tip: Vec<_> = trouble.into_iter().chain(warnings).collect();
        if tip.is_empty() {
            row.into()
        } else {
            icara::tooltip(row, tip.join(" "))
        }
    }

    fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<Element<'a, Message>> {
        let (id, at) = self.menu?;
        let when = |message| (!self.busy()).then_some(message);
        let sheets = Self::drawing(cx.view, self.data).sheets();
        let mut items = Vec::new();
        if let Some(place) = sheets.iter().position(|sheet| sheet.id == id) {
            let to = |place| when(Message::MoveSheet(id, place));
            items.push(icara::menu_item(
                says::drawing_edit(),
                when(Message::EditSheet(id)),
            ));
            if sheets.len() > 1 {
                let up = place.checked_sub(1).and_then(to);
                let down = Some(place + 1).filter(|to| *to < sheets.len());
                items.extend([
                    icara::menu_separator(),
                    icara::menu_item(says::drawing_move_up(), up),
                    icara::menu_item(says::drawing_move_down(), down.and_then(to)),
                ]);
            }
        } else {
            items.extend([
                icara::menu_item(says::drawing_edit(), when(Message::EditView(id))),
                icara::menu_item("Open what it shows", Some(Message::OpenSource(id))),
            ]);
        }
        items.extend([
            icara::menu_separator(),
            icara::menu_item(texts::common::common_delete(), when(Message::Delete(id))),
        ]);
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
        let has_sides = self.side_parent(cx).is_ok();
        let tile = |label: &str, icon, message| {
            let refused = cx.read_only.filter(|_| !self.reads_only(&message));
            Suggestion {
                label: label.into(),
                icon,
                message: refused.is_none().then_some(message),
                reason: refused.map(|why| why.short.into()),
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
            if let Some((list, number)) = Self::listed(cx, id) {
                let icon = icara::Icon::PartsList;
                let mut tiles = edit(icon, Message::EditPartsList(list), list);
                // A number goes with its list, not alone.
                tiles.truncate(if number.is_some() { 1 } else { 2 });
                return Some((says::drawing_parts_list().to_owned(), tiles));
            }
            let written = drawing.dimension(id)?;
            let mut tiles = edit(icara::Icon::Dimension, Message::EditDimension(id), id);
            let trust = self.dimensions.last(id).map(|measured| measured.trust);
            if let Some((trust, says)) = trust.and_then(|trust| Some((trust, short(trust)?))) {
                let again = tile("Pick again", icara::Icon::Select, Message::PickAgain(id));
                tiles.insert(0, again);
                if trust.is_doubted() {
                    let keep = tile("Looks right", icara::Icon::Linked, Message::LooksRight(id));
                    tiles.insert(0, keep);
                }
                detail = Some(says.to_owned());
            } else if matches!(written.text, Some(DimensionText::Instead(_))) {
                detail = Some(says::drawing_own_text_short().to_owned());
            }
            let words = self.dimensions.words(id).unwrap_or_default();
            Some((format!("Dimension {words}"), tiles))
        });
        let written_down = written.is_some();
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
                    tile("Edit", view_icon(view), Message::EditView(view.id)),
                    tile("Open", icara::Icon::Part, Message::OpenSource(view.id)),
                    tile("Delete", icara::Icon::Delete, Message::Delete(view.id)),
                ];
                if has_sides {
                    tiles.insert(1, side);
                }
                (view_name(drawing, view).into_owned(), tiles)
            },
        );
        SuggestionBar {
            label,
            detail,
            suggestions,
            selected: selected.is_some() || written_down,
            done: None,
            picks: Vec::new(),
            busy: state.is_some_and(|s| s.drag.is_some()),
        }
    }
}
