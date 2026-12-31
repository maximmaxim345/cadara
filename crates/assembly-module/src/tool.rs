//! The tools of an assembly without a UI: what the Insert, Move, Joint, Pattern, Motion link and
//! Explode dialogs do with a draft, which the dialog, a test and an outside program drive alike.
//!
//! An [`ItemTool`] reads an assembly and its session, with the open
//! [`AssemblyDraft`], and returns the [`Writes`] each action makes: opening a dialog, editing
//! its item, Accept, Cancel and Undo inside the draft. Builds include the open draft while its
//! preview is on, and [`ItemTool::status`] reads what a build said about the drafted item.
//! [`joint`], [`pattern`], [`motion_link`] and [`explode`] have the inputs of the Joint, the
//! Pattern, the Motion link and the Explode dialog, their refusals and what blocks their Accept,
//! and [`suggest`] fills the Explode dialog with a first guess. [`numbers`] sets the numbers of
//! parts and joints, and [`insert`] places a source.
//!
//! What a row of a panel does without a dialog are actions of the same tool:
//! [`ItemTool::rename`], [`ItemTool::remove`], and what [`copies`] does to the copies of a pattern.
//!
//! ```
//! use assembly_module::assembly::Assembly;
//! use assembly_module::session::{AssemblySession, DraftItem};
//! use assembly_module::tool::{joint::{JointBlocker, JointDialog}, ItemTool};
//! use module::tool::{Batches, Write};
//! use module::DataSection;
//!
//! let (assembly, mut session) = (Assembly::default(), AssemblySession::default());
//! let joint = assembly_module::joint::Joint::default();
//! for write in ItemTool::open(DraftItem::Joint(joint), true, false) {
//!     let Write::Session(change) = write else { unreachable!() };
//!     session.apply(change);
//! }
//! let tool = ItemTool::new(&assembly, &session);
//! assert_eq!(tool.joint_blocker(None), Some(JointBlocker::FirstSnap));
//! let mut batches = Batches::<()>::default();
//! let writes = tool.edit(&mut batches, None, tool.flipped(&mut JointDialog::default()), None);
//! assert!(!writes.is_empty());
//! ```

pub mod copies;
pub mod explode;
pub mod host;
pub mod insert;
pub mod joint;
pub mod motion_link;
pub mod numbers;
pub mod overrides;
pub mod parameters;
pub mod part_parameters;
pub mod pattern;
pub mod positions;
mod remove;
mod rename;
pub mod suggest;

use crate::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use crate::build::{BuiltAssembly, JointError, SourceError};
use crate::joint::Joint;
use crate::motion_link::LinkError;
use crate::pattern::PatternError;
use crate::session::SessionChange;
use crate::session::{AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft};
use crate::AssemblyModule;
use joint::SnapField;
use modeling_module::step_error::InputError;
use module::tool::{Batches, Write};
use module::DataSection;
use uuid::Uuid;

/// What an assembly tool writes: instances, joints, patterns and exploded views to the log, drafts to the session.
pub type Writes = module::tool::Writes<AssemblyTransaction, SessionChange>;

/// Records `writes` on `cb`, in order, as changes of `data`.
pub fn record(
    writes: Writes,
    data: &project::DataView<'_, AssemblyModule>,
    cb: &mut project::ChangeBuilder,
) {
    for write in writes {
        match write {
            Write::Persistent(tx) => data.apply_persistent(tx, cb),
            Write::Session(change) => data.apply_session(change, cb),
        }
    }
}

/// What an assembly holds beside its own parts, by its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemId {
    Instance(Uuid),
    Joint(Uuid),
    Pattern(Uuid),
    MotionLink(Uuid),
    Explosion(Uuid),
}

/// Whether `edits` move joints inside an instance.
fn flexes(edits: &[AssemblyTransaction]) -> bool {
    let flexes = |edit: &AssemblyTransaction| {
        matches!(
            edit,
            AssemblyTransaction::EditInstance {
                change: InstanceChange::SetPosition(_),
                ..
            }
        )
    };
    edits.iter().any(flexes)
}

