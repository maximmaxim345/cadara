//! What a Thread takes from its faces and what its type changes about its numbers.

use super::last_sizes::{Sizes, StartSizes};
use crate::built_model::BuiltModel;
use crate::number::Number;
use crate::operation::thread_step::{ByHand, RoundWall, ThreadKind, ThreadLength, ThreadStep};

/// Starts a new Thread with the play accepted last for its kind.
pub fn start(thread: &mut ThreadStep, from: &StartSizes) {
    thread.play = from.last.play(thread.kind);
}

/// Fits `thread` to its first face in `model`, but for what was chosen `by_hand`. A thread that becomes
/// another kind takes the play that kind had last.
pub fn fit(thread: &mut ThreadStep, model: &BuiltModel, by_hand: ByHand, last: &Sizes) {
    let wall = thread.faces.first().and_then(|face| model.round_wall(face));
    let Some(wall) = wall else { return };
    let kind = thread.kind;
    thread.fit_wall(&wall, by_hand);
    if thread.kind != kind && !by_hand.play {
        thread.play = last.play(thread.kind);
    }
}

/// Makes the thread a screw or a jar lid with the numbers that fit `wall`, the one of its first face.
/// The numbers it fitted lose their expressions, which the caller drops with it.
pub fn set_kind(
    thread: &mut ThreadStep,
    kind: ThreadKind,
    wall: Option<RoundWall>,
    by_hand: &mut ByHand,
    last: &Sizes,
) -> Vec<Number> {
    thread.kind = kind;
    (by_hand.kind, by_hand.size) = (true, false);
    let mut fitted = vec![Number::Diameter, Number::Pitch];
    if !by_hand.play {
        fitted.push(Number::Play);
        thread.play = last.play(kind);
    }
    if !by_hand.length {
        fitted.push(Number::ThreadLength);
    }
    let wall = wall.unwrap_or(RoundWall {
        diameter: thread.diameter,
        length: f64::INFINITY,
        boss: true,
        marked: None,
    });
    thread.fit_wall(&wall, *by_hand);
    fitted
}

/// Threads the whole face, or only a distance of it: the one it has, the one `typed` before, else as
/// long as the thread is wide.
pub fn set_whole_face(thread: &mut ThreadStep, whole: bool, typed: Option<ThreadLength>) {
    if whole {
        thread.length = ThreadLength::WholeFace;
    } else if !matches!(thread.length, ThreadLength::Distance { .. }) {
        thread.length = typed.unwrap_or(ThreadLength::Distance {
            length: thread.diameter,
        });
    }
}
