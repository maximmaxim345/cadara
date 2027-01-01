use super::WalkState;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{StepWarning, WalkError};
use crate::topo::name::{SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::Neighbors;
use occara::shape::{Face, Shape};
use std::cell::OnceCell;
use std::collections::BTreeSet;
use uuid::Uuid;

/// The faces a step picked, with what became of the ones an earlier step split.
pub(super) struct PickedFaces {
    pub(super) faces: Vec<Face>,
    /// Whether some pick has no face in the model any more.
    pub(super) unresolved: bool,
    /// Picks that stand for no single piece, with every piece of theirs.
    whole: Vec<(TopoRef, Vec<Shape>)>,
    /// Picks that stand for one piece although they were made before the split, with that piece.
    halved: Vec<(TopoRef, Shape)>,
    /// The pieces of the `halved` picks that no pick stands for.
    left: Vec<Shape>,
}

impl PickedFaces {
    /// Of a single pick, the piece it stands for, `None` when it fits none best, and every piece
    /// of the face it was made on. `None` when the pick holds no face or several alike.
    pub(super) fn pieces(self) -> Option<(Option<Shape>, Vec<Shape>)> {
        if let Some((_, pieces)) = self.whole.into_iter().next() {
            return Some((None, pieces));
        }
        let [face] = self.faces.as_slice() else {
            return None;
        };
        let face = Shape::from_face(face);
        let pieces = std::iter::once(face.clone()).chain(self.left).collect();
        Some((Some(face), pieces))
    }
}

/// The subshapes a pick stands for.
struct Found<'r> {
    pick: &'r TopoRef,
    shapes: Vec<Shape>,
    /// Whether the pick fits no single piece, so that it stands for all of them.
    whole: bool,
}

