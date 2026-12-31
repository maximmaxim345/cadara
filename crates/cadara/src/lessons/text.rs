//! The texts of the lessons, one file per language.

use super::parts::Part;
use icara::pointer::{tap_word, words_for_finger};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// The English texts, which every step has.
static ENGLISH: LazyLock<Texts> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/lessons/en.json"))
        .expect("the bundled lesson texts are valid")
});

pub fn texts() -> &'static Texts {
    &ENGLISH
}

#[derive(Debug, Deserialize)]
pub struct Texts {
    pub offer: Offer,
    pub list: List,
    pub skip: String,
    pub incomplete: StepText,
    /// The link that points at the control the step names.
    pub show_me: String,
    pub done: String,
    /// Lines above a step's text while the user is somewhere the text doesn't fit.
    pub hints: BTreeMap<String, Words>,
    pub lessons: BTreeMap<String, LessonText>,
}

#[derive(Debug, Deserialize)]
pub struct Offer {
    pub title: String,
    pub text: String,
    pub accept: String,
    pub decline: String,
}

/// The Learning Center on the Projects page.
#[derive(Debug, Deserialize)]
pub struct List {
    pub title: String,
    /// How long a lesson takes, `{minutes}` standing for the number.
    pub time: String,
    pub done: String,
    pub start: String,
    /// The step a lesson goes on at, `{step}` standing for its number and the count.
    pub go_on: String,
    pub again: String,
}

#[derive(Debug, Deserialize)]
pub struct LessonText {
    pub title: String,
    pub summary: String,
    pub minutes: u32,
    /// The names of the parts it places, made beside its document.
    #[serde(default)]
    pub parts: BTreeMap<Part, String>,
    pub steps: BTreeMap<String, StepText>,
    pub end: StepText,
}

#[derive(Debug, Deserialize)]
pub struct StepText {
    pub title: String,
    #[serde(flatten)]
    pub words: Words,
    /// The words in place of the step's own in some states of the part.
    #[serde(default)]
    pub when: BTreeMap<String, Words>,
}

/// A text for a mouse and a keyboard, each `[label]` in it naming a control, and one for fingers
/// where another word for click is not enough.
#[derive(Debug, Deserialize)]
pub struct Words {
    mouse: String,
    /// `None` where [`tap_word`] makes the mouse text fit fingers.
    touch: Option<String>,
}

impl Words {
    /// The text for the pointer used last.
    pub fn now(&self) -> Cow<'_, str> {
        match &self.touch {
            Some(touch) if words_for_finger() => touch.into(),
            _ => tap_word(&self.mouse),
        }
    }
}