/// What a build said about the drafted item, in its dialog's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStatus<'a> {
    pub instance_errors: Vec<&'a SourceError>,
    pub joint_errors: Vec<&'a JointError>,
    pub pattern_errors: Vec<&'a PatternError>,
    pub link_errors: Vec<&'a LinkError>,
    /// Expressions that do not evaluate, each number keeping its stored value.
    pub input_errors: Vec<&'a InputError>,
    /// The snaps the build found by their position, which may be the wrong ones.
    pub found_by_position: Vec<SnapField>,
    /// Whether the build found the axis of the pattern by its position.
    pub axis_by_position: bool,
}

/// The dialogs of an assembly, over its committed data and the session holding the draft.
#[derive(Debug, Clone, Copy)]
pub struct ItemTool<'a> {
    assembly: &'a Assembly,
    session: &'a AssemblySession,
}

impl<'a> ItemTool<'a> {
    #[must_use]
    pub const fn new(assembly: &'a Assembly, session: &'a AssemblySession) -> Self {
        Self { assembly, session }
    }

    #[must_use]
    pub const fn of(data: &project::DataView<'a, AssemblyModule>) -> Self {
        Self::new(data.persistent, data.session_data)
    }

    #[must_use]
    pub const fn assembly(&self) -> &'a Assembly {
        self.assembly
    }

    /// The open draft, `None` when no dialog is open.
    #[must_use]
    pub const fn draft(&self) -> Option<&'a AssemblyDraft> {
        self.session.draft.as_ref()
    }

    /// The joint of the open Joint dialog.
    #[must_use]
    pub const fn joint(&self) -> Option<&'a Joint> {
        match self.draft() {
            Some(AssemblyDraft {
                draft:
                    ItemDraft {
                        item: DraftItem::Joint(joint),
                        ..
                    },
                ..
            }) => Some(joint),
            _ => None,
        }
    }

    /// Opens a dialog on `item`, a new one or an edit of the committed item with its id,
    /// showing only what an instance sets in its source for `parameters_only`.
    #[must_use]
    pub fn open(item: DraftItem, new: bool, parameters_only: bool) -> Writes {
        let origin = if new {
            DraftOrigin::New(())
        } else {
            DraftOrigin::Edit { edits: Vec::new() }
        };
        let mut writes = Writes::new();
        writes.session(SessionChange::OpenDraft(AssemblyDraft {
            draft: ItemDraft {
                item,
                origin,
                preview: true,
                history: Vec::new(),
                redo: Vec::new(),
            },
            parameters_only,
        }));
        writes
    }

    /// Makes `edits` to the drafted item, as a new undo step unless `batch` continues the
    /// batch of the edit before. A turn or slide of a joint whose own motions are linked takes
    /// the other one along unless the link fails in `built`, a build with the draft. Empty when no
    /// dialog is open or there is nothing to edit.
    #[must_use]
    pub fn edit<B: Copy + PartialEq>(
        &self,
        batches: &mut Batches<B>,
        batch: Option<B>,
        edits: Vec<AssemblyTransaction>,
        built: Option<&BuiltAssembly>,
    ) -> Writes {
        let mut writes = Writes::new();
        if self.draft().is_none() || edits.is_empty() {
            return writes;
        }
        if batches.starts(batch) {
            writes.session(SessionChange::CheckpointDraft);
        }
        let along = self.threaded(&edits, built);
        for edit in edits.into_iter().chain(along) {
            writes.session(SessionChange::EditDraft(edit));
        }
        writes
    }

    /// Whether the item the open draft edits is no longer in the assembly, so Accept adds it again.
    #[must_use]
    pub fn deleted(&self) -> bool {
        self.draft().is_some_and(|draft| {
            matches!(draft.draft.origin, DraftOrigin::Edit { .. })
                && draft.draft.item.committed(self.assembly).is_none()
        })
    }

    /// Accepts the draft into the assembly as one undo step and closes its dialog, with where
    /// `built`, the build with the draft, shows the parts (see [`BuiltAssembly::kept`]).
    #[must_use]
    pub fn accept(&self, built: Option<&BuiltAssembly>) -> Writes {
        let mut writes = Writes::new();
        let Some(draft) = self.draft() else {
            return writes;
        };
        let mut accepted = self.assembly.clone();
        let mut changes = draft.accept(self.assembly, self.session.draft_deleted.as_ref());
        for tx in &changes {
            accepted.apply(tx.clone());
        }
        if let Some(built) = built.filter(|_| draft.draft.preview) {
            let kept = match &draft.draft.item {
                DraftItem::Instance(instance)
                    if built.opens(instance.id) && flexes(draft.positions()) =>
                {
                    let kept = built.kept_around(&accepted, instance.id);
                    // A joint set back to its stored value may have moved others.
                    if changes.is_empty() && !kept.is_empty() {
                        changes = draft.positions().to_vec();
                    }
                    kept
                }
                _ if changes.is_empty() => Vec::new(),
                DraftItem::Joint(joint) => built.kept(&accepted, joint.id),
                DraftItem::Instance(_) => built.taken_along(self.assembly, &changes),
                DraftItem::Pattern(_) | DraftItem::Explosion(_) => Vec::new(),
                DraftItem::MotionLink(link) => (link.motion.sides.iter().flatten())
                    .next()
                    .map_or_default(|side| built.kept(&accepted, side.joint)),
            };
            changes.extend(kept);
        }
        for tx in changes {
            writes.persistent(tx);
        }
        writes.session(SessionChange::CloseDraft);
        writes
    }

    /// Closes the dialog, leaving the assembly as it was.
    #[must_use]
    pub fn cancel(&self) -> Writes {
        let mut writes = Writes::new();
        if self.draft().is_some() {
            writes.session(SessionChange::CloseDraft);
        }
        writes
    }

    /// Undoes the newest undo step of the draft, or redoes the newest undone one for `redo`.
    #[must_use]
    pub fn undo<B: Copy + PartialEq>(batches: &mut Batches<B>, redo: bool) -> Writes {
        batches.end();
        let mut writes = Writes::new();
        writes.session(if redo {
            SessionChange::RedoDraft
        } else {
            SessionChange::UndoDraft
        });
        writes
    }

    /// Takes back what the batch `batch` edited, without an undo step. Nothing when it edited nothing.
    #[must_use]
    pub fn take_back<B: Copy + PartialEq>(batches: &mut Batches<B>, batch: B) -> Writes {
        let mut writes = Writes::new();
        if batches.current() == Some(batch) {
            batches.end();
            writes.session(SessionChange::DropDraftBatch);
        }
        writes
    }

    /// What `built`, a build with the draft, said about the drafted item.
    #[must_use]
    pub fn status<'b>(&self, built: &'b BuiltAssembly) -> ItemStatus<'b> {
        let id = self.draft().map(|d| d.draft.item.id());
        let of_item = |item: &Uuid| Some(*item) == id;
        ItemStatus {
            instance_errors: built
                .instance_errors
                .iter()
                .filter(|(i, _)| of_item(i))
                .map(|(_, e)| e)
                .collect(),
            joint_errors: built
                .joint_errors
                .iter()
                .filter(|(j, _)| of_item(j))
                .map(|(_, e)| e)
                .collect(),
            pattern_errors: built
                .pattern_errors
                .iter()
                .filter(|(p, _)| of_item(p))
                .map(|(_, e)| e)
                .collect(),
            link_errors: built
                .link_errors
                .iter()
                .filter(|(l, _)| of_item(l))
                .map(|(_, e)| e)
                .collect(),
            input_errors: built
                .input_errors
                .iter()
                .filter(|(i, _)| of_item(i))
                .map(|(_, e)| e)
                .collect(),
            found_by_position: built
                .joint_warnings
                .iter()
                .filter(|(j, _)| of_item(j))
                .map(|(_, snap)| SnapField::at(*snap))
                .collect(),
            axis_by_position: built.pattern_warnings.iter().any(of_item),
        }
    }
}
