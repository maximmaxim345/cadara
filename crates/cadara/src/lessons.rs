//! The guided lessons: what each step asks of the part, the step on screen and the offer.
//!
//! A lesson runs in an ordinary document. Its steps look at the part as it stands, so any way of
//! reaching a step's goal counts, and only what passes is saved in the library state.

pub mod around;
pub mod card;
mod list;
mod parts;
mod text;

use crate::workspaces::{ASSEMBLY, PART};
use crate::{home, App, Message};
use project::DataId;
use workspace::Facts;
use workspace_kit::kinds::Kind;
use workspace_kit::ui::lessons::{LessonsState, OpenLesson};
use workspace_kit::ui::library;

/// The widget id of the card in the corner of the page, a lesson's or a goal's.
pub const CARD_ID: &str = "lesson-card";
/// The size the card is taken for before it was on screen.
const USUAL_SIZE: iced::Size = iced::Size::new(260.0, 205.0);
/// The size of the opened card on a phone at the step with the longest text. A step that comes up
/// again at the end can be a line or two taller.
const OPENED_SIZE: iced::Size = iced::Size::new(260.0, 225.0);
/// Degrees the camera turns before the user has looked around.
const TURN: f32 = 8.0;
/// Thousandths a number moves before it counts as another one.
const CHANGED: u64 = 10;

pub struct Lesson {
    pub id: &'static str,
    icon: icara::Icon,
    /// The kind of document it runs in.
    kind: Kind,
    pub steps: &'static [Step],
}

pub struct Step {
    pub id: &'static str,
    goal: Goal,
    guide: Guide,
    /// The title of the dialog its text leads through, `None` without one.
    dialog: Option<&'static str>,
}

/// What makes a step done.
#[derive(Clone, Copy)]
enum Goal {
    /// The part meets it now, so Undo opens the step again.
    Part(fn(&Facts) -> bool),
    /// The camera turned since the last sketch closed, which stays done.
    LookAround,
    /// This number, in thousandths of its unit, changed since it was first there, which stays done.
    Change(fn(&Facts) -> Option<i64>),
}

/// What a step guides to, which decides its text and the lines above it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Guide {
    Sketch,
    /// A shape in the open sketch.
    Outline,
    /// A hole, drawn in the sketch or drilled once the part is solid.
    Hole,
    Extrude,
    /// Something done to the solid, outside any sketch.
    Solid,
    /// Another number in the sketch of the solid.
    Resize,
    /// A row of the Parameters list.
    Parameter,
    /// Another value for the parameter sizes read.
    Retune,
    /// Rules and dimensions in the sketch.
    Dimension,
    /// Copies of a hole or cut.
    Repeat,
    /// A sketch on a face of the solid, which a step then uses.
    OnFace,
    /// A part put into an assembly.
    Place,
    /// A joint that lets one part turn on another.
    Join,
    /// A joint that holds the third part on the two joined before.
    Hold,
    /// A drag on a part that a joint lets turn.
    Swing,
}

const START_SKETCH: Step = Step {
    id: "start-sketch",
    goal: Goal::Part(|facts| facts.sketches > 0),
    guide: Guide::Sketch,
    dialog: None,
};
const OUTLINE: Step = Step {
    id: "outline",
    goal: Goal::Part(|facts| facts.closed_shapes > 0),
    guide: Guide::Outline,
    dialog: None,
};
const SOLID: Step = Step {
    id: "solid",
    goal: Goal::Part(|facts| facts.solids > 0),
    guide: Guide::Extrude,
    dialog: Some("Extrude"),
};

