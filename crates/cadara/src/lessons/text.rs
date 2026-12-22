//! The texts of the lessons, one file per language.

use serde::Deserialize;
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
    pub skip: String,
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

#[derive(Debug, Deserialize)]
pub struct LessonText {
    pub title: String,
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

/// A text for a mouse or touchpad and one for fingers, each `[label]` in it naming a control.
#[derive(Debug, Deserialize)]
pub struct Words {
    mouse: String,
    /// `None` where the mouse text fits fingers too.
    touch: Option<String>,
}

impl Words {
    /// The text for the pointer used last.
    pub fn now(&self) -> &str {
        match icara::pointer::last_kind() {
            icara::pointer::Kind::Touch => self.touch.as_deref().unwrap_or(&self.mouse),
            icara::pointer::Kind::Mouse => &self.mouse,
        }
    }
}
