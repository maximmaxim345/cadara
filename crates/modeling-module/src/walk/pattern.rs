use super::cut_tools::{shells, Cover, CutTools, MOST_KEPT};
use super::cylinder::line_at;
use super::sound_cut::{Cut, Proof, Taken};
use super::touching::{self, Changes};
use super::{
    body_is_empty, compound_of, kernel_point, overlaps, split_reached, touches, united,
    with_untouched, Checked, CutError, LastFuse, WalkState, SHARED_TOLERANCE,
};
use crate::body::{Body, BodyId};
use crate::operation::pattern::{Axis, Pattern, PatternSource, SecondDirection, MAX_COUNT};
use crate::operation::ModelingOperation;
use crate::step_error::{AxisError, ListPick, PatternError, StepNote, StepWarning, WalkError};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::Vector3;
use occara::geom::{self, Vector};
use occara::shape::{Compound, PointState, Shape, ShapeHistory, ShapeOperation, ShapeState};
use uuid::Uuid;

/// Rows past the first count their copies from multiples of this, so a name keeps its place when
/// the count of the first direction changes.
const ROW_NAMES: u32 = 1 << 16;

/// Where a pattern puts one copy.
pub(super) struct Placement {
    /// The copy's place in names, `(1..)` along the first direction.
    pub(super) index: u32,
    /// The copy's number in messages, where the original is instance 1.
    pub(super) number: u32,
    pub(super) transformation: geom::Transformation,
}

/// What `shape` has outside all of `others`, `None` when the kernel can't tell.
fn without<'a>(shape: &Shape, others: impl IntoIterator<Item = &'a Shape>) -> Option<Shape> {
    let others: Vec<Shape> = others
        .into_iter()
        .filter(|other| !body_is_empty(other))
        .cloned()
        .collect();
    if body_is_empty(shape) || others.is_empty() {
        return Some(shape.clone());
    }
    shape.subtract_all_op(&others).shape().ok()
}

/// What a pattern step adds and removes per copy.
struct PatternDeltas {
    add: Shape,
    sub: Shape,
    sub_mass: f64,
    /// Whether every copy has to prove its cut.
    proven: bool,
    /// Whether the body has to lose all of what each copy cuts and nothing else.
    checked: bool,
    /// Whether a face of what a copy removes is freeform. One boolean slows down sharply with each tool on a
    /// spline surface the body shares, as a cut through a fillet has, and can go wrong on it.
    on_spline: bool,
}

/// Three slanted lines through every solid of `tools`.
fn proof_of(tools: &[Shape]) -> Proof {
    /// Directions as shares of the size of the solid, off its likely planes of symmetry.
    const WAYS: [[f64; 3]; 3] = [[1.0, 0.83, 0.71], [-0.77, 1.0, 0.89], [0.87, -0.73, 1.0]];
    let mut proof = Proof {
        lines: Vec::new(),
        near: f64::INFINITY,
    };
    for (low, high) in tools
        .iter()
        .flat_map(Shape::solids)
        .filter_map(|solid| solid.enclosing_box())
    {
        let size = Vector3::from(high) - Vector3::from(low);
        let middle = Vector3::from(low) + size * 0.5;
        proof.near = proof.near.min(size.min() * 5e-3);
        proof.lines.extend(WAYS.map(|way| {
            let way = size.component_mul(&Vector3::from(way));
            line_at((middle + way * 0.02).into(), way.normalize())
        }));
    }
    proof
}

impl PatternDeltas {
    fn new((add, sub): (Shape, Shape), proven: bool, checked: bool) -> Self {
        Self {
            proven,
            checked,
            on_spline: sub.faces().any(|face| face.is_spline()),
            sub_mass: sub.volume(),
            add,
            sub,
        }
    }
}

/// Measures of the body kept between pattern copies, `None` once stale.
#[derive(Default)]
struct BodyMeasure {
    mass: Option<f64>,
    solids: Option<usize>,
    /// The copies a previewed draft kept out of the body so far.
    previewed: Vec<Shape>,
}

/// How much of the original's cut a copy makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CutFit {
    Whole,
    Less,
    Nothing,
}

impl CutFit {
    /// The fit of a copy that removes the volume `removed` where the original removes `whole`.
    fn of(removed: f64, whole: f64) -> Self {
        if removed >= whole * (1.0 - 1e-3) {
            Self::Whole
        } else if removed > whole * 1e-3 {
            Self::Less
        } else {
            Self::Nothing
        }
    }
}

/// The instances whose copies cut less than the original, and those that cut nothing.
#[derive(Default)]
struct ShortCuts {
    less: Vec<String>,
    nothing: Vec<String>,
}

impl ShortCuts {
    fn add(&mut self, instance: String, cut: CutFit) {
        match cut {
            CutFit::Whole => {}
            CutFit::Less => self.less.push(instance),
            CutFit::Nothing => self.nothing.push(instance),
        }
    }
}

struct InstanceFit {
    cuts: CutFit,
    touches: bool,
    /// Whether every copy of the instance lands on its original, so it adds nothing.
    lands: bool,
}

