//! Cuts that prove themselves, for tools whose walls nearly touch the round face they cut.

use super::{
    compound_of, merge_faces, overlaps, solid_volume, with_untouched, Booleans, CutError, WalkState,
};
use crate::topo::registry::NameRegistry;
use occara::shape::{Line, PointState, Shape, ShapeOperation};
use std::borrow::Cow;
use std::cell::OnceCell;
use uuid::Uuid;

/// Solids of the body and the tools to cut out of them.
pub(super) struct Cut {
    pub solids: Vec<Shape>,
    pub tools: Vec<Shape>,
    pub taken: Taken,
}

/// What the tools of a [`Cut`] take of the lines it is proven on.
pub(super) enum Taken {
    /// These parts of each line.
    Spans(Vec<Vec<[f64; 2]>>),
    /// What the kernel finds of each line in the tools, which are known to be right.
    Tools,
}

/// What shows that a cut came out right: what is left of the body on a few lines through and beside
/// the tools is what was there without what they take.
pub(super) struct Proof {
    pub lines: Vec<Line>,
    /// How far off a wall may be, well below the size of the tools.
    pub near: f64,
}

impl WalkState<'_> {
    /// Makes every one of `cuts` in the body when the kernel finds the solids they change sound, the
    /// lines of `proof` are as they should be and the solids lose no more than their tools hold.
    /// `names` are the names of all tools.
    pub(super) fn subtract_proven(
        &mut self,
        step: Uuid,
        cuts: &[Cut],
        names: NameRegistry,
        proof: &Proof,
    ) -> Result<(), CutError> {
        let body = self.body.clone();
        let solids = body.solids();
        let (mut ops, mut previews) = (Vec::new(), Vec::new());
        let (mut reached, mut edited, mut most) = (Vec::new(), Vec::new(), 0.0);
        let mut least_tool = f64::INFINITY;
        for cut in cuts {
            let Cut {
                solids: of, tools, ..
            } = cut;
            let hit: Vec<Shape> = of
                .iter()
                .filter(|solid| solids.len() == 1 || tools.iter().any(|tool| overlaps(solid, tool)))
                .cloned()
                .collect();
            let targets = match (hit.as_slice(), self.overlaps.arguments(&hit)) {
                ([], _) => continue,
                (_, Some(arguments)) => arguments.shapes,
                ([solid], None) => vec![solid.clone()],
                (_, None) => vec![compound_of(&hit)],
            };
            for target in targets {
                let op = target.subtract_all_op(tools);
                ops.push((op.shape()?, op));
                previews.push((target, tools));
            }
            #[allow(clippy::cast_precision_loss)]
            let times = hit.len() as f64;
            let volumes: Vec<f64> = tools.iter().map(|tool| self.volume_of(tool)).collect();
            most = volumes.iter().sum::<f64>().mul_add(times, most);
            least_tool = volumes.into_iter().fold(least_tool, f64::min);
            edited.push((compound_of(&hit), cut));
            reached.extend(hit);
        }
        let untouched: Vec<Shape> = solids
            .into_iter()
            .filter(|solid| !reached.iter().any(|hit| hit.is_same(solid)))
            .collect();
        let (made, ops): (Vec<Shape>, Vec<ShapeOperation>) = ops.into_iter().unzip();
        let made = match made.as_slice() {
            [] => compound_of(&[]),
            [made] => made.clone(),
            _ => compound_of(&made.iter().flat_map(Shape::solids).collect::<Vec<_>>()),
        };
        let had = compound_of(&reached);
        let volume = self.volume_of(&had);
        let least = volume.mul_add(1.0 - 1e-6, -most * LOOSE);
        let result = with_untouched(made, &untouched);
        if result.solids().is_empty() {
            return Err(if least <= 0.0 {
                CutError::RemovesAll
            } else {
                CutError::Kernel
            });
        }
        let gain = volume.mul_add(1.0 + 1e-6, most * (LOOSE - 1.0));
        let was_sound = reached.iter().all(Shape::is_valid);
        // The volume alone tells when the body loses all the tools hold.
        let share = volume.mul_add(1e-6, least_tool * WHOLE);
        let expected = OnceCell::new();
        let sound = |made: &Shape| {
            let solids = super::changed_solids(made, &untouched);
            let changed = compound_of(&solids);
            // The kernel's checks can crash on a solid without volume.
            solid_volume(&self.volumes, &changed).map_or(least <= 0.0, |left| {
                // Each on its own, since solids that touch make no valid shape together.
                (least..=gain).contains(&left)
                    && (!was_sound || solids.iter().all(Shape::is_valid))
                    && ((volume - left - most).abs() <= share
                        || expected
                            .get_or_init(|| proof.expected(&edited))
                            .as_ref()
                            .is_some_and(|expected| proof.holds(&changed, expected)))
            })
        };
        let merged = merge_faces(&result, &body).filter(|(merge, merged)| {
            let sound = sound(merged);
            if !sound {
                merge.undo();
            }
            sound
        });
        if merged.is_none() && !sound(&result) {
            return Err(CutError::Kernel);
        }
        for (target, tools) in previews {
            self.preview_cuts(step, &target, tools);
        }
        self.names.merge(names);
        self.names.apply_history(&Booleans(ops), &result);
        self.body = match merged {
            Some((merge, merged)) => {
                self.names.apply_history(&merge, &merged);
                merged
            }
            None => result,
        };
        Ok(())
    }
}

