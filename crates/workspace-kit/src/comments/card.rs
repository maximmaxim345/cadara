//! The card of a thread: beside its pin, or as a sheet where dialogs are sheets.

use super::{
    thread, Card, CardHelp, CommentMessage, Comments, Pinned, SharesComments, FIELD, UNPOSTED,
};
use crate::words;
use annotations::{Comment, OtherAnswer, Pin, PinState, Target, Thread};
use icara::theme::{DIMMED_INK, INK, TEXT_BODY, TEXT_CAPTION, TEXT_SMALL};
use iced::widget::{column, container, row, scrollable, space, text, Column, Row};
use iced::{Element, Length};
use modeling_workspace::viewport::state::ModelingViewportState;
use texts::common;
use workspace::ViewContext;

const WIDTH: f32 = 290.0;
/// Between a pin and its card.
const GAP: f32 = 12.0;
/// Most height the comments of a floating card take before they scroll.
const THREAD_HEIGHT: f32 = 260.0;

impl Comments {
    /// The open card beside its pin, `None` where it shows as a sheet.
    pub fn card_layer<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        help: CardHelp<'_>,
    ) -> Option<Element<'a, CommentMessage>> {
        if cx.layout.dialog.is_sheet() {
            return None;
        }
        let (title, body) = self.card(cx, help, false)?;
        let head = row![
            title,
            space().width(Length::Fill),
            icara::icon_button(icara::Icon::Close, Some(CommentMessage::Close)),
        ]
        .align_y(iced::Alignment::Center);
        let card = container(column![head, body].spacing(8))
            .padding(10)
            .width(WIDTH)
            .style(icara::theme::panel_style);
        let card = iced::widget::sensor(icara::shield(card))
            .key(self.card_key())
            .on_show(CommentMessage::CardSize)
            .on_resize(CommentMessage::CardSize);
        let at = self.card_spot(cx);
        Some(
            container(card)
                .padding(iced::Padding {
                    top: at.y,
                    left: at.x,
                    ..iced::Padding::ZERO
                })
                .into(),
        )
    }

    /// The open card as a sheet, `None` where it floats.
    #[must_use]
    pub fn sheet<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        help: CardHelp<'_>,
    ) -> Option<icara::Dialog<'a, CommentMessage>> {
        if !cx.layout.dialog.is_sheet() {
            return None;
        }
        let (_, body) = self.card(cx, help, true)?;
        let title = match self.card? {
            Card::New => words::kit_comment_new().to_string(),
            Card::Thread(id) => words::kit_comment_number(thread(cx, id)?.0),
        };
        let dialog = icara::Dialog::new(title, body);
        let post = self.can_post(cx).then_some(CommentMessage::Post);
        Some(if self.deleting.is_some() {
            dialog
                .hint(Some(text(words::kit_comment_delete()).size(TEXT_SMALL)))
                .actions(
                    (common::common_cancel(), Some(CommentMessage::CancelDelete)),
                    (common::common_delete(), Some(CommentMessage::Delete)),
                )
        } else if self.editing.is_some() {
            dialog.actions(
                (common::common_cancel(), Some(CommentMessage::CancelEdit)),
                (words::kit_comment_save(), post),
            )
        } else if cx.read_only.is_some() {
            dialog.footer(icara::lone_footer(icara::pill_button(
                common::common_close(),
                Some(CommentMessage::Close),
            )))
        } else {
            dialog.actions(
                (common::common_close(), Some(CommentMessage::Close)),
                (words::kit_comment_post(), post),
            )
        })
    }

    /// A number that changes with the thread on the card.
    #[must_use]
    pub fn card_key(&self) -> u64 {
        icara::dialog::key_of(&match self.card {
            Some(Card::Thread(id)) => id.as_u128(),
            Some(Card::New) => 1,
            None => 0,
        })
    }

    /// Top left corner of the card: beside its pin inside the free part of the view.
    fn card_spot<S: SharesComments>(&self, cx: &ViewContext<'_, S>) -> iced::Point {
        let bounds = cx.viewport.bounds();
        let free = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(bounds, |s| s.free_rect(bounds));
        let highest = (free.y + free.height - self.card_size.height).max(free.y);
        let rightmost = (free.x + free.width - WIDTH).max(free.x);
        let Some(pin) = self.card_place(cx) else {
            return iced::Point::new(free.x, free.y);
        };
        // The pin draws up and to the right of its point.
        let right = pin.x + 30.0 + GAP;
        let x = if right <= rightmost {
            right
        } else {
            pin.x - GAP - WIDTH
        };
        iced::Point::new(
            x.clamp(free.x, rightmost),
            (pin.y - 40.0).clamp(free.y, highest),
        )
    }

    /// The title and the content of the open card, without the buttons a `sheet` has in its footer.
    fn card<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        help: CardHelp<'_>,
        sheet: bool,
    ) -> Option<(Element<'a, CommentMessage>, Element<'a, CommentMessage>)> {
        let title = |label: String| -> Element<'a, CommentMessage> {
            text(label)
                .size(TEXT_BODY)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::DEFAULT
                })
                .into()
        };
        let named = help.named;
        match self.card? {
            Card::New => {
                let pin = cx.shared.comments().places.get(&cx.data)?;
                let mut body = column![]
                    .push(sheet.then(|| text(named(pin)).size(TEXT_SMALL).color(DIMMED_INK)))
                    .push(self.look_up_line(cx, self.pin_state(UNPOSTED, pin), pin, None))
                    .push(self.text_field(cx, words::kit_comment_write())?)
                    .spacing(8);
                if !sheet {
                    body = body.push(self.post_row(
                        cx,
                        words::kit_comment_post(),
                        CommentMessage::Close,
                    ));
                }
                Some((title(named(pin)), body.into()))
            }
            Card::Thread(id) => {
                let (number, thread) = thread(cx, id)?;
                Some((
                    title(format!("{number}  {}", named(&thread.pin))),
                    self.thread_body(cx, thread, help, sheet)?,
                ))
            }
        }
    }

    fn thread_body<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        thread: &'a Thread,
        help: CardHelp<'_>,
        sheet: bool,
    ) -> Option<Element<'a, CommentMessage>> {
        let mut written = column![].spacing(10);
        let first = thread.comments.iter().find(|c| !c.deleted);
        for comment in &thread.comments {
            let pinned = !matches!(thread.pin.on, Target::Whole)
                && first.is_some_and(|c| c.id == comment.id);
            written = written.push(self.comment(cx, comment, pinned, help, sheet)?);
            written = self.answered_after(cx, thread, comment, written);
        }
        let written: Element<'_, _> = if sheet {
            written.into()
        } else {
            let written = container(written).padding(iced::Padding {
                right: 10.0,
                ..iced::Padding::ZERO
            });
            container(scrollable(written).id(super::WRITTEN))
                .max_height(THREAD_HEIGHT)
                .into()
        };
        let mut body = column![]
            .spacing(8)
            .push(sheet.then(|| {
                let named = (help.named)(&thread.pin);
                text(named).size(TEXT_SMALL).color(DIMMED_INK)
            }))
            .push(self.look_up_line(cx, self.state(thread), &thread.pin, Some(help)))
            .push(written);
        if self.deleting.is_some() {
            return Some(body.push((!sheet).then(delete_question)).into());
        }
        if self.editing.is_some() {
            return Some(body.into());
        }
        let look = self
            .place(thread)
            .map(|_| icara::link_button(words::kit_comment_look(), Some(CommentMessage::LookAt)));
        if let Some(why) = cx.read_only {
            let only = text(why.text.as_ref()).size(TEXT_SMALL).color(DIMMED_INK);
            return Some(body.push(look).push(only).into());
        }
        let settle = if thread.is_resolved() {
            icara::pill_button(words::kit_comment_reopen(), Some(CommentMessage::Reopen))
        } else {
            let label = if self.can_post(cx) {
                words::kit_comment_post_resolve()
            } else {
                words::kit_comment_resolve()
            };
            icara::pill_button(label, Some(CommentMessage::Resolve))
        };
        let settle = row![settle]
            .push(look)
            .spacing(6)
            .align_y(iced::Alignment::Center);
        let field = self.text_field(cx, words::kit_comment_answer())?;
        // The sheet shows its inputs down to the field at first, so its buttons go before it.
        body = if sheet {
            body.push(settle).push(field)
        } else {
            body.push(field).push(
                settle
                    .push(space().width(Length::Fill))
                    .push(self.post_button(cx, words::kit_comment_post())),
            )
        };
        Some(body.into())
    }

    /// Adds the answers that follow `comment` on other branches to `written`, to read only. A line
    /// before them names their branch, with the way there.
    fn answered_after<'a, S>(
        &'a self,
        cx: &ViewContext<'a, S>,
        thread: &Thread,
        comment: &Comment,
        mut written: Column<'a, CommentMessage>,
    ) -> Column<'a, CommentMessage> {
        let answers = self.elsewhere.get(&thread.id).into_iter().flatten();
        let mut on = None;
        for (
            OtherAnswer {
                branch, comment, ..
            },
            name,
        ) in answers.filter(|(answer, _)| answer.after == comment.id)
        {
            if on != Some(*branch) {
                on = Some(*branch);
                let line = icara::StatusLine::info(words::kit_comment_elsewhere(name)).action(
                    words::kit_comment_elsewhere_open(),
                    Some(CommentMessage::OpenBranch(*branch)),
                );
                written = written.push(icara::status_block([line]));
            }
            let head = self.signed(cx, comment);
            written = written.push(column![head, said(comment)].spacing(2));
        }
        written
    }

    /// Who wrote `comment` and when.
    fn signed<'a, S>(
        &'a self,
        cx: &ViewContext<'a, S>,
        comment: &Comment,
    ) -> Row<'a, CommentMessage> {
        let when =
            crate::local_time::Local::of_millis(comment.at).when(crate::local_time::Local::now());
        let when = if comment.edited {
            words::kit_comment_edited(&when)
        } else {
            when
        };
        row![
            text(self.name(comment.by, cx.project.user()))
                .size(TEXT_SMALL)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::DEFAULT
                }),
            text(when).size(TEXT_CAPTION).color(DIMMED_INK),
            space().width(Length::Fill),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
    }

    /// What is wrong with where `pin` sits, with what helps on the card of a thread, `None` on that
    /// of a new comment.
    fn look_up_line<'a, S>(
        &self,
        cx: &ViewContext<'a, S>,
        state: PinState,
        pin: &Pin,
        help: Option<CardHelp<'_>>,
    ) -> Option<Element<'a, CommentMessage>> {
        let kind = super::pinned_kind(pin);
        let line = |message: &'static str, found| {
            let line = icara::StatusLine::warning(message);
            let Some(help) = help.filter(|_| cx.read_only.is_none()) else {
                return line;
            };
            let building = (!self.model_ready).then_some(words::kit_pin_building());
            let line = match (found, building) {
                (false, _) => line,
                (true, None) => {
                    line.action(words::kit_pin_right(), Some(CommentMessage::LooksRight))
                }
                (true, Some(tip)) => line.greyed_action(words::kit_pin_right(), tip),
            };
            match help.no_pick {
                None => line.action(words::kit_pin_again(), Some(CommentMessage::PickAgain)),
                Some(tip) => line.greyed_action(words::kit_pin_again(), tip),
            }
        };
        let line = match state {
            PinState::Found { .. } | PinState::Document => return None,
            PinState::Unsure { .. } => line(
                match kind {
                    Pinned::Edge => words::kit_pin_unsure_edge(),
                    // A placed part is there or gone, never unsure.
                    Pinned::Face | Pinned::Part => words::kit_pin_unsure_face(),
                },
                true,
            ),
            PinState::Gone => line(
                match kind {
                    Pinned::Face => words::kit_pin_gone_face(),
                    Pinned::Edge => words::kit_pin_gone_edge(),
                    Pinned::Part => words::kit_pin_gone_part(),
                },
                false,
            ),
            PinState::PartGone => line(words::kit_pin_gone_part(), false),
            PinState::NotShown => icara::StatusLine::info(match kind {
                Pinned::Face => words::kit_pin_hidden_face(),
                Pinned::Edge => words::kit_pin_hidden_edge(),
                Pinned::Part => words::kit_pin_hidden_part(),
            }),
            PinState::NotBuilt if !self.model_ready => {
                icara::StatusLine::info(words::kit_pin_building())
            }
            PinState::NotBuilt => icara::StatusLine::info(match kind {
                Pinned::Face => words::kit_pin_failed_face(),
                Pinned::Edge => words::kit_pin_failed_edge(),
                Pinned::Part => words::kit_pin_failed_part(),
            }),
        };
        Some(icara::status_block([line]))
    }

    fn comment<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        comment: &'a Comment,
        pinned: bool,
        help: CardHelp<'_>,
        sheet: bool,
    ) -> Option<Element<'a, CommentMessage>> {
        if comment.deleted {
            return Some(
                text(words::kit_comment_deleted())
                    .size(TEXT_SMALL)
                    .color(DIMMED_INK)
                    .into(),
            );
        }
        let mine = comment.by == cx.project.user();
        let writes = cx.read_only.is_none();
        let more = (writes && self.editing.is_none() && (mine || pinned))
            .then(|| icara::link_button("...", Some(CommentMessage::Menu(comment.id))));
        let mut shown = column![self.signed(cx, comment).push(more)].spacing(2);
        if self.menu == Some(comment.id) {
            let mut choices = row![].spacing(4);
            if mine {
                choices = choices
                    .push(icara::pill_button(
                        words::kit_comment_edit(),
                        Some(CommentMessage::Edit(comment.id)),
                    ))
                    .push(icara::pill_button(
                        common::common_delete(),
                        Some(CommentMessage::AskDelete(comment.id)),
                    ));
            }
            if pinned {
                let again = help.no_pick.is_none().then_some(CommentMessage::PickAgain);
                let button = icara::pill_button(words::kit_pin_again(), again);
                choices = choices.push(match help.no_pick {
                    Some(tip) => icara::tooltip(button, tip),
                    None => button.into(),
                });
            }
            shown = shown.push(choices);
        }
        if self.editing == Some(comment.id) {
            return Some(
                shown
                    .push(self.text_field(cx, words::kit_comment_write())?)
                    .push((!sheet).then(|| {
                        self.post_row(cx, words::kit_comment_save(), CommentMessage::CancelEdit)
                    }))
                    .spacing(6)
                    .into(),
            );
        }
        Some(shown.push(said(comment)).into())
    }

    fn text_field<'a, S: SharesComments>(
        &self,
        cx: &ViewContext<'a, S>,
        placeholder: &'a str,
    ) -> Option<Element<'a, CommentMessage>> {
        let content = cx.shared.comments().texts.get(&(cx.data, self.field()?))?;
        Some(
            icara::text_area(FIELD, placeholder, content, CommentMessage::Write)
                .on_submit(Some(CommentMessage::Post))
                .into(),
        )
    }

    fn post_button<'a, S: SharesComments>(
        &self,
        cx: &ViewContext<'a, S>,
        label: &'a str,
    ) -> Element<'a, CommentMessage> {
        icara::pill_button(label, self.can_post(cx).then_some(CommentMessage::Post)).into()
    }

    pub(super) fn can_post<S: SharesComments>(&self, cx: &ViewContext<'_, S>) -> bool {
        self.field()
            .and_then(|field| cx.shared.comments().texts.get(&(cx.data, field)))
            .is_some_and(|text| !text.is_blank())
    }

    fn post_row<'a, S: SharesComments>(
        &self,
        cx: &ViewContext<'a, S>,
        label: &'a str,
        cancel: CommentMessage,
    ) -> Element<'a, CommentMessage> {
        row![
            space().width(Length::Fill),
            icara::link_button(common::common_cancel(), Some(cancel)),
            self.post_button(cx, label),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .into()
    }
}

/// The text of `comment`.
fn said(comment: &Comment) -> iced::widget::Text<'_> {
    text(&comment.text)
        .size(TEXT_BODY)
        .color(INK)
        .wrapping(text::Wrapping::WordOrGlyph)
}

fn delete_question<'a>() -> Element<'a, CommentMessage> {
    column![
        text(words::kit_comment_delete()).size(TEXT_SMALL),
        row![
            space().width(Length::Fill),
            icara::link_button(common::common_cancel(), Some(CommentMessage::CancelDelete)),
            icara::alert_pill_button(common::common_delete(), Some(CommentMessage::Delete)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(6)
    .into()
}