/// The instances of a pattern that copy what its features changed, some of the `count` it has beside the original.
struct Copies<'a> {
    placed: Vec<&'a Placement>,
    count: usize,
}

/// Whether a pattern copy lands on its original, as a mirror through the feature does.
fn coincides(copy: &Shape, original: &Shape) -> bool {
    if let (Some((a_min, a_max)), Some((b_min, b_max))) =
        (copy.enclosing_box(), original.enclosing_box())
    {
        // Copies whose enclosing boxes lie apart differ in their tight boxes too, so those are skipped.
        if (0..3).any(|i| a_min[i] - b_max[i] > 1e-3 || b_min[i] - a_max[i] > 1e-3) {
            return false;
        }
    }
    match (copy.bounding_box(), original.bounding_box()) {
        (Some((a_min, a_max)), Some((b_min, b_max))) => {
            (0..3).all(|i| (a_min[i] - b_min[i]).abs() < 1e-6 && (a_max[i] - b_max[i]).abs() < 1e-6)
        }
        _ => false,
    }
}

/// Whether a body copy is the same solid as its source, as a mirror through a symmetric body gives.
fn same_solid(copy: &Shape, source: &Shape) -> bool {
    let left = |a: &Shape, b: &Shape| {
        a.subtract_op(b)
            .shape()
            .map_or(f64::INFINITY, |rest| rest.volume())
    };
    coincides(copy, source)
        && left(copy, source) + left(source, copy) <= 1e-9f64.mul_add(source.volume(), 1e-12)
}

/// The solids of `shape` that `other` doesn't hold, so bodies the sources left alone stay out of the deltas.
fn changed_solids(shape: &Shape, other: &Shape) -> Shape {
    let kept = other.solids();
    let mut changed = Compound::builder();
    for solid in shape.solids() {
        if !kept.iter().any(|k| k.is_same(&solid)) {
            changed.add(&solid);
        }
    }
    changed.build()
}

/// Names the faces, edges and vertices `op` moved out of `source` as copy `index` of the names `of` has for them.
pub(super) fn copied_names(
    step: Uuid,
    index: u32,
    source: &Shape,
    op: &ShapeOperation,
    of: &NameRegistry,
) -> NameRegistry {
    let mut names = NameRegistry::default();
    let subshapes = source
        .faces()
        .map(|f| (SubshapeKind::Face, Shape::from_face(&f)))
        .chain(
            source
                .edges()
                .map(|e| (SubshapeKind::Edge, Shape::from_edge(&e))),
        )
        .chain(
            source
                .vertices()
                .map(|v| (SubshapeKind::Vertex, Shape::from_vertex(&v))),
        );
    for (kind, sub) in subshapes {
        let Some(parent) = of.name_of(&sub).cloned() else {
            continue;
        };
        for moved in op.modified(&sub) {
            names.insert(
                TopoName {
                    step,
                    kind,
                    tag: NameTag::PatternInstance { index },
                    parents: vec![parent.clone()],
                },
                moved,
            );
        }
    }
    names
}

