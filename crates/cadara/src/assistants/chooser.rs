//! One native save panel at a time. Its answer belongs only to the request
//! that opened it, even if another panel opens before the old one returns.

use super::authority::Authority;
use iced::{futures::channel::oneshot, Task};
use std::future::Future;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Chooser {
    pending: Option<Pending>,
}

struct Pending {
    channel: Uuid,
    id: Uuid,
    handle: Uuid,
    path: oneshot::Receiver<PathBuf>,
    _cancel: iced::task::Handle,
}

impl Chooser {
    pub(super) const fn is_open(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(super) fn choose<F>(
        &mut self,
        auth: &Authority,
        channel: Uuid,
        handle: Uuid,
        ask: impl FnOnce(&'static str) -> F,
    ) -> Task<()>
    where
        F: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    {
        let Some((grant, export)) = auth
            .export(channel)
            .filter(|(_, e)| !self.is_open() && e.handle == handle && e.destination().is_none())
        else {
            return Task::none();
        };
        // Only a wake-up goes through the shell's messages. Dropping this
        // receiver also discards a result already queued by the native panel.
        let (send, path) = oneshot::channel();
        let (task, cancel) = Task::perform(ask(export.extension()), move |file| {
            if let Some(file) = file {
                let _ = send.send(file.into());
            }
        })
        .abortable();
        self.pending = Some(Pending {
            channel,
            id: grant.id,
            handle,
            path,
            _cancel: cancel.abort_on_drop(),
        });
        task
    }

    pub(super) fn prune(&mut self, auth: &Authority) {
        self.pending.take_if(|p| {
            !auth.export(p.channel).is_some_and(|(grant, e)| {
                grant.id == p.id && e.handle == p.handle && e.destination().is_none()
            })
        });
    }

    pub(super) fn poll(&mut self, auth: &Authority) -> Option<(Uuid, Uuid, PathBuf)> {
        self.prune(auth);
        let path = match self.pending.as_mut()?.path.try_recv() {
            Ok(None) => return None,
            Ok(path) => path,
            Err(_) => None,
        };
        let request = self.pending.take()?;
        Some((request.channel, request.handle, path?))
    }
}
