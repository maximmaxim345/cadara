//! Placed part instances and their mates, the saved content of an
//! assembly.

use module::DataSection;
use project::DocumentId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// One placed part: a document of the same project and its position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    pub id: Uuid,
    /// The placed document. Resolved on every rebuild, so part edits
    /// update the assembly live.
    pub document: DocumentId,
    /// Translation of the part's origin, in model units. Mates refine
    /// this on every solve.
    pub offset: [f64; 3],
}

/// A positioning constraint between placed instances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Mate {
    /// The instance stays exactly at its stored offset.
    Fixed { instance: Uuid },
    /// `b` keeps the given translation relative to `a` (a rigid group).
    Fastened { a: Uuid, b: Uuid, delta: [f64; 3] },
    /// `b` stays `value` away from `a` along one world axis (0 = x,
    /// 1 = y, 2 = z); the other axes stay free.
    Distance {
        a: Uuid,
        b: Uuid,
        axis: usize,
        value: f64,
    },
}

/// One mate with its identity, for removal and display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MateEntry {
    pub id: Uuid,
    pub mate: Mate,
}

/// The saved state of an assembly.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistentData {
    pub instances: Vec<Instance>,
    pub mates: Vec<MateEntry>,
}

impl PersistentData {
    /// Resolved position of every instance: stored offsets refined by
    /// the mates. Deterministic relaxation, fixed instances never move.
    #[must_use]
    pub fn solve_positions(&self) -> Vec<(Uuid, [f64; 3])> {
        let mut positions: Vec<(Uuid, [f64; 3])> =
            self.instances.iter().map(|i| (i.id, i.offset)).collect();
        let fixed: Vec<Uuid> = self
            .mates
            .iter()
            .filter_map(|entry| match &entry.mate {
                Mate::Fixed { instance } => Some(*instance),
                _ => None,
            })
            .collect();
        let index_of = |positions: &Vec<(Uuid, [f64; 3])>, id: Uuid| {
            positions.iter().position(|(i, _)| *i == id)
        };
        for _ in 0..32 {
            for entry in &self.mates {
                match &entry.mate {
                    Mate::Fixed { .. } => {}
                    Mate::Fastened { a, b, delta } => {
                        let (Some(ia), Some(ib)) =
                            (index_of(&positions, *a), index_of(&positions, *b))
                        else {
                            continue;
                        };
                        if fixed.contains(b) {
                            let base = positions[ib].1;
                            positions[ia].1 =
                                [base[0] - delta[0], base[1] - delta[1], base[2] - delta[2]];
                        } else {
                            let base = positions[ia].1;
                            positions[ib].1 =
                                [base[0] + delta[0], base[1] + delta[1], base[2] + delta[2]];
                        }
                    }
                    Mate::Distance { a, b, axis, value } => {
                        let (Some(ia), Some(ib)) =
                            (index_of(&positions, *a), index_of(&positions, *b))
                        else {
                            continue;
                        };
                        if *axis >= 3 {
                            continue;
                        }
                        if fixed.contains(b) {
                            positions[ia].1[*axis] = positions[ib].1[*axis] - value;
                        } else {
                            positions[ib].1[*axis] = positions[ia].1[*axis] + value;
                        }
                    }
                }
            }
        }
        positions
    }
}

/// A change to the assembly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AssemblyTransaction {
    Place { id: Uuid, document: DocumentId },
    Remove { id: Uuid },
    SetOffset { id: Uuid, offset: [f64; 3] },
    Constrain { id: Uuid, mate: Mate },
    Unconstrain { id: Uuid },
}

fn hash_f64s<H: std::hash::Hasher>(values: &[f64], state: &mut H) {
    use std::hash::Hash;
    for v in values {
        v.to_bits().hash(state);
    }
}

impl std::hash::Hash for AssemblyTransaction {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Place { id, document } => {
                0u8.hash(state);
                id.hash(state);
                document.hash(state);
            }
            Self::Remove { id } => {
                1u8.hash(state);
                id.hash(state);
            }
            Self::SetOffset { id, offset } => {
                2u8.hash(state);
                id.hash(state);
                hash_f64s(offset, state);
            }
            Self::Constrain { id, mate } => {
                3u8.hash(state);
                id.hash(state);
                match mate {
                    Mate::Fixed { instance } => {
                        0u8.hash(state);
                        instance.hash(state);
                    }
                    Mate::Fastened { a, b, delta } => {
                        1u8.hash(state);
                        a.hash(state);
                        b.hash(state);
                        hash_f64s(delta, state);
                    }
                    Mate::Distance { a, b, axis, value } => {
                        2u8.hash(state);
                        a.hash(state);
                        b.hash(state);
                        axis.hash(state);
                        hash_f64s(&[*value], state);
                    }
                }
            }
            Self::Unconstrain { id } => {
                4u8.hash(state);
                id.hash(state);
            }
        }
    }
}

impl Eq for AssemblyTransaction {}

impl Mate {
    /// Whether the mate references the instance.
    #[must_use]
    pub fn involves(&self, id: Uuid) -> bool {
        match self {
            Self::Fixed { instance } => *instance == id,
            Self::Fastened { a, b, .. } | Self::Distance { a, b, .. } => *a == id || *b == id,
        }
    }
}

impl DataSection for PersistentData {
    type Args = AssemblyTransaction;

    fn apply(&mut self, args: Self::Args) {
        match args {
            AssemblyTransaction::Place { id, document } => {
                if self.instances.iter().all(|i| i.id != id) {
                    self.instances.push(Instance {
                        id,
                        document,
                        offset: [0.0; 3],
                    });
                }
            }
            AssemblyTransaction::Remove { id } => {
                self.instances.retain(|i| i.id != id);
                self.mates.retain(|entry| !entry.mate.involves(id));
            }
            AssemblyTransaction::SetOffset { id, offset } => {
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == id) {
                    instance.offset = offset;
                }
            }
            AssemblyTransaction::Constrain { id, mate } => {
                if self.mates.iter().all(|entry| entry.id != id) {
                    self.mates.push(MateEntry { id, mate });
                }
            }
            AssemblyTransaction::Unconstrain { id } => {
                self.mates.retain(|entry| entry.id != id);
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            AssemblyTransaction::Place { .. } => "Place part",
            AssemblyTransaction::Remove { .. } => "Remove part",
            AssemblyTransaction::SetOffset { .. } => "Move part",
            AssemblyTransaction::Constrain { .. } => "Add mate",
            AssemblyTransaction::Unconstrain { .. } => "Remove mate",
        }
        .into()
    }
}
