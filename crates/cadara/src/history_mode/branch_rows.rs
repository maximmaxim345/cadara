//! The branches in the timeline of History: the row under the line that picks, starts and
//! switches to one, the names beside the rows of all of them, and what shows where a branch
//! lacks the document (`docs/specs/branches.md` sections 2 and 3).

use super::{
    span, timeline, words, HistoryMessage, HistoryMode, ReviewMessage, Row, LEGEND_NAME, PAD,
    TOP_GAP,
};
use crate::branch_dialog::DialogMessage;
use crate::layout::{Page, SizeClass};
use crate::tabs::ShellMenu;
use crate::{App, Message};
use icara::theme::{ACCENT_INK, CANVAS, DIMMED_INK, INK, TEXT_BODY, TEXT_LARGE, TEXT_SMALL};
use iced::advanced::widget::{operation, Operation};
use iced::widget::{column, container, row, scrollable, space, text};
use iced::Length::Fill;

/// Gap between the line and the buttons under it.
const BUTTONS_GAP: f32 = 4.0;
/// Height of a button without touch density.
pub const BUTTON: f32 = 28.0;
/// Gap between the buttons.
const BETWEEN: f32 = 6.0;
/// Room a button's label leaves at its sides, its outline included.
const BUTTON_SIDES: f32 = 22.0;
/// Room the chevron of the branch menu takes beside its label.
const CHEVRON: f32 = 14.0;
/// Height of the line that says the project stays on its branch.
const PREVIEW: f32 = 18.0;
/// Names the scrolled rows of the branches.
pub const ROWS_ID: &str = "branch-rows";
/// Least room of a branch's name in the button of the menu.
const LEAST_NAME: f32 = 24.0;
/// What of the timeline depends on the branches it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shape {
    /// The rows of branches.
    pub rows: usize,
    /// Another branch than the open one shows, which a line says.
    pub preview: bool,
}

impl Shape {
    pub fn of(history: &HistoryMode) -> Self {
        Self {
            // As many as there will be once their changes are read.
            rows: history.rows.len().max(history.branches.len()),
            preview: history.preview().is_some(),
        }
    }

    /// The rows in view, the others behind a scroll.
    fn in_view(self, page: Page) -> usize {
        let most = match (page.class, page.landscape) {
            (SizeClass::Phone, true) => 2,
            (SizeClass::Phone, false) => 3,
            _ => 4,
        };
        self.rows.clamp(1, most)
    }

    pub fn scrolls(self, page: Page) -> bool {
        self.rows > self.in_view(page)
    }

    /// Height of the line or the rows in view.
    pub fn line_height(self, page: Page) -> f32 {
        timeline::height(self.in_view(page), !super::sideways(page))
    }

    /// Height of the line that names the branch the project is on. Phone held sideways has no
    /// height to spare and says it after the date.
    pub fn preview_height(self, page: Page) -> f32 {
        if self.preview && !super::sideways(page) {
            PREVIEW
        } else {
            0.0
        }
    }

    /// Width of the names of the rows, none for one line.
    pub const fn names_width(self, page: Page) -> f32 {
        match (self.rows > 1, page.class) {
            (false, _) => 0.0,
            (true, SizeClass::Phone) => 80.0,
            (true, _) => 110.0,
        }
    }
}

/// Height of the row of buttons with the gap above it, none on Phone held sideways, which has
/// them in the top row.
pub fn buttons_height(page: Page) -> f32 {
    if super::sideways(page) {
        0.0
    } else {
        icara::density::height(BUTTON) + BUTTONS_GAP
    }
}

/// Says that the project stays on its branch while another one shows.
pub fn preview_text(history: &HistoryMode) -> Option<String> {
    history.preview()?;
    let open = history.branch_name(history.open);
    Some(words::history_preview(open))
}

/// [`preview_text`] under what the selected change did.
pub fn preview_line<'a>(page: Page, history: &HistoryMode) -> Option<iced::Element<'a, Message>> {
    let line = preview_text(history).filter(|_| !super::sideways(page))?;
    let line = icara::ellipsized(line, TEXT_SMALL, 2.0f32.mul_add(-PAD, span(page).1));
    Some(container(line).height(PREVIEW).into())
}

