//! What a screen reader is told of the page, and the controls it asks for.

use super::super::stop::{EndOfStop, Mark};
use super::super::{Area, Memory, Reached, Role};
use super::{Focus, FoundStop, Place, Walk};
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable, TextInput};
use iced::advanced::widget::Id;
use iced::{Rectangle, Vector};
use std::any::Any;
use std::collections::HashMap;

/// A control or a text on screen, as a screen reader is told of it.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Seen {
    /// Stays the same while it is on screen.
    pub id: u64,
    /// The role of a control, `None` for a text beside the controls.
    pub role: Option<Role>,
    /// The name of a control, or the text.
    pub name: String,
    /// What a field holds with its unit, or what a control says beside its name.
    pub value: String,
    /// The area around it with the key it was marked with.
    pub area: Option<(Area, u64)>,
    /// What of it shows in the window, `None` while it is scrolled out of its list.
    pub bounds: Option<Rectangle>,
    /// It takes no press.
    pub greyed: bool,
    /// The chosen, checked or selected one, or the entry of an open submenu.
    pub active: bool,
    /// It has the ring or the caret.
    pub focused: bool,
    /// The ring reaches it, too.
    pub keyboard: bool,
    /// A notice or an error to say as it appears.
    pub alert: bool,
}

/// What a walk for a screen reader finds beside the stops.
#[derive(Clone, Default)]
pub struct Reading {
    texts: Vec<Text>,
    /// The stops around what is visited now.
    pub within: Vec<usize>,
    /// What is visited now is a notice or an error.
    pub alert: bool,
    /// How many parts around it are told nothing of.
    pub silent: usize,
    /// The tips around it.
    pub tips: Vec<String>,
}

/// A text beside the stops, or a field in a row, which is no stop of its own.
#[derive(Clone)]
struct Text {
    /// How many stops come before it.
    before: usize,
    area: Option<usize>,
    bounds: Option<Rectangle>,
    words: String,
    alert: bool,
    field: Option<InRow>,
}

/// A field in a row being renamed.
#[derive(Clone)]
struct InRow {
    /// The stop of the row.
    row: usize,
    value: String,
    caret: bool,
}

impl Walk {
    /// A walk that notes what a screen reader is told, too.
    #[must_use]
    pub fn reading() -> Self {
        Self {
            reading: Some(Reading::default()),
            ..Self::default()
        }
    }

    /// Notes `text`, which belongs to the control it is in.
    pub(super) fn read(&mut self, bounds: Rectangle, text: &str) {
        let bounds = self.on_screen(bounds, &self.open_scrolls);
        let area = self.area();
        let Some(reading) = self.reading.as_mut() else {
            return;
        };
        if reading.silent > 0 || text.trim().is_empty() {
            return;
        }
        if let Some(stop) = reading.within.last() {
            self.stops[*stop].words.push(text.to_owned());
        } else {
            reading.texts.push(Text {
                before: self.stops.len(),
                area,
                bounds,
                words: text.to_owned(),
                alert: reading.alert,
                field: None,
            });
        }
    }

    /// Notes the field `name` with the text `value` in the row visited now.
    pub(super) fn read_field(&mut self, bounds: Rectangle, name: String, value: String) {
        let bounds = self.on_screen(bounds, &self.open_scrolls);
        let (area, before) = (self.area(), self.stops.len());
        let Some(reading) = self.reading.as_mut().filter(|reading| reading.silent == 0) else {
            return;
        };
        reading.texts.push(Text {
            before,
            area,
            bounds,
            words: name,
            alert: false,
            field: before.checked_sub(1).map(|row| InRow {
                row,
                value,
                caret: false,
            }),
        });
    }

    /// Notes that the field in the row `row` has the caret.
    pub(super) fn read_caret(&mut self, row: usize) {
        let texts = self.reading.iter_mut().flat_map(|r| &mut r.texts);
        for field in texts.filter_map(|text| text.field.as_mut()) {
            field.caret |= field.row == row;
        }
    }

