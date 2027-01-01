//! The lines of the views on screen: asked for off the drawing thread whenever what a view shows
//! was built anew, and kept until the new ones land.

use crate::explosion::explosion_of;
use crate::says;
use crate::sizes::Sizes;
use assembly_module::explosion::{Explosion, Extent};
use drawing_module::{Scale, View};
use model_cache::{AskedLines, Awaited, Extras, ModelCache, Soon};
use model_io::dimension::Looking;
use model_io::page::{Line, Pen};
use model_io::sheet::{axes, centers, seen, view};
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::borrow::Borrow;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};
use uuid::Uuid;
use view_lines::{LineKind, Source, ViewLine};
use workspace_kit::wrongs::{wrong_with, Failure, Hidden, Wrong};

pub use design_tools::layout::lines::{frame_of, Subject};

/// How far, in millimeters of paper, a chord may lie from the curve it stands for.
const CHORD: f64 = 0.005;

/// The lines of a view in millimeters of paper around its middle, or those of the border and the
/// title block from the corner of the sheet, X to the right and Y up.
#[derive(Debug, Default, PartialEq)]
pub struct Picture {
    /// By pen.
    pub strokes: Vec<Stroke>,
    /// Width and height of what it shows.
    pub size: [f64; 2],
}

/// A straight piece of a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub pen: Pen,
    pub ends: [[f32; 2]; 2],
    /// Millimeters of paper from where the dashes of the line last started over to this piece, so
    /// they run on around corners.
    pub run: f32,
    /// The edge or face of the model it shows, `None` for what is no line of a view.
    pub from: Option<Source>,
}

/// What is wrong with a view, which shows no lines unless [`Self::Part`] left some.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// What it shows was deleted.
    Gone,
    /// What it shows has no shape yet.
    Empty,
    /// The view leaves out every part of its assembly.
    LeftOut,
    /// The section crosses nothing it cuts.
    NotCut,
    /// What it shows does not build.
    Build,
    /// The lines could not be worked out.
    Lines,
    /// Something in what it shows failed, so the lines may miss it.
    Part(Failure),
}

impl Trouble {
    /// What the sheet says in place of the lines.
    #[must_use]
    pub fn short(self) -> &'static str {
        match self {
            Self::Gone => "What it shows was deleted",
            Self::Empty => "No shape yet",
            Self::LeftOut => says::drawing_all_left_out_short(),
            Self::NotCut => says::drawing_not_cut_short(),
            Self::Build => "Could not be built",
            Self::Lines => "No lines",
            Self::Part(Failure::Step { .. }) => "A step failed",
            Self::Part(_) => says::drawing_failed_short(),
        }
    }

    /// What is wrong with a view of `name` on `view`, and what helps.
    #[must_use]
    pub fn text(self, name: &str, view: &ProjectView) -> String {
        match self {
            Self::Gone => "What this view showed was deleted. Edit the view to show something else, or delete it.".into(),
            Self::Empty => format!("{name} has no shape yet. Open it and model it."),
            Self::LeftOut => says::drawing_all_left_out(name),
            Self::NotCut => says::drawing_not_cut(name),
            Self::Build => format!("{name} could not be built. Open it to see why."),
            Self::Lines => format!("The lines of {name} could not be worked out. Close the drawing and open it again to retry."),
            Self::Part(failure) => failure.text(view),
        }
    }
}

/// How a view stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    /// The newest lines there are, which may be of an older model while `waiting`.
    pub picture: Option<Arc<Picture>>,
    pub waiting: bool,
    pub trouble: Option<Trouble>,
}

#[derive(Debug, Default)]
struct Held {
    model: Weak<BuiltModel>,
    /// What the exploded view was that its lines are made with.
    explosion: Option<Explosion>,
    /// The same in [`Lines::of_one_view`], which the cache may drop meanwhile.
    kept: Option<Arc<BuiltModel>>,
    asked: Option<AskedLines>,
    lines: Option<Arc<Vec<ViewLine>>>,
    /// Why there are no lines.
    trouble: Option<Trouble>,
    /// What is wrong with the model of the lines, known once `searched`, and what failed first.
    wrongs: Vec<Wrong>,
    failure: Option<Failure>,
    searched: bool,
    waiting: bool,
    /// Width and height of what it shows in millimeters of the model, those of its box until the
    /// lines land.
    size: Option<[f64; 2]>,
    /// What lies in the middle of the lines, in millimeters of the model.
    middle: [f64; 2],
    /// By scale, and with hidden lines and center marks or without.
    pictures: Vec<(Look, Arc<Picture>)>,
}

/// The scale of a picture and whether it has hidden lines and center marks.
type Look = (Scale, bool, bool);

/// Lines and what is wrong with their model.
type Settled<'a> = (Option<Arc<Vec<ViewLine>>>, &'a [Wrong]);