/// The first lesson: a plate with a hole and two round corners.
const KEY_TAG: Lesson = Lesson {
    id: "key-tag",
    icon: icara::Icon::KeyTag,
    kind: PART,
    steps: &[
        START_SKETCH,
        OUTLINE,
        Step {
            id: "hole",
            goal: Goal::Part(|facts| facts.openings > 0),
            guide: Guide::Hole,
            dialog: Some("Hole"),
        },
        SOLID,
        Step {
            id: "look-around",
            goal: Goal::LookAround,
            guide: Guide::Solid,
            dialog: None,
        },
        Step {
            id: "round",
            goal: Goal::Part(|facts| facts.rounded > 0 && facts.solids > 0),
            guide: Guide::Solid,
            dialog: Some("Fillet"),
        },
        Step {
            id: "resize",
            goal: Goal::Change(|facts| facts.size_um),
            guide: Guide::Resize,
            dialog: None,
        },
    ],
};

/// Rules, dimensions and a parameter that sets two of them.
const SHELF_BRACKET: Lesson = Lesson {
    id: "shelf-bracket",
    icon: icara::Icon::ShelfBracket,
    kind: PART,
    steps: &[
        Step {
            id: "parameter",
            goal: Goal::Part(|facts| facts.parameter.is_some()),
            guide: Guide::Parameter,
            dialog: None,
        },
        START_SKETCH,
        OUTLINE,
        Step {
            id: "equal",
            goal: Goal::Part(|facts| facts.equal_lengths > 0),
            guide: Guide::Dimension,
            dialog: None,
        },
        Step {
            id: "length",
            goal: Goal::Part(|facts| facts.dimensions > 0),
            guide: Guide::Dimension,
            dialog: None,
        },
        Step {
            id: "thickness",
            goal: Goal::Part(|facts| facts.parameter.as_ref().is_some_and(|p| p.sizes > 1)),
            guide: Guide::Dimension,
            dialog: None,
        },
        SOLID,
        Step {
            id: "retune",
            goal: Goal::Change(|facts| {
                let read = facts.parameter.as_ref();
                let read = read.filter(|p| p.sizes > 0 && facts.solids > 0);
                read.map(|p| p.thousandths)
            }),
            guide: Guide::Retune,
            dialog: None,
        },
    ],
};

/// A hollow plate with a row of holes and a cut from a sketch on its floor.
const WALL_PLATE: Lesson = Lesson {
    id: "wall-plate",
    icon: icara::Icon::WallPlate,
    kind: PART,
    steps: &[
        START_SKETCH,
        OUTLINE,
        SOLID,
        Step {
            id: "hollow",
            goal: Goal::Part(|facts| facts.shells > 0),
            guide: Guide::Solid,
            dialog: Some("Shell"),
        },
        Step {
            id: "drill",
            goal: Goal::Part(|facts| facts.cut.is_some()),
            guide: Guide::Solid,
            dialog: Some("Hole"),
        },
        Step {
            id: "row",
            goal: Goal::Part(|facts| facts.rows > 0),
            guide: Guide::Repeat,
            dialog: Some("Pattern"),
        },
        Step {
            id: "opening",
            goal: Goal::Part(|facts| facts.on_faces > 0),
            guide: Guide::OnFace,
            dialog: Some("Extrude"),
        },
    ],
};

/// A round part turned from half its outline.
const KNOB: Lesson = Lesson {
    id: "knob",
    icon: icara::Icon::Knob,
    kind: PART,
    steps: &[
        START_SKETCH,
        OUTLINE,
        Step {
            id: "turn",
            goal: Goal::Part(|facts| facts.turned > 0),
            guide: Guide::Extrude,
            dialog: Some("Revolve"),
        },
        Step {
            id: "chamfer",
            goal: Goal::Part(|facts| facts.rounded > 0 && facts.solids > 0),
            guide: Guide::Solid,
            dialog: Some("Chamfer"),
        },
        Step {
            id: "shaft",
            goal: Goal::Part(|facts| facts.openings > 0),
            guide: Guide::Solid,
            dialog: Some("Hole"),
        },
    ],
};