    /// What of `bounds` shows through the scrollables around it.
    fn on_screen(&self, bounds: Rectangle, scrolls: &[usize]) -> Option<Rectangle> {
        scrolls.iter().rev().try_fold(bounds, |bounds, scroll| {
            let scroll = &self.scrolls[*scroll];
            (bounds - scroll.translation).intersection(&scroll.bounds)
        })
    }

    /// The notices and errors on the page, also those a dialog covers.
    pub(crate) fn alerts(&self) -> Vec<&str> {
        let texts = self.reading.iter().flat_map(|reading| &reading.texts);
        texts
            .filter(|text| text.alert)
            .map(|text| text.words.as_str())
            .collect()
    }

    /// Everything that can be used now in the order the page draws it, each control with its stop.
    #[must_use]
    pub fn seen(&self) -> Vec<(Option<usize>, Seen)> {
        let open = self.open();
        let covered = self
            .top()
            .is_some_and(|top| self.areas[top].area >= Area::Modal);
        let told = |area: Option<usize>| area.map_or(!covered, |area| open.contains(&area));
        let key =
            |area: Option<usize>| area.map(|area| (self.areas[area].area, self.areas[area].key));
        let mut seen = Vec::new();
        let texts = self.reading.as_ref().map(|reading| &reading.texts);
        let mut texts = texts.into_iter().flatten().peekable();
        for index in 0..=self.stops.len() {
            while let Some(text) = texts.next_if(|text| text.before <= index) {
                if told(text.area) {
                    let area = key(text.area);
                    seen.push((None, Seen::text(text, area)));
                }
            }
            let Some(stop) = self.stops.get(index) else {
                break;
            };
            let name = stop.label.as_ref().unwrap_or(&stop.name);
            if !stop.told || !told(stop.area) || (name.is_empty() && stop.role != Role::Text) {
                continue;
            }
            seen.push((
                Some(index),
                Seen {
                    id: 0,
                    role: Some(stop.role),
                    name: name.clone(),
                    value: value(stop, name),
                    area: key(stop.area),
                    bounds: self.on_screen(stop.bounds, &stop.scrolls),
                    greyed: stop.greyed,
                    active: stop.active,
                    focused: stop.focus != Focus::Nothing,
                    keyboard: stop.reachable(),
                    alert: false,
                },
            ));
        }
        let mut alike: HashMap<u64, usize> = HashMap::new();
        for (_, seen) in &mut seen {
            let role = seen.role.map(|role| role as u8);
            let key = crate::dialog::key_of(&(&seen.name, role, seen.area.map(|(_, key)| key)));
            let before = alike.entry(key).or_default();
            seen.id = crate::dialog::key_of(&(key, *before));
            *before += 1;
        }
        seen
    }
}

impl Seen {
    /// Whether text is typed into it.
    pub(crate) const fn is_field(&self) -> bool {
        matches!(self.role, Some(Role::Number | Role::Text))
    }

    fn text(text: &Text, area: Option<(Area, u64)>) -> Self {
        Self {
            id: 0,
            role: text.field.as_ref().map(|_| Role::Text),
            name: text.words.clone(),
            value: (text.field.as_ref()).map_or_else(String::new, |field| field.value.clone()),
            area,
            bounds: text.bounds,
            greyed: false,
            active: false,
            focused: text.field.as_ref().is_some_and(|field| field.caret),
            keyboard: false,
            alert: text.alert,
        }
    }
}

/// What the control `stop` called `name` says beside its name.
fn value(stop: &FoundStop, name: &str) -> String {
    let (words, between) = match stop.role {
        Role::Text => return stop.words.concat(),
        Role::Number | Role::Slider => (stop.words.as_slice(), " "),
        Role::Row | Role::Button => (stop.words.as_slice(), ", "),
        Role::Choice | Role::Check => (&[][..], ", "),
    };
    let tip = stop.tip.iter().chain(&stop.help);
    let tip = tip.filter(|_| stop.role != Role::Number);
    // What changes under the pointer may be drawn twice.
    let mut told: Vec<&str> = Vec::new();
    for word in words.iter().chain(tip) {
        if !names(word, name) && !told.contains(&word.as_str()) {
            told.push(word);
        }
    }
    told.join(between)
}