/// The lines of every view of the sheet on screen.
#[derive(Debug, Default)]
pub struct Lines {
    held: HashMap<Subject, Held>,
    /// What each view showed last, which stands in for the lines it waits for.
    last: HashMap<Uuid, Arc<Picture>>,
    pub(crate) sizes: Sizes,
    /// How often lines were asked for.
    pub asks: usize,
    /// What [`Self::of_one_view`] waits for.
    awaited: Option<Awaited>,
}

/// Where the models of what the views show come from.
struct Models<'a> {
    cache: &'a Arc<ModelCache>,
    view: &'a Arc<ProjectView>,
    awaited: Option<&'a mut Awaited>,
}

impl Models<'_> {
    fn built_now(&mut self, data: DataId) -> Soon {
        match &mut self.awaited {
            Some(awaited) => awaited.built_now(self.cache, self.view, data),
            None => self.cache.built_now(self.view, data),
        }
    }
}

impl Lines {
    /// The lines of a project that stays as it is, which settle even when the cache drops what
    /// they show meanwhile.
    pub(crate) fn of_one_view() -> Self {
        Self {
            awaited: Some(Awaited::default()),
            ..Self::default()
        }
    }

    /// Catches up with the views `wanted`, dropping the lines of everything else.
    pub fn catch_up(
        &mut self,
        cache: &Arc<ModelCache>,
        view: &Arc<ProjectView>,
        wanted: &[(Uuid, Subject)],
    ) {
        self.held
            .retain(|subject, _| wanted.iter().any(|(_, wanted)| wanted == subject));
        self.last
            .retain(|id, _| wanted.iter().any(|(wanted, _)| wanted == id));
        let mut models = Models {
            cache,
            view,
            awaited: self.awaited.as_mut(),
        };
        for (_, subject) in wanted {
            let held = self.held.entry(subject.clone()).or_default();
            if held.follow(&mut models, &self.sizes, subject) {
                self.asks += 1;
            }
        }
    }

    /// Whether nothing [`Self::catch_up`] asked for is worked out any more.
    #[must_use]
    pub fn all_settled(&self) -> bool {
        self.held.values().all(Held::settled)
    }

    /// `view` of `subject` as drawn at `scale`.
    pub fn drawn(&mut self, view: &View, subject: &Subject, scale: Scale) -> Drawn {
        let id = view.id;
        let Some(held) = self.held.get_mut(subject) else {
            return Drawn::default();
        };
        if held.trouble.is_some() {
            self.last.remove(&id);
        } else if let Some(picture) = held.picture((scale, view.hidden, view.centers)) {
            self.last.insert(id, picture);
        }
        Drawn {
            picture: self.last.get(&id).cloned(),
            waiting: held.waiting,
            trouble: held.trouble(),
        }
    }

    /// Width and height on paper of `subject` at `scale`, `None` until its model is built.
    #[must_use]
    pub fn size_of(&self, subject: &Subject, scale: Scale) -> Option<[f64; 2]> {
        let size = self.held.get(subject)?.size?;
        Some(size.map(|side| side * scale.factor()))
    }

    /// What of its model lies in the middle of `subject`, `None` until its lines land.
    pub(crate) fn middle_of(&self, subject: &Subject) -> Option<[f64; 2]> {
        let held = self.held.get(subject)?;
        held.lines.is_some().then_some(held.middle)
    }

    /// The lines of `subject` with what is wrong with its model, `None` for the lines while newer ones
    /// are worked out.
    ///
    /// # Errors
    /// Returns why it shows none.
    pub(crate) fn settled(&self, subject: &Subject) -> Result<Settled<'_>, Trouble> {
        let Some(held) = self.held.get(subject) else {
            return Ok((None, &[]));
        };
        if let Some(trouble) = held.trouble.and_then(|_| held.trouble()) {
            return Err(trouble);
        }
        let lines = held.lines.clone().filter(|_| !held.waiting);
        Ok((lines, &held.wrongs))
    }

    /// The model the settled lines of `subject` show, and how they show it at `scale`.
    pub(crate) fn looking(
        &self,
        subject: &Subject,
        scale: Scale,
    ) -> Option<(Arc<BuiltModel>, Looking)> {
        let held = self.held.get(subject)?;
        let model = held.model.upgrade()?;
        let apart = held.explosion.as_ref().map(|explosion| {
            let parts = model.occurrences.iter();
            let places = parts.map(|part| (part.id, part.placement)).collect();
            let middle = |id| assembly_module::tool::explode::middle_in(&model, id);
            explosion.shifts(&places, Extent::APART, &middle)
        });
        let looking = Looking {
            frame: frame_of(subject.seen),
            seen: subject.seen,
            factor: scale.factor(),
            middle: held.middle,
            apart: apart.unwrap_or_default(),
            left_out: subject.left_out.clone(),
            whole: subject.whole(),
        };
        Some((model, looking))
    }

    /// Drops the pictures no view shows any more, such as those of the scales tried before.
    pub fn keep_shown(&mut self) {
        for held in self.held.values_mut() {
            (held.pictures).retain(|(_, made)| self.last.values().any(|p| Arc::ptr_eq(p, made)));
        }
    }

    /// How many pictures are kept.
    #[cfg(debug_driver)]
    pub(crate) fn pictures(&self) -> usize {
        self.held.values().map(|held| held.pictures.len()).sum()
    }

    /// Forgets what failed, so it is tried again.
    pub fn retry(&mut self) {
        self.held.retain(|_, held| held.trouble.is_none());
    }
}

