//! The Interference tool: lists the parts of an assembly or a part that overlap, lie closer than a
//! typed size or touch, and draws where.

#[cfg(target_arch = "wasm32")]
mod away;
mod marks;
mod panel;
mod rows;

#[cfg(target_arch = "wasm32")]
pub use away::{Answer, Away, AWAY};

use crate::analysis::Analysis;
use assembly_module::interference::{Check, Kept, Overlap, Piece, PieceId};
use model_mesh::mesh_cache::SharedModel;
use model_mesh::rich_mesh::GhostMesh;
use modeling_module::body::PartId;
use modeling_module::expression::Units;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::state::ModelingViewportState;
use rows::Row;
use std::collections::BTreeSet;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Checks comparing pairs away from the drawing thread.
#[cfg(not(target_arch = "wasm32"))]
static CHECKING: AtomicUsize = AtomicUsize::new(0);

/// Whether a check still compares pairs.
#[cfg(debug_driver)]
pub fn checking() -> bool {
    CHECKING.load(Ordering::SeqCst) > 0
}

#[derive(Debug, Clone)]
pub enum InterferenceMessage {
    /// The pointer entered the row of a pair, or left the rows.
    Hover(Option<Box<[PieceId; 2]>>),
    /// A press on the row of a pair.
    Select(Box<[PieceId; 2]>),
    /// Typed into `Gaps below`.
    Limit(String),
    /// Folds or unfolds the pairs that touch.
    FoldTouching,
    Stop,
    Again,
}

/// What holds a check back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A dialog is open in place of the panel.
    Drafting,
    /// A part or a joint handle is being dragged.
    Dragging,
    /// The view still draws the parts of an exploded view apart.
    Apart,
}

/// The size under which a gap is listed.
#[derive(Debug, Clone)]
pub struct Limit {
    /// What the field holds and the units it was typed in.
    typed: Option<(String, Units)>,
    /// The last size that could be read, in millimeters.
    millimeters: f64,
}

impl Default for Limit {
    fn default() -> Self {
        Self {
            typed: None,
            millimeters: 0.2,
        }
    }
}

/// How many rows of a list show, since every row costs on every redraw.
const LISTED: usize = 100;

/// The open Interference panel.
#[derive(Debug, Clone, Default)]
pub struct InterferenceTool {
    /// The parts selected when it opened.
    chosen: Vec<PieceId>,
    check: Option<Arc<Check>>,
    /// Where the web compares the pairs of `check`.
    #[cfg(target_arch = "wasm32")]
    away: Option<std::rc::Rc<away::Runner>>,
    /// The model `check` runs on.
    checked: Option<SharedModel>,
    /// The size `check` finds gaps below.
    reach: f64,
    held: Option<Hold>,
    hovered: Option<[PieceId; 2]>,
    selected: Option<[PieceId; 2]>,
    /// How many pairs of `check` were compared when its overlaps were last drawn.
    drawn: Option<usize>,
    /// What the panel lists, found once per result.
    rows: Arc<[Row]>,
    /// Whether the touching pairs are folded or not, once a press chose.
    touching_folded: Option<bool>,
    /// The size `rows` were found for.
    rows_below: f64,
    /// The first result since the panel opened or came back from behind a draft shows.
    framed: bool,
}

impl InterferenceTool {
    /// The rows of `rows` the panel shows when unfolded, the first [`LISTED`] of each list.
    fn listed(&self) -> impl Iterator<Item = &Row> {
        self.rows
            .chunk_by(|a, b| a.found.order() == b.found.order())
            .flat_map(|list| list.iter().take(LISTED))
    }

    /// Whether the touching pairs show as their count only, as they do in an Assembly, whose parts
    /// touch nearly everywhere, until a press opens them.
    fn folds_touching(&self) -> bool {
        self.touching_folded
            .unwrap_or_else(|| self.checks_instances())
    }

    /// Whether it checks the parts of an Assembly.
    fn checks_instances(&self) -> bool {
        self.check
            .as_ref()
            .and_then(|check| check.parts().first())
            .is_some_and(|part| matches!(part.id, PieceId::Instance(_)))
    }

    /// The pair whose parts are outlined: the hovered row's, else the selected one's.
    const fn outlined(&self) -> Option<&[PieceId; 2]> {
        match &self.hovered {
            Some(pair) => Some(pair),
            None => self.selected.as_ref(),
        }
    }

