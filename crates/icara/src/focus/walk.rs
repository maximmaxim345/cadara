//! Finding the stops on screen, and moving the ring to one of them.

mod seen;

pub use seen::{Ask, Seen};

use super::area::{
    Alert, AreaMark, EndOfAlert, EndOfArea, EndOfTip, EndOfUnreachable, Field, Help, Said, Tip,
    Unreachable,
};
use super::stop::{EndOfStop, Mark};
use super::{Area, Back, Direction, Last, Memory, Part, Reached, Role, Shown};
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable, TextInput};
use iced::advanced::widget::Id;
use iced::keyboard::key::Named;
use iced::{Rectangle, Vector};
use std::any::Any;

/// Most distance between two choices of one row, for a rounding error of the layout.
const TOUCHING: f32 = 1.0;
/// Space kept around a stop scrolled into view.
const SCROLL_MARGIN: f32 = 8.0;

/// Every stop on screen, in the order the page draws them, found by running it as an operation.
#[derive(Clone, Default)]
pub struct Walk {
    memory: Memory,
    areas: Vec<Found>,
    /// The areas around what is visited now, `None` for one out of reach or inside an area at least
    /// as high.
    open_areas: Vec<Option<usize>>,
    unreachable: usize,
    scrolls: Vec<Scroll>,
    open_scrolls: Vec<usize>,
    /// The scrollable whose content comes next.
    scroll: Option<usize>,
    stops: Vec<FoundStop>,
    /// The stop visited now.
    inside: Option<usize>,
    /// The stop of the text field visited now.
    text: Option<usize>,
    /// The name and the text of the text field visited next.
    label: Option<Field>,
    /// What the stop visited next explains of its option.
    help: Option<String>,
    /// What it notes for a screen reader, if it does.
    reading: Option<seen::Reading>,
}

/// An area on screen.
#[derive(Clone)]
struct Found {
    area: Area,
    key: u64,
    enter_accepts: bool,
}

#[derive(Clone)]
struct Scroll {
    bounds: Rectangle,
    content: Rectangle,
    translation: Vector,
}

#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
struct FoundStop {
    area: Option<usize>,
    name: String,
    role: Role,
    active: bool,
    enabled: bool,
    /// In an [`unreachable`](super::unreachable) part, like the chevron in the row of a folder.
    hidden: bool,
    /// It can be named to a screen reader.
    told: bool,
    greyed: bool,
    /// The name of a text field, which the ring doesn't go by.
    label: Option<String>,
    /// The texts in it, for a screen reader.
    words: Vec<String>,
    /// The tip of a row, or why a greyed control is greyed.
    tip: Option<String>,
    /// What its option does.
    help: Option<String>,
    focus: Focus,
    bounds: Rectangle,
    /// The scrollables around it, the outermost first.
    scrolls: Vec<usize>,
    /// The text field in it.
    field: Option<Id>,
    /// The number field the page opens for a digit.
    opens: Option<Id>,
}

/// What of the keyboard a stop has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Nothing,
    Ring,
    /// The text field in it has the caret.
    Caret,
}

/// How one control of a dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shows {
    pub name: String,
    pub role: Role,
    /// Drawn as the chosen one, or checked.
    pub active: bool,
    /// It takes no press.
    pub greyed: bool,
    /// What its card says of the option, or why it is greyed.
    pub help: Option<String>,
}

/// Where the ring goes when an area opens or closes, and where it goes back to from there.
#[derive(Default)]
pub struct Follow {
    pub back: Vec<Back>,
    /// The stop that gets the ring, `None` to take it away.
    pub place: Option<Place>,
}

/// Where a step starts: on a stop, or right before one.
enum Start {
    On(usize),
    Before(usize),
}

impl Walk {
    /// The topmost area, a later one of the same kind lying above an earlier one.
    fn top(&self) -> Option<usize> {
        (0..self.areas.len()).max_by_key(|index| (self.areas[*index].area, *index))
    }

    /// The stops of `area` that Tab visits, each with the choices of its row, the first enabled.
    fn groups(&self, area: usize) -> Vec<Vec<usize>> {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut before: Option<usize> = None;
        for (index, stop) in self.stops.iter().enumerate() {
            if stop.area != Some(area) || stop.hidden {
                continue;
            }
            let joins = before.is_some_and(|before| self.stops[before].joins(stop));
            match groups.last_mut() {
                Some(group) if joins => group.push(index),
                _ => groups.push(vec![index]),
            }
            before = Some(index);
        }
        for group in &mut groups {
            group.retain(|index| self.stops[*index].reachable());
        }
        groups.retain(|group| !group.is_empty());
        groups
    }

