//! The menu a right click or a held press on a part in the view opens: what its row offers, with
//! editing it first, the assemblies around it, and the pick list for what else lies there.

use crate::boundary::{Message, RowMessage};
use crate::panels::RowTarget;
use crate::{words, AssemblyWorkspace, Cx, ViewCx};
use icara::{menu_heading, menu_item, menu_separator, MenuItem};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::pick_list::PickList;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace_kit::pick_list::{self, PickListMessage};

/// What the pointer does in the open menu of a part.
#[derive(Debug, Clone)]
pub enum PartMenuMessage {
    /// It is on the action `run`, `None` beside them, with the submenu of the entry `open` showing.
    Point {
        run: Option<RowMessage>,
        open: Option<usize>,
    },
    Close,
}

/// The open menu of a part, beside the pick list in it, which the view holds.
#[derive(Debug, Default)]
pub struct PartMenu {
    /// The entry whose submenu shows.
    open: Option<usize>,
    /// The action under the pointer, which the release of the press that opened the menu runs.
    run: Option<RowMessage>,
}

const fn point(run: Option<RowMessage>, open: Option<usize>) -> Message {
    Message::PartMenu(PartMenuMessage::Point { run, open })
}

/// `items`, those of the submenu of the entry `open` when that is some, telling which one the
/// pointer is on.
fn pointed(items: Vec<MenuItem<Message>>, open: Option<usize>) -> Vec<MenuItem<Message>> {
    items
        .into_iter()
        .map(|item| match item.message() {
            Some(Message::Row(run)) => {
                let enter = point(Some(run.clone()), open);
                item.on_enter(enter)
            }
            _ => item,
        })
        .collect()
}

impl AssemblyWorkspace {
    /// The instances down to the part whose menu is open.
    fn menu_part(cx: &ViewCx<'_>) -> Option<Vec<Uuid>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        state.tools.pick_list.as_ref()?.about.clone()
    }

    /// The pick list open in the menu of a part.
    fn listed_part(cx: &ViewCx<'_>) -> Option<PickList> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        state.tools.pick_list.clone()
    }

    /// The entries of the menu of a part in the view.
    pub(crate) fn part_menu_items(&self, cx: &ViewCx<'_>) -> Option<Vec<MenuItem<Message>>> {
        let path = Self::menu_part(cx)?;
        let list = Self::listed_part(cx)?;
        let own = |target| cx.guard_menu(self.menu_items(cx, &target, true), Self::reads);
        let row = |path: &[Uuid]| match *path {
            [placed] if Self::assembly(cx).instance(placed).is_some() => {
                RowTarget::Instance(placed)
            }
            [copy] => RowTarget::Copy(copy),
            _ => RowTarget::Inside(path.to_vec()),
        };
        let mut items = vec![menu_heading(Self::inside_name(cx, &path))];
        items.extend(pointed(own(row(&path)), None));
        items.push(menu_separator());
        for depth in (1..path.len()).rev() {
            let around = &path[..depth];
            let entries = pointed(own(row(around)), Some(items.len()));
            items.push(menu_item(Self::placed_name(cx, around), None).submenu(entries));
        }
        let labels = Self::candidate_labels(cx, &list.candidates);
        let others = pick_list::entries(labels, Message::PickList);
        items.push(menu_item(words::assembly_select_other(), None).submenu(others));
        Some(items)
    }

    /// The menu of the part under a right click or a held press in the view.
    pub(crate) fn part_menu_layer<'a>(
        &self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let items = self.part_menu_items(cx)?;
        pick_list::part_menu(
            cx.viewport,
            &items,
            self.part_menu.open,
            |open| point(None, open),
            Message::PartMenu(PartMenuMessage::Close),
        )
    }

    pub(crate) fn update_part_menu(&mut self, cx: &Cx<'_>, message: PartMenuMessage) {
        match message {
            PartMenuMessage::Point { run, open } => {
                self.part_menu = PartMenu { open, run };
                pick_list::update(cx.viewport, &PickListMessage::Hover(None));
            }
            PartMenuMessage::Close => pick_list::update(cx.viewport, &PickListMessage::Close),
        }
    }

    /// Runs the entry of the menu the press that opened it was released on, like the pick list
    /// takes the entry it was released on, and forgets a menu that closed.
    pub(crate) fn follow_part_menu(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let released = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .withdraw(|request| matches!(request, ViewRequest::PlacedMenuReleased))
            })
            .unwrap_or_default();
        let run = self.part_menu.run.clone().filter(|_| released);
        if released && run.is_some() {
            pick_list::update(cx.viewport, &PickListMessage::Close);
        }
        let read = workspace::Read::read(&*cx);
        let part = Self::menu_part(&read);
        // Someone else may have deleted the part.
        let gone = part.as_ref().is_some_and(|path| {
            Self::shown_model(&read).is_some_and(|model| model.placed_at(path).is_none())
        });
        if gone {
            pick_list::update(cx.viewport, &PickListMessage::Close);
        }
        if gone || part.is_none() {
            self.part_menu = PartMenu::default();
        }
        match run.map(Message::Row) {
            Some(message) if !cx.refuses(Self::reads(&message)) => self.handle(cx, message),
            _ => iced::Task::none(),
        }
    }
}
