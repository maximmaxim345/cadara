//! Finding the constraints that over define a system.

use std::cell::Cell;

use nalgebra::DVector;

use crate::curve::{Contact, CurveHandle};
use crate::jacobian::Metric;
use crate::math;
use crate::rank::Triangular;
use crate::solve::{identity, Kept, SolveStatus, TOLERANCE};
use crate::system::{OffsetCurve, PointDef, PointHandle, ScalarDef, ScalarHandle, System};
use crate::Constraint;

/// Singular values below this count as lost rank, above the slope a solve leaves at a converged double root.
const RANK_TOLERANCE: f64 = 1e-4;
/// Share of the largest gap a stalled row must keep to count as part of the contradiction.
const GAP_SHARE: f64 = 1e-3;
/// Steps a removal trial takes from where the solve stalled, enough for one that resolves it to converge.
const TRIAL_ITERATIONS: usize = 30;
/// Share of a variable's size a retried trial moves it by.
const NUDGE: f64 = 1e-3;
/// Spreads the nudges of neighboring variables evenly, so no two lines keep their directions.
const GOLDEN: f64 = 0.618_033_988_749_894_9;
/// Solver work the trials of one search may spend, in steps times free variables times rows.
const WORK_BUDGET: usize = 24_000_000;
/// Share of its drawn length below which a direction a constraint reads counts as shrunk to a point.
const COLLAPSED: f64 = 1e-3;

/// A constraint that takes another form while a candidate is left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Swap {
    /// Index of the candidate whose removal changes the constraint.
    pub dropped: usize,
    /// Index of the constraint that changes.
    pub index: usize,
    /// The form the constraint takes without the candidate.
    pub form: Constraint,
}

/// What one round of the search found.
enum Round {
    /// Each of these alone ends the over definition.
    Fixes(Vec<usize>),
    /// A smallest set that over defines the system, the last one the least preferred to keep.
    Smallest(Vec<usize>),
}

/// Constraints sharing no free variable with the rest of the system, with the variables they don't read held still.
struct Part<'a> {
    sys: System,
    swaps: Vec<Swap>,
    /// What is left of [`WORK_BUDGET`], so a large sketch names only some conflicts, or none, rather than stall the app.
    work_left: &'a Cell<usize>,
}

impl System {
    /// Number of constraints added so far, the index the next one gets.
    #[must_use]
    pub const fn constraint_count(&self) -> usize {
        self.constraints.len()
    }

    /// The constraint added as the `index`th.
    #[must_use]
    pub fn constraint(&self, index: usize) -> &Constraint {
        &self.constraints[index]
    }

    /// How far constraint `index` is from holding at the current values, as the largest of its residuals.
    #[must_use]
    pub fn residual(&self, index: usize) -> f64 {
        let mut residuals = Vec::new();
        self.constraints[index].residuals(self, &mut residuals);
        residuals.into_iter().map(f64::abs).fold(0.0, f64::max)
    }

