//! Tells a screen reader what is on screen, through `AccessKit`: on Linux over AT-SPI, where the
//! adapter listens in a thread of its own, on macOS through the view of the window (`macos.rs`).
//!
//! The page is walked only while
//! an assistive tool asks for it (`docs/specs/ux-core.md` 6.6).

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Affine, DeactivationHandler, Live,
    Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use icara::dialog::key_of;
use icara::focus::{Area, Part, Role as Control, Seen};
use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::futures::{stream, StreamExt};

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "linux")]
use accesskit_unix::Adapter;
#[cfg(target_os = "macos")]
use macos::Adapter;

/// What the thread of the adapter, the page and the window tell the [`Reader`].
#[derive(Debug, Clone)]
pub enum ReaderMessage {
    /// The app runs and takes what the adapter sends here.
    Listening(UnboundedSender<Self>),
    /// A screen reader asks for the page.
    Asked,
    /// No screen reader is left.
    Left,
    /// A screen reader gives the control `id` the ring and with `press` presses it.
    Act { id: u64, press: bool },
    /// The page changed while a screen reader asks for it.
    Seen(Vec<Seen>),
    /// The window came to the front or left it.
    Focused(bool),
}

/// The connection to a screen reader.
#[derive(Default)]
pub struct Reader {
    adapter: Option<Adapter>,
    asked: bool,
    seen: Vec<Seen>,
    focused: bool,
    #[cfg(debug_driver)]
    told: Option<TreeUpdate>,
}

impl Reader {
    pub fn update(&mut self, message: ReaderMessage, scale: f32) -> iced::Task<crate::Message> {
        match message {
            ReaderMessage::Listening(sender) => {
                let handler = Handler(sender);
                let mut adapter = Adapter::new(handler.clone(), handler.clone(), handler);
                adapter.update_window_focus_state(self.focused);
                self.adapter = Some(adapter);
            }
            ReaderMessage::Asked => {
                self.asked = true;
                self.tell(scale);
            }
            ReaderMessage::Left => self.asked = false,
            ReaderMessage::Act { id, press } => return icara::focus::ask(id, press).discard(),
            ReaderMessage::Seen(seen) => {
                self.seen = seen;
                self.tell(scale);
            }
            ReaderMessage::Focused(focused) => {
                self.focused = focused;
                if let Some(adapter) = &mut self.adapter {
                    adapter.update_window_focus_state(focused);
                }
            }
        }
        iced::Task::none()
    }

    /// Tells the page again, as after the window went to a screen of another `scale`.
    pub fn tell(&mut self, scale: f32) {
        // Until the first frame the adapter answers for the page itself.
        if !self.asked || self.seen.is_empty() {
            return;
        }
        let page = tree(&self.seen, scale);
        #[cfg(debug_driver)]
        {
            self.told = Some(page.clone());
        }
        if let Some(adapter) = &mut self.adapter {
            adapter.update_if_active(|| page);
        }
    }

    /// The message a changed page sends, while a screen reader asks for it.
    pub fn on_seen(&self) -> Option<fn(Vec<Seen>) -> crate::Message> {
        self.asked
            .then_some(|seen| crate::Message::Reader(ReaderMessage::Seen(seen)))
    }

    /// The page as a screen reader was told last.
    #[cfg(debug_driver)]
    pub fn told(&self) -> TreeUpdate {
        self.told.clone().unwrap_or_else(|| tree(&[], 1.0))
    }
}

#[derive(Clone)]
struct Handler(UnboundedSender<ReaderMessage>);

impl Handler {
    fn send(&self, message: ReaderMessage) {
        // Only an app that quits takes no more messages.
        let _ = self.0.unbounded_send(message);
    }
}

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.send(ReaderMessage::Asked);
        None
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {
        self.send(ReaderMessage::Left);
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        let press = match request.action {
            Action::Click => true,
            Action::Focus => false,
            _ => return,
        };
        let id = request.target_node.0;
        self.send(ReaderMessage::Act { id, press });
    }
}

