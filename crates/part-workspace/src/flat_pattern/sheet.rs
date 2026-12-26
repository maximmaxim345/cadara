//! A body laid flat away from the drawing thread, with the lines the view draws of it.

use super::Row;
use model_io::flat::unfold::{Doubt, DoubtKind, UnfoldError, Unfolded};
use modeling_module::body::BodyId;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::sketch::Point2D;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::flat_lines::FlatLines;
use occara::shape::{CurveType, Edge, Face, Shape};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};

/// How far the lines shown of the flat sheet may lie beside its curves, in mm.
const SHOWN_TOLERANCE: f64 = 0.02;
/// Points along a curved edge of the folded part that a line lights up.
const EDGE_POINTS: usize = 25;

/// Bodies being laid flat away from the drawing thread.
static LAYING: AtomicUsize = AtomicUsize::new(0);

/// Whether a body is still being laid flat.
#[cfg(debug_driver)]
pub fn laying_flat() -> bool {
    LAYING.load(Ordering::SeqCst) > 0
}

/// What a body was laid flat with.
#[derive(Debug, Clone)]
pub(super) struct Inputs {
    pub(super) model: Weak<BuiltModel>,
    pub(super) body: BodyId,
    pub(super) base: Option<TopoRef>,
    pub(super) k_factor: f64,
}

impl PartialEq for Inputs {
    fn eq(&self, other: &Self) -> bool {
        self.model.ptr_eq(&other.model)
            && self.body == other.body
            && self.base == other.base
            && self.k_factor.to_bits() == other.k_factor.to_bits()
    }
}

#[derive(Debug)]
pub(super) struct Job {
    pub(super) inputs: Inputs,
    pub(super) laid: Arc<OnceLock<Arc<Laid>>>,
}

/// Why a body could not be laid flat.
#[derive(Debug, Clone, thiserror::Error)]
pub(super) enum FlatError {
    #[error("The base face is no longer in the part.")]
    BaseGone,
    #[error(transparent)]
    Unfold(#[from] UnfoldError),
}

/// A result with the lines the view draws of it.
#[derive(Debug)]
pub(super) struct Laid {
    pub(super) sheet: Result<Unfolded, FlatError>,
    outline: Vec<Vec<glam::Vec3>>,
    /// The middle of each bend on the flat sheet.
    bends: Vec<Vec<Vec<glam::Vec3>>>,
    /// The edges of each bend on the folded part.
    folds: Vec<Vec<Vec<glam::Vec3>>>,
    pub(super) problems: Vec<Problem>,
}

/// Something to say about a place on the part.
#[derive(Debug)]
pub(super) struct Problem {
    pub(super) about: About,
    pub(super) marks: Vec<Vec<glam::Vec3>>,
}

#[derive(Debug)]
pub(super) enum About {
    Refused(FlatError),
    /// The saved base face is gone, and one like it was found by its place or its neighbors.
    Repaired(&'static str),
    /// How many places a doubt was found in.
    Doubt(DoubtKind, usize),
}

/// The base face of a sheet, and what found it when its name is gone.
struct Base {
    face: Face,
    repaired: Option<&'static str>,
}

impl FlatError {
    /// The message with its sizes in `unit`.
    pub(super) fn text(&self, unit: LengthUnit) -> String {
        match self {
            Self::BaseGone => self.to_string(),
            Self::Unfold(error) => error.text(unit),
        }
    }
}

impl Base {
    /// The face of `body` that `base` stands for in `model`.
    fn of(model: &BuiltModel, body: &Shape, base: &TopoRef) -> Result<Self, FlatError> {
        let names = &model.names;
        let shape = (names.resolve_single(base)).filter(|shape| {
            body.faces()
                .any(|face| Shape::from_face(&face).is_same(shape))
        });
        let face = shape.and_then(Shape::as_face).ok_or(FlatError::BaseGone)?;
        let repaired = if names.repaired_by_neighbors(base) {
            Some("neighbors")
        } else {
            names.found_by_fingerprint(base).then_some("position")
        };
        Ok(Self { face, repaired })
    }
}

#[allow(clippy::cast_possible_truncation)]
fn vec3(point: &occara::geom::Point) -> glam::Vec3 {
    glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
}

/// The edges of `shapes` as polylines.
fn edges<'a>(shapes: impl IntoIterator<Item = &'a Shape>) -> Vec<Vec<glam::Vec3>> {
    let polyline = |edge: Edge| {
        let straight = matches!(edge.curve_type(), Some(CurveType::Line { .. }));
        let points = edge.sample(if straight { 2 } else { EDGE_POINTS })?;
        Some(points.iter().map(vec3).collect())
    };
    shapes
        .into_iter()
        .flat_map(|shape| shape.edges().filter_map(polyline).collect::<Vec<_>>())
        .collect()
}

impl Laid {
    fn new(body: &Shape, base: Result<Option<Base>, FlatError>, k_factor: f64) -> Self {
        let repaired = (base.as_ref().ok())
            .and_then(Option::as_ref)
            .and_then(|base| Some((base.repaired?, Shape::from_face(&base.face))));
        let sheet = base.and_then(|base| {
            let face = base.as_ref().map(|base| &base.face);
            Ok(Unfolded::of(body, face, k_factor)?)
        });
        let mut laid = Self {
            sheet,
            outline: Vec::new(),
            bends: Vec::new(),
            folds: Vec::new(),
            problems: Vec::new(),
        };
        match &laid.sheet {
            Ok(sheet) => {
                let lift = |[x, y]: [f64; 2]| vec3(&sheet.frame.lift(Point2D::new(x, y)));
                laid.outline = sheet
                    .flat
                    .paths()
                    .map(|path| {
                        let mut line: Vec<_> =
                            path.points(SHOWN_TOLERANCE).into_iter().map(lift).collect();
                        line.extend(line.first().copied());
                        line
                    })
                    .collect();
                laid.bends = (sheet.bends.iter())
                    .map(|bend| bend.lines.iter().map(|l| l.map(lift).to_vec()).collect())
                    .collect();
                laid.folds = sheet.bends.iter().map(|bend| edges(&bend.faces)).collect();
                laid.problems = doubts(&sheet.doubts);
            }
            Err(error) => {
                let at = match error {
                    FlatError::Unfold(error) => &error.at[..],
                    FlatError::BaseGone => &[],
                };
                laid.problems = vec![Problem {
                    marks: edges(at),
                    about: About::Refused(error.clone()),
                }];
            }
        }
        if let Some((by, face)) = &repaired {
            laid.problems.push(Problem {
                about: About::Repaired(by),
                marks: edges([face]),
            });
        }
        laid
    }