/// Two leaves that turn on a pin, in an assembly.
const HINGE: Lesson = Lesson {
    id: "hinge",
    icon: icara::Icon::Hinge,
    kind: ASSEMBLY,
    steps: &[
        Step {
            id: "insert",
            goal: Goal::Part(|facts| facts.instances > 0),
            guide: Guide::Place,
            dialog: Some("Insert"),
        },
        Step {
            id: "second",
            goal: Goal::Part(|facts| facts.instances > 1),
            guide: Guide::Place,
            dialog: Some("Insert"),
        },
        Step {
            id: "joint",
            goal: Goal::Part(|facts| facts.turn.is_some()),
            guide: Guide::Join,
            dialog: Some("Joint"),
        },
        Step {
            id: "pin",
            goal: Goal::Part(|facts| facts.instances > 2),
            guide: Guide::Place,
            dialog: Some("Insert"),
        },
        Step {
            id: "seat",
            goal: Goal::Part(|facts| facts.joined > 2),
            guide: Guide::Hold,
            dialog: Some("Joint"),
        },
        Step {
            id: "swing",
            goal: Goal::Change(|facts| facts.turn),
            guide: Guide::Swing,
            dialog: None,
        },
    ],
};

/// The lessons in the order the Learning Center lists them.
const LESSONS: &[Lesson] = &[KEY_TAG, SHELF_BRACKET, WALL_PLATE, KNOB, HINGE];

/// The lesson a first launch offers.
const FIRST: Lesson = KEY_TAG;

fn lesson(id: &str) -> Option<&'static Lesson> {
    LESSONS.iter().find(|lesson| lesson.id == id)
}

#[derive(Debug, Clone)]
pub enum LessonMessage {
    /// Starts this lesson in the part on screen.
    Start(&'static str),
    /// Goes on with this lesson where it was left, or starts it in a new part.
    Open(&'static str),
    /// Closes the offer for good.
    Decline,
    /// Leaves the step on screen open and goes on.
    Skip,
    /// Closes the card until `Show lesson`.
    Hide,
    Show,
    /// Draws a ring around the control the step names.
    ShowMe,
    /// The control the step names came to the page or went, or a press ends its ring.
    Pointed(icara::Pointed),
    /// Opens the card on a phone, or folds it to its line.
    Unfold(bool),
    /// The card lies here, and the view is framed beside it where it `covers` the view.
    Measured {
        card: iced::Rectangle,
        covers: bool,
    },
    /// Ends the finished lesson.
    Done,
    /// Offers the lesson as a first launch does.
    #[cfg(debug_driver)]
    Offer,
}

/// The message the debug driver's `msg lesson:NAME` sends, `start:ID` and `open:ID` for another lesson than the first.
#[cfg(debug_driver)]
pub fn debug_message(name: &str) -> Option<LessonMessage> {
    if let Some((verb, id)) = name.split_once(':') {
        let id = lesson(id)?.id;
        return match verb {
            "start" => Some(LessonMessage::Start(id)),
            "open" => Some(LessonMessage::Open(id)),
            _ => None,
        };
    }
    Some(match name {
        "start" => LessonMessage::Start(FIRST.id),
        "open" => LessonMessage::Open(FIRST.id),
        "offer" => LessonMessage::Offer,
        "decline" => LessonMessage::Decline,
        "skip" => LessonMessage::Skip,
        "hide" => LessonMessage::Hide,
        "show" => LessonMessage::Show,
        "showme" => LessonMessage::ShowMe,
        "unfold" => LessonMessage::Unfold(true),
        "fold" => LessonMessage::Unfold(false),
        "done" => LessonMessage::Done,
        _ => return None,
    })
}

/// The lesson of the tab on screen and what the shell keeps of all of them.
#[derive(Default)]
pub struct Lessons {
    pub state: LessonsState,
    /// The library state could not be written, so `state` is ahead of it until the app closes.
    unsaved: bool,
    /// What the card shows, `None` without a card.
    pub shown: Option<Shown>,
    /// The card is open on a phone, not folded to a line.
    unfolded: bool,
    /// Where a control the step names lies in the window, while the page shows one.
    control: Option<iced::Rectangle>,
    /// The ring around that control shows.
    ringed: bool,
    /// How often this text was asked for its controls, one after the other.
    asked: usize,
    /// The size the card last had where the view is framed beside it, `None` before the first.
    measured: Option<iced::Size>,
    /// The parts the offer was on screen in since the app started.
    offered: std::collections::HashSet<DataId>,
    /// Where the camera looked in this part once its last sketch closed.
    looked: Option<(DataId, [f32; 3])>,
}

/// What the card shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Offer,
    Step {
        lesson: &'static str,
        at: usize,
        /// Which steps are done.
        done: Vec<bool>,
        /// The step comes up a second time, at the end.
        again: bool,
        facts: Box<Facts>,
    },
    End {
        lesson: &'static str,
        done: Vec<bool>,
    },
}

impl Lessons {
    /// The lessons `state` keeps, with the offer when a first launch starts them.
    pub fn new(state: LessonsState) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    /// The size of the card the view is framed beside, its last one until the card on screen is
    /// measured, `None` in a sketch, which the card never moves.
    pub fn cover(&self) -> Option<iced::Size> {
        let sketching = matches!(&self.shown, Some(Shown::Step { facts, .. }) if facts.sketching);
        (self.shown.is_some() && !sketching).then(|| self.measured.unwrap_or(USUAL_SIZE))
    }

