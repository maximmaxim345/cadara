//! Finding the stops on screen, and moving the ring to one of them.

use super::area::{AreaMark, EndOfArea, EndOfUnreachable, Unreachable};
use super::stop::{EndOfStop, Mark};
use super::{Area, Back, Direction, Last, Memory, Reached, Role, Shown};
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
    /// The areas around what is visited now, `None` for one inside an area at least as high.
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
struct FoundStop {
    area: Option<usize>,
    name: String,
    role: Role,
    active: bool,
    enabled: bool,
    focus: Focus,
    bounds: Rectangle,
    /// The scrollables around it, the outermost first.
    scrolls: Vec<usize>,
    /// The text field in it.
    field: Option<Id>,
}

/// What of the keyboard a stop has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Nothing,
    Ring,
    /// The text field in it has the caret.
    Caret,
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
            if stop.area != Some(area) {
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

    /// The stop with the ring, as long as it is still the control the ring was put on.
    pub(super) fn ring(&self) -> Option<usize> {
        self.holding()
            .filter(|index| self.stops[*index].area == self.top())
    }

    /// The control the ring was put on, also under an area that opened since.
    fn holding(&self) -> Option<usize> {
        let index = self
            .stops
            .iter()
            .position(|stop| stop.focus == Focus::Ring)?;
        let last = self.memory.last.as_ref()?;
        let stop = &self.stops[index];
        let holds = stop.enabled
            && self.areas[stop.area?].key == last.area
            && self.alike(index) == last.alike;
        holds.then_some(index)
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

    /// The stop `index` as [`super::shown`] tells of it.
    pub(super) fn shown(&self, index: usize) -> Option<Shown> {
        let stop = &self.stops[index];
        let area = &self.areas[stop.area?];
        Some(Shown {
            name: stop.name.clone(),
            role: stop.role,
            area: area.area,
            enter_accepts: area.enter_accepts,
            key: area.key,
        })
    }

    /// How many stops of its area share the name of the stop `index`.
    fn alike(&self, index: usize) -> usize {
        let of = &self.stops[index];
        self.stops
            .iter()
            .filter(|stop| stop.area == of.area && stop.name == of.name)
            .count()
    }

    /// Where the ring goes one stop on, see [`super::step`].
    pub(super) fn step(&self, direction: Direction, from: Option<&Id>, leave: bool) -> Place {
        let Some(area) = self.top() else {
            return Place::nowhere();
        };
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
            .find(|index| self.stops[*index].active)
            .unwrap_or(groups[next][0]);
        let number = self
            .number_from(&groups, next)
            .and_then(|number| self.stops[number].field.clone());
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

    /// The ring on the next number after it, `None` without one.
    pub(super) fn to_number(&self) -> Option<Place> {
        let ring = self.ring()?;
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
            Some(Area::Dialog) | None => false,
        }
    }

    /// Whether the area the ring was last in is gone, as after its dialog closed.
    pub(super) fn left_area(&self) -> bool {
        self.memory
            .last
            .as_ref()
            .is_some_and(|last| self.areas.iter().all(|area| area.key != last.area))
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
        let (_, before) = last.names.split_last()?;
        let left = before.iter().rev().find_map(|name| {
            self.stops
                .iter()
                .rposition(|stop| stop.area == Some(area) && stop.name == *name)
        });
        Some(Start::Before(left.map_or(0, |left| {
            groups.partition_point(|group| group[0] <= left)
        })))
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
            if area == top || over.0 == Area::Dialog {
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
            if id == over {
                let place = self.find(top, &left.to).map(|stop| self.place(stop, None));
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
            stop.active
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
        let name = last.names.last()?;
        let before = last.names.iter().filter(|other| *other == name).count() - 1;
        let index = (0..self.stops.len())
            .filter(|index| {
                let stop = &self.stops[*index];
                stop.area == Some(area) && stop.name == *name
            })
            .nth(before)?;
        (self.stops[index].reachable() && self.alike(index) == last.alike).then_some(index)
    }

    /// The control `index` as the page remembers it.
    fn last(&self, index: usize) -> Last {
        let stop = &self.stops[index];
        Last {
            area: stop.area.map_or(0, |area| self.areas[area].key),
            names: self.stops[..=index]
                .iter()
                .filter(|other| other.area == stop.area)
                .map(|other| other.name.clone())
                .collect(),
            alike: self.alike(index),
        }
    }

    /// Where the arrow or end `key` moves the ring in its menu or its row, `None` outside both.
    pub(super) fn along(&self, key: Named) -> Option<Place> {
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
        let group = self
            .groups(area)
            .into_iter()
            .find(|group| group.contains(&ring))?;
        let at = group.iter().position(|index| *index == ring)?;
        let last = group.len() - 1;
        if last == 0 {
            return None;
        }
        let to = match key {
            Named::ArrowLeft => at.saturating_sub(1),
            Named::ArrowRight => (at + 1).min(last),
            Named::Home => 0,
            Named::End => last,
            _ => return None,
        };
        Some(self.place(group[to], None))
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
            select: false,
            stops: 0,
            scrolls: 0,
            inside: false,
            text: None,
        }
    }
}

impl FoundStop {
    fn reachable(&self) -> bool {
        self.enabled && (self.role == Role::Text || !self.name.is_empty())
    }

    /// `next` is another choice of the same row.
    fn joins(&self, next: &Self) -> bool {
        self.role == Role::Choice
            && next.role == Role::Choice
            && (self.bounds.y - next.bounds.y).abs() < TOUCHING
            && (self.bounds.x + self.bounds.width - next.bounds.x).abs() <= TOUCHING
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

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, _state: &mut dyn TextInput) {
        let index = self.inside.unwrap_or(self.stops.len());
        if self.inside.is_none() {
            self.stops.push(FoundStop {
                area: self.area(),
                name: String::new(),
                role: Role::Text,
                active: false,
                enabled: self.unreachable == 0,
                focus: Focus::Nothing,
                bounds,
                scrolls: self.open_scrolls.clone(),
                field: None,
            });
        }
        self.stops[index].field = id.cloned();
        self.text = Some(index);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if let Some(index) = self.text.take() {
            if state.is_focused() {
                self.stops[index].focus = Focus::Caret;
            }
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if let Some(memory) = state.downcast_ref::<Memory>() {
            self.memory = memory.clone();
        } else if let Some(mark) = state.downcast_ref::<AreaMark>() {
            let around = self.area();
            match around {
                Some(around) if self.areas[around].area >= mark.area => {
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
        } else if state.is::<Unreachable>() {
            self.unreachable += 1;
        } else if state.is::<EndOfUnreachable>() {
            self.unreachable -= 1;
        } else if let Some(mark) = state.downcast_ref::<Mark>() {
            self.inside = Some(self.stops.len());
            self.stops.push(FoundStop {
                area: self.area(),
                name: mark.name.clone(),
                role: mark.role,
                active: mark.active,
                enabled: mark.enabled && self.unreachable == 0,
                focus: if mark.ring {
                    Focus::Ring
                } else {
                    Focus::Nothing
                },
                bounds,
                scrolls: self.open_scrolls.clone(),
                field: None,
            });
        } else if state.is::<EndOfStop>() {
            self.inside = None;
        }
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
                memory.last = Some(to.last.clone());
            }
        } else if let Some(mark) = state.downcast_mut::<Mark>() {
            let reached = self.next_stop();
            if !self.select {
                mark.ring = reached;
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