    /// What the view draws while `row` is under the pointer.
    pub(super) fn lines(&self, row: Option<Row>) -> FlatLines {
        let lit = match row {
            Some(Row::Bend(n)) => [&self.bends, &self.folds]
                .into_iter()
                .filter_map(|lines| lines.get(n))
                .flatten()
                .cloned()
                .collect(),
            Some(Row::Problem(n)) => self.problems.get(n).map_or_default(|p| p.marks.clone()),
            None => Vec::new(),
        };
        FlatLines {
            outline: self.outline.clone(),
            bends: self.bends.iter().flatten().cloned().collect(),
            lit,
            doubted: self.problems.iter().flat_map(|p| p.marks.clone()).collect(),
        }
    }
}

/// A problem for each kind of doubt in `doubts`.
fn doubts(doubts: &[Doubt]) -> Vec<Problem> {
    let mut kinds: Vec<(DoubtKind, Vec<&Doubt>)> = Vec::new();
    for doubt in doubts {
        let same =
            |kind: &DoubtKind| std::mem::discriminant(kind) == std::mem::discriminant(&doubt.kind);
        match kinds.iter_mut().find(|(kind, _)| same(kind)) {
            Some((kind, all)) => {
                if let (DoubtKind::Wider(most), DoubtKind::Wider(more)) = (kind, doubt.kind) {
                    *most = most.max(more);
                }
                all.push(doubt);
            }
            None => kinds.push((doubt.kind, vec![doubt])),
        }
    }
    kinds
        .into_iter()
        .map(|(kind, all)| Problem {
            about: About::Doubt(kind, all.len()),
            marks: edges(all.iter().flat_map(|doubt| &doubt.at)),
        })
        .collect()
}

/// Starts laying `body` of `model` flat, natively on a build thread, which wakes the app when done.
pub(super) fn start(inputs: Inputs, body: Shape, model: &Arc<BuiltModel>) -> Job {
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            LAYING.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let laid = Arc::new(OnceLock::new());
    let slot = Arc::clone(&laid);
    LAYING.fetch_add(1, Ordering::SeqCst);
    let running = Running;
    let (base, k_factor) = (inputs.base.clone(), inputs.k_factor);
    let model = Arc::clone(model);
    let work = move || {
        let _running = running;
        let base = base.map(|base| Base::of(&model, &body, &base)).transpose();
        let _ = slot.set(Arc::new(Laid::new(&body, base, k_factor)));
    };
    #[cfg(not(target_arch = "wasm32"))]
    workspace_kit::background::spawner().spawn(Box::new(work));
    #[cfg(target_arch = "wasm32")]
    work();
    Job { inputs, laid }
}