/// Whether a view of `model` without `left_out` shows none of its parts.
pub(crate) fn leaves_nothing(model: &BuiltModel, left_out: &BTreeSet<Uuid>) -> bool {
    let placed = &model.occurrences;
    !placed.is_empty() && placed.iter().all(|part| left_out.contains(&part.id))
}

impl Held {
    /// What is wrong, a failed step rather than the shape it left missing.
    const fn trouble(&self) -> Option<Trouble> {
        match (self.trouble, self.failure) {
            (None | Some(Trouble::Empty), Some(failure)) => Some(Trouble::Part(failure)),
            (trouble, _) => trouble,
        }
    }

    /// Takes the lines that landed and asks for new ones once `source` is another model, `true`
    /// when it asked.
    fn follow(&mut self, models: &mut Models<'_>, sizes: &Sizes, subject: &Subject) -> bool {
        let &Subject {
            source,
            seen: from,
            smooth,
            axes,
            explosion,
            ref left_out,
            cut: _,
        } = subject;
        let Models { cache, view, .. } = *models;
        if view.module_of(source).is_none() {
            self.fail(Trouble::Gone);
            return false;
        }
        let kept = self.kept.clone();
        let model =
            match kept.map_or_else(|| models.built_now(source), |kept| Soon::Built(Ok(kept))) {
                Soon::Building => {
                    self.waiting = true;
                    return false;
                }
                Soon::Failed | Soon::Built(Err(_)) => {
                    self.fail(Trouble::Build);
                    return false;
                }
                Soon::Built(Ok(model)) => model,
            };
        let mut asked = false;
        let explosion = explosion.and_then(|id| explosion_of(view, source, id));
        if !std::ptr::eq(self.model.as_ptr(), Arc::as_ptr(&model))
            || self.explosion.as_ref() != explosion
        {
            // The lines of the old model stop before the new ones start.
            self.asked = None;
            match cache.view_lines(
                view,
                source,
                subject.parts(),
                frame_of(from),
                Extras { smooth, axes },
            ) {
                Some(Soon::Built(Ok(lines))) => {
                    if models.awaited.is_some() {
                        self.kept = Some(Arc::clone(&model));
                    } else if self.size.is_none() {
                        // Measuring is slow, so only where it shows until the lines land.
                        self.size = sizes.of(&model).map(|sides| {
                            let [width, height, _] = design_tools::layout::extent(sides, from);
                            [width, height]
                        });
                    }
                    self.model = Arc::downgrade(&model);
                    self.explosion = explosion.cloned();
                    self.asked = Some(lines);
                    self.trouble = None;
                    self.searched = false;
                    asked = true;
                }
                Some(Soon::Building) => {
                    self.waiting = true;
                    return false;
                }
                _ => {
                    self.fail(Trouble::Build);
                    return false;
                }
            }
        }
        if let Some(lines) = self.asked.as_ref().and_then(AskedLines::get) {
            self.asked = None;
            match lines {
                Ok(lines) if lines.is_empty() && leaves_nothing(&model, left_out) => {
                    self.fail(Trouble::LeftOut);
                }
                Ok(lines) if subject.cuts_nothing(&lines) => self.fail(Trouble::NotCut),
                Ok(lines) if lines.is_empty() => self.fail(Trouble::Empty),
                Ok(lines) => {
                    let area = seen(&lines);
                    (self.size, self.middle) = (Some(area.size()), area.middle());
                    self.lines = Some(lines);
                    self.pictures.clear();
                }
                Err(_) => self.fail(Trouble::Lines),
            }
        }
        self.waiting = self.asked.is_some();
        // The old lines keep standing for the old model until the new ones land.
        if !self.waiting && !self.searched {
            // What the view leaves out can't be missing from it.
            self.wrongs = wrong_with(view, source, &model, Hidden::LeftOut, |part| {
                !left_out.contains(&part)
            });
            self.failure = self.wrongs.iter().find_map(|wrong| match wrong {
                Wrong::Failure(failure) => Some(*failure),
                // It has the shape its steps gave it, so the lines are right.
                Wrong::Doubt(_) | Wrong::LeftOut(_) => None,
            });
            self.searched = true;
        }
        asked
    }

