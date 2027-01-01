//! The inputs of the Move dialog: its body and what an Align lays on what, and how a new Move starts
//! from the part.

use super::inputs::{only_body, words};
use super::kind::{Kind, NewStep, Takes};
use crate::body::Body;
use crate::built_model::BuiltModel;
use crate::operation::move_body::{default_pivot, Align, AlignPick, AlignTo, MoveBody};
use crate::operation::sketch::SketchPlane;
use std::borrow::Cow;

/// An input of a Move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveInput {
    Body,
    /// What an Align lays on its target.
    From,
    To,
}

impl MoveInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Body => words::inputs_move_body(),
            Self::From => words::inputs_move_from(),
            Self::To => words::inputs_move_to(),
        }
    }
}

/// The inputs `moved` has, in the order its dialog shows them.
#[must_use]
pub const fn inputs(moved: &MoveBody) -> &'static [MoveInput] {
    if moved.align.is_some() {
        &[MoveInput::Body, MoveInput::From, MoveInput::To]
    } else {
        &[MoveInput::Body]
    }
}

/// The first input `moved` still needs before Accept. An Align asks for its From first, which also
/// gives it its body.
#[must_use]
pub fn missing(moved: &MoveBody) -> Option<MoveInput> {
    let align = moved.align.as_deref();
    if align.is_some_and(|align| align.from.is_none()) {
        Some(MoveInput::From)
    } else if moved.body.is_none() {
        Some(MoveInput::Body)
    } else if align.is_some_and(|align| align.to.is_none()) {
        Some(MoveInput::To)
    } else {
        None
    }
}

/// Starts a new Move with the only body of `model`, if there is one, until a pick chooses another.
pub fn start(moved: &mut MoveBody, model: Option<&BuiltModel>) {
    if let Some(body) = only_body(model) {
        take_body(moved, body);
    }
}

/// Moves `body`, which turns about its middle.
pub fn take_body(moved: &mut MoveBody, body: &Body) {
    moved.pivot = default_pivot(&body.shape).unwrap_or(moved.pivot);
    moved.body = Some(body.id.clone());
}

/// The middle of the box around all of `bodies`, where a turn of several together starts from.
#[must_use]
pub fn common_middle<'a>(bodies: impl IntoIterator<Item = &'a Body>) -> Option<[f64; 3]> {
    let mut around: Option<([f64; 3], [f64; 3])> = None;
    for body in bodies {
        let (min, max) = body.shape.exact_box()?;
        around = Some(around.map_or((min, max), |(low, high)| {
            let low = [0, 1, 2].map(|i| f64::min(low[i], min[i]));
            (low, [0, 1, 2].map(|i| f64::max(high[i], max[i])))
        }));
    }
    let (low, high) = around?;
    Some([0, 1, 2].map(|i| f64::midpoint(low[i], high[i])))
}

/// Turns the body about `pivot` from here on, which its shift stays the same for.
pub const fn turn_about(moved: &mut MoveBody, pivot: [f64; 3]) {
    moved.pivot = pivot;
}

/// Lays `from` of `model` on the target. Without a body yet, the one it lies on moves.
pub fn take_from(moved: &mut MoveBody, from: AlignPick, model: &BuiltModel) {
    if moved.body.is_none() {
        if let Some(body) = model.body_of_align_pick(&from) {
            take_body(moved, body);
        }
    }
    if let Some(align) = &mut moved.align {
        repick(align, Some(model), |align| align.from = Some(from));
    }
}

/// Lays the body on `to` of `model`.
pub fn take_to(moved: &mut MoveBody, to: AlignTo, model: &BuiltModel) {
    if let Some(align) = &mut moved.align {
        repick(align, Some(model), |align| align.to = Some(to));
    }
}

/// Puts `change` into `align`. Picks that lay the axis of a round face on something set Flip
/// once so the body makes the smaller turn on `model`, and Flip goes back off when the axis goes.
fn repick(align: &mut Align, model: Option<&BuiltModel>, change: impl FnOnce(&mut Align)) {
    let before = (align.from.clone(), align.to.clone());
    let took_axis = align.takes_axis();
    change(align);
    if (&before.0, &before.1) == (&align.from, &align.to) {
        return;
    }
    if align.takes_axis() {
        align.flip = model.is_some_and(|model| align.turns_less_flipped(model));
    } else if took_axis {
        align.flip = false;
    }
}

/// Switches between moving freely and an Align, whether that changed anything. The numbers of a free
/// move stay, the picks of an Align go.
pub fn set_aligned(moved: &mut MoveBody, aligned: bool) -> bool {
    let switched = moved.align.is_some() != aligned;
    if switched {
        moved.align = aligned.then(Box::default);
    }
    switched
}

/// Empties `input`.
pub fn clear(moved: &mut MoveBody, input: MoveInput) {
    match (input, moved.align.as_deref_mut()) {
        (MoveInput::Body, _) => moved.body = None,
        (MoveInput::From, Some(align)) => repick(align, None, |align| align.from = None),
        (MoveInput::To, Some(align)) => repick(align, None, |align| align.to = None),
        (MoveInput::From | MoveInput::To, None) => {}
    }
}

/// A switch of a Move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveSwitch {
    /// Lays the body on something instead of moving it by numbers.
    Aligned(bool),
    /// Turns an aligned body around.
    Flipped(bool),
}

impl Kind for MoveBody {
    type Input = MoveInput;
    type Switch = MoveSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<MoveInput> {
        inputs(self).to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<MoveInput> {
        missing(self)
    }

    fn hint(&self, input: MoveInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: MoveInput) -> Takes {
        match input {
            MoveInput::Body | MoveInput::From => Takes::Other,
            MoveInput::To => Takes::Plane,
        }
    }

    fn clear(&mut self, input: MoveInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: MoveSwitch) {
        match switch {
            MoveSwitch::Aligned(aligned) => {
                set_aligned(self, aligned);
            }
            MoveSwitch::Flipped(flipped) => {
                if let Some(align) = &mut self.align {
                    align.flip = flipped;
                }
            }
        }
    }

    fn take_plane(&mut self, input: MoveInput, plane: SketchPlane, model: &BuiltModel) {
        if input == MoveInput::To {
            take_to(self, AlignTo::Plane(plane), model);
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.model);
    }
}
