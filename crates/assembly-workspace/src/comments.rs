//! Comments on the assembly (`docs/specs/comments.md`): what a new one pins to and where the pins
//! sit on the placed parts as the view shows them.

use crate::{AssemblyWorkspace, Cx, Message, Shared, ViewCx};
use annotations::{Pin, Target};
use assembly_module::build::BuiltAssembly;
use assembly_module::AssemblyModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::comments::{
    analysis_tip, CardHelp, CommentMessage, CommentSession, Comments, SharesComments, Waiting,
};
use workspace_kit::documents::instance_name;
use workspace_kit::pick_list::Label;
use workspace_kit::views::open_dialog_tip;

/// Why no pick can go to a comment while the Interference panel shows parts.
const INTERFERENCE_TIP: &str = "Close Interference first";

/// Why a comment takes no copy a pattern placed.
const COPY_NOTICE: &str = "A copy takes no comment. Comment on the part it copies.";

/// The pins on the placed parts and what they were last looked up in.
#[derive(Debug, Default)]
pub struct PlacedPins {
    pins: annotations::AssemblyPins,
    looked_up: Option<LookedUp>,
}

#[derive(Debug)]
struct LookedUp {
    /// The project view the pins were read from.
    view: Weak<project::ProjectView>,
    built: Weak<BuiltAssembly>,
    /// No newer model was being built.
    settled: bool,
    unposted: Option<Pin>,
}

impl PartialEq for LookedUp {
    fn eq(&self, other: &Self) -> bool {
        self.view.ptr_eq(&other.view)
            && self.built.ptr_eq(&other.built)
            && self.settled == other.settled
            && self.unposted == other.unposted
    }
}

impl SharesComments for Shared {
    fn comments(&self) -> &CommentSession {
        &self.comments
    }

    fn comments_mut(&mut self) -> &mut CommentSession {
        &mut self.comments
    }
}

/// What `pin` sits on, like `Face of Leg 2`, or `Face of Bolt in Gearbox` for a part of a placed
/// assembly.
pub fn named(cx: &ViewCx<'_>, pin: &Pin) -> String {
    let part = annotations::placements(&pin.on).and_then(|path| placed_name(cx, &path));
    match (&pin.on, part) {
        (Target::Whole, _) => "Whole document".into(),
        (Target::Placement(_), part) => part.unwrap_or_else(|| "Part".into()),
        (Target::Item { on, .. }, part) => {
            let kind = workspace_kit::comments::kind_name(on.name.kind);
            part.map_or_else(|| kind.into(), |part| Label::Of(kind, part).to_string())
        }
    }
}

/// The name of the part at `path`, with the placed assembly right around it. `None` once it is gone.
fn placed_name(cx: &ViewCx<'_>, path: &[Uuid]) -> Option<String> {
    let mut within = cx.data;
    let mut names = Vec::new();
    for id in path {
        let assembly = cx.view.open_data_by_id::<AssemblyModule>(within)?;
        let instances = assembly.persistent.instances();
        within = assembly.persistent.instance(*id)?.source;
        names.push(instance_name(cx.view, instances, *id));
    }
    let part = names.pop()?;
    Some(match names.last() {
        Some(assembly) => format!("{part} in {assembly}"),
        None => part,
    })
}

impl AssemblyWorkspace {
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

    /// The `Comment` tool: comments on the picked face, edge or part, else on the next face or edge
    /// picked.
    fn comment_on_selection(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if Self::draft(&cx.read()).is_some() {
            return iced::Task::none();
        }
        if self.comments.waiting().is_some() {
            self.comments.stop_waiting();
            return iced::Task::none();
        }
        let task = self.handle(cx, Message::Select);
        if self.analysis.armed() {
            return task;
        }
        let read = cx.read();
        let pin = self.pin_of_pick(&read).or_else(|| Self::pin_of_part(&read));
        if let Some(pin) = pin {
            return self.comments.start(cx, pin).map(Message::Comment);
        }
        if self.selected_copy(&read).is_some() || self.picked_copy(&read) {
            cx.request(workspace::Request::Notice(COPY_NOTICE.into()));
        }
        self.comments.wait_for_pick(Waiting::New);
        self.clear_for_comment(cx);
        iced::Task::none()
    }

    /// Whether the face or edge picked last lies on a copy a pattern placed.
    fn picked_copy(&self, cx: &ViewCx<'_>) -> bool {
        workspace_kit::comments::picked_item(cx.viewport)
            .zip(self.built(cx))
            .is_some_and(|((on, _), built)| annotations::on_pattern_copy(&built.model, &on))
    }

    /// The pin for the face or edge picked last, in the frame of its part.
    fn pin_of_pick(&self, cx: &ViewCx<'_>) -> Option<Pin> {
        let (on, at) = workspace_kit::comments::picked_item(cx.viewport)?;
        annotations::pin_on_part(cx.view, cx.data, &self.built(cx)?.model, &on, at)
    }

    /// The pin for the one part selected as a whole.
    fn pin_of_part(cx: &ViewCx<'_>) -> Option<Pin> {
        Self::selected_instance(cx).map(|part| Pin {
            data: cx.data,
            on: Target::Placement(part),
        })
    }

