//! Comments on the part (`docs/specs/comments.md`): what a new one pins to and where the pins
//! sit in the part's finished model.

use crate::{Cx, Message, PartSession, PartWorkspace, ViewCx};
use annotations::{PartPins, Pin, PinState, Siblings, Target};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::{Rollback, Splice};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::comments::{
    CardHelp, CommentMessage, CommentSession, Comments, SharesComments, Waiting,
};

/// Why the part takes no comment while it is edited in place.
const IN_PLACE_TIP: &str = "Open the part in its own tab to comment on it";
/// Why no pick can go to a comment while Section or Measure takes them.
const ANALYSIS_TIP: &str = "Close Section or Measure first";

/// What decides where the pins sit, to look them up again only when it changed.
#[derive(Debug)]
pub struct LookedUp {
    /// The project view the pins were read from.
    view: Weak<project::ProjectView>,
    pins: Vec<(Uuid, Pin)>,
    model: LookedAt,
}

#[derive(Debug)]
struct LookedAt {
    built: Weak<BuiltModel>,
    /// Every step and whether it is suppressed.
    steps: Vec<(Uuid, bool)>,
    rollback: Rollback,
    draft: Option<(Uuid, Splice)>,
    hidden: BTreeSet<modeling_module::body::PartId>,
}

impl PartialEq for LookedAt {
    fn eq(&self, other: &Self) -> bool {
        self.built.ptr_eq(&other.built)
            && self.steps == other.steps
            && self.rollback == other.rollback
            && self.draft == other.draft
            && self.hidden == other.hidden
    }
}

impl SharesComments for PartSession {
    fn comments(&self) -> &CommentSession {
        &self.comments
    }

    fn comments_mut(&mut self) -> &mut CommentSession {
        &mut self.comments
    }
}

/// The face or edge picked last in the view as shown, at the point clicked on it.
fn picked_pin(cx: &ViewCx<'_>) -> Option<Pin> {
    let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
    let view = &state.view;
    let pick = view
        .selected
        .iter()
        .filter(|pick| matches!(pick.kind, SubshapeKind::Face | SubshapeKind::Edge))
        .max_by_key(|pick| view.last_pick.as_ref() == Some(&pick.name))?;
    let at = view
        .clicked
        .as_ref()
        .filter(|(name, _)| *name == pick.name)
        .map_or(pick.fingerprint.centroid, |(_, at)| {
            at.to_array().map(f64::from)
        });
    Some(Pin {
        data: cx.data,
        on: Target::Item {
            instance: None,
            on: Box::new(pick.reference()),
            at,
            numbered: Siblings::default(),
            holes: Siblings::default(),
            copies: Vec::new(),
        },
    })
}

/// What `pin` sits on, like `Face of Extrude 1`.
pub fn named(cx: &ViewCx<'_>, pin: &Pin) -> String {
    let Target::Item { on, .. } = &pin.on else {
        return "Whole document".into();
    };
    let kind = match on.name.kind {
        SubshapeKind::Face => "Face",
        SubshapeKind::Edge => "Edge",
        SubshapeKind::Vertex => "Corner",
    };
    PartWorkspace::step(cx, on.name.step)
        .map_or_else(|| kind.into(), |step| format!("{kind} of {}", step.name))
}

impl PartWorkspace {
    pub(crate) fn update_comments(
        &mut self,
        cx: &mut Cx<'_>,
        message: CommentMessage,
    ) -> iced::Task<Message> {
        match message {
            CommentMessage::Tool => return self.comment_on_selection(cx),
            CommentMessage::LooksRight => {
                self.keep_found_place(cx);
                return iced::Task::none();
            }
            CommentMessage::PickAgain if self.pick_blocker(&cx.read()).is_some() => {
                return iced::Task::none();
            }
            _ => {}
        }
        let waited = self.comments.waiting().is_some();
        let task = self.comments.update(cx, message).map(Message::Comment);
        if !waited && self.comments.waiting().is_some() {
            self.clear_for_comment(cx);
        }
        task
    }