    /// The areas the ring can be in, in the order [`super::jump`] visits them: the parts of the
    /// page and the dialog beside them, or the one area over them.
    fn open(&self) -> Vec<usize> {
        let Some(top) = self.top() else {
            return Vec::new();
        };
        if self.areas[top].area >= Area::Modal {
            return vec![top];
        }
        let mut open: Vec<usize> = (0..self.areas.len())
            .filter(|area| self.is_part(*area))
            .collect();
        open.sort_by_key(|area| self.areas[*area].area);
        open.extend((!self.is_part(top)).then_some(top));
        open
    }

    fn is_part(&self, area: usize) -> bool {
        matches!(self.areas[area].area, Area::Part(_))
    }

    /// The key of the dialog beside the page.
    fn dialog(&self) -> Option<u64> {
        let dialog = |found: &&Found| found.area == Area::Dialog;
        self.areas.iter().rfind(dialog).map(|found| found.key)
    }

    /// The stop with the ring, as long as it is still the control the ring was put on.
    pub(super) fn ring(&self) -> Option<usize> {
        let open = self.open();
        self.holding().filter(|index| {
            self.stops[*index]
                .area
                .is_some_and(|area| open.contains(&area))
        })
    }

    /// The control the ring was put on, also under an area that opened since.
    fn holding(&self) -> Option<usize> {
        let index = self
            .stops
            .iter()
            .position(|stop| stop.focus == Focus::Ring)?;
        let last = self.memory.last.as_ref()?;
        let stop = &self.stops[index];
        let area = stop.area?;
        // A part of the page loses the ring to a dialog opening or closing beside it.
        let covered = self
            .top()
            .is_some_and(|top| self.areas[top].area >= Area::Modal);
        let beside = !self.is_part(area) || covered || self.dialog() == last.dialog;
        let holds = stop.enabled
            && beside
            && self.areas[area].key == last.area
            && self.alike(index) == last.alike;
        holds.then_some(index)
    }

    /// Where the ring goes on when its control only moved in the page, like the tab of a document
    /// in a strip that scrolled.
    pub(super) fn moved(&self) -> Option<Place> {
        let last = self.memory.last.as_ref()?;
        if self.has_ring() || self.dialog() != last.dialog {
            return None;
        }
        let area = self
            .open()
            .into_iter()
            .find(|area| self.areas[*area].key == last.area)?;
        self.find(area, last).map(|stop| self.place(stop, None))
    }

    /// Some stop has the ring, also one it no longer belongs to.
    pub(super) fn has_ring(&self) -> bool {
        self.stops.iter().any(|stop| stop.focus == Focus::Ring)
    }

    /// The controls of the topmost area that take a press or a value, by name and in order, each
    /// with its bounds. One the keyboard can't reach for want of a name has an empty one.
    #[must_use]
    pub fn controls(&self) -> Vec<(&str, Role, Rectangle)> {
        let top = self.top();
        self.stops
            .iter()
            .filter(|stop| top.is_some() && stop.area == top && stop.enabled)
            .map(|stop| (stop.name.as_str(), stop.role, stop.bounds))
            .collect()
    }

    /// How the controls of the topmost area show, the greyed ones too, in order.
    #[must_use]
    pub fn shows(&self) -> Vec<Shows> {
        let top = self.top();
        self.stops
            .iter()
            .filter(|stop| top.is_some() && stop.area == top)
            .map(|stop| Shows {
                name: stop.name.clone(),
                role: stop.role,
                active: stop.active,
                greyed: stop.greyed,
                help: stop.help.clone(),
            })
            .collect()
    }

    /// The controls of every area that take a press, by name, each with its bounds.
    #[must_use]
    pub fn pressable(&self) -> Vec<(String, Rectangle)> {
        self.stops
            .iter()
            .filter(|stop| stop.enabled && !stop.greyed)
            .map(|stop| (stop.name.clone(), self.shown_at(stop)))
            .collect()
    }

    /// The controls of every area that take no press, by name, each with its bounds.
    #[must_use]
    pub fn greyed(&self) -> Vec<(String, Rectangle)> {
        self.stops
            .iter()
            .filter(|stop| stop.greyed)
            .map(|stop| (stop.name.clone(), self.shown_at(stop)))
            .collect()
    }

    /// Where `stop` shows, which a list around it may have scrolled.
    fn shown_at(&self, stop: &FoundStop) -> Rectangle {
        stop.scrolls.iter().fold(stop.bounds, |bounds, scroll| {
            bounds - self.scrolls[*scroll].translation
        })
    }

