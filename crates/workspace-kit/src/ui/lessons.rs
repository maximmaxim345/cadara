//! What the library state keeps of the guided lessons.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Lessons under way the library state keeps, dropping the oldest.
pub const OPEN_LESSONS: usize = 10;

/// The guided lessons of this user.
///
/// Lessons and steps go by id, and one this build does not know is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LessonsState {
    /// An empty part offers the first lesson. The first launch sets it, and once cleared it stays so.
    pub offer: bool,
    /// Lessons under way, newest first.
    pub open: Vec<OpenLesson>,
    /// The project the Learning Center puts new lessons in, relative to the projects root.
    pub project: Option<String>,
    /// Seconds since the epoch each finished lesson was finished at.
    pub done: BTreeMap<String, u64>,
}

/// A lesson under way in one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenLesson {
    pub lesson: String,
    /// Path of the project relative to the projects root.
    pub path: String,
    pub document: project::DocumentId,
    pub data: project::DataId,
    /// Steps that stay done although what showed it passed.
    #[serde(default)]
    pub seen: BTreeSet<String>,
    /// Steps skipped, which come up once more at the end.
    #[serde(default)]
    pub skipped: BTreeSet<String>,
    /// Steps skipped again at the end.
    #[serde(default)]
    pub passed: BTreeSet<String>,
    /// The step last on screen, `None` before the first and at the end.
    #[serde(default)]
    pub step: Option<String>,
    /// The number a step asks to change, in thousandths of its unit, as the solid was made.
    #[serde(default, rename = "size_um")]
    pub number: Option<i64>,
    /// Closed with its cross, which `Show lesson` undoes.
    #[serde(default)]
    pub hidden: bool,
}

impl OpenLesson {
    /// Whether the lesson runs in `data` of `document` in the project at `path`, relative to the
    /// projects root.
    #[must_use]
    pub fn runs_in(
        &self,
        path: &str,
        document: project::DocumentId,
        data: project::DataId,
    ) -> bool {
        self.path == path && self.document == document && self.data == data
    }
}

impl LessonsState {
    /// Puts `lesson` first, in place of one its document has, keeping [`OPEN_LESSONS`].
    pub fn start(&mut self, lesson: OpenLesson) {
        self.open
            .retain(|open| !open.runs_in(&lesson.path, lesson.document, lesson.data));
        self.open.insert(0, lesson);
        self.open.truncate(OPEN_LESSONS);
        self.offer = false;
    }

    /// Drops the lessons in `documents` of the project at `path`, relative to the projects root.
    pub fn forget(&mut self, path: &str, documents: &[project::DocumentId]) {
        self.open
            .retain(|open| open.path != path || !documents.contains(&open.document));
    }
}