/// The name of each branch beside its row, whose first runs `line_y` down.
pub fn names<'a>(history: &'a HistoryMode, width: f32, line_y: f32) -> iced::Element<'a, Message> {
    let picked = history.row().branch;
    let name = |row: &'a Row| {
        let ink = if row.branch == history.open {
            ACCENT_INK
        } else if row.branch == picked {
            INK
        } else {
            DIMMED_INK
        };
        let short = history.short_name(row.branch, width - PAD);
        let cut = short != row.name;
        let name = icara::ellipsized(short, TEXT_BODY, width - PAD);
        let name = container(name)
            .center_y(timeline::ROW)
            .width(width)
            .style(move |_theme| container::Style {
                text_color: Some(ink),
                ..container::Style::default()
            });
        let name = icara::tap_area(name)
            .on_press(Message::History(HistoryMessage::Branch(row.branch)))
            .interaction(iced::mouse::Interaction::Pointer);
        if cut {
            icara::tooltip(name, row.name.as_str())
        } else {
            name.into()
        }
    };
    column(history.rows.iter().map(name))
        .padding(iced::Padding::ZERO.top(line_y - timeline::ROW / 2.0))
        .into()
}

/// The `rows` of the branches under a scroll.
pub fn scrolled(rows: iced::Element<'_, Message>) -> iced::Element<'_, Message> {
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4);
    scrollable(rows)
        .id(ROWS_ID)
        .direction(scrollable::Direction::Vertical(bar))
        .into()
}

/// Scrolls the rows of the branches, `in_view` at a time, just enough to show `row`.
#[allow(clippy::cast_precision_loss, reason = "row counts are small")]
fn reveal(row: usize, in_view: usize) -> impl Operation<Message> {
    /// The least and most offset that show the row.
    struct Reveal(f32, f32);

    impl Operation<Message> for Reveal {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&iced::widget::Id>,
            _bounds: iced::Rectangle,
            _content: iced::Rectangle,
            translation: iced::Vector,
            state: &mut dyn operation::Scrollable,
        ) {
            if id != Some(&iced::widget::Id::new(ROWS_ID)) {
                return;
            }
            let y = translation.y.clamp(self.0, self.1);
            if (y - translation.y).abs() > 0.5 {
                state.scroll_to(operation::scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                });
            }
        }
    }

    let most = row as f32 * timeline::ROW;
    let least = ((in_view - 1) as f32).mul_add(-timeline::ROW, most);
    Reveal(least, most)
}

/// The width a button labeled `label` takes with the gap after it.
fn button_width(label: &str) -> f32 {
    icara::text_width(label, TEXT_BODY) + BUTTON_SIDES + BETWEEN
}