    /// The stop `index` as [`super::shown`] tells of it.
    pub(super) fn shown(&self, index: usize) -> Option<Shown> {
        let stop = &self.stops[index];
        let area = &self.areas[stop.area?];
        Some(Shown {
            name: stop.name.clone(),
            role: stop.role,
            area: area.area,
            enter_accepts: area.enter_accepts,
            bounds: self.shown_at(stop),
            key: area.key,
        })
    }

    /// How many stops of its area share the name and role of the stop `index`.
    fn alike(&self, index: usize) -> usize {
        let of = &self.stops[index];
        self.stops
            .iter()
            .filter(|stop| (stop.area, stop.role, &stop.name) == (of.area, of.role, &of.name))
            .count()
    }

    /// Where the ring goes one stop on, see [`super::step`].
    pub(super) fn step(&self, direction: Direction, from: Option<&Id>, leave: bool) -> Place {
        let Some(top) = self.top() else {
            return Place::nowhere();
        };
        let ring = self.ring().and_then(|ring| self.stops[ring].area);
        let area = ring.unwrap_or(top);
        if self.is_part(area) {
            return self.step_page(direction, leave);
        }
        let groups = self.groups(area);
        let count = groups.len();
        let typing_beside = !leave
            && self
                .stops
                .iter()
                .any(|stop| stop.focus == Focus::Caret && stop.area != Some(area));
        if count == 0 || typing_beside {
            return Place::nowhere();
        }
        let next = match (self.start(area, &groups, from), direction) {
            (Some(Start::On(at)), Direction::Forward) => (at + 1) % count,
            (Some(Start::Before(at)), Direction::Forward) => at % count,
            (Some(Start::On(at) | Start::Before(at)), Direction::Back) => (at + count - 1) % count,
            (None, Direction::Forward) => 0,
            (None, Direction::Back) => count - 1,
        };
        let chosen = groups[next]
            .iter()
            .copied()
            .find(|index| self.stops[*index].is_chosen())
            .unwrap_or(groups[next][0]);
        let number = self.stops[chosen].opens.clone().or_else(|| {
            let number = self.number_from(&groups, next)?;
            self.stops[number].field.clone()
        });
        self.place(chosen, number)
    }

    /// The first number of `groups` from the one at `start` on, around the end.
    fn number_from(&self, groups: &[Vec<usize>], start: usize) -> Option<usize> {
        groups[start..]
            .iter()
            .chain(&groups[..start])
            .flatten()
            .copied()
            .find(|index| self.stops[*index].role == Role::Number)
    }

    /// The ring on the next number after it, `None` without one and where the page opens one.
    pub(super) fn to_number(&self) -> Option<Place> {
        let ring = self
            .ring()
            .filter(|ring| self.stops[*ring].opens.is_none())?;
        let groups = self.groups(self.stops[ring].area?);
        let start = groups.iter().position(|group| group.contains(&ring))?;
        self.number_from(&groups, start)
            .map(|number| self.place(number, None))
    }

    /// Whether a menu or a question lies over the open dialog, so a `digit` or Enter isn't meant for it.
    ///
    /// Enter stays with the page over a question, which it answers.
    pub(super) fn keeps_from_dialog(&self, digit: bool) -> bool {
        match self.top().map(|top| self.areas[top].area) {
            Some(Area::Menu) => digit || self.areas.iter().any(|area| area.area == Area::Dialog),
            Some(Area::Modal) => digit,
            _ => false,
        }
    }

    /// Whether a menu or a dialog that covers the page is on top.
    pub(super) fn covers_page(&self) -> bool {
        self.top()
            .is_some_and(|top| matches!(self.areas[top].area, Area::Menu | Area::Modal))
    }

    /// Whether the area `last` was in is gone for good, as after its dialog closed. The parts of a
    /// page come back.
    pub(super) fn closed(&self, last: &Last) -> bool {
        !last.part && self.areas.iter().all(|area| area.key != last.area)
    }

    /// Where Tab goes from a part of the page or without a dialog: to the next part, or on in the
    /// part whose control with the ring is gone.
    fn step_page(&self, direction: Direction, leave: bool) -> Place {
        let caret = self.stops.iter().any(|stop| stop.focus == Focus::Caret);
        if caret && !leave {
            return Place::nowhere();
        }
        let open = self.open_stops();
        if self.ring().is_none() && !caret {
            let left = self.memory.last.as_ref().and_then(|last| {
                open.iter().find(|area| {
                    self.areas[**area].key == last.area && last.dialog == self.dialog()
                })
            });
            let start = match direction {
                Direction::Forward => open.first(),
                Direction::Back => open.last(),
            };
            return left
                .or(start)
                .map_or_else(Place::nowhere, |area| self.arrive(*area));
        }
        self.jump(direction)
    }

