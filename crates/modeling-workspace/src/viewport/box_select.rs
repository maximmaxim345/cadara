//! Box selection: a rectangle dragged out from empty space selects what lies in it.
//!
//! Dragged to the right the box takes what lies fully inside it, to the left
//! also what it crosses. The camera holds still while a box drags, so what
//! the box can take is projected onto the screen once, when it starts.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use iced::time::{Duration, Instant};
use modeling_module::inputs::HeldFiles;
use modeling_module::operation::sketch::{ResolvedFrame, Sketch, ORIGIN, X_AXIS, Y_AXIS};
use modeling_module::profile::{FragmentCurve, Profile, RegionRef};
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use uuid::Uuid;

use super::camera::Camera;
use super::gesture::BOX_HOLD;
use super::model_picks::{edge_pick, face_pick};
use super::picking::{cut_away, face_triangles, triangles_beside};
use super::section::clipped;
use super::shared::Shared;
use super::sketch_mode::{entity_strokes, SketchPick};
use super::sketch_picks::VisibleSketch;
use super::state::{ModelingViewportState, PickMode, PointPick, SelectedPick};
use model_mesh::rich_mesh::RichMesh;
use scene::clip::Clip;

/// How long a press on empty space waits before its hold shows, so a click shows none.
pub const HOLD_SHOWS: Duration = Duration::from_millis(100);
/// Side of the depth grid's cells in logical pixels.
const CELL_PX: f32 = 2.0;
/// Farthest apart the points a curve or edge is sampled at, in logical pixels.
const SAMPLE_PX: f32 = 4.0;
/// How far from its ends along the screen an edge's samples tell whether it shows, in logical pixels.
const END_PX: f32 = 8.0;
/// World distance within which an edge lying on a face still shows, as the mesh approximates curves.
const MESH_SLACK: f32 = 0.02;

/// A press held in place, which draws a box once held for [`BOX_HOLD`] on empty space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxHold {
    pub from: iced::Point,
    /// The first frame of the press, `None` until it was drawn.
    pub since: Option<Instant>,
    /// Nothing a click picks, no handle and no view cube lies under the press.
    pub empty: bool,
    /// No handle and no view cube lies under the press.
    pub clear: bool,
}

impl BoxHold {
    /// How much of [`BOX_HOLD`] passed at `now`, from 0 to 1.
    #[must_use]
    pub fn filled(&self, now: Instant) -> f32 {
        self.since.map_or(0.0, |since| {
            (now.duration_since(since).as_secs_f32() / BOX_HOLD.as_secs_f32()).min(1.0)
        })
    }

    /// A drag from the press draws a box.
    #[must_use]
    pub fn armed(&self, now: Instant) -> bool {
        self.empty && self.filled(now) >= 1.0
    }

    /// The hold shows its square and ring.
    #[must_use]
    pub fn shows(&self, now: Instant) -> bool {
        self.empty
            && self
                .since
                .is_some_and(|since| now.duration_since(since) >= HOLD_SHOWS)
    }
}

/// What a box takes in the pick mode it started in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxMode {
    /// Points and curves of the edited sketch, replacing the sketch selection.
    Sketch,
    /// Faces and edges, and parts of an assembly, replacing the selection.
    Select,
    /// The picks of the active field, added to it.
    Field(PickMode),
}

impl BoxMode {
    /// What a box takes in `state`, `None` where boxes draw nothing.
    #[must_use]
    pub fn of(
        state: &ModelingViewportState,
        in_sketch_mode: bool,
        tool: SketchTool,
    ) -> Option<Self> {
        if state.tools.pick_list.is_some() || state.inbox.part_picks.is_some() {
            return None;
        }
        if in_sketch_mode {
            return (tool == SketchTool::Select && !state.inbox.single_pick)
                .then_some(Self::Sketch);
        }
        match state.inbox.pick_mode {
            _ if state.inbox.single_pick => None,
            PickMode::Normal => Some(Self::Select),
            PickMode::FacesOrDatums => Some(Self::Field(PickMode::Faces)),
            mode @ (PickMode::Edges
            | PickMode::Faces
            | PickMode::Regions
            | PickMode::Sections
            | PickMode::Profiles
            | PickMode::Curves
            | PickMode::CurvesAndEdges
            | PickMode::Points
            | PickMode::Parts) => Some(Self::Field(mode)),
            PickMode::Off
            | PickMode::ExactPoints
            | PickMode::Plane
            | PickMode::PlanesOrFaces
            | PickMode::Axis
            | PickMode::Rim
            | PickMode::Corners
            | PickMode::Center
            | PickMode::Snaps
            | PickMode::PartSnaps { .. }
            | PickMode::Measure
            | PickMode::Calibrate => None,
        }
    }