impl WalkState<'_> {
    /// The solids of `shape` that `other` doesn't hold, united when they overlap each other since one
    /// boolean argument may not overlap itself, `None` when their fuse fails.
    fn changed_apart(&mut self, shape: &Shape, other: &Shape) -> Option<Shape> {
        let changed = changed_solids(shape, other);
        match self.overlaps.arguments(&changed.solids()) {
            Some(arguments) => united(&arguments.shapes),
            None => Some(changed),
        }
    }

    pub(super) fn apply_pattern(&mut self, step: Uuid, p: &Pattern) {
        match p.source() {
            PatternSource::Features(sources) => self.apply_feature_pattern(step, sources, p),
            PatternSource::Bodies { bodies, new_body } => {
                self.apply_body_pattern(step, bodies, *new_body, p);
            }
        }
    }

    /// Copies whole bodies, as bodies of their own when `new_body`, else fused into the model.
    fn apply_body_pattern(&mut self, step: Uuid, ids: &[BodyId], new_body: bool, p: &Pattern) {
        if ids.is_empty() {
            return;
        }
        if self.lose_bodies(step, ids) {
            self.fail(step, PatternError::MissingBody);
            return;
        }
        let mut picked: Vec<&Body> = Vec::new();
        for body in ids.iter().filter_map(|id| self.bodies.body(id)) {
            // An id the body had before and the one it has now may both be picked.
            if picked.iter().all(|other| other.id != body.id) {
                picked.push(body);
            }
        }
        let sources: Vec<Shape> = picked.iter().map(|body| body.shape.clone()).collect();
        let Some(placements) = self.pattern_placements(step, p) else {
            return;
        };
        let mut landed = Vec::new();
        for placement in &placements {
            let mut lands = true;
            for source in &sources {
                let op = source.transform_op(&placement.transformation);
                let Ok(copy) = op.shape() else {
                    self.fail(step, PatternError::Transform);
                    return;
                };
                if same_solid(&copy, source) {
                    continue;
                }
                lands = false;
                let names = self.instance_names(step, placement.index, source, &op);
                let placed = if new_body {
                    self.add_bodies(step, copy, names)
                } else {
                    self.fuse_into_body(step, copy, names, None).map(drop)
                };
                if placed.is_err() {
                    self.fail(step, PatternError::Boolean);
                    return;
                }
            }
            if lands {
                landed.push(placement.number.to_string());
            }
        }
        self.note_landed(step, p, &landed, placements.len());
    }

    /// [`copied_names`] of the names the model holds.
    fn instance_names(
        &self,
        step: Uuid,
        index: u32,
        source: &Shape,
        op: &ShapeOperation,
    ) -> NameRegistry {
        copied_names(step, index, source, op, &self.names)
    }

    /// What the source features at `indices` of the snapshots added and removed, `None` after a failure.
    ///
    /// A feature that failed changed nothing: the failure names it, and with others that did
    /// change something a warning does.
    fn feature_deltas(&mut self, step: Uuid, indices: &[usize], checked: bool) -> Option<Changes> {
        let first = *indices.iter().min().expect("a pattern has a source");
        let last = *indices.iter().max().expect("a pattern has a source");
        let before = if first == 0 {
            Compound::builder().build()
        } else {
            self.snapshots[first - 1].1.clone()
        };
        let after = self.snapshots[last].1.clone();
        let (Some(before), Some(after)) = (
            self.changed_apart(&before, &after),
            self.changed_apart(&after, &before),
        ) else {
            self.fail(step, PatternError::Boolean);
            return None;
        };
        let empty = || Compound::builder().build();
        let whole = |sides| Some(Changes { sides, plain: None });
        let changes = if body_is_empty(&before) {
            whole((after, empty()))
        } else if body_is_empty(&after) {
            whole((empty(), empty()))
        } else {
            touching::changes(&before, &after, checked)
        };
        let Some(changes) = changes else {
            self.fail(step, PatternError::Boolean);
            return None;
        };
        let failed = indices
            .iter()
            .map(|&i| self.snapshots[i].0)
            .find(|source| self.errors.iter().any(|e| e.step == *source));
        let name = |id: Uuid| self.step_names.get(&id).cloned().unwrap_or_default();
        let named = failed.map(|feature| (name(feature), name(step)));
        let (add, sub) = &changes.sides;
        if body_is_empty(add) && body_is_empty(sub) {
            match named {
                Some((feature, name)) => {
                    self.fail(
                        step,
                        WalkError::FeatureFailed {
                            feature,
                            step: name,
                        },
                    );
                }
                None => self.fail(step, PatternError::NoMaterial),
            }
            return None;
        }
        if let Some((feature, name)) = named {
            self.warnings.push(StepWarning {
                step,
                message: format!("{feature} failed, so {name} copies only the other steps."),
                accept: vec![],
                pick_again: None,
            });
        }
        Some(changes)
    }

    /// Whether `source` is a hole on a cylinder, which proves its cut so that its copies do too, or a
    /// pattern that repeats one.
    fn copies_proven_cut(&self, source: Uuid) -> bool {
        let Some(at) = self.steps.iter().position(|step| step.id == source) else {
            return false;
        };
        match &self.steps[at].operation {
            ModelingOperation::Hole(hole) => hole.on_cylinder().is_some(),
            ModelingOperation::Pattern(pattern) => match pattern.source() {
                PatternSource::Features(sources) => sources.iter().any(|id| {
                    // A source stands before its pattern, so this ends.
                    self.steps[..at].iter().any(|step| step.id == *id)
                        && self.copies_proven_cut(*id)
                }),
                PatternSource::Bodies { .. } => false,
            },
            _ => false,
        }
    }

    fn apply_feature_pattern(&mut self, step: Uuid, sources: &[Uuid], p: &Pattern) {
        let fresh = self.clone();
        self.copy_features(step, sources, p, true);
        if self.errors.len() == fresh.errors.len() {
            return;
        }
        // The kernel can measure a small feature on a freeform body worse than the checks allow.
        let mut unchecked = fresh.clone();
        unchecked.copy_features(step, sources, p, false);
        if unchecked.errors.len() == fresh.errors.len() && unchecked.may_hold(&fresh, sources, p) {
            *self = unchecked;
        }
    }

    /// Whether the volume of the body can come from copies of `sources` on the body of `fresh`, as far as the kernel
    /// measures it, and the body is as valid as that one.
    fn may_hold(&self, fresh: &Self, sources: &[Uuid], p: &Pattern) -> bool {
        let at = |source| self.snapshots.iter().position(|(step, _)| step == source);
        let indices: Vec<usize> = sources.iter().filter_map(at).collect();
        let (Some(&first), Some(&last)) = (indices.iter().min(), indices.iter().max()) else {
            return false;
        };
        let volume = |shape: &Shape| {
            if body_is_empty(shape) {
                0.0
            } else {
                self.volume_of(shape)
            }
        };
        let empty = compound_of(&[]);
        let before = first.checked_sub(1).map(|at| &self.snapshots[at].1);
        let (before, after) = (before.unwrap_or(&empty), &self.snapshots[last].1);
        // What the features added and removed, or only the difference where the kernel can't tell them apart.
        let (added, removed) = touching::changed_volumes(before, after).unwrap_or_else(|| {
            let grown = volume(after) - volume(before);
            (grown.max(0.0), (-grown).max(0.0))
        });
        #[allow(clippy::cast_precision_loss)]
        let copies = p.instances().saturating_sub(1) as f64;
        // Each of overlapping bodies changes.
        #[allow(clippy::cast_precision_loss)]
        let times = copies * fresh.body.solids().len().max(1) as f64;
        let (had, has) = (volume(&fresh.body), volume(&self.body));
        // Each copy brings along the error the features were measured with.
        let rounding = (had + has) * touching::ROUNDING * (copies + 1.0);
        let (grown, cut) = (added * times, removed * times);
        let slack = ((grown + cut) * 2e-3).max(rounding);
        (-cut - slack..=grown + slack).contains(&(has - had))
            && (self.body.is_valid() || !fresh.body.is_valid())
    }

    /// Copies what the features `sources` changed, `checked` when the changes and each copy have to explain how the
    /// volume of the body changed.
    fn copy_features(&mut self, step: Uuid, sources: &[Uuid], p: &Pattern, checked: bool) {
        if sources.is_empty() {
            return;
        }
        let mut indices: Vec<usize> = Vec::new();
        let mut gone: Vec<Uuid> = Vec::new();
        for id in sources {
            match self.snapshots.iter().position(|(s, _)| s == id) {
                Some(i) => indices.push(i),
                None => gone.push(*id),
            }
        }
        if let Some(first) = gone.first() {
            let error = if self.step_names.contains_key(first) {
                PatternError::MissingSource
            } else {
                PatternError::DeletedSource
            };
            self.fail(step, error);
            for id in gone {
                self.lose(step, ListPick::Step(id));
            }
            return;
        }
        let Some(changes) = self.feature_deltas(step, &indices, checked) else {
            return;
        };
        let Some(placements) = self.pattern_placements(step, p) else {
            return;
        };
        let range = indices.iter().min().zip(indices.iter().max());
        let (&first, &last) = range.expect("a pattern has a source");
        let openings = self.openings(&changes.sides.1, (first, last), placements.len());
        let (points, covering) = openings
            .covered(&self.body, &placements)
            .unwrap_or_default();
        let covered = openings.covers(&points);
        let tools = body_is_empty(&changes.sides.0)
            .then(|| self.tools_between(first, last))
            .flatten();
        let mut copies = Copies {
            placed: placements.iter().collect(),
            count: placements.len(),
        };
        let fresh = self.clone();
        if let Some(tools) = &tools {
            // A pattern of this one copies them too.
            let count: usize = tools.iter().map(|tools| tools.shapes.len()).sum();
            if count * placements.len() <= MOST_KEPT {
                let removed = &changes.sides.1;
                let moves = |transformation: &geom::Transformation| {
                    let copy = removed.transform_op(transformation).shape();
                    copy.is_ok_and(|copy| !coincides(&copy, removed))
                };
                let placed = copies.placed.iter().copied();
                let placed: Vec<_> = placed.filter(|to| moves(&to.transformation)).collect();
                self.cut_tools
                    .extend(CutTools::copied(step, tools, &placed));
            }
            let cut = (tools.as_slice(), &changes.sides.1);
            let whole = if openings.closed_later {
                Vec::new()
            } else {
                self.take_whole_tools(cut, first, (&covered, &covering), &placements)
            };
            if whole.contains(&true) {
                let mut whole = whole.into_iter();
                let (whole, open) = (copies.placed.into_iter())
                    .partition::<Vec<_>, _>(|_| whole.next() == Some(true));
                copies.placed = open;
                if let Err(error) = self.cut_whole_copies(step, cut, &whole, &covering) {
                    *self = fresh;
                    self.fail(step, error);
                    return;
                }
            }
        }
        let proven = indices
            .iter()
            .any(|&index| self.copies_proven_cut(self.snapshots[index].0));
        let altered = self.copy_changes(step, p, changes, (proven, checked), &copies)
            || copies.placed.len() < copies.count;
        if self.errors.len() > fresh.errors.len() {
            if copies.placed.len() < copies.count {
                // Without the copies cut with the whole tool.
                let errors = std::mem::replace(self, fresh).errors;
                self.errors = errors;
            }
            return;
        }
        let hollow = covered.iter().position(|cover| *cover == Cover::Whole);
        let hollow = hollow.filter(|_| tools.is_none() && shells(&self.body) > shells(&fresh.body));
        if let Some(at) = hollow {
            *self = fresh;
            let instance = placements[at].number;
            self.fail(step, PatternError::Hollow { instance });
            return;
        }
        self.warn_covered(step, &openings, &points, &placements);
        // Copies that change nothing copy nothing extra either.
        if altered {
            self.warn_of_unpicked_steps(step, &indices, first, last);
        }
    }

    /// The difference between the two snapshots includes the material changed in between.
    fn warn_of_unpicked_steps(&mut self, step: Uuid, picked: &[usize], first: usize, last: usize) {
        // A handle drag rebuilds every frame, so the check waits for its release.
        if self.handle_drag && self.preview_step == Some(step) {
            return;
        }
        let between: Vec<usize> = (first + 1..last)
            .filter(|index| !picked.contains(index) && self.changes_material(*index))
            .collect();
        for index in self.left_changed(&between, last) {
            let id = self.snapshots[index].0;
            let name = self.step_names.get(&id).cloned().unwrap_or_default();
            self.warnings.push(StepWarning {
                step,
                message: super::words::steps_pattern_includes(&name),
                accept: vec![],
                pick_again: Some(PatternError::MissingSource.into()),
            });
        }
    }

    /// Whether the step of the snapshot at `index` built and added or removed material.
    fn changes_material(&self, index: usize) -> bool {
        let (id, after) = &self.snapshots[index];
        // A Split changes the solids, but neither adds nor removes material.
        !after.is_same(&self.snapshots[index - 1].1)
            && self.errors.iter().all(|error| error.step != *id)
            && self.steps.iter().any(|step| {
                step.id == *id && !matches!(step.operation, ModelingOperation::Split(_))
            })
    }

    /// Those of the unpicked steps `between` whose change is still there at `last`: not a boss a later step cut
    /// away again, nor a hole another of them filled. A step the kernel can't tell this of stays in.
    fn left_changed(&self, between: &[usize], last: usize) -> Vec<usize> {
        if between.is_empty() {
            return Vec::new();
        }
        let end = &self.snapshots[last].1;
        // A boolean may write into its arguments, and a later Pattern reads the snapshots again.
        let states: Vec<ShapeState> = between
            .iter()
            .flat_map(|index| [index - 1, *index])
            .chain([last])
            .map(|index| self.snapshots[index].1.state())
            .collect();
        // What the steps before the looked at one added and removed.
        let (mut added, mut removed) = (Vec::new(), Vec::new());
        let mut left = Vec::new();
        for &index in between {
            let (before, after) = (&self.snapshots[index - 1].1, &self.snapshots[index].1);
            let more = without(after, [before]);
            let less = without(before, [after]);
            let (Some(more), Some(less)) = (more, less) else {
                left.push(index);
                continue;
            };
            let kept = without(&more, [end])
                .and_then(|gone| without(&more, removed.iter().chain([&gone])));
            let open = without(&less, added.iter().chain([end]));
            let size = more.volume() + less.volume();
            if kept
                .zip(open)
                .is_none_or(|(kept, open)| kept.volume() + open.volume() > size * SHARED_TOLERANCE)
            {
                left.push(index);
            }
            added.push(more);
            removed.push(less);
        }
        // What the booleans made shares faces with the snapshots, so it goes first.
        drop((added, removed));
        states.iter().for_each(ShapeState::restore);
        left
    }

    /// Applies the copies of `changes` to the body, `proven` when each has to prove its cut and `checked` when the
    /// body has to lose all of it. Whether any changed something.
    fn copy_changes(
        &mut self,
        step: Uuid,
        p: &Pattern,
        changes: Changes,
        (proven, checked): (bool, bool),
        copies: &Copies,
    ) -> bool {
        if copies.placed.is_empty() {
            return false;
        }
        // A saved pattern named its faces after the plain cuts.
        let keeps_names = !self.joins_touching && self.preview_step != Some(step);
        let plain = changes.plain.filter(|_| keeps_names).map(|plain| {
            let mut walk = self.clone();
            walk.copy_deltas(step, p, &PatternDeltas::new(plain, proven, checked), copies);
            walk
        });
        let altered = self.copy_deltas(
            step,
            p,
            &PatternDeltas::new(changes.sides, proven, checked),
            copies,
        );
        if let Some(plain) = plain.filter(|plain| plain.holds_up_to(self)) {
            *self = plain;
        }
        altered
    }

    /// Whether the body of this walk is as sound as the one of `other` and fills the same space, or only `other` failed.
    fn holds_up_to(&self, other: &Self) -> bool {
        if self.errors.len() != other.errors.len() {
            return self.errors.len() < other.errors.len();
        }
        let (solids, wanted) = (self.body.solids(), other.body.solids());
        let volume =
            |solids: &[Shape]| touching::volumes(solids).map(|volumes| volumes.iter().sum::<f64>());
        let (Some(filled), Some(expected)) = (volume(&solids), volume(&wanted)) else {
            return false;
        };
        let walled = |solids: &[Shape]| solids.iter().any(touching::walled);
        solids.len() == wanted.len()
            && (filled - expected).abs() <= expected * touching::ROUNDING
            && (self.body.is_valid() || !other.body.is_valid())
            && (!walled(&solids) || walled(&wanted))
    }

    /// Applies the `copies` of `deltas` to the body. Whether any changed something.
    fn copy_deltas(
        &mut self,
        step: Uuid,
        p: &Pattern,
        deltas: &PatternDeltas,
        copies: &Copies,
    ) -> bool {
        let mut short_cuts = ShortCuts::default();
        let (mut loose_joins, mut landed) = (Vec::new(), Vec::new());
        if body_is_empty(&deltas.add) && !deltas.on_spline {
            let Some(short) = self.cut_pattern_copies(step, &copies.placed, deltas, &mut landed)
            else {
                return false;
            };
            short_cuts = short;
        } else {
            let mut body = BodyMeasure::default();
            let fresh = self.clone();
            for placement in &copies.placed {
                let Some(fit) = self.apply_pattern_instance(step, placement, deltas, &mut body)
                else {
                    // Without the copies that worked, as when one boolean cuts all.
                    let errors = std::mem::replace(self, fresh).errors;
                    self.errors = errors;
                    return false;
                };
                short_cuts.add(placement.number.to_string(), fit.cuts);
                if !fit.touches {
                    loose_joins.push(placement.number.to_string());
                }
                if fit.lands {
                    landed.push(placement.number.to_string());
                }
            }
        }
        self.note_landed(step, p, &landed, copies.count);
        let plural = |list: &[String]| list.len() > 1;
        let ShortCuts { less, nothing } = short_cuts;
        if !less.is_empty() {
            let verb = if plural(&less) { "cut" } else { "cuts" };
            self.warn_instances(step, &less, &format!("{verb} less than the original"));
        }
        self.warn_of_no_cuts(step, &nothing);
        // A copy that cuts nothing can still add something.
        let idle = if body_is_empty(&deltas.add) {
            landed.len() + nothing.len()
        } else {
            landed.len()
        };
        if !loose_joins.is_empty() {
            let verb = if plural(&loose_joins) {
                "don't"
            } else {
                "doesn't"
            };
            self.warn_instances(step, &loose_joins, &format!("{verb} touch the body"));
        }
        idle < copies.placed.len()
    }

    /// Cuts `copy` out of the body, by treating what lies ever farther apart as touching where the kernel goes wrong
    /// on a freeform face both share.
    fn cut_copy(
        &mut self,
        step: Uuid,
        copy: &Shape,
        names: NameRegistry,
        deltas: &PatternDeltas,
    ) -> Result<(), CutError> {
        let tools = std::slice::from_ref(copy);
        if deltas.proven || !deltas.on_spline || !deltas.checked {
            return self.cut_copies(step, tools, names, deltas);
        }
        let fresh = self.clone();
        if self.cut_copies(step, tools, names.clone(), deltas).is_ok()
            && self.lost_only(copy, &fresh.body, deltas.sub_mass)
            && (self.body.is_valid() || !fresh.body.is_valid())
        {
            return Ok(());
        }
        for fuzzy in touching::FARTHER {
            *self = fresh.clone();
            if self.cut_fuzzy(step, copy, names.clone(), fuzzy).is_some()
                && self.body.is_valid()
                && self.lost_only(copy, &fresh.body, deltas.sub_mass)
            {
                return Ok(());
            }
        }
        // Let the whole pattern try again under the volume and validity checks in may_hold.
        Err(CutError::Kernel)
    }

    /// Cuts `copy` out of the body with what lies up to `fuzzy` apart treated as touching, `None` when that fails
    /// or leaves nothing.
    fn cut_fuzzy(
        &mut self,
        step: Uuid,
        copy: &Shape,
        names: NameRegistry,
        fuzzy: f64,
    ) -> Option<()> {
        let tools = std::slice::from_ref(copy);
        let before = self.body.clone();
        let (reached, untouched) = split_reached(&before, |solid| overlaps(solid, copy));
        let target = compound_of(&reached);
        let op = target.subtract_all_fuzzy_op(tools, fuzzy);
        let cut = touching::without_tools(op.shape().ok()?, &reached, tools, copy.volume());
        let cut = with_untouched(cut, &untouched);
        if cut.solids().is_empty() {
            return None;
        }
        self.preview_cuts(step, &target, tools);
        self.take_checked(names, Checked::merged((op, cut), Some(&before)));
        Some(())
    }

    /// Whether the body lost all of `copy`, of the volume `mass`, and nothing else since it was `before`.
    fn lost_only(&self, copy: &Shape, before: &Shape, mass: f64) -> bool {
        let (had, has) = (self.volume_of(before), self.volume_of(&self.body));
        // Each of overlapping bodies loses it.
        #[allow(clippy::cast_precision_loss)]
        let most = mass * before.solids().len().max(1) as f64;
        let slack = (mass * 2e-3).max((had + has) * touching::ROUNDING);
        if had - has > most + slack || has > had + slack {
            return false;
        }
        let points = touching::points_inside(copy).unwrap_or_default();
        body_is_empty(&self.body)
            || self
                .body
                .classify_points(&points, super::FLUSH)
                .is_none_or(|states| !states.contains(&PointState::Inside))
    }

    /// Notes the `landed` instances, of `copies`, that land on their original.
    fn note_landed(&mut self, step: Uuid, p: &Pattern, landed: &[String], copies: usize) {
        let message = match landed {
            [] => return,
            [_] if copies == 1 && matches!(p, Pattern::Mirror { .. }) => {
                "The mirrored copy lands on the original, so this adds nothing.".to_owned()
            }
            _ if landed.len() == copies => {
                "Every copy lands on the original, so this adds nothing.".to_owned()
            }
            [only] => format!("Instance {only} lands on the original."),
            several => format!("Instances {} land on the original.", several.join(", ")),
        };
        self.notes.push(StepNote::new(step, message));
    }

    fn warn_of_no_cuts(&mut self, step: Uuid, instances: &[String]) {
        if !instances.is_empty() {
            let verb = if instances.len() > 1 { "cut" } else { "cuts" };
            let what = format!("{verb} nothing, as the body has no material there");
            self.warn_instances(step, instances, &what);
        }
    }

    pub(super) fn warn_instances(&mut self, step: Uuid, instances: &[String], what: &str) {
        let noun = if instances.len() > 1 {
            "Instances"
        } else {
            "Instance"
        };
        self.warnings.push(StepWarning {
            step,
            message: format!("{noun} {} {what}.", instances.join(", ")),
            accept: vec![],
            pick_again: None,
        });
    }

    /// Cuts every copy of a pattern that only removes material in one boolean,
    /// returning the instances that cut less than the original or nothing and adding those landing on it to
    /// `landed`, `None` when a kernel call failed.
    fn cut_pattern_copies(
        &mut self,
        step: Uuid,
        placements: &[&Placement],
        deltas: &PatternDeltas,
        landed: &mut Vec<String>,
    ) -> Option<ShortCuts> {
        let (mut numbers, mut copies, mut names) =
            (Vec::new(), Vec::new(), NameRegistry::default());
        for placement in placements {
            let op = deltas.sub.transform_op(&placement.transformation);
            let Ok(copy) = op.shape() else {
                self.fail(step, PatternError::Transform);
                return None;
            };
            if coincides(&copy, &deltas.sub) {
                landed.push(placement.number.to_string());
                continue;
            }
            names.merge(self.instance_names(step, placement.index, &deltas.sub, &op));
            numbers.push(placement.number);
            copies.push(copy);
        }
        if copies.is_empty() || body_is_empty(&self.body) {
            return Some(ShortCuts::default());
        }
        let before = self.body.clone();
        let mass_before = self.volume_of(&before);
        if self.cut_copies(step, &copies, names, deltas).is_err() {
            self.fail(step, PatternError::Boolean);
            return None;
        }
        let after = self.body.clone();
        let removed = mass_before - self.volume_of(&after);
        #[allow(clippy::cast_precision_loss)]
        if removed >= deltas.sub_mass * (copies.len() as f64 - 1e-3) {
            return Some(ShortCuts::default());
        }
        let mut short = ShortCuts::default();
        for (number, copy) in numbers.iter().zip(&copies) {
            if let Ok(cut) = before.intersect_op(copy).shape() {
                let cut = CutFit::of(cut.volume(), deltas.sub_mass);
                short.add(number.to_string(), cut);
            }
        }
        Some(short)
    }

    /// Cuts `copies` of what `deltas` removed out of the body.
    fn cut_copies(
        &mut self,
        step: Uuid,
        copies: &[Shape],
        names: NameRegistry,
        deltas: &PatternDeltas,
    ) -> Result<(), CutError> {
        if !deltas.proven {
            return self.subtract_from_body(step, copies, names, None);
        }
        let proof = proof_of(copies);
        let cut = Cut {
            solids: self.body.solids(),
            tools: copies.to_vec(),
            taken: Taken::Tools,
        };
        self.subtract_proven(step, &[cut], names, &proof)
    }

    /// Applies one transformed copy of the pattern deltas to the body,
    /// `None` when a kernel boolean failed.
    fn apply_pattern_instance(
        &mut self,
        step: Uuid,
        placement: &Placement,
        deltas: &PatternDeltas,
        body: &mut BodyMeasure,
    ) -> Option<InstanceFit> {
        let mut fit = InstanceFit {
            cuts: CutFit::Whole,
            touches: true,
            lands: true,
        };
        for (delta, subtract) in [(&deltas.add, false), (&deltas.sub, true)] {
            if body_is_empty(delta) {
                continue;
            }
            let op = delta.transform_op(&placement.transformation);
            let Ok(copy) = op.shape() else {
                self.fail(step, PatternError::Transform);
                return None;
            };
            if coincides(&copy, delta) {
                continue;
            }
            fit.lands = false;
            let names = self.instance_names(step, placement.index, delta, &op);
            if subtract {
                if body_is_empty(&self.body) {
                    continue;
                }
                let whole = self.body.clone();
                let before = body.mass.unwrap_or_else(|| self.volume_of(&whole));
                if self.cut_copy(step, &copy, names, deltas).is_err() {
                    self.fail(step, PatternError::Boolean);
                    return None;
                }
                let cut = self.body.clone();
                let after = self.volume_of(&cut);
                fit.cuts = CutFit::of(before - after, deltas.sub_mass);
                body.mass = Some(after);
                body.solids = None;
            } else {
                let before = (!body_is_empty(&self.body))
                    .then(|| body.solids.unwrap_or_else(|| self.body.solids().len()));
                let Ok(fused) = self.fuse_into_body(step, copy.clone(), names, None) else {
                    self.fail(step, PatternError::Boolean);
                    return None;
                };
                let after = before.map(|before| {
                    let after = fused.solids().len();
                    fit.touches &= self.last_fuse == LastFuse::SteppedAside
                        || after <= before
                        || body
                            .previewed
                            .iter()
                            .rev()
                            .any(|earlier| touches(earlier, &copy));
                    after
                });
                // A previewed draft keeps the copy out of the body, so its measures still hold.
                if self.preview_step == Some(step) {
                    body.previewed.push(copy);
                } else {
                    body.mass = None;
                    body.solids = after;
                }
            }
        }
        Some(fit)
    }

    /// Where a pattern puts its copies, without the original's own place.
    fn pattern_placements(&mut self, step: Uuid, p: &Pattern) -> Option<Vec<Placement>> {
        if p.instances() > u64::from(MAX_COUNT) {
            let grid = p.second().is_some() && p.count().is_some_and(|count| count <= MAX_COUNT);
            self.fail(
                step,
                if grid {
                    PatternError::TooManyInRows
                } else {
                    PatternError::TooMany
                },
            );
            return None;
        }
        let transformations = match p {
            Pattern::Mirror { plane, .. } => match self.resolve_sketch_plane(plane) {
                Ok(frame) => {
                    let mirror_plane =
                        kernel_point(&frame.origin).plane_axis_with(&frame.normal_dir());
                    vec![geom::Transformation::plane_mirror(&mirror_plane)]
                }
                Err(e) => {
                    self.fail(step, PatternError::Plane(e));
                    return None;
                }
            },
            Pattern::Linear {
                direction,
                count,
                spacing,
                second,
                ..
            } => {
                return self.linear_placements(step, direction, (*count, *spacing), second.as_ref())
            }
            Pattern::Circular {
                axis, count, angle, ..
            } => {
                if *count < 2 {
                    self.fail(step, PatternError::Count);
                    return None;
                }
                let axis = match self.resolve_axis(axis) {
                    Ok(resolved) => resolved,
                    Err(e) => {
                        self.fail_axis(step, axis, e, |e| PatternError::Axis(e).into());
                        return None;
                    }
                };
                let gaps = if angle.abs() < std::f64::consts::TAU - 1e-9 {
                    *count - 1
                } else {
                    *count
                };
                let per_instance = angle / f64::from(gaps);
                (1..*count)
                    .map(|i| geom::Transformation::rotation(&axis, per_instance * f64::from(i)))
                    .collect()
            }
        };
        Some(
            (1..)
                .zip(transformations)
                .map(|(index, transformation)| Placement {
                    index,
                    number: index + 1,
                    transformation,
                })
                .collect(),
        )
    }

    /// The copies of a linear pattern of `count` instances `spacing` apart, and of its further rows.
    fn linear_placements(
        &mut self,
        step: Uuid,
        direction: &Axis,
        (count, spacing): (u32, f64),
        second: Option<&SecondDirection>,
    ) -> Option<Vec<Placement>> {
        if count < 2 || second.is_some_and(|second| second.count < 2) {
            self.fail(step, PatternError::Count);
            return None;
        }
        let along = self.pattern_direction(step, direction, PatternError::Axis)?;
        let across = match second {
            Some(second) => {
                let across =
                    self.pattern_direction(step, &second.direction, PatternError::SecondAxis)?;
                if along.cross(&across).norm() < 1e-6 {
                    self.fail(step, PatternError::SameDirection);
                    return None;
                }
                Some((across, second.spacing))
            }
            None => None,
        };
        Some(
            (0..second.map_or(1, |second| second.count))
                .flat_map(|row| (0..count).map(move |i| (row, i)))
                .zip(1..)
                .skip(1)
                .map(|((row, i), number)| {
                    // The distance comes first, since another order moves saved copies by a last bit.
                    let mut d = along * (f64::from(i) * spacing);
                    if let Some((across, apart)) = across {
                        d += across * (f64::from(row) * apart);
                    }
                    Placement {
                        index: row.wrapping_mul(ROW_NAMES).wrapping_add(i),
                        number,
                        transformation: geom::Transformation::translation(&Vector::new(
                            d.x, d.y, d.z,
                        )),
                    }
                })
                .collect(),
        )
    }

    /// The direction `axis` gives a linear pattern, `None` after failing the step with `error`.
    fn pattern_direction(
        &mut self,
        step: Uuid,
        axis: &Axis,
        error: impl FnOnce(AxisError) -> PatternError,
    ) -> Option<Vector3<f64>> {
        match self.resolve_axis(axis) {
            Ok(resolved) => {
                let (x, y, z) = resolved.direction().get_components();
                Some(Vector3::new(x, y, z))
            }
            Err(e) => {
                self.fail_axis(step, axis, e, |e| error(e).into());
                None
            }
        }
    }
}