/// The buttons under the timeline and their full width. On desktop Revert comes first for
/// an assistant batch. Shorten the branch name to fit the menu, switch and start buttons in
/// the remaining `room`. The row scrolls sideways when it still needs more space.
pub fn branch_buttons<'a>(
    history: &'a HistoryMode,
    room: f32,
) -> (iced::Element<'a, Message>, f32) {
    let mut used = 0.0;
    let mut buttons: Vec<iced::Element<'a, Message>> = Vec::new();
    let mut push = |button: iced::Element<'a, Message>, label: &str, more: f32| {
        used += button_width(label) + more;
        buttons.push(button);
    };
    #[cfg(not(target_arch = "wasm32"))]
    let room = history.assistant_change().map_or(room, |key| {
        let label = crate::assistants::words::assistants_revert();
        let revert = Some(Message::History(HistoryMessage::Revert(key)));
        push(icara::pill_button(label, revert).into(), label, 0.0);
        room - button_width(label)
    });
    let start_label = words::history_start();
    if history.branches.len() > 1 {
        // Shorten the menu first so the switch button can name its destination.
        let available = room - button_width(start_label) - BUTTON_SIDES - CHEVRON;
        let switch = history.preview().map(|row| {
            let least = history.least_name(row.branch, 40.0);
            let width = available - LEAST_NAME - button_width(&words::history_switch_to(""));
            let name = history.short_name(row.branch, width.clamp(least, LEGEND_NAME));
            (row.branch, words::history_switch_to(name))
        });
        let taken = switch
            .as_ref()
            .map_or(0.0, |(_, label)| button_width(label));
        let shown = history.row().branch;
        let least = history.least_name(shown, LEAST_NAME);
        let most = (available - taken).clamp(least, LEGEND_NAME);
        let name = history.short_name(shown, most);
        let menu = if history.waits() {
            icara::pill_menu_button(name.clone(), None).into()
        } else {
            icara::anchored(
                icara::pill_menu_button(name.clone(), Some(Message::CloseMenu)),
                |at| Message::OpenMenu(ShellMenu::Branches, at),
            )
            .into()
        };
        push(menu, &name, CHEVRON);
        if let Some((branch, label)) = switch {
            let switch = Message::BranchDialog(DialogMessage::Switch(branch));
            push(
                icara::pill_button(label.clone(), Some(switch)).into(),
                &label,
                0.0,
            );
        }
    }
    let start = icara::pill_button(start_label, Some(Message::BranchDialog(DialogMessage::New)));
    push(start.into(), start_label, 0.0);
    if let Some(row) = history.preview() {
        let most = LEGEND_NAME * 2.0;
        let left = most - icara::text_width(&words::history_review(""), TEXT_BODY);
        let label = words::history_review(history.short_name(history.open, left));
        let review_label = icara::cut_to_width(&label, TEXT_BODY, most);
        let review = Message::Review(ReviewMessage::Open(row.branch));
        let review = history.merge_blocked().map_or_else(
            || icara::pill_button(review_label.clone(), Some(review)).into(),
            |why| icara::tooltip(icara::pill_button(review_label.clone(), None), why),
        );
        push(review, &review_label, 0.0);
    }
    if history.left > 0 {
        let label = words::history_left(history.left);
        let open = Some(Message::Review(ReviewMessage::OpenLeft));
        push(icara::pill_button(label.clone(), open).into(), &label, 0.0);
    }
    let buttons = iced::widget::Row::with_children(buttons)
        .spacing(BETWEEN)
        .align_y(iced::Alignment::Center);
    (icara::side_scroll::side_scroll(buttons), used)
}

impl HistoryMode {
    /// Includes a deleted parent when starting a branch from one of its changes.
    pub(super) fn branch_name(&self, branch: project::BranchId) -> &str {
        self.list
            .name(branch)
            .unwrap_or_else(|| words::history_deleted())
    }

    /// The name of `branch` in about `width`. One that begins with its author, as those of an
    /// assistant do, loses that first, since its last words tell the ideas apart.
    pub(super) fn short_name(&self, branch: project::BranchId, width: f32) -> String {
        let name = self.branch_name(branch);
        if icara::text_width(name, TEXT_BODY) <= width {
            return name.to_owned();
        }
        let idea = self.idea(branch);
        icara::cut_to_width(idea.as_deref().unwrap_or(name), TEXT_BODY, width)
    }

    /// The name of `branch` without the author it begins with, none when it has no such name.
    fn idea(&self, branch: project::BranchId) -> Option<String> {
        let listed = self.branches.iter().find(|b| b.id == branch)?;
        let author = listed.author_name.as_deref()?;
        let name = self.branch_name(branch).strip_prefix(author)?;
        Some(format!("\u{2026}{}", name.strip_prefix(": ")?))
    }

    /// The least width of the name of `branch` on a button, `least` for all but an idea, which
    /// is readable even where the buttons then need a scroll.
    fn least_name(&self, branch: project::BranchId, least: f32) -> f32 {
        self.idea(branch).map_or(least, |idea| {
            icara::text_width(&idea, TEXT_BODY)
                .ceil()
                .clamp(least, LEGEND_NAME)
        })
    }