    /// The candidates (indices in the order added) whose removal alone ends the over definition, else a smallest set per conflict keeping later candidates.
    #[must_use]
    pub fn conflicts(&self, candidates: &[usize], swaps: &[Swap]) -> Vec<usize> {
        let mut out = Vec::new();
        let work_left = Cell::new(WORK_BUDGET);
        for members in self.parts(swaps) {
            let local = |i: usize| members.iter().position(|&m| m == i);
            let candidates: Vec<usize> = candidates.iter().filter_map(|&c| local(c)).collect();
            let swaps: Vec<Swap> = swaps
                .iter()
                .filter_map(|s| {
                    Some(Swap {
                        dropped: local(s.dropped)?,
                        index: local(s.index)?,
                        form: s.form.clone(),
                    })
                })
                .collect();
            let part = Part {
                sys: self.only(&members, &swaps),
                swaps,
                work_left: &work_left,
            };
            out.extend(part.search(&candidates).into_iter().map(|i| members[i]));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The constraints in groups that share no free variable, also through a swap, drags left out.
    fn parts(&self, swaps: &[Swap]) -> Vec<Vec<usize>> {
        const fn root(parent: &[usize], mut i: usize) -> usize {
            while parent[i] != i {
                i = parent[i];
            }
            i
        }
        let mut parent: Vec<usize> = (0..self.constraints.len()).collect();
        let mut owner: Vec<Option<usize>> = vec![None; self.vars.len()];
        let reading = self
            .constraints
            .iter()
            .enumerate()
            .filter(|(_, c)| !matches!(c, Constraint::Drag { .. }))
            .chain(swaps.iter().map(|s| (s.index, &s.form)));
        let mut ties: Vec<(usize, usize)> = swaps.iter().map(|s| (s.dropped, s.index)).collect();
        for (i, c) in reading {
            for slot in self.reads(c) {
                match owner[slot] {
                    Some(other) => ties.push((other, i)),
                    None => owner[slot] = Some(i),
                }
            }
        }
        for (a, b) in ties {
            let (a, b) = (root(&parent, a), root(&parent, b));
            parent[a] = b;
        }
        let mut parts: Vec<(usize, Vec<usize>)> = Vec::new();
        for (i, c) in self.constraints.iter().enumerate() {
            if matches!(c, Constraint::Drag { .. }) {
                continue;
            }
            let r = root(&parent, i);
            match parts.iter_mut().find(|(at, _)| *at == r) {
                Some((_, part)) => part.push(i),
                None => parts.push((r, vec![i])),
            }
        }
        parts.into_iter().map(|(_, part)| part).collect()
    }

    /// The system of the `part` constraints alone, with every variable they and their `swaps` don't read held still.
    fn only(&self, part: &[usize], swaps: &[Swap]) -> Self {
        let mut sys = self.clone();
        sys.constraints = part.iter().map(|&i| self.constraints[i].clone()).collect();
        let mut read = vec![false; self.vars.len()];
        for c in sys.constraints.iter().chain(swaps.iter().map(|s| &s.form)) {
            for slot in self.reads(c) {
                read[slot] = true;
            }
        }
        for (frozen, read) in sys.frozen.iter_mut().zip(read) {
            *frozen |= !read;
        }
        sys
    }

    /// The free variable slots the residuals of `c` read.
    pub(crate) fn reads(&self, c: &Constraint) -> Vec<usize> {
        let (points, scalars, _) = c.operands();
        self.slots(&points, &scalars)
    }

    /// The free variable slots `points` and `scalars` depend on, ascending.
    pub(crate) fn slots(&self, points: &[PointHandle], scalars: &[ScalarHandle]) -> Vec<usize> {
        let mut slots: Vec<usize> = scalars.iter().map(|&s| self.scalar_slot(s)).collect();
        for &p in points {
            self.point_slots(p, &mut slots);
        }
        slots.retain(|&slot| !self.frozen[slot]);
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    pub(crate) fn point_slots(&self, p: PointHandle, out: &mut Vec<usize>) {
        match self.point_defs()[p.0] {
            PointDef::Var(slot) => out.extend([slot, slot + 1]),
            PointDef::Translated { base, along, .. } => {
                for p in [base, along.0, along.1] {
                    self.point_slots(p, out);
                }
            }
            PointDef::Rotated { base, center, .. }
            | PointDef::RadialOffset { base, center, .. } => {
                for p in [base, center] {
                    self.point_slots(p, out);
                }
            }
            PointDef::Mirrored { base, axis } => {
                for p in [base, axis.0, axis.1] {
                    self.point_slots(p, out);
                }
            }
            PointDef::LineOffset { base, line, .. } => {
                for p in [base, line.0, line.1] {
                    self.point_slots(p, out);
                }
            }
            PointDef::Corner {
                near,
                first,
                second,
            } => {
                self.point_slots(near, out);
                for curve in [first, second] {
                    let (a, b) = match curve {
                        OffsetCurve::Free { curve, .. } => {
                            self.curve_slots(curve, out);
                            continue;
                        }
                        OffsetCurve::Line { a, b, .. } => (a, b),
                        OffsetCurve::Circle {
                            center, through, ..
                        } => (center, through),
                    };
                    self.point_slots(a, out);
                    self.point_slots(b, out);
                }
            }
            PointDef::OnCurve { curve, contact, .. } => {
                self.curve_slots(curve, out);
                match contact {
                    Contact::Nearest(p) | Contact::Around { center: p, .. } => {
                        self.point_slots(p, out);
                    }
                    Contact::AlongLine { line: (a, b), .. } => {
                        self.point_slots(a, out);
                        self.point_slots(b, out);
                    }
                    Contact::Beside { other, .. } => self.curve_slots(other, out),
                    Contact::End(_) => {}
                }
            }
        }
    }

    fn curve_slots(&self, curve: CurveHandle, out: &mut Vec<usize>) {
        let def = self.curve_def(curve);
        for p in &def.points {
            self.point_slots(*p, out);
        }
        out.extend(def.scalars.iter().map(|s| self.scalar_slot(*s)));
    }

    pub(crate) fn scalar_slot(&self, s: ScalarHandle) -> usize {
        match self.scalar_defs()[s.0] {
            ScalarDef::Var(slot) => slot,
            ScalarDef::Offset { base, .. } => self.scalar_slot(base),
        }
    }
}

impl Part<'_> {
    fn search(&self, candidates: &[usize]) -> Vec<usize> {
        let mut dropped = vec![false; self.sys.constraints.len()];
        let mut start = self.sys.vars.clone();
        let mut out = Vec::new();
        while self.work_left.get() > 0 {
            let Some((suspects, stalled)) = self.suspects(&dropped, &start) else {
                break;
            };
            // Trials start where the solve stalled, so one that resolves it converges in a few steps.
            start = stalled;
            let left: Vec<usize> = candidates
                .iter()
                .copied()
                .filter(|&c| !dropped[c])
                .collect();
            let near: Vec<usize> = left
                .iter()
                .copied()
                .filter(|c| suspects.contains(c))
                .collect();
            let round_from = |start: &[f64]| {
                self.round(&dropped, &near, start).or_else(|| {
                    (near.len() < left.len())
                        .then(|| self.round(&dropped, &left, start))
                        .flatten()
                })
            };
            let round = match round_from(&start) {
                Some(Round::Fixes(fixes)) => Some(Round::Fixes(fixes)),
                // The stall may have collapsed a curve or stopped where a residual has no slope, so no removal converges from it.
                stalled => round_from(&self.nudged()).or(stalled),
            };
            match round {
                Some(Round::Fixes(fixes)) => {
                    out.extend(fixes);
                    break;
                }
                Some(Round::Smallest(smallest)) => {
                    dropped[*smallest.last().expect("a smallest set is never empty")] = true;
                    out.extend(smallest);
                }
                None => break,
            }
        }
        out
    }

    /// The positions of the sketch moved a little, a start off any point where a residual has no slope.
    // Only a diagnosis starts here and nothing of it is stored, so its bits may differ by platform.
    #[allow(clippy::disallowed_methods)]
    fn nudged(&self) -> Vec<f64> {
        let mut start = self.sys.vars.clone();
        let mut turn = 0.0_f64;
        for slot in self.sys.free_slots() {
            turn = (turn + GOLDEN).fract();
            let spread = turn.mul_add(2.0, -1.0);
            start[slot] = (NUDGE * spread).mul_add(1.0 + start[slot].abs(), start[slot]);
        }
        start
    }

    /// The fixes among `candidates`, else a smallest set of them, `None` when neither is found within the work left.
    fn round(&self, dropped: &[bool], candidates: &[usize], start: &[f64]) -> Option<Round> {
        let mut fixes = Vec::new();
        for &c in candidates {
            let mut without = dropped.to_vec();
            without[c] = true;
            match self.over_defined(&without, start) {
                Some(false) => fixes.push(c),
                Some(true) => {}
                None => break,
            }
        }
        if !fixes.is_empty() {
            return Some(Round::Fixes(fixes));
        }
        let mut trial = dropped.to_vec();
        for &c in candidates {
            trial[c] = true;
            if !self.over_defined(&trial, start)? {
                trial[c] = false;
            }
        }
        let smallest: Vec<usize> = candidates.iter().copied().filter(|&c| !trial[c]).collect();
        (!smallest.is_empty()).then_some(Round::Smallest(smallest))
    }

    /// The system without the `dropped` constraints, solved from `start`, whether it converged and the index each constraint left had.
    fn solved_without(
        &self,
        dropped: &[bool],
        start: &[f64],
        near: bool,
    ) -> (System, bool, Vec<usize>) {
        let mut sys = self.sys.clone();
        sys.vars = start.to_vec();
        let kept: Vec<usize> = (0..dropped.len()).filter(|&i| !dropped[i]).collect();
        sys.constraints = kept
            .iter()
            .map(|&i| {
                self.swaps
                    .iter()
                    .rev()
                    .find(|s| s.index == i && dropped[s.dropped])
                    .map_or(&self.sys.constraints[i], |s| &s.form)
                    .clone()
            })
            .collect();
        let free = sys.free_slots();
        let converged = if free.is_empty() {
            sys.residual_vector().amax() < TOLERANCE
        } else if near {
            let metric = identity(free.len());
            let met = self.descend(&mut sys, &free, &metric);
            if self.collapses(&sys) {
                // Steps that keep the directions the constraints read turn a line rather than shrink it to a point.
                sys.vars = start.to_vec();
                let directions: Vec<Kept> = sys
                    .constraints
                    .iter()
                    .flat_map(Constraint::directions)
                    .map(|(a, b)| Kept::Offset(a, b))
                    .collect();
                let metric = sys.kept_metric(&free, &directions);
                self.descend(&mut sys, &free, &metric) && !self.collapses(&sys)
            } else {
                met
            }
        } else {
            sys.solve().status == SolveStatus::Converged
        };
        (sys, converged, kept)
    }

    /// Takes the steps of one trial from where `sys` lies, `true` when they meet its constraints.
    fn descend(&self, sys: &mut System, free: &[usize], metric: &Metric) -> bool {
        let rows = sys.residual_vector().len();
        let (gap, steps) = sys.descend(free, &DVector::zeros(rows), metric, TRIAL_ITERATIONS);
        // The rank check after a converged trial costs about one more step.
        let work = (steps + 1) * free.len() * rows;
        self.work_left
            .set(self.work_left.get().saturating_sub(work));
        gap < TOLERANCE
    }

    /// Whether the system without the `dropped` constraints fails to solve or repeats a constraint, `None` once the work is spent.
    fn over_defined(&self, dropped: &[bool], start: &[f64]) -> Option<bool> {
        if self.work_left.get() == 0 {
            return None;
        }
        let (sys, converged, _) = self.solved_without(dropped, start, true);
        if !converged {
            return Some(true);
        }
        let free = sys.free_slots();
        if free.is_empty() || sys.constraints.is_empty() {
            return Some(false);
        }
        let rows = sys.binding_rows(sys.holding_rows(&free, &sys.places_read()));
        Some(Triangular::new(free.len(), &rows, RANK_TOLERANCE).rank() < rows.len())
    }

    /// Whether `solved` meets its constraints only by shrinking a direction one of them reads to a point.
    fn collapses(&self, solved: &System) -> bool {
        let length = |sys: &System, (a, b): (PointHandle, PointHandle)| {
            let (a, b) = (sys.point(a), sys.point(b));
            math::hypot(b.0 - a.0, b.1 - a.1)
        };
        solved
            .constraints
            .iter()
            .flat_map(Constraint::directions)
            .any(|pair| length(solved, pair) < COLLAPSED * length(&self.sys, pair))
    }

    /// The constraints the over definition shows in and where the solve ended, `None` while the system without the `dropped` ones isn't over defined.
    fn suspects(&self, dropped: &[bool], start: &[f64]) -> Option<(Vec<usize>, Vec<f64>)> {
        let (sys, converged, kept) = self.solved_without(dropped, start, false);
        let mut owners = Vec::new();
        let mut residuals = Vec::new();
        for (i, c) in sys.constraints.iter().enumerate() {
            c.residuals(&sys, &mut residuals);
            owners.resize(residuals.len(), i);
        }
        let rows: Vec<usize> = if converged {
            let free = sys.free_slots();
            if free.is_empty() || sys.constraints.is_empty() {
                return None;
            }
            let holding = sys.holding();
            let mut held = holding.iter();
            owners.retain(|&i| {
                held.next().copied().unwrap_or(true) && !sys.constraints[i].may_repeat()
            });
            let m = owners.len();
            let mut columns = vec![Vec::new(); free.len()];
            let rows = sys.binding_rows(sys.holding_rows(&free, &sys.places_read()));
            for (row, entries) in rows.into_iter().enumerate() {
                for (col, value) in entries {
                    columns[col].push((row, value));
                }
            }
            // Rows the others repeat combine to zero along the null space of the transpose.
            let null = Triangular::new(m, &columns, RANK_TOLERANCE).null_space();
            if null.is_empty() {
                return None;
            }
            (0..m)
                .filter(|&row| null.iter().any(|n| n[row].abs() > 1e-6))
                .collect()
        } else {
            let gap = residuals.iter().fold(0.0_f64, |most, r| most.max(r.abs()));
            (0..residuals.len())
                .filter(|&row| residuals[row].abs() > GAP_SHARE * gap)
                .collect()
        };
        let mut suspects: Vec<usize> = rows.into_iter().map(|row| kept[owners[row]]).collect();
        suspects.dedup();
        Some((suspects, sys.vars))
    }
}