    const fn faces(self) -> bool {
        matches!(
            self,
            Self::Select | Self::Field(PickMode::Faces | PickMode::Profiles | PickMode::Parts)
        )
    }

    const fn edges(self) -> bool {
        matches!(
            self,
            Self::Select | Self::Field(PickMode::Edges | PickMode::CurvesAndEdges)
        )
    }

    /// Whether the box takes whole instances.
    const fn parts(self) -> bool {
        matches!(self, Self::Select | Self::Field(PickMode::Parts))
    }
}

/// What a box takes, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoxPicks {
    pub picks: Vec<SelectedPick>,
    pub parts: Vec<Uuid>,
    /// Points and curves of the edited sketch.
    pub sketch: Vec<SketchPick>,
    pub regions: Vec<(Uuid, RegionRef)>,
    pub curves: Vec<(Uuid, Uuid)>,
    /// Points of shown sketches, by sketch and point.
    pub points: Vec<(Uuid, Uuid)>,
}

impl BoxPicks {
    /// Whether the box takes the face or edge `name` and `fingerprint` describe.
    #[must_use]
    pub fn takes(&self, name: &TopoName, fingerprint: &Fingerprint) -> bool {
        self.picks
            .iter()
            .any(|p| &p.name == name && &p.fingerprint == fingerprint)
            || (name.tag == NameTag::Inserted && self.parts.contains(&name.step))
    }
}

/// A box being dragged from `from` to `to`, in window coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxDrag {
    pub from: iced::Point,
    pub to: iced::Point,
    pub mode: BoxMode,
    /// What a release selects now.
    pub picks: BoxPicks,
    scene: Scene,
}

impl BoxDrag {
    /// Starts a box at `from`, projecting what `mode` takes onto the view.
    #[must_use]
    pub fn new(
        from: iced::Point,
        mode: BoxMode,
        state: &ModelingViewportState,
        mesh: &RichMesh,
        sketches: &[VisibleSketch],
        active: Option<(&Sketch, &ResolvedFrame)>,
        bounds: iced::Rectangle,
    ) -> Self {
        let view = Projector::new(&state.view.camera, bounds);
        let clip = state.clip(mesh);
        let mut items = Vec::new();
        let grid =
            (mode.faces() || mode.edges() || mode.parts()).then(|| Grid::new(&view, mesh, clip));
        if let Some(grid) = &grid {
            model_items(
                &mut items,
                mode,
                state.picks_whole_threads(),
                &view,
                mesh,
                grid,
                clip,
            );
        }
        match (mode, active) {
            (BoxMode::Sketch, Some((sketch, frame))) => {
                sketch_items(
                    &mut items,
                    &view,
                    sketch,
                    frame,
                    &state.tools.sketch_files,
                    |pick| Some(Target::Sketch(pick)),
                );
            }
            (
                BoxMode::Field(
                    kind @ (PickMode::Curves
                    | PickMode::CurvesAndEdges
                    | PickMode::Points
                    | PickMode::Sections),
                ),
                _,
            ) => {
                for shown in sketches {
                    let step = shown.step_id;
                    sketch_items(
                        &mut items,
                        &view,
                        &shown.sketch,
                        &shown.frame,
                        &shown.files,
                        |pick| match (kind, pick) {
                            (
                                PickMode::Curves | PickMode::CurvesAndEdges,
                                SketchPick::Entity(id),
                            ) => Some(Target::Curve(step, id)),
                            (PickMode::Points, SketchPick::Point(id)) => {
                                Some(Target::Point(step, id))
                            }
                            (PickMode::Sections, SketchPick::Point(id))
                                if shown.takes_section(state, id) =>
                            {
                                Some(Target::Point(step, id))
                            }
                            _ => None,
                        },
                    );
                }
            }
            _ => {}
        }
        if matches!(
            mode,
            BoxMode::Field(PickMode::Regions | PickMode::Sections | PickMode::Profiles)
        ) {
            for shown in sketches {
                region_items(&mut items, &view, shown);
            }
        }
        let mut drag = Self {
            from,
            to: from,
            mode,
            picks: BoxPicks::default(),
            scene: Scene(Arc::new(SceneParts { grid, items })),
        };
        drag.move_to(from);
        drag
    }

    /// The box is dragged to the left, so it also takes what it crosses.
    #[must_use]
    pub fn crossing(&self) -> bool {
        self.to.x < self.from.x
    }

