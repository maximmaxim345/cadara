//! What a tool writes that changes the parts made in an assembly along with the assembly.

use crate::assembly::AssemblyTransaction;
use crate::session::SessionChange;
use crate::{host_of, AssemblyModule};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange as PartSessionChange;
use modeling_module::tool::Writes as PartWrites;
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
    /// `writes` as changes of the assembly's own part `part`, or of one with its own document.
    pub(super) fn of_part(part: DataId, writes: PartWrites) -> Self {
        let writes = writes.into_iter();
        Self(writes.map(|write| HostWrite::Part(part, write)).collect())
    }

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
        self.record_on(view, Some(data), cb);
    }

    /// Records these on `cb` like [`Self::record`], for an edit of `part`. The assembly that made it
    /// in `view` takes the changes to one, of which a part with its own document has none.
    pub fn record_for_part(self, view: &ProjectView, part: DataId, cb: &mut ChangeBuilder) {
        let host = host_of(view, part);
        let host = host.and_then(|(host, _)| view.open_data_by_id::<AssemblyModule>(host));
        self.record_on(view, host.as_ref(), cb);
    }

    fn record_on(
        self,
        view: &ProjectView,
        host: Option<&DataView<'_, AssemblyModule>>,
        cb: &mut ChangeBuilder,
    ) {
        for write in self.0 {
            match write {
                HostWrite::Assembly(change) => {
                    let Some(host) = host else {
                        continue;
                    };
                    match change {
                        Write::Persistent(change) => host.apply_persistent(change, cb),
                        Write::Session(change) => host.apply_session(change, cb),
                    }
                }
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

impl<'a> IntoIterator for &'a HostWrites {
    type Item = &'a HostWrite;
    type IntoIter = std::slice::Iter<'a, HostWrite>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
