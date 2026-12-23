//! The lines of the views on screen: asked for off the drawing thread whenever what a view shows
//! was built anew, and kept until the new ones land.

use crate::failure::{Failure, Search};
use crate::sizes::Sizes;
use drawing_module::{Direction, Scale};
use model_cache::{AskedLines, ModelCache, Soon, ViewParts};
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use view_lines::ViewLine;

/// How far, in millimeters of paper, a chord may lie from the curve it stands for.
const CHORD: f64 = 0.005;

/// What a view shows, and from where.
pub type Subject = (DataId, Direction);

/// The visible lines of a view in millimeters of paper around its middle, X to the right and Y up.
#[derive(Debug, Default, PartialEq)]
pub struct Picture {
    pub strokes: Vec<[[f32; 2]; 2]>,
    /// Width and height of what it shows.
    pub size: [f64; 2],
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
    asked: Option<AskedLines>,
    lines: Option<Arc<Vec<ViewLine>>>,
    /// Why there are no lines.
    trouble: Option<Trouble>,
    /// What failed in the model of the lines, known once `searched`.
    failure: Option<Failure>,
    searched: bool,
    waiting: bool,
    pictures: Vec<(Scale, Arc<Picture>)>,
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
}

impl Lines {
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
        for &(_, (source, direction)) in wanted {
            let held = self.held.entry((source, direction)).or_default();
            if held.follow(cache, view, source, direction) {
                self.asks += 1;
            }
        }
    }

    /// The view `id` of `subject` as drawn at `scale`.
    pub fn drawn(&mut self, id: Uuid, subject: Subject, scale: Scale) -> Drawn {
        let Some(held) = self.held.get_mut(&subject) else {
            return Drawn::default();
        };
        if held.trouble.is_some() {
            self.last.remove(&id);
        } else if let Some(picture) = held.picture(scale) {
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

    /// Width and height on paper of what the view `id` shows.
    #[must_use]
    pub fn size_of(&self, id: Uuid) -> Option<[f64; 2]> {
        Some(self.last.get(&id)?.size)
    }

    /// Whether the lines of `subject` landed.
    #[must_use]
    pub fn landed(&self, subject: Subject) -> bool {
        (self.held.get(&subject)).is_some_and(|held| held.lines.is_some())
    }

    /// Forgets what failed, so it is tried again.
    pub fn retry(&mut self) {
        self.held.retain(|_, held| held.trouble.is_none());
    }
}

impl Held {
    /// Takes the lines that landed and asks for new ones once `source` is another model, `true`
    /// when it asked.
    fn follow(
        &mut self,
        cache: &Arc<ModelCache>,
        view: &Arc<ProjectView>,
        source: DataId,
        direction: Direction,
    ) -> bool {
        if view.module_of(source).is_none() {
            self.fail(Trouble::Gone);
            return false;
        }
        let model = match cache.built_now(view, source) {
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
            let from = frame_of(direction).frame();
            match cache.view_lines(view, source, ViewParts::All, from, false) {
                Some(Soon::Built(Ok(lines))) => {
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
                    self.lines = Some(lines);
                    self.pictures.clear();
                }
                Err(_) => self.fail(Trouble::Lines),
            }
        }
        self.waiting = self.asked.is_some();
        // The old lines keep standing for the old model until the new ones land.
        if !self.waiting && !self.searched {
            let mut search = Search::new(cache, view);
            self.failure = search.first(source, &model);
            self.searched = search.settled;
        }
        asked
    }

    fn fail(&mut self, trouble: Trouble) {
        self.asked = None;
        self.lines = None;
        self.pictures.clear();
        self.waiting = false;
        self.trouble = Some(trouble);
        if matches!(trouble, Trouble::Gone | Trouble::Build) {
            self.model = Weak::new();
            self.failure = None;
        }
    }

    fn picture(&mut self, scale: Scale) -> Option<Arc<Picture>> {
        if let Some((_, picture)) = self.pictures.iter().find(|(at, _)| *at == scale) {
            return Some(Arc::clone(picture));
        }
        let picture = Arc::new(Picture::of(self.lines.as_ref()?, scale.factor()));
        self.pictures.push((scale, Arc::clone(&picture)));
        Some(picture)
    }
}

impl Picture {
    /// The visible ones of `lines` with `factor` millimeters of paper for one of the model.
    #[must_use]
    pub fn of(lines: &[ViewLine], factor: f64) -> Self {
        let curves: Vec<_> = (lines.iter())
            .filter(|line| !line.hidden)
            .map(|line| line.curve.points(CHORD / factor))
            .collect();
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for point in curves.iter().flatten() {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        if low[0] > high[0] {
            return Self::default();
        }
        #[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
        let on_paper = |point: [f64; 2]| {
            [0, 1].map(|axis| ((point[axis] - low[axis].midpoint(high[axis])) * factor) as f32)
        };
        Self {
            strokes: (curves.iter())
                .flat_map(|points| points.windows(2))
                .map(|ends| [on_paper(ends[0]), on_paper(ends[1])])
                .collect(),
            size: [0, 1].map(|axis| (high[axis] - low[axis]) * factor),
        }
    }
}

/// The direction as the line work knows it.
pub(crate) const fn frame_of(direction: Direction) -> view_lines::Direction {
    match direction {
        Direction::Front => view_lines::Direction::Front,
        Direction::Back => view_lines::Direction::Back,
        Direction::Top => view_lines::Direction::Top,
        Direction::Bottom => view_lines::Direction::Bottom,
        Direction::Left => view_lines::Direction::Left,
        Direction::Right => view_lines::Direction::Right,
        Direction::Iso => view_lines::Direction::Iso,
    }
}
