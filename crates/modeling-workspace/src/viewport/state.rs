use super::camera::Camera;
use super::plane_pick::PlaneCandidate;
use super::sketch_mode::{SketchPick, ToolState};
use modeling_module::operation::sketch::{Point2D, SketchChange, SketchConstraint};
use modeling_module::persistent_data::{StepError, StepProblem};
use modeling_module::profile::RegionRef;
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::{CurveFragmentKey, Fingerprint, SubshapeKind, TopoName};
use std::collections::BTreeSet;
use uuid::Uuid;

/// One selected pickable: the semantic name plus the picked fragment's
/// fingerprint, enough to build a `TopoRef` later without re-querying the mesh.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SelectedPick {
    pub name: TopoName,
    pub kind: SubshapeKind,
    pub fingerprint: Fingerprint,
    /// For faces: whether the surface is planar (sketchable).
    pub planar: bool,
}

/// Interactive state of the modeling viewport plugin.
#[derive(Default, Clone, Debug, PartialEq)]
// Input state is naturally a set of independent flags.
#[allow(clippy::struct_excessive_bools)]
pub struct ModelingViewportState {
    pub l_button_pressed: bool,
    pub r_button_pressed: bool,
    pub cursor_position: iced::Point,
    pub camera: Camera,
    pub hovered: Option<TopoName>,
    pub selected: BTreeSet<SelectedPick>,
    /// True while the left button moved between press and release
    /// (drag = camera, click = pick).
    pub dragging: bool,
    /// Cursor position at the last left press, for the click-drag threshold.
    pub press_position: Option<iced::Point>,
    /// Keyboard modifiers, tracked for modifier-drag camera gestures.
    pub modifiers: iced::keyboard::Modifiers,
    /// Sketch transactions produced by viewport gestures, drained by the app.
    /// Each change is stamped with the sketch step it was produced for, so a
    /// sketch switch between gesture and drain cannot misapply changes.
    pub pending_changes: Vec<(Uuid, SketchChange)>,
    /// Preview point positions while dragging, consumed by the overlay.
    pub drag_preview: Vec<(Uuid, Point2D)>,
    /// Preview circle radii while dragging, keyed by entity.
    pub drag_radii: Vec<(Uuid, f64)>,
    /// Sketch that was active on the previous update, drives camera flips.
    pub last_active_sketch: Option<Uuid>,
    /// Resolved frame the camera was last aligned to, to realign when the
    /// active sketch's plane changes.
    pub last_sketch_frame: Option<modeling_module::operation::sketch::ResolvedFrame>,
    /// In-progress drawing-tool clicks and rubber-band preview.
    pub tool_state: ToolState,
    /// Tool active on the previous update, a switch clears `tool_state`.
    pub last_tool: SketchTool,
    /// Selected sketch points and entities (Select tool).
    pub sketch_selection: Vec<SketchPick>,
    /// Picks of the armed constraint, in pick order.
    pub constraint_picks: Vec<SketchPick>,
    /// Constraints completed by picking, drained by the application.
    pub pending_constraints: Vec<SketchConstraint>,
    /// A pick was rejected by the armed constraint, drained by the application.
    pub pick_rejected: bool,
    /// A dimension whose value is being typed, with where its value sits.
    pub dimension_preview: Option<(SketchConstraint, Option<Point2D>)>,
    /// A Dimension placed by clicking empty canvas, drained by the application.
    pub dimension_placed: Option<(Vec<SketchConstraint>, Point2D)>,
    /// Cursor on the sketch plane, snapped like a drawing click.
    pub sketch_cursor: Option<Point2D>,
    /// Sketch elements drawn as hovered, those of the hovered constraint glyph.
    pub highlighted: Vec<SketchPick>,
    /// Clicks in the sketch, so the application can drop a glyph selection on the next one.
    pub sketch_clicks: u32,
    /// Sketch element under the cursor (Select tool).
    pub sketch_hover: Option<SketchPick>,
    /// Point grabbed by the Select tool while the button is down.
    pub drag_point: Option<Uuid>,
    /// True while a shape tool drags out its shape (press = first click,
    /// release = second) instead of panning the camera.
    pub tool_drag: bool,
    /// The drawing tool completed its shape, drained by the application to
    /// return to selection.
    pub tool_done: bool,
    /// Step whose faces tint as a preview, with `true` for subtractive
    /// (red) instead of additive (green). Set by the application while a
    /// step's parameter panel is open.
    pub preview: Option<(Uuid, bool)>,
    /// What clicks pick right now (feature parameter panels set this).
    pub pick_mode: PickMode,
    /// Picked regions of visible sketches, with their sketch step.
    pub picked_regions: Vec<(Uuid, RegionRef)>,
    /// Sketch and boundary of the region under the cursor.
    pub hovered_region: Option<(Uuid, Vec<CurveFragmentKey>)>,
    /// Picked curves of visible sketches, as sketch step and entity.
    pub picked_curves: Vec<(Uuid, Uuid)>,
    pub hovered_curve: Option<(Uuid, Uuid)>,
    pub picked_points: Vec<PointPick>,
    /// Walk errors of the last build, mirrored for the application.
    pub step_errors: Vec<StepError>,
    /// The same failures with repairability context.
    pub step_problems: Vec<StepProblem>,
    /// World box around the model and visible sketches, `None` when empty.
    pub scene_bounds: SceneBounds,
    /// Whether the model had a body on the previous update, so the first
    /// body to appear gets framed.
    pub had_body: bool,
    /// Plane or planar face under the cursor while choosing a sketch plane.
    pub plane_hover: Option<PlaneCandidate>,
    /// Plane clicked while choosing a sketch plane, drained by the application.
    pub plane_picked: Option<PlaneCandidate>,
    /// Part of the view not covered by floating panels, in fractions of
    /// its size, `None` until the application reports it.
    pub free_frame: Option<iced::Rectangle>,
}

/// Minimum and maximum corner of a world-space box.
pub type SceneBounds = Option<(glam::Vec3, glam::Vec3)>;

impl ModelingViewportState {
    /// Frames the whole scene. An empty scene keeps the view.
    pub fn fit_all(&mut self) {
        if let Some((min, max)) = self.scene_bounds {
            let frame = self.free_frame.unwrap_or(iced::Rectangle {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            });
            self.camera.fit(min, max, frame);
        }
    }

    /// Returns to the default view direction and frames the scene.
    pub fn fit_default_view(&mut self) {
        self.camera.default_perspective();
        self.fit_all();
    }
}

/// What the viewport picks on click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickMode {
    /// Faces, edges, and regions of visible sketches.
    #[default]
    Normal,
    /// Nothing is pickable.
    Off,
    /// Only edges are pickable, face hits are ignored.
    Edges,
    Faces,
    /// Regions of visible sketches.
    Regions,
    /// Curves of visible sketches.
    Curves,
    /// Points of visible sketches, or points on planar faces.
    Points,
    /// Origin planes, datum planes, and planar faces are pickable as a sketch plane.
    Plane,
}

/// A picked point: a sketch point, or a spot on a planar model face.
#[derive(Debug, Clone, PartialEq)]
pub enum PointPick {
    Sketch { sketch: Uuid, point: Uuid },
    Face { face: SelectedPick, at: [f64; 3] },
}