    /// Checks the parts of `model` without the `hidden` ones for gaps below `limit`.
    fn start(
        &mut self,
        model: Option<SharedModel>,
        hidden: &BTreeSet<PartId>,
        limit: f64,
        kept: &mut Kept,
    ) {
        if let Some(check) = self.check.take() {
            check.stop();
            check.keep(kept);
        }
        self.reach = limit;
        self.check = model.as_ref().map(|model| {
            let (parts, against) = scope(Piece::shown(&model.0, hidden), &self.chosen);
            Arc::new(Check::new(parts, against.as_ref(), limit, kept))
        });
        self.checked = model;
        self.drawn = None;
        self.rows = Arc::default();
        #[cfg(target_arch = "wasm32")]
        {
            self.away = self
                .check
                .as_ref()
                .filter(|check| !check.done())
                .map(|check| std::rc::Rc::new(away::Runner::start(check)));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(check) = self.check.as_ref().filter(|check| !check.done()) {
            run(check);
        }
    }
}

/// Whether `a` and `b` are the same two parts, which a new build can list the other way around.
fn same_pair(a: &[PieceId; 2], b: &[PieceId; 2]) -> bool {
    a == b || (a[0] == b[1] && a[1] == b[0])
}

/// The ones of `parts` the check takes and the part it checks against, from the parts `chosen` when it opened.
fn scope(mut parts: Vec<Piece>, chosen: &[PieceId]) -> (Vec<Piece>, Option<PieceId>) {
    match chosen {
        [one] => {
            let against = parts.iter().any(|p| p.id == *one).then(|| one.clone());
            (parts, against)
        }
        [] => (parts, None),
        many => {
            parts.retain(|p| many.contains(&p.id));
            (parts, None)
        }
    }
}

/// Compares the pairs of `check` on a build thread.
#[cfg(not(target_arch = "wasm32"))]
fn run(check: &Arc<Check>) {
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            CHECKING.fetch_sub(1, Ordering::SeqCst);
        }
    }
    CHECKING.fetch_add(1, Ordering::SeqCst);
    let running = Running;
    // Closing the panel, the tab or the document drops the check, which ends the thread after its pair.
    let check = Arc::downgrade(check);
    crate::background::spawner().spawn(Box::new(move || {
        let _running = running;
        while check.upgrade().is_some_and(|check| check.step()) {
            crate::background::wake();
        }
    }));
}

/// The parts selected in the view or in the Parts panel.
fn selected_parts(state: &ModelingViewportState) -> Vec<PieceId> {
    let instances: Vec<PieceId> = state
        .view
        .selected_parts
        .iter()
        .map(|id| PieceId::Instance(*id))
        .collect();
    let Some(model) = &state.view.model else {
        return instances;
    };
    if !model.0.occurrences.is_empty() {
        return instances;
    }
    let picked = state.view.selected.iter().filter_map(|pick| {
        let face = match pick.kind {
            SubshapeKind::Face => &pick.name,
            _ => pick.adjacency.first()?,
        };
        Some(&model.0.body_of_face(face)?.id)
    });
    let mut bodies = Vec::new();
    for body in state.inbox.selected_body.iter().chain(picked) {
        let id = PieceId::Body(body.clone());
        if !bodies.contains(&id) {
            bodies.push(id);
        }
    }
    bodies
}

impl Analysis {
    /// Whether the Interference panel is open.
    #[must_use]
    pub const fn interfering(&self) -> bool {
        self.interference.is_some()
    }