    /// Where the ring goes one part of the page on, see [`super::jump`].
    pub(super) fn jump(&self, direction: Direction) -> Place {
        let open = self.open_stops();
        let count = open.len();
        if count == 0 {
            return Place::nowhere();
        }
        let caret = || {
            self.stops
                .iter()
                .position(|stop| stop.focus == Focus::Caret)
        };
        let here = self
            .ring()
            .or_else(caret)
            .and_then(|stop| self.stops[stop].area)
            .and_then(|area| open.iter().position(|other| *other == area));
        // Without a ring back to the part used last, like the tool that opened the dialog.
        let used = || {
            self.memory.places.iter().rev().find_map(|place| {
                open.iter()
                    .position(|area| self.is_part(*area) && self.areas[*area].key == place.area)
            })
        };
        let to = match (here, direction) {
            (Some(at), Direction::Forward) => (at + 1) % count,
            (Some(at), Direction::Back) => (at + count - 1) % count,
            (None, Direction::Forward) => used().unwrap_or(0),
            (None, Direction::Back) => used().unwrap_or(count - 1),
        };
        if here == Some(to) {
            return Place::nowhere();
        }
        self.arrive(open[to])
    }

    /// The [`open`](Self::open) areas with a stop to reach.
    fn open_stops(&self) -> Vec<usize> {
        let mut open = self.open();
        open.retain(|area| !self.entries(*area).is_empty());
        open
    }

    /// The ring in `area`: on its chosen control, else where it last was, else on its first row,
    /// else on its first control. In the toolbar where it last was comes before the tool in use.
    fn arrive(&self, area: usize) -> Place {
        let entries = self.entries(area);
        let last = self
            .memory
            .places
            .iter()
            .find(|place| place.area == self.areas[area].key);
        let chosen = || {
            let chosen = |index: &usize| self.stops[*index].is_chosen();
            self.is_part(area)
                .then(|| entries.iter().copied().find(chosen))
                .flatten()
        };
        let tools = self.areas[area].area == Area::Part(Part::Toolbar);
        let after = || {
            let before = self.closest_left(area, last?)?;
            entries.iter().copied().find(|index| *index > before)
        };
        (!tools)
            .then(chosen)
            .flatten()
            .or_else(|| last.and_then(|last| self.find(area, last)))
            .or_else(after)
            .or_else(chosen)
            .or_else(|| {
                let row = |index: &usize| self.stops[*index].role == Role::Row;
                entries.iter().copied().find(row)
            })
            .or_else(|| entries.first().copied())
            .map_or_else(Place::nowhere, |stop| self.place(stop, None))
    }

    fn start(&self, area: usize, groups: &[Vec<usize>], from: Option<&Id>) -> Option<Start> {
        let group_of = |stop: usize| groups.iter().position(|group| group.contains(&stop));
        let on = |is: &dyn Fn(&FoundStop) -> bool| {
            let stop = self
                .stops
                .iter()
                .position(|stop| stop.area == Some(area) && is(stop))?;
            group_of(stop).map(Start::On)
        };
        self.ring()
            .and_then(group_of)
            .map(Start::On)
            .or_else(|| on(&|stop| stop.focus == Focus::Caret))
            .or_else(|| self.last_place(area, groups))
            .or_else(|| on(&|stop| from.is_some() && stop.field.as_ref() == from))
    }

    /// The place of a ring whose control is gone: after the closest stop before it that is left.
    fn last_place(&self, area: usize, groups: &[Vec<usize>]) -> Option<Start> {
        let last = self.memory.last.as_ref()?;
        if last.area != self.areas[area].key {
            return None;
        }
        let left = self.closest_left(area, last);
        Some(Start::Before(left.map_or(0, |left| {
            groups.partition_point(|group| group[0] <= left)
        })))
    }

    /// The closest stop before the control `last` that is still in `area`.
    fn closest_left(&self, area: usize, last: &Last) -> Option<usize> {
        let (_, before) = last.stops.split_last()?;
        before.iter().enumerate().rev().find_map(|(at, id)| {
            let earlier = before[..at].iter().filter(|other| *other == id).count();
            (0..self.stops.len())
                .filter(|index| {
                    let stop = &self.stops[*index];
                    stop.area == Some(area) && stop.role == id.1 && stop.name == id.0
                })
                .nth(earlier)
                .filter(|index| self.stops[*index].reachable())
        })
    }

