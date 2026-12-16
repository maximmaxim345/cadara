use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};

use scene::Geometry;

use super::{Forest, MeshCache};

pub(super) type Failure = String;

#[derive(Debug)]
pub(super) struct Worker {
    requests: SyncSender<(Arc<Geometry>, Arc<Self>)>,
    // The render thread is the sole reader. The job only holds a lifetime lease.
    replies: Mutex<Receiver<Forest>>,
}

impl Worker {
    pub(super) fn new() -> Result<Arc<Self>, Failure> {
        let (requests, incoming) = sync_channel::<(Arc<Geometry>, Arc<Self>)>(1);
        let (outgoing, replies) = sync_channel(1);
        std::thread::Builder::new()
            .name("cadara-bvh".into())
            .spawn(move || {
                let mut cache = MeshCache::default();
                // The job keeps this mailbox alive until the reply is ready. A
                // returning viewport can reattach, otherwise both caches drop.
                for (geometry, _lease) in incoming {
                    if outgoing.send(cache.build(&geometry)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Arc::new(Self {
            requests,
            replies: Mutex::new(replies),
        }))
    }

    pub(super) fn send(self: &Arc<Self>, geometry: &Arc<Geometry>) -> Result<(), Failure> {
        self.requests
            .try_send((Arc::clone(geometry), Arc::clone(self)))
            .map_err(|error| error.to_string())
    }

    pub(super) fn receive(&self) -> Result<Option<Forest>, Failure> {
        let replies = self
            .replies
            .lock()
            .expect("only held while polling a reply");
        match replies.try_recv() {
            Ok(forest) => Ok(Some(forest)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(error @ TryRecvError::Disconnected) => Err(error.to_string()),
        }
    }
}
