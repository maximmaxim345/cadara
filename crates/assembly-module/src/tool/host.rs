//! What a tool writes that changes the parts made in an assembly along with the assembly.

use crate::assembly::AssemblyTransaction;
use crate::session::SessionChange;
use crate::tool::Writes;
use crate::AssemblyModule;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange as PartSessionChange;
use modeling_module::ModelingModule;
use module::tool::Write;
use project::{ChangeBuilder, DataId, DataView, ProjectView};

/// One change of [`HostWrites`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostWrite {
    Assembly(Write<AssemblyTransaction, SessionChange>),
    /// To the assembly's own part with this data.
    Part(DataId, Write<ModelingTransaction, PartSessionChange>),
}

/// The changes of one action to an assembly and to its own parts, in the order they apply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostWrites(Vec<HostWrite>);

impl HostWrites {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, HostWrite> {
        self.0.iter()
    }

    pub(super) fn assembly(&mut self, change: AssemblyTransaction) {
        self.0.push(HostWrite::Assembly(Write::Persistent(change)));
    }

    pub(super) fn part(&mut self, part: DataId, change: ModelingTransaction) {
        self.0
            .push(HostWrite::Part(part, Write::Persistent(change)));
    }

    pub(super) fn part_session(&mut self, part: DataId, change: PartSessionChange) {
        self.0.push(HostWrite::Part(part, Write::Session(change)));
    }

    /// Records these on `cb`, in order: those to the assembly as changes of `data`, those to its
    /// own parts as changes of theirs in `view`, the view the tool read. A part gone from there
    /// takes none.
    pub fn record(
        self,
        view: &ProjectView,
        data: &DataView<'_, AssemblyModule>,
        cb: &mut ChangeBuilder,
    ) {
        for write in self.0 {
            match write {
                HostWrite::Assembly(Write::Persistent(change)) => data.apply_persistent(change, cb),
                HostWrite::Assembly(Write::Session(change)) => data.apply_session(change, cb),
                HostWrite::Part(part, change) => {
                    let Some(part) = view.open_data_by_id::<ModelingModule>(part) else {
                        continue;
                    };
                    match change {
                        Write::Persistent(change) => part.apply_persistent(change, cb),
                        Write::Session(change) => part.apply_session(change, cb),
                    }
                }
            }
        }
    }
}

impl From<Writes> for HostWrites {
    fn from(writes: Writes) -> Self {
        Self(writes.into_iter().map(HostWrite::Assembly).collect())
    }
}

impl<'a> IntoIterator for &'a HostWrites {
    type Item = &'a HostWrite;
    type IntoIter = std::slice::Iter<'a, HostWrite>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