    /// What becomes of the ring once an area opened over its control or closed, `None` while
    /// neither happened.
    pub(super) fn follow(&self) -> Option<Follow> {
        let mut back = self.memory.back.clone();
        let Some(top) = self.top() else {
            return (!back.is_empty()).then(Follow::default);
        };
        let over = self.id(top);
        let into = |top| {
            (over.0 == Area::Menu)
                .then(|| {
                    self.entries(top)
                        .first()
                        .map(|entry| self.place(*entry, None))
                })
                .flatten()
        };
        if let Some(ring) = self.holding() {
            let area = self.stops[ring].area?;
            if self.open().contains(&area) {
                return None;
            }
            back.push(Back {
                over,
                area: self.areas[area].area,
                to: self.last(ring),
            });
            let place = into(top);
            return Some(Follow { back, place });
        }
        let mut closed = false;
        while let Some(left) = back.last() {
            if (0..self.areas.len()).any(|area| self.id(area) == left.over) {
                break;
            }
            closed = true;
            let mut left = back.pop()?;
            let id = (left.area, left.to.area);
            if let Some(area) = self.open().into_iter().find(|area| self.id(*area) == id) {
                // What the menu or dialog over it opened beside the page takes the ring away.
                let place = (self.dialog() == left.to.dialog)
                    .then(|| self.find(area, &left.to))
                    .flatten()
                    .map(|stop| self.place(stop, None));
                return Some(Follow { back, place });
            }
            if (0..self.areas.len()).any(|area| self.id(area) == id) {
                left.over = over;
                back.push(left);
                let place = into(top);
                return Some(Follow { back, place });
            }
        }
        closed.then_some(Follow { back, place: None })
    }

    /// The first or last entry `key` puts the ring on in an open menu without one, and the entry
    /// the open submenu belongs to.
    pub(super) fn enter(&self, key: Named) -> Option<Follow> {
        let top = self.top()?;
        if self.areas[top].area != Area::Menu {
            return None;
        }
        let entries = self.entries(top);
        let entry = match key {
            Named::ArrowDown | Named::Home => entries.first()?,
            Named::ArrowUp | Named::End => entries.last()?,
            _ => return None,
        };
        let opener = self.stops.iter().position(|stop| {
            stop.is_chosen()
                && stop
                    .area
                    .is_some_and(|area| area != top && self.areas[area].area == Area::Menu)
        });
        Some(Follow {
            back: opener
                .map(|opener| Back {
                    over: self.id(top),
                    area: Area::Menu,
                    to: self.last(opener),
                })
                .into_iter()
                .collect(),
            place: Some(self.place(*entry, None)),
        })
    }

    /// The area `area` as it is told from the others.
    fn id(&self, area: usize) -> (Area, u64) {
        (self.areas[area].area, self.areas[area].key)
    }

    /// The stops of `area` the ring can go to, one by one.
    fn entries(&self, area: usize) -> Vec<usize> {
        self.groups(area).concat()
    }

    /// The stop of `area` that is the control `last`.
    fn find(&self, area: usize, last: &Last) -> Option<usize> {
        let id = last.stops.last()?;
        let before = last.stops.iter().filter(|other| *other == id).count() - 1;
        let index = (0..self.stops.len())
            .filter(|index| {
                let stop = &self.stops[*index];
                stop.area == Some(area) && stop.role == id.1 && stop.name == id.0
            })
            .nth(before)?;
        (self.stops[index].reachable() && self.alike(index) == last.alike).then_some(index)
    }

    /// The control `index` as the page remembers it.
    fn last(&self, index: usize) -> Last {
        let stop = &self.stops[index];
        Last {
            area: stop.area.map_or(0, |area| self.areas[area].key),
            stops: self.stops[..=index]
                .iter()
                .filter(|other| other.area == stop.area)
                .map(FoundStop::id)
                .collect(),
            alike: self.alike(index),
            dialog: self.dialog(),
            part: stop.area.is_some_and(|area| self.is_part(area)),
        }
    }

    /// Where the arrow or end `key` moves the ring in its menu or its row, `None` outside both.
    pub(super) fn along(&self, key: Named) -> Option<Place> {
        let place = self.place_along(key)?;
        Some(Place {
            along: true,
            ..place
        })
    }