    /// The size the card on a phone has once opened, whatever its step, `None` in a sketch. The
    /// view leaves it free while the card is folded, so opening the card covers no part.
    pub fn opened(&self) -> Option<iced::Size> {
        self.cover().map(|_| OPENED_SIZE)
    }
}

/// The step a lesson is at and whether it comes up a second time, `None` at its end.
///
/// It is the first open one after the last the part meets, so nobody is sent back in the middle.
/// Those left open before it come up once more at the end. A step the part can't show is never
/// passed over by a later one.
fn current(lesson: &Lesson, open: &OpenLesson, done: &[bool]) -> Option<(usize, bool)> {
    let steps = || lesson.steps.iter().zip(done).enumerate();
    let after = steps()
        .filter(|(_, (step, done))| **done && matches!(step.goal, Goal::Part(_)))
        .map(|(at, _)| at + 1)
        .next_back()
        .unwrap_or(0);
    let left =
        |(_, (step, done)): &(usize, (&Step, &bool))| !**done && !open.passed.contains(step.id);
    let comes = |at: usize, step: &Step| at >= after || !matches!(step.goal, Goal::Part(_));
    steps()
        .filter(left)
        .filter(|(at, (step, _))| comes(*at, step))
        .find(|(_, (step, _))| !open.skipped.contains(step.id))
        .map(|(at, _)| (at, false))
        .or_else(|| steps().find(left).map(|(at, _)| (at, true)))
}

fn turned(from: [f32; 3], to: [f32; 3]) -> bool {
    let angle = glam::Vec3::from_array(from).angle_between(glam::Vec3::from_array(to));
    angle.to_degrees() >= TURN
}

impl App {
    /// Offers the first lesson in the next empty part.
    pub(crate) fn offer_lessons(&mut self) {
        self.change_lessons(|state| state.offer = true);
    }

    /// Changes the saved lessons, in memory too when the library state can't be written.
    fn change_lessons(&mut self, change: impl Fn(&mut LessonsState)) {
        change(&mut self.lessons.state);
        match library::change_lessons(&storage::layout::projects_root(), &change) {
            Ok(saved) if !self.lessons.unsaved => self.lessons.state = saved,
            Ok(_) => {}
            Err(e) => {
                if !std::mem::replace(&mut self.lessons.unsaved, true) {
                    self.report_file_error(format!("Saving the lesson failed. {e}"));
                }
            }
        }
    }

