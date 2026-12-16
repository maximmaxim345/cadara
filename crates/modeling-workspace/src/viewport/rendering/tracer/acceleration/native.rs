use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};

use scene::Geometry;

use super::{Forest, MeshCache};

pub(super) type Failure = String;

#[derive(Debug)]
pub(super) struct Worker {
    requests: SyncSender<Arc<Geometry>>,
    // The pipeline is Sync. Only its mutable owner can poll the receiver.
    replies: Mutex<Receiver<Forest>>,
}

impl Worker {
    pub(super) fn new() -> Result<Self, Failure> {
        let (requests, incoming) = sync_channel::<Arc<Geometry>>(1);
        let (outgoing, replies) = sync_channel(1);
        std::thread::Builder::new()
            .name("cadara-bvh".into())
            .spawn(move || {
                let mut cache = MeshCache::default();
                for geometry in incoming {
                    if outgoing.send(cache.build(&geometry)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            requests,
            replies: Mutex::new(replies),
        })
    }

    pub(super) fn send(&self, geometry: &Arc<Geometry>) -> Result<(), Failure> {
        self.requests
            .try_send(Arc::clone(geometry))
            .map_err(|error| error.to_string())
    }

    pub(super) fn receive(&mut self) -> Result<Option<Forest>, Failure> {
        let replies = self.replies.get_mut().expect("only polled through get_mut");
        match replies.try_recv() {
            Ok(forest) => Ok(Some(forest)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(error @ TryRecvError::Disconnected) => Err(error.to_string()),
        }
    }
}