    fn place_along(&self, key: Named) -> Option<Place> {
        let ring = self.ring()?;
        let area = self.stops[ring].area?;
        if self.areas[area].area == Area::Menu {
            let entries = self.entries(area);
            let at = entries.iter().position(|index| *index == ring)?;
            let count = entries.len();
            let to = match key {
                Named::ArrowUp => (at + count - 1) % count,
                Named::ArrowDown => (at + 1) % count,
                Named::Home => 0,
                Named::End => count - 1,
                _ => return None,
            };
            return Some(self.place(entries[to], None));
        }
        if self.is_part(area) || self.areas[area].area == Area::Popover {
            return Some(self.place(self.beside(area, ring, key)?, None));
        }
        let group = self
            .groups(area)
            .into_iter()
            .find(|group| group.contains(&ring))?;
        let at = group.iter().position(|index| *index == ring)?;
        let last = group.len() - 1;
        if last == 0 {
            return None;
        }
        let rows = self.stops[ring].role == Role::Row;
        let to = match key {
            Named::ArrowUp if rows => at.saturating_sub(1),
            Named::ArrowDown if rows => (at + 1).min(last),
            Named::ArrowLeft if !rows => at.saturating_sub(1),
            Named::ArrowRight if !rows => (at + 1).min(last),
            Named::Home => 0,
            Named::End => last,
            _ => return None,
        };
        Some(self.place(group[to], None))
    }

    /// The stop the arrow or end `key` leads to from the stop `ring` of a part of the page, which
    /// is itself where there is none: Left and Right in the order of the page, Up and Down to the
    /// closest one of the next row.
    fn beside(&self, area: usize, ring: usize, key: Named) -> Option<usize> {
        let entries = self.entries(area);
        let at = entries.iter().position(|index| *index == ring)?;
        let from = self.stops[ring].bounds;
        let row = |down: bool| {
            let rows = || {
                entries.iter().copied().filter(move |index| {
                    let to = self.stops[*index].bounds;
                    if down {
                        to.center_y() > from.y + from.height
                    } else {
                        to.center_y() < from.y
                    }
                })
            };
            let away =
                |index: &usize| (self.stops[*index].bounds.center_y() - from.center_y()).abs();
            let next = rows().min_by(|a, b| away(a).total_cmp(&away(b)))?;
            let next = self.stops[next].bounds;
            let across =
                |index: &usize| (self.stops[*index].bounds.center_x() - from.center_x()).abs();
            rows()
                .filter(|index| {
                    let y = self.stops[*index].bounds.center_y();
                    y >= next.y && y <= next.y + next.height
                })
                .min_by(|a, b| across(a).total_cmp(&across(b)))
        };
        // Left and Right pass the cards of a grid, not the rows of a list.
        let along = |next: usize| {
            let to = self.stops[next].bounds;
            let list = self.stops[ring].role == Role::Row && (from.x - to.x).abs() < TOUCHING;
            if list {
                ring
            } else {
                next
            }
        };
        Some(match key {
            Named::ArrowLeft => along(entries[at.saturating_sub(1)]),
            Named::ArrowRight => along(entries[(at + 1).min(entries.len() - 1)]),
            Named::ArrowUp => row(false).unwrap_or(ring),
            Named::ArrowDown => row(true).unwrap_or(ring),
            Named::Home => entries[0],
            Named::End => entries[entries.len() - 1],
            _ => return None,
        })
    }

    /// The ring on the stop `index`, scrolled into view.
    fn place(&self, index: usize, number: Option<Id>) -> Place {
        let stop = &self.stops[index];
        let mut bounds = stop.bounds;
        let mut scrolls = Vec::new();
        for scroll in stop.scrolls.iter().rev() {
            let Scroll {
                bounds: view,
                content,
                translation,
            } = &self.scrolls[*scroll];
            let by = |start: f32, length: f32, from: f32, view: f32, scrolled: f32, most: f32| {
                let (start, end) = (start - SCROLL_MARGIN, start + length + SCROLL_MARGIN);
                let wanted = if start - scrolled < from || end - start > view {
                    start - from
                } else if end - scrolled > from + view {
                    end - from - view
                } else {
                    scrolled
                };
                wanted.clamp(0.0, (most - view).max(0.0)) - scrolled
            };
            let offset = AbsoluteOffset {
                x: by(
                    bounds.x,
                    bounds.width,
                    view.x,
                    view.width,
                    translation.x,
                    content.width,
                ),
                y: by(
                    bounds.y,
                    bounds.height,
                    view.y,
                    view.height,
                    translation.y,
                    content.height,
                ),
            };
            scrolls.push((*scroll, offset));
            bounds = bounds - Vector::new(translation.x + offset.x, translation.y + offset.y);
        }
        Place {
            to: Some(Target {
                stop: index,
                text: stop.role == Role::Text,
                scrolls,
                last: self.last(index),
            }),
            reached: Reached { number },
            along: false,
            select: false,
            stops: 0,
            scrolls: 0,
            inside: false,
            text: None,
        }
    }
}