    /// Reads the saved lessons again after projects or documents moved or went.
    pub(crate) fn reload_lessons(&mut self) {
        if !self.lessons.unsaved {
            self.lessons.state = library::load_state(&storage::layout::projects_root()).lessons;
        }
    }

    /// How the library state names the document and data of the tab on screen, `None` while it
    /// edits a part in place or shows an earlier state in History.
    fn lesson_place(&self) -> Option<(String, project::DocumentId, DataId)> {
        let tab = self.tab().filter(|tab| {
            self.active_tab == home::ActiveTab::Document
                && tab.host.is_none()
                && tab.history.is_none()
        })?;
        let path = library::relative(&storage::layout::projects_root(), &tab.path);
        Some((path, tab.document, tab.data))
    }

    /// The lesson under way in the tab on screen, also a hidden one.
    fn open_lesson(&self) -> Option<(&'static Lesson, &OpenLesson)> {
        let (path, document, data) = self.lesson_place()?;
        self.lessons
            .state
            .open
            .iter()
            .filter(|open| open.runs_in(&path, document, data))
            .find_map(|open| Some((lesson(&open.lesson)?, open)))
    }

    /// Changes the saved lesson of the tab on screen.
    fn change_open_lesson(&mut self, change: impl Fn(&mut OpenLesson)) {
        let Some((path, document, data)) = self.lesson_place() else {
            return;
        };
        self.change_lessons(|state| {
            state
                .open
                .iter_mut()
                .filter(|open| open.runs_in(&path, document, data))
                .for_each(&change);
        });
    }

    /// Whether the title menu offers to show the lesson again.
    pub(crate) fn lesson_hidden(&self) -> bool {
        self.open_lesson().is_some_and(|(_, open)| open.hidden)
    }

    /// Looks at the part on screen for the lesson running in it, or for whether to offer one.
    pub(crate) fn sync_lesson(&mut self) {
        let before = self.lessons.shown.take();
        let place = self.lesson_place();
        if place.is_none() {
            self.lessons.control = None;
        }
        let running = self
            .open_lesson()
            .filter(|(_, open)| !open.hidden)
            .map(|(lesson, open)| (lesson, open.clone()));
        if running.is_none() && !self.lessons.state.offer {
            return;
        }
        let Some((_, _, data)) = place else {
            return;
        };
        let Some((workspace, show)) = self.shown_workspace() else {
            return;
        };
        let part = workspace.kind() == crate::workspaces::PART;
        let facts = workspace.facts(show);
        let shown = match running {
            Some((lesson, open)) => Some(self.lesson_step(lesson, &open, data, &facts)),
            None if self.knows_sketching(&facts, data) => {
                self.change_lessons(|state| state.offer = false);
                None
            }
            // A card still to be read may tell of a sketch.
            None if self.reads_cards() => None,
            None => (part && !facts.started).then_some(Shown::Offer),
        };
        if shown == Some(Shown::Offer) {
            self.lessons.offered.insert(data);
        }
        if matches!(shown, Some(Shown::End { .. })) && !matches!(before, Some(Shown::End { .. })) {
            self.lessons.unfolded = true;
        }
        if shown != before {
            self.lessons.ringed = false;
            if self.said(shown.as_ref()) != self.said(before.as_ref()) {
                self.lessons.asked = 0;
            }
        }
        self.lessons.shown = shown;
    }

    /// The step `shown` is at and the text the card has for it.
    fn said(&self, shown: Option<&Shown>) -> Option<(&'static str, usize, String)> {
        let named = self.lessons.control.is_some();
        let text = card::shown_text(shown?, self.page(), named)?;
        match shown? {
            Shown::Offer => None,
            Shown::Step { lesson, at, .. } => Some((*lesson, *at, text)),
            Shown::End { lesson, done } => Some((*lesson, done.len(), text)),
        }
    }