/// Whether `word` is `name`, also cut in the middle to fit.
fn names(word: &str, name: &str) -> bool {
    let cut = word.split_once('\u{2026}');
    word == name || cut.is_some_and(|(start, end)| name.starts_with(start) && name.ends_with(end))
}

/// Finds the control a screen reader knows by its [`Seen::id`], to give it the ring and press it.
pub struct Ask {
    walk: Walk,
    id: u64,
    press: bool,
}

impl Ask {
    pub fn new(id: u64, press: bool) -> Self {
        Self {
            walk: Walk::reading(),
            id,
            press,
        }
    }

    /// What the page has to do for it.
    fn answer(&self) -> Option<Answer> {
        let seen = self.walk.seen();
        let (stop, seen) = seen.into_iter().find(|(_, seen)| seen.id == self.id)?;
        let stop = stop.filter(|_| !(seen.greyed && self.press))?;
        Some(Answer {
            press: self.press.then_some(stop),
            stops: 0,
            inside: false,
            ring: if self.press && seen.role == Some(Role::Number) {
                Ring::Caret
            } else if seen.keyboard {
                Ring::To(self.walk.place(stop, None))
            } else {
                Ring::Stays
            },
        })
    }
}

impl Operation<Reached> for Ask {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Reached>)) {
        self.walk.traverse(operate);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        Operation::<Reached>::container(&mut self.walk, id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        Operation::<Reached>::scrollable(
            &mut self.walk,
            id,
            bounds,
            content_bounds,
            translation,
            state,
        );
    }

    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        Operation::<Reached>::focusable(&mut self.walk, id, bounds, state);
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn TextInput) {
        Operation::<Reached>::text_input(&mut self.walk, id, bounds, state);
    }

    fn text(&mut self, id: Option<&Id>, bounds: Rectangle, text: &str) {
        Operation::<Reached>::text(&mut self.walk, id, bounds, text);
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        Operation::<Reached>::custom(&mut self.walk, id, bounds, state);
    }

    fn finish(&self) -> Outcome<Reached> {
        self.answer()
            .map_or(Outcome::None, |answer| Outcome::Chain(Box::new(answer)))
    }
}

/// Has a control pressed, then puts the ring on it.
struct Answer {
    press: Option<usize>,
    /// How many stops were visited, counted as [`Walk`] counts them.
    stops: usize,
    inside: bool,
    ring: Ring,
}

/// Where the ring goes for a screen reader.
enum Ring {
    To(Place),
    /// The control is out of its reach.
    Stays,
    /// Away, since the field of a number opens.
    Caret,
}

impl Operation<Reached> for Answer {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Reached>)) {
        operate(self);
    }

    fn text_input(&mut self, _id: Option<&Id>, _bounds: Rectangle, _state: &mut dyn TextInput) {
        self.stops += usize::from(!self.inside);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        if let Some(mark) = state.downcast_mut::<Mark>() {
            mark.asked |= self.press == Some(self.stops);
            mark.ring &= !matches!(self.ring, Ring::Caret);
            self.stops += 1;
            self.inside = true;
        } else if state.is::<EndOfStop>() {
            self.inside = false;
        } else if let Some(memory) = state.downcast_mut::<Memory>() {
            memory.last.take_if(|_| matches!(self.ring, Ring::Caret));
        }
    }

    fn finish(&self) -> Outcome<Reached> {
        match &self.ring {
            Ring::To(place) => Outcome::Chain(Box::new(place.clone())),
            Ring::Stays | Ring::Caret => Outcome::None,
        }
    }
}