    #[must_use]
    pub fn rect(&self) -> iced::Rectangle {
        let (min, max) = (
            iced::Point::new(self.from.x.min(self.to.x), self.from.y.min(self.to.y)),
            iced::Point::new(self.from.x.max(self.to.x), self.from.y.max(self.to.y)),
        );
        iced::Rectangle::new(min, iced::Size::new(max.x - min.x, max.y - min.y))
    }

    /// Drags the box's corner to `to` and works out what it takes there.
    pub fn move_to(&mut self, to: iced::Point) {
        self.to = to;
        let rect = self.rect();
        let (min, max) = (
            Vec2::new(rect.x, rect.y),
            Vec2::new(rect.x + rect.width, rect.y + rect.height),
        );
        let inside = |p: Vec2| p.cmpge(min).all() && p.cmple(max).all();
        let crossing = self.crossing();
        let parts = &*self.scene.0;
        let crossed = match (&parts.grid, crossing) {
            (Some(grid), true) => grid.faces_in(min, max),
            _ => Vec::new(),
        };
        let center = (min + max) / 2.0;
        let mut picks = BoxPicks::default();
        for item in &parts.items {
            let shows = !item.shown.is_empty()
                || parts
                    .grid
                    .as_ref()
                    .is_some_and(|grid| item.faces.iter().any(|f| grid.seen[*f as usize]));
            let window = shows && item.span.is_some_and(|(lo, hi)| inside(lo) && inside(hi));
            let crossed = crossing
                && (item.shown.iter().any(|p| inside(*p))
                    || item
                        .faces
                        .iter()
                        .any(|f| crossed.get(*f as usize) == Some(&true))
                    || item.contains(center)
                    || item.touches(min, max));
            if !(window || crossed) {
                continue;
            }
            match &item.target {
                Target::Pick(pick) => picks.picks.push(pick.clone()),
                Target::Part(part) => picks.parts.push(*part),
                Target::Sketch(pick) => picks.sketch.push(*pick),
                Target::Region(sketch, region) => picks.regions.push((*sketch, region.clone())),
                Target::Curve(sketch, entity) => picks.curves.push((*sketch, *entity)),
                Target::Point(sketch, point) => picks.points.push((*sketch, *point)),
            }
        }
        self.picks = picks;
    }

    /// Selects what the box takes, adding to the selection when `add` and in a pick field.
    pub fn release(self, state: &mut ModelingViewportState, add: bool) {
        let picks = self.picks;
        let add = add || matches!(self.mode, BoxMode::Field(_));
        if self.mode == BoxMode::Sketch {
            if !add {
                state.tools.sketch_selection.clear();
            }
            for pick in picks.sketch {
                if !state.tools.sketch_selection.contains(&pick) {
                    state.tools.sketch_selection.push(pick);
                }
            }
            state.tools.sketch_boxed = true;
            return;
        }
        if !add {
            state.view.selected = Shared::default();
            state.view.selected_datums.clear();
            state.view.clear_parts();
            state.view.selected_sketch = None;
            state.view.picked_regions.clear();
            state.view.picked_curves.clear();
        }
        if !picks.picks.is_empty() {
            state.view.clear_parts();
        }
        for pick in picks.picks {
            let model = state.view.picks_model();
            if !state
                .view
                .selected
                .iter()
                .any(|p| state.pick_is(p, &pick.name, &pick.fingerprint, model))
            {
                state.view.select(pick, None);
            }
        }
        state.view.selected_inside.clear();
        for part in picks.parts {
            if !state.view.selected_parts.contains(&part) {
                state.view.selected_parts.push(part);
            }
        }
        for (sketch, region) in picks.regions {
            if !state
                .view
                .picked_regions
                .iter()
                .any(|(s, r)| *s == sketch && r.key == region.key)
            {
                state.view.picked_regions.push((sketch, region));
            }
        }
        for curve in picks.curves {
            if !state.view.picked_curves.contains(&curve) {
                state.view.picked_curves.push(curve);
            }
        }
        for (sketch, point) in picks.points {
            let pick = PointPick::Sketch { sketch, point };
            if !state.view.picked_points.contains(&pick) {
                state.view.picked_points.push(pick);
            }
        }
    }
}

/// What a box would select of one item.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Pick(SelectedPick),
    Part(Uuid),
    Sketch(SketchPick),
    Region(Uuid, RegionRef),
    Curve(Uuid, Uuid),
    Point(Uuid, Uuid),
}

/// One thing a box can take, projected onto the view.
#[derive(Debug, Clone)]
struct Item {
    target: Target,
    /// The screen box around every point of it the sections keep, `None` when one lies behind the camera.
    span: Option<(Vec2, Vec2)>,
    /// Its points the view shows, by which a crossing box takes it.
    shown: Vec<Vec2>,
    /// Its faces, whose shown cells a crossing box takes it by.
    faces: Vec<u32>,
    /// A sketch region's outer loop followed by its holes.
    loops: Vec<Vec<Vec2>>,
}