pub fn subscription() -> iced::Subscription<ReaderMessage> {
    let heard = iced::Subscription::run(|| {
        let (sender, receiver) = mpsc::unbounded();
        stream::iter([ReaderMessage::Listening(sender)]).chain(receiver)
    });
    let focus = iced::event::listen_with(|event, _status, _window| match event {
        iced::Event::Window(iced::window::Event::Focused) => Some(ReaderMessage::Focused(true)),
        iced::Event::Window(iced::window::Event::Unfocused) => Some(ReaderMessage::Focused(false)),
        _ => None,
    });
    iced::Subscription::batch([heard, focus])
}

const WINDOW: NodeId = NodeId(0);

/// An area on screen and what is in it.
struct Shown<'a> {
    area: Option<(Area, u64)>,
    inside: Vec<&'a Seen>,
}

/// The whole page as a tree: the window, its areas and what is in each.
fn tree(page: &[Seen], scale: f32) -> TreeUpdate {
    let mut areas: Vec<Shown<'_>> = Vec::new();
    for seen in page {
        match areas.iter_mut().find(|shown| shown.area == seen.area) {
            Some(shown) => shown.inside.push(seen),
            None => areas.push(Shown {
                area: seen.area,
                inside: vec![seen],
            }),
        }
    }
    // The dialog or menu on top stands in while no control has the ring or the caret.
    let on_top = areas
        .iter()
        .filter(|shown| !matches!(shown.area, None | Some((Area::Part(_), _))))
        .max_by_key(|shown| shown.area);
    let focus = page
        .iter()
        .find(|seen| seen.focused)
        .map_or_else(|| on_top.map_or(WINDOW, Shown::id), |seen| NodeId(seen.id));
    let mut window = Node::new(Role::Window);
    window.set_label("Hinagata");
    window.set_transform(Affine::scale(scale.into()));
    window.set_children(areas.iter().map(Shown::id).collect::<Vec<_>>());
    let mut nodes = vec![(WINDOW, window)];
    for shown in &areas {
        nodes.extend(shown.nodes());
    }
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus,
    }
}

impl Shown<'_> {
    fn id(&self) -> NodeId {
        NodeId(key_of(&("area", self.area)))
    }

    /// The node of the area and those of what is in it.
    fn nodes(&self) -> Vec<(NodeId, Node)> {
        let (role, name) = match self.area.map(|(area, _)| area) {
            Some(Area::Part(Part::Toolbar)) => (Role::Toolbar, Some("Tools")),
            Some(Area::Part(Part::Title)) => (Role::Group, Some("Document")),
            Some(Area::Part(Part::Controls)) => (Role::Group, Some("Controls")),
            Some(Area::Part(Part::Suggestions)) => (Role::Toolbar, Some("Suggestions")),
            Some(Area::Part(Part::View)) => (Role::Group, Some("View")),
            Some(Area::Part(Part::Tabs)) => (Role::TabList, Some("Documents")),
            Some(Area::Part(Part::Panel(_) | Part::Card) | Area::Popover) | None => {
                (Role::Group, None)
            }
            Some(Area::Dialog | Area::Modal) => (Role::Dialog, None),
            Some(Area::Menu) => (Role::Menu, Some("Menu")),
        };
        // A panel or dialog begins with its title.
        let title = self.inside.first().filter(|first| first.role.is_none());
        let name = name.or_else(|| title.map(|title| title.name.as_str()));
        // A title or a label beside its control would be read twice.
        let repeats = |text: &Seen| {
            Some(text.name.as_str()) == name
                || (self.inside.iter()).any(|seen| seen.role.is_some() && seen.name == text.name)
        };
        let mut children = Vec::new();
        let mut nodes = Vec::new();
        for seen in &self.inside {
            if seen.role.is_none() && repeats(seen) {
                continue;
            }
            let (node, text) = control(seen);
            children.push(NodeId(seen.id));
            nodes.push((NodeId(seen.id), node));
            nodes.extend(text);
        }
        let mut node = Node::new(role);
        let around = (self.inside.iter().filter_map(|seen| seen.bounds))
            .reduce(|around, bounds| around.union(&bounds));
        // An area without a size counts as hidden on macOS.
        if let Some(around) = around {
            node.set_bounds(rect(around));
        }
        if let Some(name) = name {
            node.set_label(name);
        }
        node.set_children(children);
        if matches!(self.area, Some((Area::Modal, _))) {
            node.set_modal();
        }
        nodes.push((self.id(), node));
        nodes
    }
}

