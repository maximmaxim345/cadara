//! What the views of a drawing need lines of, and how they look at it.

use drawing_module::{Drawing, Scale, Seen, View};
use model_cache::{SheetCut, ViewParts};
use project::DataId;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;
use view_lines::{Frame, Item, ViewLine};

/// Projected lines shared by the sheet preview and file builder.
pub type SheetLines = Arc<Vec<ViewLine>>;

/// The direction as the line work knows it.
///
/// # Panics
/// Panics if a caller supplies axes that are not perpendicular.
#[must_use]
pub fn frame_of(seen: Seen) -> Frame {
    let axes = match seen {
        Seen::Iso => return view_lines::Direction::Iso.frame(),
        Seen::Along { right, up } => [right, up].map(|way| way.map(f64::from)),
        Seen::Cut { right, up, .. } => [right, up].map(|way| way.map(drawing_module::Finite::get)),
    };
    let [right, up] = axes;
    Frame::new(right, up).expect("the axes of a view are square to each other")
}

/// What a view shows, and how. Its place, its hidden lines and its center marks change none of its
/// lines.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Subject {
    pub source: DataId,
    pub seen: Seen,
    /// With the edges between faces that run into each other smoothly.
    pub smooth: bool,
    /// With the axes of what is round and seen from the side.
    pub axes: bool,
    /// The exploded view it shows its assembly as.
    pub explosion: Option<Uuid>,
    /// The instances of its assembly it leaves out.
    pub left_out: BTreeSet<Uuid>,
    /// Of a section, the instances that stay whole, and the scale, which its hatching goes by.
    pub cut: Option<(BTreeSet<Uuid>, Scale)>,
}

impl Subject {
    /// What the lines of `view` of `drawing` are of, `None` for one that shows nothing.
    #[must_use]
    pub fn of(drawing: &Drawing, view: &View) -> Option<Self> {
        let (source, seen) = drawing.seen(view.id)?;
        let cut = match view.section() {
            Some((_, cut)) => Some((cut.whole.clone(), drawing.scale_of(view.id)?)),
            None => None,
        };
        Some(Self {
            source,
            seen,
            smooth: view.smooth,
            axes: view.axes,
            explosion: drawing.explosion(view.id),
            left_out: drawing.left_out(view.id).clone(),
            cut,
        })
    }

    /// What its lines are worked out of.
    #[must_use]
    pub fn parts(&self) -> ViewParts {
        let cut = match (self.seen, &self.cut) {
            (Seen::Cut { depth, .. }, Some((whole, scale))) => Some(SheetCut {
                depth: depth.get(),
                spacing: model_io::sheet::hatch_spacing(*scale),
                whole: whole.clone(),
            }),
            _ => None,
        };
        ViewParts::OnSheet {
            explosion: self.explosion,
            left_out: self.left_out.clone(),
            cut,
        }
    }

    /// The instances a section of it does not cut.
    #[must_use]
    pub fn whole(&self) -> BTreeSet<Uuid> {
        (self.cut.as_ref()).map_or_default(|(whole, _)| whole.clone())
    }

    /// Whether `lines` of it are those of a section whose plane goes past every part it cuts.
    #[must_use]
    pub fn cuts_nothing(&self, lines: &[ViewLine]) -> bool {
        let is_cut = |line: &ViewLine| matches!(line.from.item, Item::Cut(_));
        self.cut.is_some() && !lines.iter().any(is_cut)
    }
}