impl Item {
    /// A crossing box can lie entirely inside a region without touching its boundary.
    fn contains(&self, point: Vec2) -> bool {
        let Some((outer, holes)) = self.loops.split_first() else {
            return false;
        };
        let inside = |points: &[Vec2]| points.len() > 2 && polygon_contains(points, point);
        inside(outer) && !holes.iter().any(|hole| inside(hole))
    }

    /// Whether its boundary enters the box, also one too thin for a point of `shown`.
    fn touches(&self, min: Vec2, max: Vec2) -> bool {
        let mut segments = self.loops.iter().flat_map(|points| points.windows(2));
        segments.any(|ends| enters(ends[0], ends[1], min, max))
    }

    const fn new(target: Target) -> Self {
        Self {
            target,
            span: None,
            shown: Vec::new(),
            faces: Vec::new(),
            loops: Vec::new(),
        }
    }
}

/// Whether the line from `a` to `b` has a point in the box.
fn enters(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    let along = b - a;
    let (mut first, mut last) = (0.0_f32, 1.0_f32);
    for axis in 0..2 {
        if along[axis].abs() < f32::EPSILON {
            if a[axis] < min[axis] || a[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let ends = [min, max].map(|side| (side[axis] - a[axis]) / along[axis]);
        first = first.max(ends[0].min(ends[1]));
        last = last.min(ends[0].max(ends[1]));
    }
    first <= last
}

/// What a box can take, compared by identity so the state stays cheap to compare.
#[derive(Clone)]
struct Scene(Arc<SceneParts>);

struct SceneParts {
    grid: Option<Grid>,
    items: Vec<Item>,
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Scene({} items)", self.0.items.len())
    }
}

/// Projects world points onto the view.
struct Projector {
    view: glam::Mat4,
    view_proj: glam::Mat4,
    camera: Camera,
    bounds: iced::Rectangle,
    orthographic: bool,
}

impl Projector {
    fn new(camera: &Camera, bounds: iced::Rectangle) -> Self {
        Self {
            view: camera.view_matrix(),
            view_proj: camera.view_projection_matrix(),
            camera: camera.clone(),
            bounds,
            orthographic: camera.is_orthographic(),
        }
    }

    /// Window position and distance in front of the camera of `p`, `None` outside the depth range.
    fn project(&self, p: Vec3) -> Option<(Vec2, f32)> {
        let ndc = self.view_proj.project_point3(p);
        if !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        let at = Vec2::new(
            f32::midpoint(ndc.x, 1.0).mul_add(self.bounds.width, self.bounds.x),
            ((1.0 - ndc.y) / 2.0).mul_add(self.bounds.height, self.bounds.y),
        );
        Some((at, -self.view.transform_point3(p).z))
    }

    fn screen(&self, p: Vec3) -> Option<Vec2> {
        self.project(p).map(|(at, _)| at)
    }

    /// Where the camera sits, for telling which side of a triangle faces it.
    fn eye(&self) -> Vec3 {
        self.view.inverse().transform_point3(Vec3::ZERO)
    }
}

/// The face nearest the camera at each cell of the view, as the renderer shows it.
struct Grid {
    origin: Vec2,
    cols: usize,
    rows: usize,
    depth: Vec<f32>,
    face: Vec<u32>,
    /// Faces nearest the camera at one cell at least, by index into the mesh's faces.
    seen: Vec<bool>,
}

const NO_FACE: u32 = u32::MAX;

impl Grid {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the view is a few thousand pixels wide"
    )]
    fn new(view: &Projector, mesh: &RichMesh, clip: Clip) -> Self {
        let cols = (view.bounds.width / CELL_PX).ceil().max(1.0) as usize;
        let rows = (view.bounds.height / CELL_PX).ceil().max(1.0) as usize;
        let mut grid = Self {
            origin: Vec2::new(view.bounds.x, view.bounds.y),
            cols,
            rows,
            depth: vec![f32::INFINITY; cols * rows],
            face: vec![NO_FACE; cols * rows],
            seen: vec![false; mesh.faces.len()],
        };
        let cutting = !clip.planes().is_empty();
        let eye = view.eye();
        for (index, face) in mesh.faces.iter().enumerate() {
            for corners in face_triangles(mesh, face) {
                let [a, b, c] = corners;
                let toward = if view.orthographic {
                    view.camera.front()
                } else {
                    a - eye
                };
                // While a plane cuts, inner sides draw as its cap, which takes no picks.
                if cutting && (b - a).cross(c - a).dot(toward) > 0.0 {
                    continue;
                }
                let projected = corners.map(|p| view.project(p));
                let [Some(pa), Some(pb), Some(pc)] = projected else {
                    continue;
                };
                grid.fill(view, index as u32, [pa, pb, pc], corners, clip);
            }
        }
        for face in &grid.face {
            if *face != NO_FACE {
                grid.seen[*face as usize] = true;
            }
        }
        grid
    }

    /// Writes `face` into the cells whose centers the triangle covers where it lies nearest,
    /// at least into the cell under its middle.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "cell indices stay far below f32 precision"
    )]
    fn fill(
        &mut self,
        view: &Projector,
        face: u32,
        at: [(Vec2, f32); 3],
        world: [Vec3; 3],
        clip: Clip,
    ) {
        let [(a, da), (b, db), (c, dc)] = at;
        let edge = |u: Vec2, v: Vec2, p: Vec2| (v - u).perp_dot(p - u);
        let area = edge(a, b, c);
        let keeps_all = clip.planes().is_empty();
        let outward = (world[1] - world[0]).cross(world[2] - world[0]);
        let sample = |p: Vec2, grid: &mut Self| -> bool {
            let weights = if area.abs() < 1e-9 {
                [1.0 / 3.0; 3]
            } else {
                [
                    edge(b, c, p) / area,
                    edge(c, a, p) / area,
                    edge(a, b, p) / area,
                ]
            };
            if weights.iter().any(|w| *w < 0.0) {
                return false;
            }
            let [wa, wb, wc] = weights;
            let (depth, point) = if view.orthographic {
                (
                    wa.mul_add(da, wb.mul_add(db, wc * dc)),
                    world[0] * wa + world[1] * wb + world[2] * wc,
                )
            } else {
                let inverse = wa / da + wb / db + wc / dc;
                (
                    1.0 / inverse,
                    (world[0] * (wa / da) + world[1] * (wb / db) + world[2] * (wc / dc)) / inverse,
                )
            };
            if !keeps_all && !clip.keeps_face(point, outward) {
                return true;
            }
            let cell = ((p - grid.origin) / CELL_PX).floor();
            if cell.x < 0.0 || cell.y < 0.0 {
                return true;
            }
            let (col, row) = (cell.x as usize, cell.y as usize);
            if col < grid.cols && row < grid.rows {
                let i = row * grid.cols + col;
                if depth < grid.depth[i] {
                    grid.depth[i] = depth;
                    grid.face[i] = face;
                }
            }
            true
        };
        // Cell centers sit at half cells, so a row or column spans from its first center on.
        let first = |at: f32| (at / CELL_PX - 0.5).ceil().max(0.0);
        let last = |at: f32| (at / CELL_PX - 0.5).floor();
        let (top, bottom) = (
            first(a.y.min(b.y).min(c.y) - self.origin.y),
            last(a.y.max(b.y).max(c.y) - self.origin.y),
        );
        let mut covered = false;
        if bottom >= top {
            for row in top as usize..=(bottom as usize).min(self.rows - 1) {
                let center_y = (row as f32 + 0.5).mul_add(CELL_PX, self.origin.y);
                let Some((left, right)) = row_span([a, b, c], center_y) else {
                    continue;
                };
                let (left, right) = (first(left - self.origin.x), last(right - self.origin.x));
                if right < left {
                    continue;
                }
                for col in left as usize..=(right as usize).min(self.cols - 1) {
                    let x = (col as f32 + 0.5).mul_add(CELL_PX, self.origin.x);
                    covered |= sample(Vec2::new(x, center_y), self);
                }
            }
        }
        if !covered {
            sample((a + b + c) / 3.0, self);
        }
    }

    /// Whether a point at `depth` and `at` shows: its cell holds no face, a face `on` takes, or
    /// one no nearer than it.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell indices stay far below f32 precision"
    )]
    fn shows(&self, at: Vec2, depth: f32, slack: f32, on: impl Fn(u32) -> bool) -> bool {
        let cell = ((at - self.origin) / CELL_PX).floor();
        if cell.x < 0.0 || cell.y < 0.0 {
            return true;
        }
        let (col, row) = (cell.x as usize, cell.y as usize);
        if col >= self.cols || row >= self.rows {
            return true;
        }
        let i = row * self.cols + col;
        self.face[i] == NO_FACE || on(self.face[i]) || self.depth[i] >= depth - slack
    }

    /// Per face of the mesh, whether it lies nearest the camera in some cell between `min` and `max`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell indices stay far below f32 precision"
    )]
    fn faces_in(&self, min: Vec2, max: Vec2) -> Vec<bool> {
        let lo = ((min - self.origin) / CELL_PX).floor().max(Vec2::ZERO);
        let hi = ((max - self.origin) / CELL_PX).floor();
        let mut faces = vec![false; self.seen.len()];
        if hi.x < 0.0 || hi.y < 0.0 {
            return faces;
        }
        let (c0, r0) = (lo.x as usize, lo.y as usize);
        let (c1, r1) = (
            (hi.x as usize).min(self.cols - 1),
            (hi.y as usize).min(self.rows - 1),
        );
        for row in r0..=r1 {
            let cells = self
                .face
                .get(row * self.cols + c0..=row * self.cols + c1.max(c0));
            for face in cells.into_iter().flatten() {
                if *face != NO_FACE {
                    faces[*face as usize] = true;
                }
            }
        }
        faces
    }
}