impl Proof {
    /// What has to be left on every line of the solids of `edited` after their cuts, `None` when the
    /// kernel can't tell.
    fn expected(&self, edited: &[(Shape, &Cut)]) -> Option<Vec<Vec<[f64; 2]>>> {
        let mut expected = vec![Vec::new(); self.lines.len()];
        for (solids, cut) in edited {
            let were = solids.spans_along(&self.lines, 1e-7)?;
            let taken = match &cut.taken {
                Taken::Spans(spans) => Cow::Borrowed(spans),
                Taken::Tools => Cow::Owned(compound_of(&cut.tools).spans_along(&self.lines, 1e-7)?),
            };
            for ((expected, were), taken) in expected.iter_mut().zip(were).zip(taken.iter()) {
                expected.extend(without(were, taken));
            }
        }
        Some(expected)
    }

    /// Whether what `made` has on every line is what is `expected` there.
    fn holds(&self, made: &Shape, expected: &[Vec<[f64; 2]>]) -> bool {
        let Some(spans) = made.spans_along(&self.lines, 1e-7) else {
            return false;
        };
        let differ: Vec<([f64; 3], PointState)> = self
            .lines
            .iter()
            .zip(&spans)
            .zip(expected)
            .flat_map(|((line, is), should)| {
                let left = without(is.clone(), should).into_iter();
                let lost = without(should.clone(), is).into_iter();
                left.map(|part| (part, PointState::Outside))
                    .chain(lost.map(|part| (part, PointState::Inside)))
                    .filter(|([from, to], _)| to - from > self.near)
                    .map(|([from, to], should)| (line.at(f64::midpoint(from, to)), should))
                    .collect::<Vec<_>>()
            })
            .collect();
        if differ.is_empty() {
            return true;
        }
        // The line can have missed a face it crosses, so more than it has to tell.
        let (points, should): (Vec<_>, Vec<_>) = differ.into_iter().unzip();
        made.classify_points(&points, 1e-7)
            .is_some_and(|states| states == should)
    }
}

/// The parts of `spans` outside `taken`.
fn without(spans: Vec<[f64; 2]>, taken: &[[f64; 2]]) -> Vec<[f64; 2]> {
    taken.iter().fold(spans, |spans, [start, end]| {
        spans
            .into_iter()
            .flat_map(|[from, to]| [[from, to.min(*start)], [from.max(*end), to]])
            .filter(|[from, to]| to > from)
            .collect()
    })
}

/// How close to the volume of its tools a cut that takes all of it comes, as a share of the smallest
/// tool. Then nothing is left in them and nothing lost beside them.
const WHOLE: f64 = 5e-3;

/// How much more than the volume of its tools a cut may seem to remove, and by how much of it the
/// body may seem to grow. The kernel misreads the volume of a solid whose faces nearly touching
/// curves bound by a few percent.
const LOOSE: f64 = 1.1;