    /// Whether this user has drawn a sketch, a document of the example counting only when the
    /// offer showed in it.
    fn knows_sketching(&self, facts: &Facts, data: DataId) -> bool {
        let example = storage::layout::collection_dir(
            &storage::layout::projects_root(),
            storage::layout::PERSONAL,
        )
        .join(crate::example::PROJECT);
        let own = self.tab().is_some_and(|tab| tab.path != example);
        let finished = facts.sketches > 0 && !facts.sketching;
        finished && (own || self.lessons.offered.contains(&data))
            || self
                .home_listing
                .projects
                .iter()
                .filter(|project| project.path != example)
                .any(|project| project.documents.shown().iter().any(|d| d.sketched))
    }

    /// The step `lesson` is at in the part `data`, saving what won't show in the part later.
    fn lesson_step(
        &mut self,
        lesson: &'static Lesson,
        open: &OpenLesson,
        data: DataId,
        facts: &Facts,
    ) -> Shown {
        if facts.sketching || facts.sketches == 0 {
            self.lessons.looked = None;
        } else if self.lessons.looked.is_none_or(|(of, _)| of != data) {
            self.lessons.looked = facts.front.map(|front| (data, front));
        }
        let looked = self.lessons.looked.map(|(_, front)| front);
        let mut open = open.clone();
        let before = open.clone();
        let number = lesson.steps.iter().find_map(|step| match step.goal {
            Goal::Change(number) => number(facts),
            _ => None,
        });
        if open.number.is_none() || number.is_none() {
            open.number = number;
        }
        let done: Vec<bool> = lesson
            .steps
            .iter()
            .map(|step| {
                let reached = match step.goal {
                    Goal::Part(met) => return met(facts),
                    Goal::LookAround => looked
                        .zip(facts.front)
                        .is_some_and(|(from, to)| turned(from, to)),
                    Goal::Change(_) => open
                        .number
                        .zip(number)
                        .is_some_and(|(from, to)| from.abs_diff(to) > CHANGED),
                };
                if reached {
                    open.seen.insert(step.id.to_owned());
                }
                open.seen.contains(step.id)
            })
            .collect();
        let current = current(lesson, &open, &done);
        open.step = current.map(|(at, _)| lesson.steps[at].id.to_owned());
        if open != before {
            self.change_open_lesson(|saved| {
                saved.seen.extend(open.seen.iter().cloned());
                saved.number = open.number;
                saved.step.clone_from(&open.step);
            });
        }
        let Some((at, again)) = current else {
            if !self.lessons.state.done.contains_key(lesson.id) {
                let now = storage::layout::now_secs();
                self.change_lessons(|state| {
                    state.done.entry(lesson.id.to_owned()).or_insert(now);
                });
            }
            return Shown::End {
                lesson: lesson.id,
                done,
            };
        };
        Shown::Step {
            lesson: lesson.id,
            at,
            done,
            again,
            facts: Box::new(facts.clone()),
        }
    }

    /// Starts `lesson` in the tab on screen.
    fn start_lesson(&mut self, lesson: &Lesson) {
        let Some((path, document, data)) = self.lesson_place() else {
            return;
        };
        let start = OpenLesson {
            lesson: lesson.id.to_owned(),
            path,
            document,
            data,
            seen: std::collections::BTreeSet::new(),
            skipped: std::collections::BTreeSet::new(),
            passed: std::collections::BTreeSet::new(),
            step: None,
            number: None,
            hidden: false,
        };
        self.change_lessons(|state| state.start(start.clone()));
        self.lessons.unfolded = true;
    }

    /// Folds the card on a phone, where a sheet leaves the part no room beside it.
    pub(crate) const fn fold_lesson(&mut self) {
        self.lessons.unfolded = false;
    }