/// Faces and edges, or for an assembly whole parts, that `mode` takes.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a mesh holds far fewer faces than u32 counts"
)]
fn model_items(
    items: &mut Vec<Item>,
    mode: BoxMode,
    whole_threads: bool,
    view: &Projector,
    mesh: &RichMesh,
    grid: &Grid,
    clip: Clip,
) {
    let mut parts: Vec<Item> = Vec::new();
    // The item of each thread, by the face that stands for it.
    let mut threads: HashMap<usize, usize> = HashMap::new();
    for (index, face) in mesh.faces.iter().enumerate() {
        let placed = face.name.tag == NameTag::Inserted;
        let item = if placed && mode.parts() {
            let part = face.name.step;
            if let Some(at) = parts
                .iter()
                .position(|p| matches!(p.target, Target::Part(id) if id == part))
            {
                &mut parts[at]
            } else {
                parts.push(Item::new(Target::Part(part)));
                parts.last_mut().expect("pushed above")
            }
        } else if !placed
            && mode.faces()
            && mode != BoxMode::Field(PickMode::Parts)
            && (mode != BoxMode::Field(PickMode::Profiles) || face.planar)
        {
            // Every face of a thread belongs to the item of the face that stands for it.
            let thread = face.thread.filter(|_| whole_threads);
            let at = thread.and_then(|of| threads.get(&of.stands).copied());
            let at = at.unwrap_or_else(|| {
                let whole = thread.map_or(face, |of| &mesh.faces[of.stands]);
                items.push(Item::new(Target::Pick(SelectedPick {
                    thread: thread.map(|of| of.step),
                    ..face_pick(whole)
                })));
                items.len() - 1
            });
            if let Some(of) = thread {
                threads.insert(of.stands, at);
            }
            &mut items[at]
        } else {
            continue;
        };
        let points: Vec<Vec3> = face_triangles(mesh, face)
            .filter(|[a, b, c]| clip.reaches([*a, *b, *c], (b - a).cross(c - a)))
            .flat_map(|triangle| kept(triangle, clip))
            .collect();
        if points.is_empty() {
            continue;
        }
        let span = span_of(view, points.into_iter());
        item.span = match (item.faces.is_empty(), item.span, span) {
            (true, _, span) => span,
            (false, Some((lo, hi)), Some((l, h))) => Some((lo.min(l), hi.max(h))),
            _ => None,
        };
        item.faces.push(index as u32);
    }
    items.extend(parts);
    if !mode.edges() {
        return;
    }
    for edge in mesh
        .edges
        .iter()
        .filter(|e| e.name.tag != NameTag::Inserted)
        .filter(|e| e.thread.is_none() || !whole_threads)
    {
        let mut pieces = edge.polyline.array_windows::<2>();
        if pieces.clone().all(|ends| clip.touches(*ends))
            && pieces.next().is_some_and(|ends| {
                let beside = triangles_beside(mesh, edge, ends[0].midpoint(ends[1]));
                cut_away(&beside, *ends, &clip)
            })
        {
            continue;
        }
        let mut item = Item::new(Target::Pick(edge_pick(edge)));
        item.span = span_of(
            view,
            edge.polyline
                .windows(2)
                .filter_map(|pair| clipped([pair[0], pair[1]], clip.planes().iter()))
                .flatten(),
        );
        let bounds_face = |face: u32| {
            mesh.faces
                .get(face as usize)
                .is_some_and(|f| f.edges.contains(&edge.name))
        };
        for (p, at, depth) in inner(samples(view, &edge.polyline).collect()) {
            let slack = MESH_SLACK
                .max(depth * 1e-3)
                .max(2.0 * CELL_PX * view.camera.world_per_pixel_at(p, view.bounds.height));
            if clip.keeps(p) && grid.shows(at, depth, slack, bounds_face) {
                item.shown.push(at);
            }
        }
        items.push(item);
    }
}

