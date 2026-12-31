//! What peers of one project send each other, without a transport or a UI
//! (`docs/specs/sync.md`).
//!
//! A [`Peer`] holds the state of every connection of one open project. The caller moves its
//! messages with a [`Transport`] by calling [`Peer::pump`], which hands received entries to
//! [`project::Project::receive`] and never writes an entry itself. On a connection the peers
//!
//! 1. agree on their [`Versions`], before anything of the project is sent,
//! 2. name their project once each side called [`Peer::share`],
//! 3. tell which entries they hold, per session,
//! 4. send the entries the other lacks, and from then on every new one, with the files they add
//!    fetched by their hash before the entry joins the log,
//! 5. pass on what is not saved, such as open drafts ([`Peer::set_unsaved`]).
//!
//! A host takes from each guest only what its [`project::Admission`] allows: [`Peer::host`] and
//! [`Peer::share_with`] there, [`Peer::join`] and [`Peer::refused_work`] on the guest's side.
//!
//! ```
//! use project::{ModuleRegistry, Project, UserId};
//! use std::collections::VecDeque;
//! use sync::{Channel, Disconnected, Event, Local, NoFiles, Peer, Transport};
//!
//! #[derive(Default)]
//! struct Queue(VecDeque<(Channel, Vec<u8>)>, VecDeque<(Channel, Vec<u8>)>);
//! impl Transport for Queue {
//!     fn send(&mut self, channel: Channel, message: Vec<u8>) -> Result<(), Disconnected> {
//!         self.1.push_back((channel, message));
//!         Ok(())
//!     }
//!     fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
//!         Ok(self.0.pop_front())
//!     }
//! }
//!
//! let reg = ModuleRegistry::new();
//! let mut hosted = Project::new();
//! hosted.start_session();
//! let (mut host, mut guest) = (Peer::new(&reg), Peer::new(&reg));
//! let (to_guest, to_host) = (host.connect(), guest.connect());
//! host.share(to_guest);
//!
//! let (mut a, mut b) = (Queue::default(), Queue::default());
//! let mut joined: Option<Project> = None;
//! for _ in 0..8 {
//!     let stored = hosted.log_len();
//!     let mut local = Local { project: &mut hosted, reg: &reg, files: &mut NoFiles, stored };
//!     assert!(!matches!(
//!         host.pump(to_guest, &mut a, Some(&mut local), 0).last(),
//!         Some(Event::Ended(_))
//!     ));
//!     std::mem::swap(&mut a.1, &mut b.0);
//!     let mut files = NoFiles;
//!     let mut local = joined.as_mut().map(|project| {
//!         let stored = project.log_len();
//!         Local { project, reg: &reg, files: &mut files, stored }
//!     });
//!     for event in guest.pump(to_host, &mut b, local.as_mut(), 0) {
//!         if let Event::Shared { project, root } = event {
//!             joined = Some(Project::for_guest(project, root, UserId::new()));
//!             guest.share(to_host);
//!         }
//!     }
//!     std::mem::swap(&mut b.1, &mut a.0);
//! }
//! assert_eq!(joined.unwrap().log_len(), hosted.log_len());
//! ```

#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

mod files;
mod frame;
mod keys;
mod link;
mod message;
mod peer;
mod report;
mod transport;
mod unsaved;
mod versions;
mod withheld;

pub use keys::Keys;
pub use link::LinkId;
pub use message::ReadError;
pub use peer::{Event, LinkError, Local, Peer};
pub use report::{stuck, Cause, Progress, Said, Stuck, Told, Waited};
pub use transport::{Channel, Disconnected, FileRead, Files, NoFiles, Transport, MAX_FRAME};
pub use unsaved::{Origin, Unsaved, UnsavedTooLarge};
pub use versions::{VersionMismatch, Versions, PROTOCOL_VERSION, UNSAVED_VERSION};
pub use withheld::Withheld;
