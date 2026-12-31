//! Answers to threads that go along with a batch, so the edits and what they answer are saved
//! together or not at all.
//!
//! They are written by the assistant itself in a session after that of the batch. Revert takes
//! the batch back and leaves the discussion, as Undo does with every comment.

use super::super::design;
use super::{changes, Error};
use annotations::AnnotationsModule;
use desktop_mcp::policy::ThreadReply;
use project::{DocumentId, LogEntry, ModuleRegistry, Project, ProjectSource, ProjectView, UserId};

/// Whether every reply still has an open thread, asked before the batch is built.
pub(super) fn check(view: &ProjectView, replies: &[ThreadReply]) -> Result<(), Error> {
    replies.iter().try_for_each(|reply| {
        design::check_thread(view, DocumentId::from_uuid(reply.document), reply.thread)
    })
}

/// Writes `replies` as `author` signing with `name`, and returns the entries of that session.
pub(super) fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    (author, name): (UserId, String),
    replies: &[ThreadReply],
) -> Result<Vec<LogEntry>, Error> {
    if replies.is_empty() {
        return Ok(Vec::new());
    }
    let branch = project.current_branch();
    let start = project.log_len();
    project.set_user(author, Some(name));
    let before = project.create_view(reg).map_err(|_| Error::Failed)?;
    check(&before, replies)?;
    for reply in replies {
        design::answer(
            project,
            reg,
            DocumentId::from_uuid(reply.document),
            reply.thread,
            &reply.text,
        )?;
    }
    if !project.is_same_source_as(&before) || project.current_branch() != branch {
        return Err(Error::Denied);
    }
    let entries = project.log()[start..].to_vec();
    let written = changes::session_changes(&entries, author, branch)?;
    let exact = written.len() == replies.len()
        && written.iter().zip(replies).all(|(change, reply)| {
            let document = DocumentId::from_uuid(reply.document);
            change
                .transaction::<AnnotationsModule>()
                .is_some_and(|(id, answer)| {
                    Some(id) == annotations::annotations_id(&before, document)
                        && changes::answers(answer, author, reply.thread, &reply.text)
                })
        });
    if exact {
        Ok(entries)
    } else {
        Err(Error::Denied)
    }
}
