//! The booleans of a Combine that joins bodies, also of bodies that touch only along a line.

use super::combine::boolean;
use super::line_contact::{crosses, LineContact};
use super::touching::{Expected, Judge};
use super::{compound_of, sound_boolean, Checked, FuseError};
use crate::operation::combine::CombineMode;
use occara::shape::{FaceVolumes, OperationError, Shape, ShapeOperation};
use std::slice::from_ref;

/// How a target and its tools become one.
pub(super) struct Join {
    /// Every operation in turn, with all solids there are after it.
    pub(super) steps: Vec<(ShapeOperation, Vec<Shape>)>,
    /// Whether a tool moved off a line it touched another body along.
    pub(super) stepped_aside: bool,
}

/// Fuses `tools` into `target` at once. When some of them touch along a line of a round face, where the kernel
/// often gives a wrong result, that result stays only when it is right. Else they are joined one after another,
/// the `oldest_first`.
pub(super) fn join(
    target: &Shape,
    tools: &[Shape],
    oldest_first: &[Shape],
    volumes: &FaceVolumes,
) -> Result<Join, FuseError> {
    let at_once = || fuse(target, tools, volumes);
    let whole = |made: Checked| Join {
        steps: vec![(made.op, made.result.solids())],
        stepped_aside: false,
    };
    if !touch_along_line(target, tools) {
        return Ok(whole(at_once()?));
    }
    let one_by_one = one_by_one(target, oldest_first, volumes);
    // The only tool was judged with everything there is.
    if tools.len() == 1 {
        return one_by_one;
    }
    let reached: Vec<Shape> = from_ref(target)
        .iter()
        .chain(tools)
        .flat_map(Shape::solids)
        .collect();
    let judge = Judge {
        reached: &reached,
        untouched: &[],
        expected: one_by_one
            .as_ref()
            .ok()
            .and_then(|join| Expected::like(&join.steps.last()?.1, &reached)),
        refuses_walls: false,
    };
    let right = |made: &Checked| {
        judge.sound(&made.body) != Some(false)
            && judge.complete(&made.body)
            && tools.iter().all(|tool| !crosses(&judge, &made.body, tool))
    };
    let before = compound_of(&reached);
    match at_once().map(|made| Checked::merged((made.op, made.result), Some(&before))) {
        Ok(made) => {
            let right = right(&made);
            let made = made.unmerged();
            if right {
                Ok(whole(made))
            } else {
                one_by_one
            }
        }
        Err(_) => one_by_one,
    }
}

/// One boolean that joins `tools` into `target`.
fn fuse(target: &Shape, tools: &[Shape], volumes: &FaceVolumes) -> Result<Checked, OperationError> {
    let inputs = [from_ref(target), tools].concat();
    let run = |fuzzy| boolean(CombineMode::Join, target, tools, fuzzy);
    sound_boolean(run, inputs, volumes)
}

/// Whether some of the bodies touch each other along a line of a round face.
fn touch_along_line(target: &Shape, tools: &[Shape]) -> bool {
    let bodies: Vec<&Shape> = from_ref(target).iter().chain(tools).collect();
    bodies.iter().enumerate().any(|(i, body)| {
        let solids = body.solids();
        bodies[i + 1..]
            .iter()
            .any(|other| LineContact::find(&solids, other).is_some())
    })
}

/// Fuses each of `tools` in turn, stepped aside where it touches along a line and the kernel gets that wrong.
/// When that doesn't help either, the bodies are fused into the tool instead, which the kernel can get right.
fn one_by_one(target: &Shape, tools: &[Shape], volumes: &FaceVolumes) -> Result<Join, FuseError> {
    let mut joined = target.clone();
    let mut join = Join {
        steps: Vec::new(),
        stepped_aside: false,
    };
    for (i, tool) in tools.iter().enumerate() {
        let reached = joined.solids();
        let waiting: Vec<Shape> = tools[i + 1..].iter().flat_map(Shape::solids).collect();
        let judge = Judge {
            reached: &reached,
            untouched: &[],
            expected: Expected::new(&reached, false, &tool.solids()),
            refuses_walls: false,
        };
        let before = compound_of(&reached);
        let fuse = |target: &Shape, tool: &Shape| {
            let made = fuse(target, from_ref(tool), volumes)?;
            Ok(Checked::merged((made.op, made.result), Some(&before)))
        };
        // The move of what stepped aside, with that and what stayed in place.
        let (made, aside) = if let Some(contact) = LineContact::find(&reached, tool) {
            let turned = || {
                let contact = LineContact::find(&tool.solids(), &joined)?;
                let fused = contact.fuse(&judge, &joined, |joined| fuse(tool, joined));
                let (made, aside) = fused.ok()?;
                Some((made, aside.map(|(op, aside)| (op, aside, tool))))
            };
            match contact.fuse(&judge, tool, |tool| fuse(&joined, tool)) {
                Ok((made, aside)) => (made, aside.map(|(op, aside)| (op, aside, &joined))),
                Err(refused) => turned().ok_or(refused)?,
            }
        } else {
            let made: Checked =
                fuse(&joined, tool).map_err(|_: OperationError| FuseError::Kernel)?;
            if judge.sound(&made.body) == Some(false) {
                return Err(FuseError::Kernel);
            }
            (made, None)
        };
        if let Some((op, aside, still)) = aside {
            join.stepped_aside = true;
            let solids = [still.solids(), aside.solids(), waiting.clone()].concat();
            join.steps.push((op, solids));
        }
        // The Combine merges the faces once all tools are in.
        let made = made.unmerged();
        let solids = [made.result.solids(), waiting].concat();
        join.steps.push((made.op, solids));
        joined = made.result;
    }
    Ok(join)
}