    /// The `Comment` tool: comments on the picked face or edge, else on the next one picked.
    fn comment_on_selection(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if cx.in_place.is_some() || Self::draft(&cx.read()).is_some() {
            return iced::Task::none();
        }
        if self.comments.waiting().is_some() {
            self.comments.stop_waiting();
            return iced::Task::none();
        }
        if self.analysis.armed() {
            let task = self.handle(cx, Message::Select);
            if self.analysis.armed() {
                return task;
            }
        }
        if let Some(pin) = self.pin_of_pick(&cx.read()) {
            return self.comments.start(cx, pin).map(Message::Comment);
        }
        self.comments.wait_for_pick(Waiting::New);
        self.clear_for_comment(cx);
        iced::Task::none()
    }

    /// The pin for the face or edge picked last, measured in the finished model that pins are looked
    /// up in. A pick that model has not or not for sure is kept as shown.
    fn pin_of_pick(&self, cx: &ViewCx<'_>) -> Option<Pin> {
        let pin = picked_pin(cx)?;
        let Some(built) = self.cache.built_ready(cx.view, cx.data) else {
            return Some(pin);
        };
        let pins = PartPins::new(Self::persistent(cx), &built, Self::session(cx).shown());
        match pins.state(&pin) {
            PinState::Found { .. } => pins.accepted(&pin),
            _ => Some(pin),
        }
    }

    /// Leaves nothing selected, so the next pick is the comment's.
    fn clear_for_comment(&mut self, cx: &Cx<'_>) {
        self.release_fields(&cx.read());
        self.rows = crate::row_selection::RowSelection::default();
        self.body_selected = None;
    }

    /// `Looks right`: pins the open thread to what its amber pin found.
    fn keep_found_place(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let Some(built) = self.cache.built_ready(read.view, read.data) else {
            return;
        };
        let accepted = self.comments.open_pin(&read).and_then(|(thread, pin)| {
            let part = Self::persistent(&read);
            let pins = PartPins::new(part, &built, Self::session(&read).shown());
            Some((thread, pins.accepted(pin)?))
        });
        if let Some((thread, pin)) = accepted {
            self.comments.pin_again(cx, thread, pin);
        }
    }

    /// Hands a pick to the comment waiting for it and catches the pins up with the model.
    pub(crate) fn sync_comments(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if cx.in_place.is_some() {
            return iced::Task::none();
        }
        let mut task = iced::Task::none();
        if self.comments.waiting().is_some() {
            if Self::draft(&cx.read()).is_some() || self.analysis.armed() {
                self.comments.stop_waiting();
            } else if let Some(pin) = self.pin_of_pick(&cx.read()) {
                task = self
                    .comments
                    .picked(cx, pin)
                    .map_or_else(iced::Task::none, |task| task.map(Message::Comment));
            }
        }
        self.comments.sync(cx);
        self.look_up_pins(&cx.read());
        self.comments.sync_sight(&cx.read());
        task
    }

    /// Looks the pins up in the finished model once it landed. Until then they stay where the last
    /// one had them.
    fn look_up_pins(&mut self, cx: &ViewCx<'_>) {
        if Comments::pins(cx).next().is_none() {
            return;
        }
        self.comments.set_model_ready(false);
        if self.cache.building(cx.data) {
            return;
        }
        let Some(built) = self.cache.built_ready(cx.view, cx.data) else {
            return;
        };
        // Asking for the model may have started its build.
        if self.cache.building(cx.data) {
            return;
        }
        self.comments.set_model_ready(true);
        let part = Self::persistent(cx);
        let shown = Self::session(cx).shown();
        let model = LookedAt {
            built: Arc::downgrade(&built),
            steps: part.steps().iter().map(|s| (s.id, s.suppressed)).collect(),
            rollback: shown.rollback,
            draft: shown.draft.map(|draft| (draft.step.id, draft.splice)),
            hidden: shown.hidden_parts.clone(),
        };
        let view = Arc::downgrade(cx.view);
        if let Some(last) = self.pins_looked_up.as_mut().filter(|l| l.model == model) {
            // Pins can hold the places of many holes, so they are compared once per project view.
            let same = last.view.ptr_eq(&view)
                || Comments::pins(cx).eq(last.pins.iter().map(|(thread, pin)| (*thread, pin)));
            if same {
                last.view = view;
                return;
            }
        }
        let pins = PartPins::new(part, &built, shown);
        let states: HashMap<Uuid, PinState> = Comments::pins(cx)
            .map(|(thread, pin)| (thread, pins.state(pin)))
            .collect();
        self.comments.found(states);
        self.pins_looked_up = Some(LookedUp {
            view,
            pins: Comments::pins(cx)
                .map(|(thread, pin)| (thread, pin.clone()))
                .collect(),
            model,
        });
    }