    pub(crate) fn update_lesson(&mut self, message: &LessonMessage) {
        match *message {
            LessonMessage::Start(id) => {
                if let Some(lesson) = lesson(id) {
                    self.start_lesson(lesson);
                }
            }
            LessonMessage::Open(id) => {
                if let Some(lesson) = lesson(id) {
                    self.enter_lesson(lesson);
                }
            }
            #[cfg(debug_driver)]
            LessonMessage::Offer => self.offer_lessons(),
            LessonMessage::Decline => self.change_lessons(|state| state.offer = false),
            LessonMessage::Skip => {
                let Some(Shown::Step {
                    lesson: id,
                    at,
                    again,
                    ..
                }) = self.lessons.shown
                else {
                    return;
                };
                let Some(step) = lesson(id).and_then(|lesson| lesson.steps.get(at)) else {
                    return;
                };
                self.change_open_lesson(|open| {
                    let skips = if again {
                        &mut open.passed
                    } else {
                        &mut open.skipped
                    };
                    skips.insert(step.id.to_owned());
                });
            }
            LessonMessage::Hide => self.change_open_lesson(|open| open.hidden = true),
            LessonMessage::Show => {
                self.change_open_lesson(|open| open.hidden = false);
                self.lessons.unfolded = true;
            }
            LessonMessage::ShowMe => {
                self.lessons.ringed = true;
                self.lessons.asked += 1;
            }
            LessonMessage::Pointed(icara::Pointed::Found(at)) => self.lessons.control = at,
            LessonMessage::Pointed(icara::Pointed::Missing) => {}
            LessonMessage::Pointed(icara::Pointed::Pressed) => self.lessons.ringed = false,
            LessonMessage::Unfold(unfolded) => self.lessons.unfolded = unfolded,
            LessonMessage::Measured { card, covers } => {
                self.around.card = Some(card);
                if covers {
                    self.lessons.measured = Some(card.size());
                }
            }
            LessonMessage::Done => {
                let Some((path, document, data)) = self.lesson_place() else {
                    return;
                };
                self.change_lessons(|state| {
                    state
                        .open
                        .retain(|open| !open.runs_in(&path, document, data));
                });
            }
        }
    }

    /// What the card shows, for the debug driver's `dump`: the step with the steps done so far.
    #[cfg(debug_driver)]
    pub(crate) fn debug_lesson(&self) -> String {
        let ticked = |id: &str, done: &[bool]| {
            let steps = lesson(id).map_or(&[][..], |lesson| lesson.steps);
            let ids: Vec<&str> = steps
                .iter()
                .zip(done)
                .filter(|(_, done)| **done)
                .map(|(step, _)| step.id)
                .collect();
            format!("done {}", ids.join(" "))
        };
        match &self.lessons.shown {
            None if self.lesson_hidden() => "hidden".to_owned(),
            None => "none".to_owned(),
            Some(Shown::Offer) => "offer".to_owned(),
            Some(Shown::Step {
                lesson: id,
                at,
                done,
                again,
                ..
            }) => {
                let step = lesson(id).map_or("", |lesson| lesson.steps[*at].id);
                let again = if *again { " again" } else { "" };
                format!("{id} at {step}{again}, {}", ticked(id, done))
            }
            Some(Shown::End { lesson: id, done }) => {
                format!("{id} at its end, {}", ticked(id, done))
            }
        }
    }

    /// The text of the card on screen, for the tests that play it.
    #[cfg(debug_driver)]
    pub(crate) fn lesson_text(&self) -> Option<String> {
        let named = self.lessons.control.is_some();
        card::shown_text(self.lessons.shown.as_ref()?, self.page(), named)
    }

    /// The control the ring is around, `None` while there is no ring.
    #[cfg(debug_driver)]
    pub(crate) fn lesson_ring(&self) -> Option<iced::Rectangle> {
        self.lessons.control.filter(|_| self.lessons.ringed)
    }

    /// The entry of the title menu that shows a hidden lesson again.
    pub(crate) fn lesson_menu_item(&self) -> Option<icara::MenuItem<Message>> {
        self.lesson_hidden().then(|| {
            icara::menu_item(
                "Show lesson",
                Some(Message::MenuPick(Box::new(Message::Lesson(
                    LessonMessage::Show,
                )))),
            )
        })
    }
}
