//! Comments on a part, and helpers for two replicas of one project.
#![allow(dead_code)]

pub mod part;

use annotations::{Annotations, AnnotationsChange, Comment, Pin, Target};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, UserId};
use uuid::Uuid;

pub fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    annotations::register(&mut reg);
    reg
}

/// A project written by a user of its own holding one empty part, its document and its data.
pub fn project(reg: &ModuleRegistry) -> (Project, DocumentId, DataId) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, "/Bracket".try_into().unwrap());
    let (document, data) = (planned.id, planned.primary);
    project.apply_changes(cb, reg).unwrap();
    (project, document, data)
}

/// The comments of one document of a replica, written as the replica's user.
pub struct Writer<'a> {
    pub reg: &'a ModuleRegistry,
    pub project: Project,
    pub document: DocumentId,
    pub data: DataId,
}

impl Writer<'_> {
    pub fn comments(&self) -> Annotations {
        let view = self.project.create_view(self.reg).unwrap();
        annotations::annotations(&view, self.document)
            .cloned()
            .unwrap_or_default()
    }

    pub fn write(&mut self, change: AnnotationsChange) {
        annotations::write_change(&mut self.project, self.reg, self.document, change).unwrap();
    }

    fn comment(&self, text: &str) -> Comment {
        Comment::new(self.project.user(), 1_766_500_000_000, text.into())
    }

    /// Starts a thread on the whole document, returning its id.
    pub fn post(&mut self, text: &str) -> Uuid {
        let thread = Uuid::new_v4();
        self.write(AnnotationsChange::AddThread {
            thread,
            pin: Pin {
                data: self.data,
                on: Target::Whole,
            },
            comment: self.comment(text),
        });
        thread
    }

    /// Answers `thread`, returning the id of the answer.
    pub fn answer(&mut self, thread: Uuid, text: &str) -> Uuid {
        let comment = self.comment(text);
        let id = comment.id;
        self.write(AnnotationsChange::Answer { thread, comment });
        id
    }

    pub fn resolve(&mut self, thread: Uuid) {
        let resolve = self.comments().thread(thread).unwrap().resolve();
        self.write(resolve);
    }

    /// The first comment of `thread`.
    pub fn first(&self, thread: Uuid) -> Uuid {
        self.comments().thread(thread).unwrap().comments[0].id
    }

    pub fn delete(&mut self, thread: Uuid, comment: Uuid) {
        self.write(AnnotationsChange::DeleteComment { thread, comment });
    }

    pub fn is_resolved(&self, thread: Uuid) -> bool {
        self.comments().thread(thread).unwrap().is_resolved()
    }

    /// The texts of each thread that shows, by its number.
    pub fn texts(&self) -> Vec<(usize, Vec<String>)> {
        self.comments()
            .threads()
            .map(|(number, thread)| {
                let texts = thread.comments.iter().map(|c| c.text.clone());
                (number, texts.collect())
            })
            .collect()
    }

    /// A second replica of the project, written by another user.
    pub fn replica(&self) -> Self {
        Self {
            project: self.project.fork_replica(UserId::new()),
            ..*self
        }
    }

    /// Raises the clock of this replica, so what it writes next lands later in the log.
    pub fn tick(&mut self) {
        for n in 0..4 {
            let view = self.project.create_view(self.reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            view.open_document(self.document)
                .unwrap()
                .rename(&mut cb, &format!("Bracket {n}"));
            self.project.apply_changes(cb, self.reg).unwrap();
        }
    }
}
