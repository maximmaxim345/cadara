//! Debug driver messages and dumps of comments, shared by every workspace that shows them.

use super::pins::on_screen;
use super::{
    first_line, thread, threads, Card, CommentMessage, Comments, SharesComments, ThreadFilter,
};
use annotations::Pin;
use icara::text_area::TextAreaChange;
use iced::widget::text_editor::{Action, Edit};
use uuid::Uuid;
use workspace::ViewContext;

impl Comments {
    /// The message the debug driver message `name` stands for, `None` for names of others.
    #[must_use]
    pub fn debug_message<S>(
        &self,
        cx: &ViewContext<'_, S>,
        name: &str,
        arg: &str,
    ) -> Option<CommentMessage> {
        let numbered = || {
            let number: usize = arg.parse().ok()?;
            Some(threads(cx).find(|(n, _)| *n == number)?.1.id)
        };
        // The branch of the newest answer to the open thread that this one lacks.
        let answered = || {
            let Some(Card::Thread(open)) = self.card else {
                return None;
            };
            let (answer, _) = self.elsewhere.get(&open)?.last()?;
            Some(answer.branch)
        };
        // A comment of the open thread by its place in it, from 1.
        let written = || -> Option<Uuid> {
            let Some(Card::Thread(open)) = self.card else {
                return None;
            };
            let at: usize = arg.parse().ok()?;
            Some(thread(cx, open)?.1.comments.get(at.checked_sub(1)?)?.id)
        };
        Some(match name {
            "comment" => CommentMessage::Tool,
            "commentwhole" => CommentMessage::Whole,
            "commenttext" => CommentMessage::Write(TextAreaChange::Action(Action::Edit(
                Edit::Paste(std::sync::Arc::new(arg.replace("\\n", "\n"))),
            ))),
            "commentpost" => CommentMessage::Post,
            "commentopen" => CommentMessage::Open(numbered()?),
            "commentclose" => CommentMessage::Close,
            "commentresolve" => CommentMessage::Resolve,
            "commentreopen" => CommentMessage::Reopen,
            "commentaccept" => CommentMessage::LooksRight,
            "commentrepick" => CommentMessage::PickAgain,
            "commentlook" => CommentMessage::LookAt,
            "commentbranch" => CommentMessage::OpenBranch(answered()?),
            "commentmenu" => CommentMessage::Menu(written()?),
            "commentedit" => CommentMessage::Edit(written()?),
            "commentdelete" => CommentMessage::AskDelete(written()?),
            "commentdeletenow" => CommentMessage::Delete,
            "commentpins" => CommentMessage::ShowPins(arg != "off"),
            "commentmine" => CommentMessage::Filter(if arg == "off" {
                ThreadFilter::All
            } else {
                ThreadFilter::Mine
            }),
            "commentpanel" => CommentMessage::TogglePanel,
            "commentresolved" => CommentMessage::ToggleResolved,
            _ => return None,
        })
    }

    /// The card, what waits for a pick and each thread with where its pin shows.
    pub fn debug_dump<S: SharesComments>(
        &self,
        cx: &ViewContext<'_, S>,
        named: impl Fn(&Pin) -> String,
    ) -> Vec<String> {
        let shared = cx.shared.comments();
        let card = match self.card {
            Some(Card::Thread(id)) => thread(cx, id).map(|(number, _)| number.to_string()),
            Some(Card::New) => Some("new".into()),
            None => None,
        };
        let text = self
            .field()
            .and_then(|field| shared.texts.get(&(cx.data, field)))
            .map(icara::TextAreaContent::text);
        let mut lines = vec![format!(
            "debug dump comments: threads={} card={card:?} waiting={:?} pins={} mine={} text={text:?}",
            threads(cx).count(),
            self.waiting,
            !shared.pins_hidden,
            shared.filter == ThreadFilter::Mine,
        )];
        for (number, thread) in threads(cx) {
            let at = self.place(thread).and_then(|at| on_screen(cx, at));
            lines.push(format!(
                "debug dump comment {number}: {:?} state={:?} screen={:?} behind={} resolved={} \
                 comments={} first={:?}",
                named(&thread.pin),
                self.state(thread),
                at.map(|at| (at.x.round(), at.y.round())),
                self.sight.hides(thread.id),
                thread.is_resolved(),
                thread.comments.len(),
                first_line(thread),
            ));
        }
        lines
    }
}
