//! The lines of the views on screen: asked for off the drawing thread whenever what a view shows
//! was built anew, and kept until the new ones land.

use crate::failure::{Failure, Search};
use crate::sizes::Sizes;
use drawing_module::{Scale, Seen};
use model_cache::{AskedLines, Awaited, ModelCache, Soon, ViewParts};
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use view_lines::{Frame, LineKind, ViewLine};

/// How far, in millimeters of paper, a chord may lie from the curve it stands for.
const CHORD: f64 = 0.005;
/// The same in millimeters of the model, for the box around what a view shows.
const BOX_CHORD: f64 = 0.002;
/// Millimeters of paper of a dash of a hidden line and of the space after it.
pub const DASH: f64 = 3.0;
pub const SPACE: f64 = 1.0;

/// What a view shows, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subject {
    pub source: DataId,
    pub seen: Seen,
    /// With the edges between faces that run into each other smoothly.
    pub smooth: bool,
}

/// How a line of a view is drawn, first what lies below the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pen {
    Hidden,
    Smooth,
    Visible,
}

/// The lines of a view in millimeters of paper around its middle, X to the right and Y up.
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
    /// Millimeters of paper from the start of the last dash of the line to this piece, so its
    /// dashes run on around corners.
    pub run: f32,
}

/// What is wrong with a view, which shows no lines unless [`Self::Part`] left some.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// What it shows was deleted.
    Gone,
    /// What it shows has no shape yet.
    Empty,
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
    pub const fn short(self) -> &'static str {
        match self {
            Self::Gone => "What it shows was deleted",
            Self::Empty => "No shape yet",
            Self::Build => "Could not be built",
            Self::Lines => "No lines",
            Self::Part(_) => "A step failed",
        }
    }

    /// What is wrong with a view of `name` on `view`, and what helps.
    #[must_use]
    pub fn text(self, name: &str, view: &ProjectView) -> String {
        match self {
            Self::Gone => "What this view showed was deleted. Edit the view to show something else, or delete it.".into(),
            Self::Empty => format!("{name} has no shape yet. Open it and model it."),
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
    /// The same in [`Lines::of_one_view`], which the cache may drop meanwhile.
    kept: Option<Arc<BuiltModel>>,
    asked: Option<AskedLines>,
    lines: Option<Arc<Vec<ViewLine>>>,
    /// Why there are no lines.
    trouble: Option<Trouble>,
    /// What failed in the model of the lines, known once `searched`.
    failure: Option<Failure>,
    searched: bool,
    waiting: bool,
    /// Width and height of what it shows in millimeters of the model, those of its box until the
    /// lines land.
    size: Option<[f64; 2]>,
    /// By scale, and with hidden lines or without.
    pictures: Vec<((Scale, bool), Arc<Picture>)>,
}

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
pub struct Models<'a> {
    cache: &'a Arc<ModelCache>,
    pub view: &'a Arc<ProjectView>,
    awaited: Option<&'a mut Awaited>,
}