    /// The selected point as a new branch of `project` starts from it. A present is that of the
    /// project, also while the timeline lacks its newest changes.
    pub(crate) fn fork_point(&self, project: &project::Project) -> crate::branch_switch::ForkPoint {
        let point = &self.points[self.selected];
        let present = self.selected == self.present();
        let newest = || project.log().iter().map(project::LogEntry::key).max();
        crate::branch_switch::ForkPoint {
            from: point.branch,
            key: present.then(newest).flatten().unwrap_or(point.key),
        }
    }

    /// The name of the branch a new one starts from and the date of its start, none at a present.
    pub(crate) fn fork_start(&self) -> (String, Option<String>) {
        let present = self.selected == self.present();
        let when = (!present).then(|| self.when(self.selected));
        let from = self.points[self.selected].branch;
        (self.branch_name(from).to_owned(), when)
    }

    /// The branches of the project.
    pub(crate) fn branches(&self) -> &[project::Branch] {
        &self.branches
    }

    /// The branch the project has open.
    pub(crate) const fn open_branch(&self) -> project::BranchId {
        self.open
    }
}

impl App {
    /// The buttons under the line and the legend at their right, `None` where the top row holds
    /// the buttons.
    pub(super) fn bottom_row<'a>(
        &self,
        page: Page,
        history: &'a HistoryMode,
    ) -> Option<iced::Element<'a, Message>> {
        if super::sideways(page) {
            return None;
        }
        let room = 2.0f32.mul_add(-PAD, span(page).1);
        let (buttons, used) = branch_buttons(history, room);
        let legend = (page.class != SizeClass::Phone)
            .then(|| self.legend(history, room - used - TOP_GAP))
            .flatten();
        let row = container(
            row![container(buttons).width(Fill)]
                .push(legend)
                .spacing(TOP_GAP)
                .align_y(iced::Alignment::Center),
        )
        .padding(iced::Padding::ZERO.top(BUTTONS_GAP))
        .height(buttons_height(page));
        Some(row.into())
    }

    /// The marks named: a black dot with the document's name, a grey one "Used parts", then
    /// where a branch starts and a merge. `None` where they take more than `room`.
    fn legend<'a>(&self, history: &HistoryMode, room: f32) -> Option<iced::Element<'a, Message>> {
        const GAP: f32 = 4.0;
        const BETWEEN: f32 = 16.0;
        let shows = |wanted: fn(&timeline::Kind) -> bool| {
            history.points.iter().any(|point| wanted(&point.kind))
        };
        let name = icara::cut_to_width(&self.document_name(), TEXT_SMALL, LEGEND_NAME);
        let entries = [
            (true, "●", name, INK),
            (
                shows(|kind| *kind == timeline::Kind::Used),
                "○",
                words::history_used().into(),
                DIMMED_INK,
            ),
            (
                shows(|kind| *kind == timeline::Kind::Fork),
                "◆",
                words::history_origin().into(),
                INK,
            ),
            (
                shows(|kind| matches!(kind, timeline::Kind::Merge { .. })),
                "■",
                words::history_merge().into(),
                INK,
            ),
        ];
        let mut width = 0.0;
        let mut legend = row![].spacing(BETWEEN);
        for (_, glyph, label, color) in entries.into_iter().filter(|(shown, ..)| *shown) {
            width += [glyph, &label]
                .map(|part| icara::text_width(part, TEXT_SMALL))
                .iter()
                .sum::<f32>()
                + GAP
                + BETWEEN;
            legend = legend.push(
                row![
                    text(glyph).size(TEXT_SMALL).color(color),
                    text(label).size(TEXT_SMALL).color(DIMMED_INK),
                ]
                .spacing(GAP),
            );
        }
        (width - BETWEEN <= room && !history.waits()).then(|| legend.into())
    }

    /// The entries of the branch menu: every branch, and below them what the picked one offers.
    pub(crate) fn branch_menu_items(&self) -> Option<[Vec<icara::MenuItem<Message>>; 2]> {
        let history = self.shown_history()?;
        let pick = |message| Some(Message::MenuPick(Box::new(message)));
        let picked = history.row();
        let listed: Vec<_> = history
            .branches
            .iter()
            .map(|branch| {
                // A project may hold any text for one.
                let author = branch.author_name.clone();
                let author = author.and_then(|name| session::Name::try_from(name).ok());
                let made = author.map(|name| words::history_author(name.as_str()));
                let open = (branch.id == history.open).then(|| words::history_current().to_owned());
                let detail: Vec<_> = open.into_iter().chain(made).collect();
                let item = icara::menu_item(
                    branch.name.clone(),
                    pick(Message::History(HistoryMessage::Branch(branch.id))),
                );
                if detail.is_empty() {
                    item
                } else {
                    item.detail(detail.join(" · "))
                }
            })
            .collect();
        let rename = icara::menu_item(
            words::history_rename(&picked.name),
            pick(Message::BranchDialog(DialogMessage::Rename(picked.branch))),
        );
        let delete = words::history_delete(&picked.name);
        let delete = if picked.branch == history.open {
            icara::menu_item(delete, None).detail(words::history_switch_first())
        } else {
            icara::menu_item(
                delete,
                pick(Message::BranchDialog(DialogMessage::Delete(picked.branch))),
            )
        };
        let merge = history.preview().map(|row| {
            let label = words::history_merge_into(&row.name, history.branch_name(history.open));
            match history.merge_blocked() {
                None => {
                    let open = ReviewMessage::Open(row.branch);
                    icara::menu_item(label, pick(Message::Review(open)))
                }
                Some(why) => icara::menu_item(label, None).detail(why),
            }
        });
        let picked = std::iter::once(icara::menu_separator())
            .chain(merge)
            .chain([rename, delete]);
        Some([listed, picked.collect()])
    }

    /// Scrolls the rows of the branches to that of the selected point once it is on another.
    pub(crate) fn reveal_branch_row(&mut self) -> iced::Task<Message> {
        let page = self.page();
        let scrolls = page.timeline() && page.branches.scrolls(page);
        let shown = self.shown_history().filter(|_| scrolls).map(|history| {
            let row = history.points[history.selected].row;
            // A dialog on Phone takes the place of the rows, which come back at their first.
            let covered = self.branch_dialog.is_some();
            super::ShownRow {
                data: self.tab().map(|tab| tab.data),
                rows: history.rows.len(),
                covered,
                selected: row,
                in_view: page.branches.in_view(page),
            }
        });
        if shown == self.shown_row {
            return iced::Task::none();
        }
        self.shown_row = shown;
        shown.map_or_else(iced::Task::none, |shown| {
            iced::advanced::widget::operate(reveal(shown.selected, shown.in_view))
        })
    }

    /// Whether the tab on screen shows a point of History at which its document doesn't exist.
    pub(crate) fn view_absent(&self) -> bool {
        self.shown_history().is_some_and(HistoryMode::absent)
    }

    /// Why the view of the tab on screen is empty, `None` where it shows its document.
    pub(crate) fn absent_text(&self) -> Option<String> {
        let history = self.shown_history().filter(|history| history.absent())?;
        if let Some(review) = history.shown_review() {
            return Some(review.absent_text());
        }
        Some(words::history_absent(
            self.document_name(),
            &history.row().name,
        ))
    }

    /// The empty view of a point at which the document doesn't exist.
    pub(crate) fn absent_layer(&self) -> Option<iced::Element<'_, Message>> {
        let page = self.page();
        let line = text(self.absent_text()?)
            .size(TEXT_LARGE)
            .color(DIMMED_INK)
            .center();
        let free = container(line).center(Fill).padding(PAD);
        let below = if page.timeline() {
            super::height(page)
        } else {
            0.0
        };
        let cover = column![free, space().height(below)];
        Some(icara::shield(
            container(cover)
                .width(Fill)
                .height(Fill)
                .style(|_theme| CANVAS.into()),
        ))
    }
}