/// The points and curves of `sketch` that `target` names, the origin and axes left out.
fn sketch_items(
    items: &mut Vec<Item>,
    view: &Projector,
    sketch: &Sketch,
    frame: &ResolvedFrame,
    files: &HeldFiles,
    target: impl Fn(SketchPick) -> Option<Target>,
) {
    for (id, point) in sketch.drawn_points().filter(|(id, _)| *id != ORIGIN) {
        let Some(target) = target(SketchPick::Point(*id)) else {
            continue;
        };
        let mut item = Item::new(target);
        if let Some(at) = view.screen(lift(frame, point.pos)) {
            item.span = Some((at, at));
            item.shown.push(at);
        }
        items.push(item);
    }
    for (id, _) in sketch
        .entities
        .iter()
        .filter(|(id, _)| ![X_AXIS, Y_AXIS].contains(id))
    {
        let strokes = entity_strokes(sketch, *id, &[], &[], files);
        let Some(target) = target(SketchPick::Entity(*id)).filter(|_| !strokes.is_empty()) else {
            continue;
        };
        let world: Vec<Vec<Vec3>> = strokes
            .into_iter()
            .map(|stroke| stroke.into_iter().map(|p| lift(frame, p)).collect())
            .collect();
        let mut item = Item::new(target);
        item.span = span_of(view, world.iter().flatten().copied());
        item.shown = world
            .iter()
            .flat_map(|stroke| samples(view, stroke).map(|(_, at, _)| at))
            .collect();
        items.push(item);
    }
}

