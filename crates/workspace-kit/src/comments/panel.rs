//! The Comments panel: the open threads, those whose pin needs a look, and the resolved ones.

use super::pins::Look;
use super::{first_line, threads, Card, CommentMessage, Comments, SharesComments};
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
        let (resolved, open): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|(_, thread)| thread.is_resolved());
        let count = open.len();
        let (look, fine): (Vec<_>, Vec<_>) = open.into_iter().partition(|(_, thread)| {
            matches!(
                self.state(thread),
                PinState::Unsure { .. } | PinState::Gone | PinState::PartGone
            )
        });
        let mut rows = column![container(icara::checkbox(
            "Pins shown",
            !shared.pins_hidden,
            CommentMessage::ShowPins,
        ))
        .padding([4, 4])];
        for (number, thread) in fine {
            rows = rows.push(self.row(number, thread));
        }
        if !look.is_empty() {
            rows = rows.push(
                container(text("Needs a look").size(TEXT_CAPTION).color(WARNING_INK))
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
                text(format!("Resolved ({})", resolved.len())).size(TEXT_SMALL),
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
        let title = if count == 0 {
            "Comments".to_string()
        } else {
            format!("Comments ({count})")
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
            PinState::Unsure { .. } => Some((format!("May be on another {kind}"), WARNING_INK)),
            PinState::Gone => Some((format!("Its {kind} is gone"), WARNING_INK)),
            PinState::PartGone => Some(("Its part is gone".into(), WARNING_INK)),
            PinState::NotShown => Some(("Not shown now".into(), DISABLED_INK)),
            PinState::NotBuilt => Some(("Not built now".into(), DISABLED_INK)),
            PinState::Found { .. } | PinState::Document => None,
        };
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
        .push(note.map(|(note, ink)| text(note).size(TEXT_CAPTION).color(ink)));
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