    /// The `Comment` tool of the Inspect group, greyed with `blocker` as its tip while it is set.
    pub(crate) fn comment_tool(
        &self,
        cx: &ViewCx<'_>,
        blocker: Option<&'static str>,
    ) -> icara::Tool<Message> {
        let blocker = cx.in_place.map(|_| IN_PLACE_TIP).or(blocker);
        icara::Tool::new(
            icara::Icon::Comment,
            "Comment",
            self.comments.waiting() == Some(Waiting::New),
            blocker
                .is_none()
                .then_some(Message::Comment(CommentMessage::Tool)),
        )
        .tip(blocker)
        .search_names(&["note", "annotation", "remark", "review"])
        .fit(icara::Fit::Partial)
    }

    /// What the bar offers beside a pick while a new comment waits for one.
    pub(crate) fn whole_document_suggestion(&self) -> Option<workspace::Suggestion<Message>> {
        (self.comments.waiting() == Some(Waiting::New)).then(|| workspace::Suggestion {
            label: "Whole document".into(),
            icon: icara::Icon::Part,
            message: Some(Message::Comment(CommentMessage::Whole)),
            reason: None,
        })
    }

    /// Whether the open comment shows as a sheet, which step dialogs, Section and Measure go before.
    pub(crate) fn comment_sheet_shown(&self, cx: &ViewCx<'_>) -> bool {
        self.comments.open()
            && cx.layout.dialog.is_sheet()
            && self.selected_step.is_none()
            && self.export.is_none()
            && Self::draft(cx).is_none()
            && !self.analysis.armed()
    }

    /// Why no pick in the view can go to a comment now.
    fn pick_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        Self::open_step_tip(cx).or_else(|| self.analysis.armed().then_some(ANALYSIS_TIP))
    }

    /// Esc for the comment on screen or the one waiting for a pick, `false` when there is none.
    pub(crate) fn escape_comment(&mut self, cx: &ViewCx<'_>) -> bool {
        let shown = !cx.layout.dialog.is_sheet() || self.comment_sheet_shown(cx);
        (shown || self.comments.waiting().is_some()) && self.comments.escape()
    }

    pub(crate) fn comment_sheet<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        if !self.comment_sheet_shown(cx) {
            return None;
        }
        let help = CardHelp {
            named: &|pin| named(cx, pin),
            no_pick: self.pick_blocker(cx),
        };
        let sheet = self.comments.sheet(cx, help)?;
        Some(workspace::Dialog::measured(
            sheet.map(Message::Comment),
            &self.dialog_key(cx),
            Message::DialogResized,
        ))
    }

    pub(crate) fn comment_card<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let help = CardHelp {
            named: &|pin| named(cx, pin),
            no_pick: self.pick_blocker(cx),
        };
        let card = self.comments.card_layer(cx, help)?;
        Some(card.map(Message::Comment))
    }

    pub(crate) fn comment_pins<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        // A step dialog, a sketch, Measure and Section take clicks in the view.
        let through =
            Self::draft(cx).is_some() || self.analysis.armed() || self.comments.waiting().is_some();
        cx.in_place
            .is_none()
            .then(|| self.comments.pins_layer(cx, through).map(Message::Comment))
    }

    pub(crate) fn comments_panel<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        if cx.in_place.is_some() {
            return None;
        }
        Some(self.comments.panel(cx)?.map(Message::Comment))
    }
}