/// The regions of a shown sketch, including their holes, and its texts, each as one.
fn region_items(items: &mut Vec<Item>, view: &Projector, shown: &VisibleSketch) {
    for text in &shown.profile.texts {
        let Some(first) = text.letters.regions.first() else {
            continue;
        };
        let pick = shown.profile.pick(first, first.probe);
        let mut item = Item::new(Target::Region(shown.step_id, pick));
        let letters: Vec<Vec<Vec3>> = text
            .letters
            .regions
            .iter()
            .map(|letter| {
                outline(&text.letters, &letter.outer)
                    .into_iter()
                    .map(|p| lift(&shown.frame, p))
                    .collect()
            })
            .collect();
        item.span = span_of(view, letters.iter().flatten().copied());
        item.shown = letters
            .iter()
            .flat_map(|letter| samples(view, letter).map(|(_, at, _)| at))
            .collect();
        items.push(item);
    }
    for region in &shown.profile.regions {
        let mut item = Item::new(Target::Region(
            shown.step_id,
            shown.profile.pick(region, region.probe),
        ));
        for boundary in std::iter::once(&region.outer).chain(&region.holes) {
            let world: Vec<Vec3> = outline(&shown.profile, boundary)
                .into_iter()
                .map(|p| lift(&shown.frame, p))
                .collect();
            if item.loops.is_empty() {
                item.span = span_of(view, world.iter().copied());
            }
            item.shown
                .extend(samples(view, &world).map(|(_, at, _)| at));
            item.loops
                .push(world.iter().filter_map(|p| view.screen(*p)).collect());
        }
        items.push(item);
    }
}