impl WalkState<'_> {
    /// The faces of `picks`: the one each resolves to, else every piece an earlier step split it into.
    pub(super) fn picked_faces(&self, picks: &[TopoRef]) -> PickedFaces {
        let around = Surroundings::new(self);
        let mut unresolved = false;
        let mut found: Vec<Found<'_>> = Vec::new();
        for pick in picks {
            let resolved: Vec<Shape> = self.names.resolve_all(pick).into_iter().cloned().collect();
            let whole = resolved.is_empty();
            let shapes = if whole { around.whole(pick) } else { resolved };
            if shapes.is_empty() || shapes.iter().any(|shape| shape.as_face().is_none()) {
                unresolved = true;
                continue;
            }
            found.push(Found {
                pick,
                shapes,
                whole,
            });
        }
        let mut chosen: Vec<Shape> = Vec::new();
        for shape in found.iter().flat_map(|found| &found.shapes) {
            if !holds(&chosen, shape) {
                chosen.push(shape.clone());
            }
        }
        let mut halved = Vec::new();
        let mut left: Vec<Shape> = Vec::new();
        for Found { pick, shapes, .. } in found.iter().filter(|found| !found.whole) {
            let [shape] = shapes.as_slice() else {
                continue;
            };
            let missed: Vec<Shape> = around
                .split_off(pick, shapes)
                .into_iter()
                .filter(|piece| !holds(&chosen, piece))
                .collect();
            if missed.is_empty() {
                continue;
            }
            halved.push(((*pick).clone(), shape.clone()));
            for piece in missed {
                if !holds(&left, &piece) {
                    left.push(piece);
                }
            }
        }
        PickedFaces {
            faces: chosen.iter().filter_map(Shape::as_face).collect(),
            unresolved,
            whole: found
                .into_iter()
                .filter(|found| found.whole)
                .map(|found| (found.pick.clone(), found.shapes))
                .collect(),
            halved,
            left,
        }
    }

    /// The warnings that an earlier step split faces of `picks`, the faces of `step`, with Looks
    /// right running `accept` with the picks that stand for just the pieces it took.
    ///
    /// They read the model the step starts from, and are true only once the step has built.
    pub(super) fn split_warnings(
        &self,
        step: Uuid,
        picks: &[TopoRef],
        picked: &PickedFaces,
        words: &SplitWords,
        accept: impl Fn(Vec<TopoRef>) -> ModelingTransaction,
    ) -> Vec<StepWarning> {
        let mut warnings = Vec::new();
        let mut add = |message, now| {
            warnings.push(StepWarning {
                step,
                message,
                accept: vec![accept(now)],
                pick_again: Some(words.pick_again.clone()),
                only_here: false,
            });
        };
        if !picked.whole.is_empty() {
            let pieces: usize = picked.whole.iter().map(|(_, pieces)| pieces.len()).sum();
            let faces = match picked.whole.len() {
                1 => "a picked face, so its".to_owned(),
                several => format!("{several} picked faces, so their"),
            };
            let message = format!(
                "An earlier step split {faces} {pieces} pieces are {}. Check them.",
                words.taken
            );
            let now = self.stored_anew(picks, |pick| {
                let (_, pieces) = picked.whole.iter().find(|(whole, _)| whole == pick)?;
                Some(pieces.clone())
            });
            add(message, now);
        }
        if let Some(now) = self.kept_pieces(picks, picked) {
            add(self.left_out(&picked.left, words), now);
        }
        warnings
    }

    /// The picks Looks right stores when a step took only part of a split face.
    pub(super) fn kept_pieces(
        &self,
        picks: &[TopoRef],
        picked: &PickedFaces,
    ) -> Option<Vec<TopoRef>> {
        (!picked.halved.is_empty()).then(|| {
            self.stored_anew(picks, |pick| {
                let (_, piece) = picked.halved.iter().find(|(halved, _)| halved == pick)?;
                Some(vec![piece.clone()])
            })
        })
    }

    /// The sentences naming the `left` pieces by the parts they lie on.
    fn left_out(&self, left: &[Shape], words: &SplitWords) -> String {
        let parts = self.parts_holding(left);
        let several = left.len() > 1;
        let pieces = if several { "pieces" } else { "piece" };
        let place = match parts.as_slice() {
            [] => format!("other {pieces}"),
            [only] => format!("{pieces} on {only}"),
            [rest @ .., last] => format!("{pieces} on {} and {last}", rest.join(", ")),
        };
        let (spared, pick) = if several {
            (words.spared[1], ("those pieces", "them"))
        } else {
            (words.spared[0], ("that piece", "it"))
        };
        format!(
            "An earlier step split a picked face, and its {place} {spared}. Pick {} to {} {} too.",
            pick.0, words.act, pick.1
        )
    }

    /// The names of the parts that hold one of `pieces`, none with a single part in the model.
    pub(super) fn parts_holding(&self, pieces: &[Shape]) -> Vec<String> {
        let bodies = self.bodies.bodies();
        if bodies.len() < 2 {
            return Vec::new();
        }
        bodies
            .iter()
            .filter(|body| {
                body.shape
                    .faces()
                    .any(|face| holds(pieces, &Shape::from_face(&face)))
            })
            .map(|body| self.part_name(body))
            .collect()
    }

    /// `picks` with each one `pieces` knows replaced by references to those pieces as they are now.
    fn stored_anew(
        &self,
        picks: &[TopoRef],
        pieces: impl Fn(&TopoRef) -> Option<Vec<Shape>>,
    ) -> Vec<TopoRef> {
        let neighbors = self.names.neighbors(&self.body);
        let mut now: Vec<TopoRef> = Vec::new();
        for pick in picks {
            let stored = pieces(pick).map_or_else(
                || vec![pick.clone()],
                |pieces| {
                    pieces
                        .iter()
                        .filter_map(|piece| neighbors.placed_reference(piece))
                        .collect()
                },
            );
            for reference in stored {
                if !now.contains(&reference) {
                    now.push(reference);
                }
            }
        }
        now
    }
}

/// How a step's warning of a split face speaks of the pieces.
pub(super) struct SplitWords {
    /// What the pieces it took are.
    pub(super) taken: &'static str,
    /// What one piece it left out does, and what several do.
    pub(super) spared: [&'static str; 2],
    /// What picking a piece makes the step do with it.
    pub(super) act: &'static str,
    pub(super) pick_again: WalkError,
}

/// The model around the pieces of split faces, looked at only when a face is in several pieces.
struct Surroundings<'s, 'a> {
    state: &'s WalkState<'a>,
    neighbors: OnceCell<Neighbors<'s>>,
}

/// One piece of a split face, or several taken together.
struct Piece {
    size: f64,
    /// The names of the faces around it, see [`plain`].
    around: BTreeSet<TopoName>,
}

impl<'s, 'a> Surroundings<'s, 'a> {
    const fn new(state: &'s WalkState<'a>) -> Self {
        Self {
            state,
            neighbors: OnceCell::new(),
        }
    }