    const fn settled(&self) -> bool {
        // Nobody looks for what failed in a model that is gone.
        let known = matches!(self.trouble, Some(Trouble::Gone | Trouble::Build)) || self.searched;
        !self.waiting && known
    }

    fn fail(&mut self, trouble: Trouble) {
        self.asked = None;
        self.lines = None;
        self.size = None;
        self.pictures.clear();
        self.waiting = false;
        self.trouble = Some(trouble);
        if matches!(trouble, Trouble::Gone | Trouble::Build) {
            self.model = Weak::new();
            self.failure = None;
            self.wrongs.clear();
        }
    }

    fn picture(&mut self, look: Look) -> Option<Arc<Picture>> {
        if let Some((_, picture)) = self.pictures.iter().find(|(made, _)| *made == look) {
            return Some(Arc::clone(picture));
        }
        let (scale, hidden, centers) = look;
        let lines = self.lines.as_ref()?;
        let picture = Arc::new(Picture::of(lines, scale.factor(), hidden, centers));
        self.pictures.push((look, Arc::clone(&picture)));
        Some(picture)
    }
}

impl Picture {
    /// `lines` with `factor` millimeters of paper for one of the model.
    ///
    /// It has hidden lines when they are to be `hidden`, and center marks when `marked`,
    /// and the axes that `lines` have. Its middle
    /// is that of the visible lines, whatever else is drawn, so a view and its side
    /// views stay in line.
    ///
    /// # Panics
    /// If the stroke count exceeds the address space.
    #[must_use]
    pub fn of(lines: &[ViewLine], factor: f64, hidden: bool, marked: bool) -> Self {
        let marks = marked.then(|| centers(lines, factor, [0.0; 2], hidden));
        let marks = marks.into_iter().flatten();
        let marks = marks.chain(axes(lines, factor, [0.0; 2]));
        let marks = marks.map(|mark| (None, mark));
        let shown = view(lines, factor, [0.0; 2], hidden);
        let shown = shown.map(|(line, drawn)| {
            // Nothing can be measured of a trail or of hatching.
            let from =
                (!matches!(line.kind, LineKind::Trail | LineKind::Hatch)).then_some(line.from);
            (from, drawn)
        });
        Self {
            strokes: strokes(shown.chain(marks), usize::MAX)
                .expect("the stroke count fits the address space"),
            size: seen(lines).size().map(|side| side * factor),
        }
    }

    /// What stands on a sheet beside its views.
    ///
    /// # Panics
    /// If the stroke count exceeds the address space.
    #[must_use]
    pub fn around(page: &model_io::page::Page) -> Self {
        Self::around_bounded(page, usize::MAX).expect("the stroke count fits the address space")
    }

    /// `lines` from the corner of the sheet.
    pub(crate) fn of_lines(lines: &[Line]) -> Self {
        Self {
            strokes: strokes(lines.iter().map(|line| (None, line)), usize::MAX)
                .expect("the stroke count fits the address space"),
            size: [0.0; 2],
        }
    }

    /// Like [`Self::around`], refusing a page before its strokes exceed `limit`.
    #[must_use]
    pub fn around_bounded(page: &model_io::page::Page, limit: usize) -> Option<Self> {
        Some(Self {
            strokes: strokes(page.lines.iter().map(|line| (None, line)), limit)?,
            size: page.size,
        })
    }
}

/// `lines` in straight pieces by pen.
fn strokes<T: Borrow<Line>>(
    lines: impl Iterator<Item = (Option<Source>, T)>,
    limit: usize,
) -> Option<Vec<Stroke>> {
    let mut strokes = Vec::new();
    for (from, line) in lines {
        let line = line.borrow();
        let pen = line.pen;
        let period: f64 = pen.dashes().map_or(1.0, |dashes| dashes.iter().sum());
        let mut run = 0.0;
        let points = (limit - strokes.len()).saturating_add(1);
        for ends in line.curve.points_bounded(CHORD, points)?.windows(2) {
            let [start, end] = [ends[0], ends[1]];
            strokes.push(Stroke {
                pen,
                ends: [start, end].map(single),
                run: single([run, 0.0])[0],
                from,
            });
            // Reduced here, where the length of a long line still fits the numbers.
            run = (run + (end[0] - start[0]).hypot(end[1] - start[1])) % period;
        }
    }
    strokes.sort_by_key(|stroke| stroke.pen);
    Some(strokes)
}

#[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
fn single(point: [f64; 2]) -> [f32; 2] {
    point.map(|along| along as f32)
}