impl FoundStop {
    /// What tells it from the other stops of its area.
    fn id(&self) -> (String, Role) {
        (self.name.clone(), self.role)
    }

    /// Whether it is the chosen one of its area. A checked box is no choice among the others.
    fn is_chosen(&self) -> bool {
        self.active && self.role != Role::Check
    }

    fn reachable(&self) -> bool {
        self.enabled && (self.role == Role::Text || !self.name.is_empty())
    }

    /// `next` is another choice of the same row or the next row of the same list, which may have a
    /// gap or a heading in it.
    fn joins(&self, next: &Self) -> bool {
        let (from, to) = (self.bounds, next.bounds);
        self.role == next.role
            && match self.role {
                Role::Choice => {
                    (from.y - to.y).abs() < TOUCHING
                        && (from.x + from.width - to.x).abs() <= TOUCHING
                }
                Role::Row => (from.x - to.x).abs() < TOUCHING,
                _ => false,
            }
    }
}

impl<T> Operation<T> for Walk {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        let scroll = self.scroll.take();
        self.open_scrolls.extend(scroll);
        operate(self);
        if scroll.is_some() {
            self.open_scrolls.pop();
        }
    }

    fn container(&mut self, _id: Option<&Id>, _bounds: Rectangle) {
        self.scroll = None;
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.scroll = Some(self.scrolls.len());
        self.scrolls.push(Scroll {
            bounds,
            content,
            translation,
        });
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn TextInput) {
        let label = self.label.take();
        let (label, value) = label.map_or_else(
            || (None, state.text().to_owned()),
            |field| (Some(field.name), field.value),
        );
        let index = self.inside.unwrap_or(self.stops.len());
        if self.inside.is_none() {
            self.stops.push(FoundStop {
                area: self.area(),
                name: String::new(),
                role: Role::Text,
                active: false,
                enabled: self.unreachable == 0,
                hidden: self.unreachable > 0,
                told: self.unreachable == 0,
                greyed: false,
                label,
                words: vec![value],
                tip: None,
                help: None,
                focus: Focus::Nothing,
                bounds,
                scrolls: self.open_scrolls.clone(),
                field: None,
                opens: None,
            });
        } else if self.stops[index].role == Role::Row {
            self.read_field(bounds, label.unwrap_or_default(), value);
        } else if self.reading.is_some() {
            self.stops[index].words.push(value);
        }
        self.stops[index].field = id.cloned();
        self.text = Some(index);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if let Some(index) = self.text.take() {
            if state.is_focused() {
                self.stops[index].focus = Focus::Caret;
                self.read_caret(index);
            }
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if let Some(memory) = state.downcast_ref::<Memory>() {
            self.memory = memory.clone();
        } else if state.is::<AreaMark>() && self.unreachable > 0 {
            self.open_areas.push(None);
        } else if let Some(mark) = state.downcast_ref::<AreaMark>() {
            let around = self.area();
            let part = matches!(mark.area, Area::Part(_));
            let same = |found: &Found| part && found.key == mark.key;
            match around {
                _ if self.areas.iter().any(same) => {
                    self.open_areas.push(self.areas.iter().position(same));
                }
                Some(around)
                    if self.areas[around].area >= mark.area && !(part && self.is_part(around)) =>
                {
                    let around = &mut self.areas[around];
                    around.key = crate::dialog::key_of(&(around.key, mark.key));
                    around.enter_accepts |= mark.enter_accepts;
                    self.open_areas.push(None);
                }
                _ => {
                    self.open_areas.push(Some(self.areas.len()));
                    self.areas.push(Found {
                        area: mark.area,
                        key: mark.key,
                        enter_accepts: mark.enter_accepts,
                    });
                }
            }
        } else if state.is::<EndOfArea>() {
            self.open_areas.pop();
        } else if let Some(part) = state.downcast_ref::<Unreachable>() {
            self.unreachable += 1;
            if let Some(reading) = &mut self.reading {
                reading.silent += usize::from(!part.told);
            }
        } else if let Some(part) = state.downcast_ref::<EndOfUnreachable>() {
            self.unreachable -= 1;
            if let Some(reading) = &mut self.reading {
                reading.silent -= usize::from(!part.told);
            }
        } else if let Some(field) = state.downcast_ref::<Field>() {
            self.label = Some(field.clone());
        } else if let Some(word) = state.downcast_ref::<Said>() {
            self.read(bounds, &word.0);
        } else if let Some(help) = state.downcast_ref::<Help>() {
            self.help = Some(help.0.clone());
        } else if let Some(tip) = state.downcast_ref::<Tip>() {
            if let Some(reading) = &mut self.reading {
                reading.tips.push(tip.0.clone());
            }
        } else if state.is::<EndOfTip>() {
            if let Some(reading) = &mut self.reading {
                reading.tips.pop();
            }
        } else if state.is::<Alert>() || state.is::<EndOfAlert>() {
            if let Some(reading) = &mut self.reading {
                reading.alert = state.is::<Alert>();
            }
        } else if let Some(mark) = state.downcast_ref::<Mark>() {
            self.inside = Some(self.stops.len());
            let tip = self.reading.as_mut().and_then(|reading| {
                reading.within.push(self.stops.len());
                let told = mark.greyed || mark.role == Role::Row;
                reading.tips.last().filter(|_| told).cloned()
            });
            self.stops.push(FoundStop {
                area: self.area(),
                name: mark.name.clone(),
                role: mark.role,
                active: mark.active,
                enabled: mark.enabled && !mark.spoken && self.unreachable == 0,
                hidden: self.unreachable > 0 || mark.spoken,
                told: self.unreachable == 0,
                greyed: mark.greyed,
                label: None,
                words: Vec::new(),
                tip,
                help: self.help.take(),
                focus: if mark.ring {
                    Focus::Ring
                } else {
                    Focus::Nothing
                },
                bounds,
                scrolls: self.open_scrolls.clone(),
                field: None,
                opens: mark.opens.clone(),
            });
        } else if state.is::<EndOfStop>() {
            self.inside = None;
            if let Some(reading) = &mut self.reading {
                reading.within.pop();
            }
        }
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.read(bounds, text);
    }
}