    /// Every piece of the face `pick` was made on, when it names several and fits none of them best.
    fn whole(&self, pick: &TopoRef) -> Vec<Shape> {
        // Only faces the exact name holds are pieces of one face, twins never were.
        let live: Vec<Shape> = self
            .state
            .names
            .resolve(&pick.name)
            .iter()
            .map(|live| live.shape.clone())
            .collect();
        if live.len() < 2 {
            return Vec::new();
        }
        let split_off = self.split_off(pick, &live);
        live.into_iter().chain(split_off).collect()
    }

    /// The pieces besides `taken` of the face `pick` was made on, which an earlier step split since.
    fn split_off(&self, pick: &TopoRef, taken: &[Shape]) -> Vec<Shape> {
        let names = &self.state.names;
        if pick.name.kind != SubshapeKind::Face {
            return Vec::new();
        }
        let Some(first) = taken.first() else {
            return Vec::new();
        };
        // The pick may stand for a face numbered alike while its own name went to another face.
        let own_name = names.resolve(&pick.name);
        let name = if own_name.iter().any(|live| live.shape.is_same(first)) {
            &pick.name
        } else if let Some(name) = names.name_of(first) {
            name
        } else {
            return Vec::new();
        };
        let mut others = names.pieces(name);
        others.retain(|(_, live)| !holds(taken, &live.shape));
        if others.is_empty() {
            return Vec::new();
        }
        let part = self.piece(taken);
        others
            .into_iter()
            .map(|(_, live)| live.shape.clone())
            .filter(|other| {
                let other = self.piece(std::slice::from_ref(other));
                covers(pick, name.uncut().step, &part, &other)
            })
            .collect()
    }

    fn piece(&self, shapes: &[Shape]) -> Piece {
        let neighbors = self
            .neighbors
            .get_or_init(|| self.state.names.neighbors(&self.state.body));
        let around: Vec<TopoName> = shapes
            .iter()
            .flat_map(|shape| neighbors.of(shape))
            .collect();
        Piece {
            size: shapes
                .iter()
                .filter_map(|shape| shape.as_face()?.area())
                .sum(),
            around: plain(&around),
        }
    }
}

/// `names` as they were before a split, each once.
fn plain(names: &[TopoName]) -> BTreeSet<TopoName> {
    names.iter().map(|name| name.uncut().untwined()).collect()
}

/// Whether `pick`, which stands for `part` now, was made on a face that also held `other`.
///
/// `own` is the step that made the face. The faces around a pick are stored with it, so one made
/// after the split holds a wall of the step that parted the pieces. The size decides only when
/// no face around tells.
fn covers(pick: &TopoRef, own: Uuid, part: &Piece, other: &Piece) -> bool {
    let stored = plain(&pick.adjacency);
    let only_other = |name: &TopoName| other.around.contains(name) && !part.around.contains(name);
    if stored.iter().any(only_other) {
        return true;
    }
    if !stored.is_empty() {
        let known: BTreeSet<Uuid> = stored.iter().map(|name| name.step).collect();
        let mut near_other = other
            .around
            .iter()
            .filter(|name| name.step != own && known.contains(&name.step))
            .peekable();
        if near_other.peek().is_some() {
            // One face around both pieces may be a chamfer along the whole face or the wall that
            // parted them, and only a wall leaves no newer step between them.
            let newer = |name: &TopoName| {
                !known.contains(&name.step)
                    && other.around.iter().any(|face| face.step == name.step)
            };
            return near_other.all(|name| stored.contains(name)) && part.around.iter().any(newer);
        }
        if !part.around.is_subset(&stored) {
            return true;
        }
    }
    let off = |size: f64| {
        (size.max(1e-9) / pick.fingerprint.size.max(1e-9))
            .ln()
            .abs()
    };
    off(part.size + other.size) < off(part.size)
}

pub(super) fn holds(shapes: &[Shape], shape: &Shape) -> bool {
    shapes.iter().any(|s| s.is_same(shape))
}