impl Models<'_> {
    pub fn built_now(&mut self, data: DataId) -> Soon {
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
        for &(_, subject) in wanted {
            let held = self.held.entry(subject).or_default();
            if held.follow(&mut models, &self.sizes, subject) {
                self.asks += 1;
            }
        }
    }

    /// Whether nothing [`Self::catch_up`] asked for is worked out any more.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.held.values().all(Held::settled)
    }

    /// The view `id` of `subject` as drawn at `scale`, with its hidden lines when `hidden`.
    pub fn drawn(&mut self, id: Uuid, subject: Subject, scale: Scale, hidden: bool) -> Drawn {
        let Some(held) = self.held.get_mut(&subject) else {
            return Drawn::default();
        };
        if held.trouble.is_some() {
            self.last.remove(&id);
        } else if let Some(picture) = held.picture(scale, hidden) {
            self.last.insert(id, picture);
        }
        Drawn {
            picture: self.last.get(&id).cloned(),
            waiting: held.waiting,
            trouble: match (held.trouble, held.failure) {
                (None | Some(Trouble::Empty), Some(failure)) => Some(Trouble::Part(failure)),
                (trouble, _) => trouble,
            },
        }
    }

    /// Width and height on paper of `subject` at `scale`, `None` until its model is built.
    #[must_use]
    pub fn size_of(&self, subject: Subject, scale: Scale) -> Option<[f64; 2]> {
        let size = self.held.get(&subject)?.size?;
        Some(size.map(|side| side * scale.factor()))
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

impl Held {
    /// Takes the lines that landed and asks for new ones once `source` is another model, `true`
    /// when it asked.
    fn follow(&mut self, models: &mut Models<'_>, sizes: &Sizes, subject: Subject) -> bool {
        let Subject {
            source,
            seen,
            smooth,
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
        if !std::ptr::eq(self.model.as_ptr(), Arc::as_ptr(&model)) {
            // The lines of the old model stop before the new ones start.
            self.asked = None;
            match cache.view_lines(view, source, ViewParts::All, frame_of(seen), smooth) {
                Some(Soon::Built(Ok(lines))) => {
                    if models.awaited.is_some() {
                        self.kept = Some(Arc::clone(&model));
                    } else if self.size.is_none() {
                        // Measuring is slow, so only where it shows until the lines land.
                        self.size = sizes.of(&model).map(|sides| {
                            let [width, height, _] = crate::start::extent(sides, seen);
                            [width, height]
                        });
                    }
                    self.model = Arc::downgrade(&model);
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
                Ok(lines) if lines.is_empty() => self.fail(Trouble::Empty),
                Ok(lines) => {
                    self.size = Some(sides(bounds(&lines)));
                    self.lines = Some(lines);
                    self.pictures.clear();
                }
                Err(_) => self.fail(Trouble::Lines),
            }
        }
        self.waiting = self.asked.is_some();
        // The old lines keep standing for the old model until the new ones land.
        if !self.waiting && !self.searched {
            let mut search = Search::new(models);
            self.failure = search.first(source, &model);
            self.searched = search.settled;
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
        }
    }

    fn picture(&mut self, scale: Scale, hidden: bool) -> Option<Arc<Picture>> {
        let key = (scale, hidden);
        if let Some((_, picture)) = self.pictures.iter().find(|(made, _)| *made == key) {
            return Some(Arc::clone(picture));
        }
        let picture = Arc::new(Picture::of(self.lines.as_ref()?, scale.factor(), hidden));
        self.pictures.push((key, Arc::clone(&picture)));
        Some(picture)
    }
}

impl Picture {
    /// `lines` with `factor` millimeters of paper for one of the model.
    ///
    /// Its middle is that of the visible lines, whatever else is drawn, so a view and its side
    /// views stay in line.
    #[must_use]
    pub fn of(lines: &[ViewLine], factor: f64, hidden: bool) -> Self {
        let (low, high) = bounds(lines);
        let middle = [0, 1].map(|axis| f64::midpoint(low[axis], high[axis]));
        let mut strokes = Vec::new();
        for line in lines {
            let pen = match (line.hidden, line.kind) {
                (false, LineKind::Smooth) => Pen::Smooth,
                (false, _) => Pen::Visible,
                // Dashed ones would only clutter the view.
                (true, LineKind::Smooth) => continue,
                (true, _) if hidden => Pen::Hidden,
                (true, _) => continue,
            };
            let points: Vec<_> = (line.curve.points(CHORD / factor).into_iter())
                .map(|point| [0, 1].map(|axis| (point[axis] - middle[axis]) * factor))
                .collect();
            let mut run = 0.0;
            for ends in points.windows(2) {
                let [from, to] = [ends[0], ends[1]];
                strokes.push(Stroke {
                    pen,
                    ends: [from, to].map(single),
                    run: single([run, 0.0])[0],
                });
                // Reduced here, where the length of a long line still fits the numbers.
                run = (run + (to[0] - from[0]).hypot(to[1] - from[1])) % (DASH + SPACE);
            }
        }
        strokes.sort_by_key(|stroke| stroke.pen);
        Self {
            strokes,
            size: sides((low, high)).map(|side| side * factor),
        }
    }
}

/// The lower left and the upper right corner of the box around the visible ones of `lines`.
fn bounds(lines: &[ViewLine]) -> ([f64; 2], [f64; 2]) {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for line in lines {
        if line.hidden || line.kind == LineKind::Smooth {
            continue;
        }
        for point in line.curve.points(BOX_CHORD) {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
    }
    if low[0] > high[0] {
        return ([0.0; 2], [0.0; 2]);
    }
    (low, high)
}

fn sides((low, high): ([f64; 2], [f64; 2])) -> [f64; 2] {
    [0, 1].map(|axis| high[axis] - low[axis])
}

#[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
fn single(point: [f64; 2]) -> [f32; 2] {
    point.map(|along| along as f32)
}

/// The direction as the line work knows it.
pub(crate) fn frame_of(seen: Seen) -> Frame {
    match seen {
        Seen::Iso => view_lines::Direction::Iso.frame(),
        Seen::Along { right, up } => Frame::new(right.map(f64::from), up.map(f64::from))
            .expect("the axes of a view are square to each other"),
    }
}
