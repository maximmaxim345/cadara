//! The Comments panel: the open threads, those whose pin needs a look, and the resolved ones.

use super::pins::Look;
use super::{
    first_line, threads, Card, CommentMessage, Comments, Pinned, SharesComments, ThreadFilter,
};
use crate::words;
use annotations::{PinState, Thread};
use icara::theme::{self, DISABLED_INK, INK, TEXT_CAPTION, TEXT_ROW, TEXT_SMALL, WARNING_INK};
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use workspace::ViewContext;

impl Comments {
    /// The panel, `None` before the first comment.
    pub fn panel<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
    ) -> Option<Element<'a, CommentMessage>> {
        let shared = cx.shared.comments();
        let all: Vec<_> = threads(cx).collect();
        if all.is_empty() {
            return None;
        }
        let me = cx.project.user();
        let others = all.iter().any(|(_, thread)| !thread.has_words_of(me));
        let (resolved, open): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|(_, thread)| thread.is_resolved());
        let total = open.len();
        let listed = |threads: Vec<(usize, &'a Thread)>| -> Vec<_> {
            let threads = threads.into_iter();
            threads.filter(|(_, t)| shared.lists(t, me)).collect()
        };
        let (resolved, open) = (listed(resolved), listed(open));
        let count = open.len();
        let none = open.is_empty() && resolved.is_empty();
        let (look, fine): (Vec<_>, Vec<_>) = open.into_iter().partition(|(_, thread)| {
            matches!(
                self.state(thread),
                PinState::Unsure { .. } | PinState::Gone | PinState::PartGone
            )
        });
        let mut rows = column![container(icara::checkbox(
            words::kit_comments_pins(),
            !shared.pins_hidden,
            CommentMessage::ShowPins,
        ))
        .padding([4, 4])];
        if others {
            rows = rows.push(container(filter(shared.filter)).padding([4, 4]));
        }
        if none {
            let none = text(words::kit_comments_none_mine()).size(TEXT_SMALL);
            rows = rows.push(container(none.color(DISABLED_INK)).padding([4, 4]));
        }
        for (number, thread) in fine {
            rows = rows.push(self.row(number, thread));
        }
        if !look.is_empty() {
            rows = rows.push(
                container(
                    text(words::kit_comments_look())
                        .size(TEXT_CAPTION)
                        .color(WARNING_INK),
                )
                .padding([4, 4]),
            );
            for (number, thread) in look {
                rows = rows.push(self.row(number, thread));
            }
        }
        if !resolved.is_empty() {
            let chevron = if shared.resolved_shown {
                icara::Icon::ChevronDown
            } else {
                icara::Icon::ChevronRight
            };
            let fold = row![
                icara::inline_icon(chevron, 12.0),
                text(words::kit_comments_resolved(resolved.len())).size(TEXT_SMALL),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            rows = rows.push(
                icara::tap_area(container(fold).padding([5, 4]).width(Length::Fill))
                    .on_click(CommentMessage::ToggleResolved)
                    .style(row_style),
            );
            for (number, thread) in resolved.into_iter().filter(|_| shared.resolved_shown) {
                rows = rows.push(self.row(number, thread));
            }
        }
        let title = match (count, total) {
            (0, 0) => words::kit_comments().to_string(),
            _ if count == total => words::kit_comments_count(count),
            _ => words::kit_comments_count_of(count, total),
        };
        Some(
            icara::collapsible_panel(
                title,
                shared.collapsed,
                CommentMessage::TogglePanel,
                None,
                scrollable(rows),
            )
            .style(theme::panel_translucent_style)
            .width(Length::Fill)
            .into(),
        )
    }

    fn row<'a>(&self, number: usize, thread: &Thread) -> Element<'a, CommentMessage> {
        let state = self.state(thread);
        let kind = super::pinned_kind(&thread.pin);
        let note = match state {
            PinState::Unsure { .. } => Some((
                match kind {
                    Pinned::Edge => words::kit_pin_row_unsure_edge(),
                    // A placed part is there or gone, never unsure.
                    Pinned::Face | Pinned::Part => words::kit_pin_row_unsure_face(),
                },
                WARNING_INK,
            )),
            PinState::Gone => Some((
                match kind {
                    Pinned::Face => words::kit_pin_row_gone_face(),
                    Pinned::Edge => words::kit_pin_row_gone_edge(),
                    Pinned::Part => words::kit_pin_row_gone_part(),
                },
                WARNING_INK,
            )),
            PinState::PartGone => Some((words::kit_pin_row_gone_part(), WARNING_INK)),
            PinState::NotShown => Some((words::kit_pin_row_hidden(), DISABLED_INK)),
            PinState::NotBuilt => Some((words::kit_pin_row_not_built(), DISABLED_INK)),
            PinState::Found { .. } | PinState::Document => None,
        };
        let answered = self
            .elsewhere
            .get(&thread.id)
            .and_then(|answers| answers.last())
            .map(|(_, name)| words::kit_comment_elsewhere(name));
        let grey = thread.is_resolved() || matches!(state, PinState::NotShown | PinState::NotBuilt);
        let fill = if grey {
            DISABLED_INK
        } else if note.is_some() {
            WARNING_INK
        } else {
            theme::ACCENT
        };
        let selected = self.card == Some(Card::Thread(thread.id));
        let mark = Look {
            fill,
            faint: false,
            open: false,
        }
        .mark(number.to_string(), None);
        let words = column![icara::ellipsized(
            first_line(thread),
            TEXT_ROW,
            f32::INFINITY
        )]
        .push(note.map(|(note, ink)| text(note).size(TEXT_CAPTION).color(ink)))
        .push(answered.map(|line| icara::ellipsized(line, TEXT_CAPTION, f32::INFINITY)));
        let content = row![mark, words]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill);
        icara::tap_area(
            container(content)
                .padding([icara::density::padding(4.0, 22.0), 4.0])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    text_color: Some(if grey { DISABLED_INK } else { INK }),
                    ..container::Style::default()
                }),
        )
        .on_click(CommentMessage::Open(thread.id))
        .style(move |hovered| {
            if selected {
                fill_style(theme::ACTIVE_FILL)
            } else {
                row_style(hovered)
            }
        })
        .into()
    }
}

/// The `count` of open comments on what `name` says, which a press on it opens. `None` without
/// any.
pub fn count_mark<'a, M: Clone + 'a>(count: usize, name: &str, open: M) -> Option<Element<'a, M>> {
    (count > 0).then(|| {
        icara::tooltip(
            icara::count_button(icara::Icon::Comment, count, Some(open)),
            words::kit_comments_mark(count, name),
        )
    })
}

/// `All` and `Mine`, of which `chosen` is on.
fn filter<'a>(chosen: ThreadFilter) -> Element<'a, CommentMessage> {
    let choice = |label, choice| {
        icara::segment_button(
            label,
            chosen == choice,
            Some(CommentMessage::Filter(choice)),
        )
    };
    row![
        choice(words::kit_comments_all(), ThreadFilter::All),
        icara::tooltip(
            choice(words::kit_comments_mine(), ThreadFilter::Mine),
            words::kit_comments_mine_tip()
        ),
    ]
    .into()
}

fn row_style(hovered: bool) -> container::Style {
    if hovered {
        fill_style(theme::HOVER_FILL)
    } else {
        container::Style::default()
    }
}

fn fill_style(fill: iced::Color) -> container::Style {
    container::Style {
        background: Some(fill.into()),
        border: iced::Border {
            radius: theme::RADIUS_SM.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    }
}