    /// Opens the Interference panel on the parts selected in `viewport`, or closes it when it is open.
    pub(crate) fn toggle_interference(&mut self, viewport: &viewport::Viewport) {
        if self.close_interference(viewport) {
            return;
        }
        self.close_measure(viewport);
        self.hide_section_panel(viewport);
        let chosen = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| selected_parts(&s));
        self.interference = Some(InterferenceTool {
            chosen,
            ..InterferenceTool::default()
        });
    }

    /// Closes the Interference panel and stops its check, `false` when it was not open.
    pub fn close_interference(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = self.interference.take() else {
            return false;
        };
        if let Some(check) = &tool.check {
            check.stop();
            check.keep(&mut self.interference_kept);
        }
        self.interference_kept.release();
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.interference = None);
        true
    }

    /// Esc unselects the selected row, then closes the panel, `false` when it was not open.
    pub fn escape_interference(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = &mut self.interference else {
            return false;
        };
        if tool.selected.take().is_none() {
            self.close_interference(viewport);
        }
        true
    }

    /// Whether the open Interference panel shows the first result since it opened, or since it
    /// came back from behind a draft, which frames the view beside it once.
    #[must_use]
    pub fn interference_framed(&self) -> Option<bool> {
        self.interference.as_ref().map(|tool| tool.framed)
    }

    /// The parts of the hovered or selected row, which the view outlines.
    #[must_use]
    pub fn interference_outlined(&self) -> Option<&[PieceId; 2]> {
        self.interference.as_ref()?.outlined()
    }

    /// Changes whenever the open Interference panel shows more or fewer lines, so it measures
    /// itself again.
    #[must_use]
    pub fn interference_layout(&self) -> Option<impl std::hash::Hash> {
        let tool = self.interference.as_ref()?;
        let done = tool.check.as_ref().is_some_and(|c| c.done());
        let mut lines = [0; 4];
        for row in &*tool.rows {
            lines[row.found.order()] += 1;
        }
        Some((
            lines,
            tool.folds_touching(),
            done && tool.held.is_none(),
            self.interference_limit.error().is_some(),
            self.interference_limit.millimeters > 0.0,
        ))
    }

    /// Brings both parts of the selected row into the part of the view a dialog of `dialog_height`
    /// leaves free, when one lies under a panel or out of the view.
    pub fn bring_pair_into_view(
        &self,
        viewport: &viewport::Viewport,
        layout: &workspace::Layout,
        dialog_height: f32,
    ) {
        let Some(tool) = &self.interference else {
            return;
        };
        let (Some(pair), Some(check)) = (&tool.selected, &tool.check) else {
            return;
        };
        #[expect(clippy::cast_possible_truncation, reason = "the view draws with f32")]
        let corners: Vec<glam::Vec3> = check
            .parts()
            .iter()
            .filter(|part| pair.contains(&part.id))
            .flat_map(Piece::corners)
            .map(|corner| glam::Vec3::from_array(corner.map(|c| c as f32)))
            .collect();
        if !corners.is_empty() {
            crate::view_frame::request_points_fit(viewport, layout, dialog_height, corners);
        }
    }

    pub(crate) fn update_interference(&mut self, units: Units, message: InterferenceMessage) {
        let Some(tool) = self.interference.as_mut() else {
            return;
        };
        match message {
            InterferenceMessage::Hover(pair) => tool.hovered = pair.map(|pair| *pair),
            InterferenceMessage::Select(pair)
                if tool.selected.as_ref().is_some_and(|s| same_pair(s, &pair)) =>
            {
                tool.selected = None;
            }
            InterferenceMessage::Select(pair) => tool.selected = Some(*pair),
            InterferenceMessage::FoldTouching => {
                tool.touching_folded = Some(!tool.folds_touching());
            }
            InterferenceMessage::Limit(text) => self.interference_limit.type_in(text, units),
            InterferenceMessage::Stop => {
                if let Some(check) = &tool.check {
                    check.stop();
                }
                #[cfg(target_arch = "wasm32")]
                {
                    tool.away = None;
                }
            }
            // The next sync checks again, reusing what this check found.
            InterferenceMessage::Again => {
                if let Some(check) = tool.check.take() {
                    check.keep(&mut self.interference_kept);
                }
                tool.checked = None;
            }
        }
    }

    /// Checks again once the model `viewport` shows or the size typed changed, unless `held`, and
    /// draws the overlaps found. The parts in `hidden` are left out.
    pub fn sync_interference(
        &mut self,
        viewport: &viewport::Viewport,
        hidden: &BTreeSet<PartId>,
        held: Option<Hold>,
    ) {
        let Some(tool) = &mut self.interference else {
            return;
        };
        let Some(model) = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.view.model.clone())
        else {
            return;
        };
        let limit = self.interference_limit.millimeters;
        tool.held = held;
        let running = tool
            .check
            .as_ref()
            .is_some_and(|c| !c.done() && !c.stopped());
        let resized = limit > tool.reach || (running && limit < tool.reach);
        if held.is_none() && (model != tool.checked || resized) {
            tool.start(model, hidden, limit, &mut self.interference_kept);
        }
        #[cfg(target_arch = "wasm32")]
        if let (Some(check), Some(away)) = (&tool.check, &tool.away) {
            away.go_on(check);
        }
        let landed = tool.check.as_ref().is_some_and(|c| c.done() || c.stopped());
        tool.framed = held != Some(Hold::Drafting) && (tool.framed || (held.is_none() && landed));
        let Some(check) = &tool.check else {
            return;
        };
        let drawn = held.is_none().then(|| check.compared());
        if drawn != tool.drawn || limit.to_bits() != tool.rows_below.to_bits() {
            tool.rows_below = limit;
            tool.rows = if held.is_some() {
                Arc::default()
            } else {
                rows::of(check, limit).into()
            };
        }
        if check.done() && held.is_none() {
            let rows = &tool.rows;
            tool.selected
                .take_if(|pair| !rows.iter().any(|row| same_pair(&row.parts, pair)));
        }
        if drawn == tool.drawn {
            return;
        }
        tool.drawn = drawn;
        let solids: Vec<occara::shape::Shape> = if held.is_some() {
            Vec::new()
        } else {
            check
                .pairs()
                .into_iter()
                .filter_map(|pair| match pair.overlap? {
                    Overlap::Interference { solid, .. } => Some(solid),
                    _ => None,
                })
                .collect()
        };
        let mesh = (!solids.is_empty()).then(|| Arc::new(GhostMesh::of(&solids)));
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.interference = mesh);
    }
}