fn rect(at: iced::Rectangle) -> Rect {
    Rect {
        x0: at.x.into(),
        y0: at.y.into(),
        x1: (at.x + at.width).into(),
        y1: (at.y + at.height).into(),
    }
}

/// The node of a control or a text, with the one holding the text of a field.
fn control(seen: &Seen) -> (Node, Option<(NodeId, Node)>) {
    let area = seen.area.map(|(area, _)| area);
    let role = match seen.role {
        None => Role::Label,
        Some(Control::Button) => match area {
            Some(Area::Menu) => Role::MenuItem,
            // The keyboard closes a tab from the tab itself.
            Some(Area::Part(Part::Tabs)) if seen.keyboard => Role::Tab,
            _ => Role::Button,
        },
        Some(Control::Choice) => Role::RadioButton,
        Some(Control::Check) if area == Some(Area::Menu) => Role::MenuItemCheckBox,
        Some(Control::Check) => Role::CheckBox,
        Some(Control::Number) => Role::NumberInput,
        Some(Control::Row) => Role::ListItem,
        Some(Control::Text) => Role::TextInput,
        Some(Control::Slider) => Role::Slider,
    };
    let mut node = Node::new(role);
    // What is scrolled out of its list has no place on screen, so only its order leads to it.
    let bounds = seen.bounds.map(rect);
    if let Some(bounds) = bounds {
        node.set_bounds(bounds);
    }
    if role == Role::Label {
        node.set_value(seen.name.clone());
        if seen.alert {
            node.set_live(Live::Polite);
        }
        return (node, None);
    }
    node.set_label(seen.name.clone());
    if seen.greyed {
        node.set_disabled();
    } else if seen.keyboard || role != Role::TextInput {
        node.add_action(Action::Click);
    }
    if seen.keyboard {
        node.add_action(Action::Focus);
    }
    match role {
        Role::RadioButton | Role::CheckBox | Role::MenuItemCheckBox => {
            node.set_toggled(Toggled::from(seen.active));
        }
        Role::Button if seen.active => node.set_toggled(Toggled::True),
        Role::MenuItem if seen.active => node.set_expanded(true),
        Role::Tab | Role::ListItem => node.set_selected(seen.active),
        Role::Slider => node.set_value(seen.value.clone()),
        _ => {}
    }
    let mut text = None;
    if matches!(role, Role::NumberInput | Role::TextInput) {
        node.set_value(seen.value.clone());
        let id = NodeId(key_of(&("text", seen.id)));
        node.set_children([id]);
        text = Some((id, line(&seen.value, bounds)));
    } else if role != Role::Slider && !seen.value.is_empty() {
        node.set_description(seen.value.clone());
    }
    (node, text)
}

/// The text of a field, whose characters and words a screen reader reads one by one.
fn line(text: &str, bounds: Option<Rect>) -> Node {
    let lengths: Vec<u8> = text
        .chars()
        .map(|char| u8::try_from(char.len_utf8()).expect("a character has up to 4 bytes"))
        .collect();
    let before = std::iter::once(' ').chain(text.chars());
    let words: Vec<u8> = before
        .zip(text.chars())
        .enumerate()
        .filter(|(_, (before, char))| before.is_whitespace() && !char.is_whitespace())
        .map_while(|(index, _)| u8::try_from(index).ok())
        .collect();
    let mut node = Node::new(Role::TextRun);
    node.set_value(text);
    node.set_character_lengths(lengths);
    node.set_word_starts(words);
    if let Some(bounds) = bounds {
        node.set_bounds(bounds);
    }
    node
}