impl Walk {
    /// The area around what is visited now.
    fn area(&self) -> Option<usize> {
        self.open_areas.iter().rev().find_map(|area| *area)
    }
}

/// Puts the ring on one stop, or the caret into a text field, and takes both from every other.
#[derive(Clone)]
pub struct Place {
    to: Option<Target>,
    reached: Reached,
    /// An arrow key moves the ring, which chooses a row it reaches.
    along: bool,
    /// Only selects the text of the field to reach, a second pass since taking the focus undoes it.
    select: bool,
    /// How many stops and scrollables were visited, counted as [`Walk`] counts them.
    stops: usize,
    scrolls: usize,
    inside: bool,
    /// Whether the text field visited now is the one to reach.
    text: Option<bool>,
}

#[derive(Clone)]
struct Target {
    stop: usize,
    /// A text field without a ring.
    text: bool,
    scrolls: Vec<(usize, AbsoluteOffset)>,
    last: Last,
}

impl Place {
    const fn nowhere() -> Self {
        Self {
            to: None,
            reached: Reached { number: None },
            along: false,
            select: false,
            stops: 0,
            scrolls: 0,
            inside: false,
            text: None,
        }
    }

    /// Counts a stop and returns whether it is the one to reach.
    fn next_stop(&mut self) -> bool {
        self.stops += 1;
        self.to.as_ref().is_some_and(|to| to.stop + 1 == self.stops)
    }
}

impl Operation<Reached> for Place {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Reached>)) {
        if self.to.is_some() {
            operate(self);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        let Some(to) = self.to.as_ref().filter(|_| !self.select) else {
            return;
        };
        if let Some((_, by)) = to.scrolls.iter().find(|(index, _)| *index == self.scrolls) {
            if by.x != 0.0 || by.y != 0.0 {
                state.scroll_by(*by, bounds, content);
            }
        }
        self.scrolls += 1;
    }

    fn text_input(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn TextInput) {
        let reached = !self.inside && self.next_stop();
        if reached && self.select {
            state.select_all();
        }
        self.text = Some(reached);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        let reached = self.text.take() == Some(true);
        if self.select {
            return;
        }
        if reached {
            state.focus();
        } else if self.to.is_some() {
            state.unfocus();
        }
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        if let Some(memory) = state.downcast_mut::<Memory>() {
            if let Some(to) = &self.to {
                memory.note(to.last.clone());
            }
        } else if let Some(mark) = state.downcast_mut::<Mark>() {
            let reached = self.next_stop();
            if !self.select {
                mark.ring = reached;
                mark.came_along = reached && (mark.came_along || self.along);
            }
            self.inside = true;
        } else if state.is::<EndOfStop>() {
            self.inside = false;
        }
    }

    fn finish(&self) -> Outcome<Reached> {
        if self.select || !self.to.as_ref().is_some_and(|to| to.text) {
            return Outcome::Some(self.reached.clone());
        }
        Outcome::Chain(Box::new(Self {
            select: true,
            stops: 0,
            scrolls: 0,
            inside: false,
            text: None,
            ..self.clone()
        }))
    }
}
