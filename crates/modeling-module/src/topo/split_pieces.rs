//! What the pieces of the Splits are known by, to find a piece again that is known by something else now.

use super::name::{NameTag, SplitSide, TopoName};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// The pieces of every Split so far that have a face to themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitPieces(Arc<Vec<SplitPiece>>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SplitPiece {
    pub step: Uuid,
    pub side: SplitSide,
    /// The seed of the body the Split cut.
    pub whole: Option<TopoName>,
    /// The sorted [`TopoName::unsplit`] names of the faces that no other piece on its side has.
    pub faces: Vec<TopoName>,
    pub known_by: TopoName,
}

impl SplitPieces {
    pub(crate) fn extend(&mut self, pieces: impl IntoIterator<Item = SplitPiece>) {
        Arc::make_mut(&mut self.0).extend(pieces);
    }

    /// `name` with what each piece in it was known by replaced by what the piece is known by now,
    /// `None` when nothing changes. The piece is the only one on its side with that face.
    pub(crate) fn current_name(&self, name: &TopoName) -> Option<TopoName> {
        if self.0.is_empty() {
            return None;
        }
        let current = name.rebuilt(
            |name| name,
            |name, parents| self.with_current(name.with(name.tag.clone(), parents)),
        );
        (current != *name).then_some(current)
    }

    /// [`Self::current_name`] of `current`, whose parents are current.
    fn with_current(&self, mut current: TopoName) -> TopoName {
        let step = current.step;
        match current.tag {
            NameTag::SplitOff { side, index: None } => {
                let only = current.parents.last().and_then(|known_by| {
                    let mut holders = self.holders(step, side, known_by);
                    let piece = holders.next()?;
                    holders.next().is_none().then(|| piece.known_by.clone())
                });
                if let (Some(known_by), Some(now)) = (current.parents.last_mut(), only) {
                    *known_by = now;
                }
            }
            NameTag::SplitCut { side, index: None } => {
                let found = current.parents.split_last().and_then(|(known_by, whole)| {
                    let whole = whole.first().map(TopoName::untwined);
                    let mut holders = self.holders(step, side, known_by);
                    holders
                        .find(|piece| piece.whole.as_ref().map(TopoName::untwined) == whole)
                        .map(|piece| piece.known_by.clone())
                });
                if let (Some(known_by), Some(now)) = (current.parents.last_mut(), found) {
                    *known_by = now;
                }
            }
            NameTag::FaceAmong { .. } | NameTag::EdgeBetween { .. } | NameTag::VertexOf { .. } => {
                current.parents.sort_unstable();
            }
            _ => {}
        }
        current
    }

    fn holders<'a>(
        &'a self,
        step: Uuid,
        side: SplitSide,
        face: &'a TopoName,
    ) -> impl Iterator<Item = &'a SplitPiece> {
        self.0.iter().filter(move |piece| {
            piece.step == step && piece.side == side && piece.faces.binary_search(face).is_ok()
        })
    }
}