    /// Hands the whole `part`, whose row was pressed, to the comment waiting for a pick. `None` when
    /// none waits.
    pub(crate) fn comment_on_row(
        &mut self,
        cx: &mut Cx<'_>,
        part: Uuid,
    ) -> Option<iced::Task<Message>> {
        if Self::assembly(&cx.read()).instance(part).is_none() {
            self.comments.waiting()?;
            cx.request(workspace::Request::Notice(COPY_NOTICE.into()));
            return Some(iced::Task::none());
        }
        let pin = Pin {
            data: cx.data,
            on: Target::Placement(part),
        };
        Some(self.comments.picked(cx, pin)?.map(Message::Comment))
    }

    /// Leaves nothing selected, so the next pick is the comment's.
    fn clear_for_comment(&mut self, cx: &Cx<'_>) {
        Self::select_instance(&cx.read(), None);
        self.selected_joint = None;
        self.renaming = None;
    }

    /// `Looks right`: pins the open thread to what its amber pin found.
    fn keep_found_place(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let Some(built) = self.built(&read) else {
            return;
        };
        let accepted = self.comments.open_pin(&read).and_then(|(thread, pin)| {
            let pin = annotations::accepted_on_part(read.view, read.data, &built.model, pin)?;
            Some((thread, pin))
        });
        if let Some((thread, pin)) = accepted {
            self.comments.pin_again(cx, thread, pin);
        }
    }

    /// Whether a dialog, the Insert picker or an Inspect tool is open.
    fn busy(&self, cx: &ViewCx<'_>) -> bool {
        self.picker.is_some() || self.pick_blocker(cx).is_some()
    }

    /// Hands a pick to the comment waiting for it and catches the pins up with the model.
    pub(crate) fn sync_comments(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let mut task = iced::Task::none();
        if self.comments.waiting().is_some() {
            if self.busy(&cx.read()) {
                self.comments.stop_waiting();
            } else if let Some(pin) = self.pin_of_pick(&cx.read()) {
                task = self
                    .comments
                    .picked(cx, pin)
                    .map_or_else(iced::Task::none, |task| task.map(Message::Comment));
            } else if self.picked_copy(&cx.read()) {
                cx.request(workspace::Request::Notice(COPY_NOTICE.into()));
                self.clear_for_comment(cx);
            }
        }
        self.comments.sync(cx);
        let read = cx.read();
        let waiting = self.comments.waiting().is_some();
        read.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.items_first != waiting {
                    s.inbox.items_first = waiting;
                }
            });
        self.look_up_pins(&read);
        self.comments.sync_sight(&read);
        task
    }

    /// Looks the pins up in the model that landed last, which the view draws, also while a drag or a
    /// playing joint has a newer one built.
    fn look_up_pins(&mut self, cx: &ViewCx<'_>) {
        let unposted = self.comments.unposted(cx);
        if unposted.is_none() && Comments::pins(cx).next().is_none() {
            return;
        }
        self.comments.set_model_ready(false);
        let Some(built) = self.built(cx) else {
            return;
        };
        // Asking for the model may have started its build.
        let settled = !self.cache.building(cx.data);
        self.comments.set_model_ready(settled);
        let look = LookedUp {
            view: Arc::downgrade(cx.view),
            built: Arc::downgrade(&built),
            settled,
            unposted: unposted.map(|(_, pin)| pin.clone()),
        };
        if self.placed_pins.looked_up.as_ref() == Some(&look) {
            return;
        }
        let pins = Comments::pins(cx).chain(unposted);
        let states = self
            .placed_pins
            .pins
            .look_up(cx.view, cx.data, &built.model, settled, pins);
        self.comments.found(states);
        self.placed_pins.looked_up = Some(look);
    }

    /// What the bar shows while a comment waits for its pick.
    pub(crate) fn comment_bar(&self) -> Option<workspace::SuggestionBar<Message>> {
        let waiting = self.comments.waiting()?;
        let whole = workspace::Suggestion {
            label: "Whole document".into(),
            icon: icara::Icon::Assembly,
            message: Some(Message::Comment(CommentMessage::Whole)),
            reason: None,
        };
        Some(workspace::SuggestionBar {
            label: "Comment".into(),
            detail: Some(icara::pointer::tap_word("Click a face or an edge").into_owned()),
            suggestions: (waiting == Waiting::New)
                .then_some(whole)
                .into_iter()
                .collect(),
            selected: false,
            done: Some(Message::Comment(CommentMessage::Tool)),
            picks: Vec::new(),
            busy: false,
        })
    }

    /// Whether the open comment shows as a sheet, which every other dialog goes before.
    pub(crate) fn comment_sheet_shown(&self, cx: &ViewCx<'_>) -> bool {
        self.comments.open()
            && cx.layout.dialog.is_sheet()
            && self.export.is_none()
            && !self.busy(cx)
    }

    /// Why no pick in the view can go to a comment now.
    fn pick_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if Self::draft(cx).is_some() {
            Some(open_dialog_tip())
        } else if self.analysis.armed() {
            Some(analysis_tip())
        } else {
            self.analysis.interfering().then_some(INTERFERENCE_TIP)
        }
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
            &self.comments.card_key(),
            |size| Message::DialogResized(size, None),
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

    pub(crate) fn comment_pins<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        // A dialog, the picker and the Inspect tools take clicks in the view.
        let through = self.busy(cx) || self.comments.waiting().is_some();
        self.comments.pins_layer(cx, through).map(Message::Comment)
    }

    pub(crate) fn comments_panel<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        Some(self.comments.panel(cx)?.map(Message::Comment))
    }

    /// The comments and where their pins show.
    #[cfg(debug_driver)]
    pub(crate) fn comments_dump(&self, cx: &ViewCx<'_>) -> Vec<String> {
        self.comments.debug_dump(cx, |pin| named(cx, pin))
    }
}
