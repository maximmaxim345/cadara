//! The pick list a held press opens over the view, to choose one of the things under it, which
//! each workspace names in its own words.

use crate::words;
use icara::menu::EDGE;
use icara::MenuItem;
use modeling_workspace::viewport::pick_list::{self, PickCandidate};
use modeling_workspace::viewport::state::ModelingViewportState;

#[derive(Debug, Clone)]
pub enum PickListMessage {
    /// The pointer entered an entry, `None` for no entry.
    Hover(Option<usize>),
    Choose(usize),
    Close,
}

/// Shows or picks an entry of the open pick list, or closes it.
pub fn update(viewport: &viewport::Viewport, message: &PickListMessage) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| match message {
            PickListMessage::Hover(index) => pick_list::hover(s, *index),
            PickListMessage::Choose(index) => pick_list::choose(s, *index),
            PickListMessage::Close => pick_list::close(s),
        });
}

/// Closes the open pick list, returning whether one was open.
#[must_use]
pub fn close(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            let open = s.tools.pick_list.is_some();
            pick_list::close(s);
            open
        })
        .unwrap_or_default()
}

/// Opens the pick list at the cursor on the next update, as a held press does.
#[cfg(debug_driver)]
pub fn open_at_cursor(viewport: &viewport::Viewport) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.inbox.pick_list_at = Some(s.view.cursor_position);
        });
}

/// The open pick list as a menu at the held press, its entries named by `labels`.
pub fn layer<'a, M: Clone + 'a>(
    viewport: &viewport::Viewport,
    labels: impl FnOnce(&[PickCandidate]) -> Vec<String>,
    message: fn(PickListMessage) -> M,
) -> Option<iced::Element<'a, M>> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let list = state.tools.pick_list.as_ref()?;
    let items = entries(labels(&list.candidates), message);
    let size = iced::Size::new(icara::menu::MENU_WIDTH, icara::menu::menu_height(&items));
    let position = list_position(list.at, list.touch, size, viewport.bounds().size());
    Some(icara::context_menu(
        position,
        &items,
        None,
        move |_| message(PickListMessage::Hover(None)),
        message(PickListMessage::Close),
    ))
}

/// The entries of a pick list named by `labels`.
pub fn entries<M>(labels: Vec<String>, message: fn(PickListMessage) -> M) -> Vec<MenuItem<M>> {
    labels
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            icara::menu_item(label, Some(message(PickListMessage::Choose(i))))
                .on_enter(message(PickListMessage::Hover(Some(i))))
        })
        .collect()
}

/// `items` as the menu of the part the open pick list is about, at the held press. The submenu of
/// the entry `open` shows, which `hover` sets.
pub fn part_menu<'a, M: Clone + 'a>(
    viewport: &viewport::Viewport,
    items: &[MenuItem<M>],
    open: Option<usize>,
    hover: impl Fn(Option<usize>) -> M + 'a,
    close: M,
) -> Option<iced::Element<'a, M>> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let list = state.tools.pick_list.as_ref()?;
    let window = viewport.bounds().size();
    let size = iced::Size::new(icara::menu::MENU_WIDTH, icara::menu::menu_height(items));
    let at = list_position(list.at, list.touch, size, window);
    // Closer to the edge the menu would scroll although it fits.
    let inside = |at: f32, size: f32, window: f32| at.min(window - EDGE - size).max(EDGE);
    let position = iced::Point::new(
        inside(at.x, size.width, window.width),
        inside(at.y, size.height, window.height),
    );
    Some(icara::bounded_context_menu(
        position, window, items, open, hover, close,
    ))
}

/// What an entry of a pick list is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// `Edge of Extrude 1`: the kind of thing and the name of what it belongs to.
    Of(&'static str, String),
    Name(String),
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Of(kind, name) => f.write_str(&words::kit_of(kind, name)),
            Self::Name(name) => f.write_str(name),
        }
    }
}

impl From<String> for Label {
    fn from(name: String) -> Self {
        Self::Name(name)
    }
}

impl From<&str> for Label {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}

/// `labels` with those that read the same numbered in list order, like `Edge 2 of Extrude 1`.
#[must_use]
pub fn numbered(labels: &[Label]) -> Vec<String> {
    labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            if labels.iter().filter(|l| *l == label).count() < 2 {
                return label.to_string();
            }
            let n = labels[..i].iter().filter(|l| *l == label).count() + 1;
            match label {
                Label::Of(kind, name) => words::kit_of_numbered(kind, n, name),
                Label::Name(name) => format!("{name} {n}"),
            }
        })
        .collect()
}

/// How far a pick list keeps from the finger that held it, so the finger and the
/// picks the list names stay in sight.
const FINGER_CLEARANCE: f32 = 56.0;

/// Where a pick list of `size` opens for a press held at `at`: beside the cursor, or for a
/// finger above it, else below, right or left of it, inside `window`.
fn list_position(
    at: iced::Point,
    touch: bool,
    size: iced::Size,
    window: iced::Size,
) -> iced::Point {
    let clamp = |x: f32, y: f32| {
        iced::Point::new(
            x.clamp(0.0, (window.width - size.width).max(0.0)),
            y.clamp(0.0, (window.height - size.height).max(0.0)),
        )
    };
    if !touch {
        return clamp(at.x + 8.0, at.y + 8.0);
    }
    let centered_x = at.x - size.width / 2.0;
    let centered_y = at.y - size.height / 2.0;
    let above = at.y - FINGER_CLEARANCE - size.height;
    let below = at.y + FINGER_CLEARANCE;
    let right = at.x + FINGER_CLEARANCE;
    let left = at.x - FINGER_CLEARANCE - size.width;
    if above >= 0.0 {
        clamp(centered_x, above)
    } else if below + size.height <= window.height {
        clamp(centered_x, below)
    } else if right + size.width <= window.width {
        clamp(right, centered_y)
    } else if left >= 0.0 {
        clamp(left, centered_y)
    } else {
        clamp(at.x + 8.0, at.y + 8.0)
    }
}