/// Points along a loop of a profile, in order.
#[allow(clippy::cast_precision_loss, reason = "arcs take a few dozen points")]
fn outline(
    profile: &Profile,
    outer: &modeling_module::profile::ProfileLoop,
) -> Vec<modeling_module::operation::sketch::Point2D> {
    use modeling_module::operation::sketch::Point2D;
    let mut points = Vec::new();
    for (key, forward) in &outer.fragments {
        let Some(fragment) = profile.fragments.iter().find(|f| &f.key == key) else {
            continue;
        };
        let mut piece = match fragment.curve {
            FragmentCurve::Spline { ref pieces } => {
                modeling_module::free_curve::sampled(pieces, 64)
            }
            FragmentCurve::Ellipse(ref part) => part.points(64),
            FragmentCurve::Line { from, to } => vec![from, to],
            FragmentCurve::Arc {
                center,
                radius,
                start,
                end,
            } => {
                const STEPS: usize = 32;
                (0..=STEPS)
                    .map(|k| {
                        let angle = (end - start).mul_add(k as f64 / STEPS as f64, start);
                        Point2D::new(
                            radius.mul_add(angle.cos(), center.x),
                            radius.mul_add(angle.sin(), center.y),
                        )
                    })
                    .collect()
            }
        };
        if !forward {
            piece.reverse();
        }
        points.extend(piece);
    }
    points
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn lift(frame: &ResolvedFrame, p: modeling_module::operation::sketch::Point2D) -> Vec3 {
    let at = frame.lift(p);
    Vec3::new(at.x() as f32, at.y() as f32, at.z() as f32)
}

/// The corners of the part of `triangle` that every plane of `clip` keeps.
fn kept(triangle: [Vec3; 3], clip: Clip) -> Vec<Vec3> {
    let mut polygon = triangle.to_vec();
    for plane in clip.planes() {
        let side = |p: Vec3| plane.side(p);
        let mut next = Vec::with_capacity(polygon.len() + 1);
        for (i, &p) in polygon.iter().enumerate() {
            let q = polygon[(i + 1) % polygon.len()];
            let (dp, dq) = (side(p), side(q));
            if dp <= 0.0 {
                next.push(p);
            }
            if (dp <= 0.0) != (dq <= 0.0) {
                next.push(p.lerp(q, dp / (dp - dq)));
            }
        }
        polygon = next;
    }
    polygon
}

/// The screen box around `points`, `None` when one lies outside the depth range.
fn span_of(view: &Projector, points: impl Iterator<Item = Vec3>) -> Option<(Vec2, Vec2)> {
    let mut span: Option<(Vec2, Vec2)> = None;
    for p in points {
        let at = view.screen(p)?;
        span = Some(span.map_or((at, at), |(lo, hi)| (lo.min(at), hi.max(at))));
    }
    span
}

/// Points along `polyline` at most [`SAMPLE_PX`] apart on screen, with where they show and how deep.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a segment takes a few hundred samples at most"
)]
fn samples<'a>(
    view: &'a Projector,
    polyline: &'a [Vec3],
) -> impl Iterator<Item = (Vec3, Vec2, f32)> + 'a {
    polyline.windows(2).enumerate().flat_map(move |(i, pair)| {
        let (a, b) = (pair[0], pair[1]);
        let length = match (view.screen(a), view.screen(b)) {
            (Some(pa), Some(pb)) => pa.distance(pb),
            _ => 0.0,
        };
        let steps = (length / SAMPLE_PX).ceil().clamp(1.0, 4096.0) as usize;
        // Each segment leaves its end to the next one, the last one keeps it.
        let last = if i + 2 == polyline.len() {
            steps
        } else {
            steps - 1
        };
        (0..=last).filter_map(move |k| {
            let p = a.lerp(b, k as f32 / steps as f32);
            view.project(p).map(|(at, depth)| (p, at, depth))
        })
    })
}

/// The samples farther than [`END_PX`] along the line from both its ends, or its middle one
/// when it is shorter, since a hidden edge meets the outline at its ends.
fn inner(all: Vec<(Vec3, Vec2, f32)>) -> Vec<(Vec3, Vec2, f32)> {
    let mut along = Vec::with_capacity(all.len());
    let mut length = 0.0;
    for (i, (_, at, _)) in all.iter().enumerate() {
        if i > 0 {
            length += all[i - 1].1.distance(*at);
        }
        along.push(length);
    }
    if length <= 2.0 * END_PX {
        return all.get(all.len() / 2).copied().into_iter().collect();
    }
    all.into_iter()
        .zip(along)
        .filter(|(_, d)| *d > END_PX && *d < length - END_PX)
        .map(|(sample, _)| sample)
        .collect()
}

/// Where the triangle `corners` meets the row at `y`, from left to right.
fn row_span(corners: [Vec2; 3], y: f32) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    for (p, q) in [
        (corners[0], corners[1]),
        (corners[1], corners[2]),
        (corners[2], corners[0]),
    ] {
        if (p.y - y) * (q.y - y) > 0.0 {
            continue;
        }
        let xs = if (q.y - p.y).abs() < f32::EPSILON {
            (p.x.min(q.x), p.x.max(q.x))
        } else {
            let x = ((y - p.y) / (q.y - p.y)).mul_add(q.x - p.x, p.x);
            (x, x)
        };
        span = Some(span.map_or(xs, |(l, r)| (l.min(xs.0), r.max(xs.1))));
    }
    span
}

/// Whether `p` lies inside the polygon `outline`, by the even-odd rule.
fn polygon_contains(outline: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    let mut previous = outline[outline.len() - 1];
    for &at in outline {
        if (at.y > p.y) != (previous.y > p.y)
            && p.x < (previous.x - at.x) * (p.y - at.y) / (previous.y - at.y) + at.x
        {
            inside = !inside;
        }
        previous = at;
    }
    inside
}
