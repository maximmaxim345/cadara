use super::camera::{Camera, FIT_FILL};
use super::curve_drag::CurveDrag;
use super::inference::{ModelSnaps, ENTITY_SNAP_PX, POINT_SNAP_PX};
use super::navigation::{view_cube::CubeRegion, ViewAnimation};
use super::outbox::ViewRequest;
use super::plane_pick::PlaneCandidate;
use super::point_drag::PointDrag;
use super::shared::Shared;
use super::sketch_mode::{closest_on_entity, Cursor, SketchPick, ToolState};
use assembly_module::joint::Snap;
use indexmap::IndexSet;
use model_mesh::mesh_cache::SharedModel;
use model_mesh::snap::{SnapKind, SnapPoint};
use modeling_module::operation::move_body::AlignPick;
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::persistent_user_data::SavedView;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::SketchTool;
use modeling_module::snap::{frame_at, FaceNormal, SnapGeometry};
use modeling_module::topo::name::{
    CurveFragmentKey, Fingerprint, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use nalgebra::Isometry3;
use occara::shape::Shape;
use std::collections::BTreeSet;
use uuid::Uuid;

/// The selected faces and edges in the order they were picked, which the tools they seed keep.
pub type Picks = IndexSet<SelectedPick>;

/// One selected pickable: the semantic name plus the picked fragment's
/// fingerprint, enough to build a `TopoRef` later without re-querying the mesh.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelectedPick {
    pub name: TopoName,
    pub kind: SubshapeKind,
    pub fingerprint: Fingerprint,
    /// For faces: whether the surface is planar (sketchable).
    pub planar: bool,
    /// Names of the faces around it, see [`TopoRef::adjacency`].
    pub adjacency: Vec<TopoName>,
    /// The Thread step, for the face that stands for a whole thread.
    pub thread: Option<Uuid>,
}

impl SelectedPick {
    #[must_use]
    pub fn reference(&self) -> TopoRef {
        TopoRef {
            name: self.name.clone(),
            selector: RefSelector::Single,
            fingerprint: self.fingerprint,
            adjacency: self.adjacency.clone(),
        }
    }

    /// The step that made this, for a thread the one that cut it.
    #[must_use]
    pub fn made_by(&self) -> Uuid {
        self.thread.unwrap_or(self.name.step)
    }

    /// Whether [`Self::reference`] is the pick `reference` stores.
    #[must_use]
    pub fn stores(&self, reference: &TopoRef) -> bool {
        self.name == reference.name && self.fingerprint == reference.fingerprint
    }

    /// Whether this pick stands for the subshape `name` and `fingerprint`
    /// describe in `model`: of the subshapes sharing its name there, the one
    /// nearest its fingerprint. A name stored before twins had names of their
    /// own stands for the nearest of them, a name numbered by rounding noise
    /// for the one subshape numbered alike that matches its fingerprint, and a
    /// name that went to another piece of a cut subshape for the piece picked.
    #[must_use]
    pub fn stands_for(
        &self,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        let current = model.and_then(|m| m.0.names.beside(&self.name).current_name(&self.name));
        let same = self.name == *name || current.as_ref() == Some(name);
        if same && self.fingerprint == *fingerprint {
            return true;
        }
        let names = || Some(model?.0.names.beside(&self.name));
        if self.name.holds_order_index() && (same || name.alike_but_order(&self.name)) {
            if let Some(found) =
                names().and_then(|names| names.matching_alike(&self.name, &self.fingerprint))
            {
                return found.fingerprint == *fingerprint;
            }
        }
        if name.alike_but_pieces(&self.name) {
            let beside = model.and_then(|m| m.0.names.found_beside_name(&self.reference()));
            if let Some(found) = beside {
                return NameRegistry::fingerprint(found) == *fingerprint;
            }
        }
        if !same && !name.untwins_to(&self.name) {
            return false;
        }
        let Some(names) = names() else {
            return same;
        };
        names
            .resolve_or_twins(&self.name)
            .iter()
            .min_by(|a, b| {
                let to_pick = |f: &Fingerprint| f.distance(&self.fingerprint);
                to_pick(&a.fingerprint).total_cmp(&to_pick(&b.fingerprint))
            })
            .is_none_or(|nearest| nearest.fingerprint == *fingerprint)
    }
}

/// The model geometry projected into the active sketch for snapping, for the
/// model and sketch it was projected for, compared by identity.
#[derive(Debug, Clone)]
pub struct Projectable(std::sync::Arc<ProjectableParts>);

/// The model, the sketch, its projections, them resolved and a bounding circle around each.
type ProjectableParts = (SharedModel, Uuid, ModelSnaps, Sketch, Vec<(Point2D, f64)>);

impl PartialEq for Projectable {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Projectable {
    /// Projects the vertices and edges of `model` into the sketch `sketch`.
    #[must_use]
    pub fn new(model: SharedModel, sketch: Uuid) -> Self {
        let all = ModelSnaps(model.0.projectable(sketch));
        let resolved = all.onto(&Sketch::default());
        // A circle around each projection, so `near` skips the far ones cheaply.
        let bounds = all
            .0
            .iter()
            .map(|p| {
                let first = p
                    .points
                    .first()
                    .map_or(Point2D::new(0.0, 0.0), |(_, at)| *at);
                let spread = p
                    .points
                    .iter()
                    .map(|(_, at)| at.distance(first))
                    .fold(0.0, f64::max);
                let radius = p
                    .curve
                    .as_ref()
                    .and_then(SketchEntity::saved_radius)
                    .unwrap_or(0.0);
                (first, spread + radius)
            })
            .collect();
        Self(std::sync::Arc::new((model, sketch, all, resolved, bounds)))
    }

    #[must_use]
    pub fn is_for(&self, model: &SharedModel, sketch: Uuid) -> bool {
        self.0 .0 == *model && self.0 .1 == sketch
    }

    /// The projections within twice the snap zones of `cursor`, so the zones a drag holds snaps in stay covered.
    #[must_use]
    pub fn near(&self, cursor: Cursor) -> ModelSnaps {
        let (_, _, all, resolved, bounds) = &*self.0;
        let reach = |px: f64| 2.0 * px / cursor.px_per_world.max(1e-9);
        let widest = reach(POINT_SNAP_PX.max(ENTITY_SNAP_PX));
        ModelSnaps(
            all.0
                .iter()
                .zip(bounds)
                .filter(|(_, (at, radius))| at.distance(cursor.pos) - radius <= widest)
                .map(|(p, _)| p)
                .filter(|p| {
                    p.curve.as_ref().map_or_else(
                        || {
                            p.points
                                .iter()
                                .any(|(_, at)| at.distance(cursor.pos) <= reach(POINT_SNAP_PX))
                        },
                        |curve| {
                            closest_on_entity(resolved, curve, cursor.pos)
                                .is_some_and(|on| on.distance(cursor.pos) <= reach(ENTITY_SNAP_PX))
                        },
                    )
                })
                .cloned()
                .collect(),
        )
    }
}

/// The window position the debug driver last moved to in sketch coordinates, with the exact sketch
/// point it stands for while the camera and the sketch it was aimed through stay.
#[cfg(debug_driver)]
#[derive(Clone, Debug, PartialEq)]
pub struct DriverSketchPoint {
    pub at: iced::Point,
    pub point: Point2D,
    pub camera: Camera,
    pub sketch: Uuid,
}

/// Interactive state of the modeling viewport plugin.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct ModelingViewportState {
    /// What the view shows: the camera, the drawn model, the selection, the hover and the pointer.
    pub view: Shared<ViewState>,
    /// What the active tool, its handles and its previews need.
    pub tools: Shared<Tools>,
    /// What the application tells the view, set by the application and read by the view.
    pub inbox: Shared<Inbox>,
    /// What the view asks of the application until it takes it, and what the last build reported.
    pub outbox: super::outbox::Outbox,
}

/// A mesh compared by identity, so states holding it stay cheap to compare. It keeps no mesh
/// alive, so a tab off screen lets its scene go.
#[derive(Debug, Clone)]
pub struct DrawnMesh(std::sync::Weak<model_mesh::rich_mesh::RichMesh>);

impl DrawnMesh {
    #[must_use]
    pub fn new(mesh: &std::sync::Arc<model_mesh::rich_mesh::RichMesh>) -> Self {
        Self(std::sync::Arc::downgrade(mesh))
    }

    /// The mesh, `None` once nothing draws it any more.
    #[must_use]
    pub fn get(&self) -> Option<std::sync::Arc<model_mesh::rich_mesh::RichMesh>> {
        self.0.upgrade()
    }
}

impl PartialEq for DrawnMesh {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

/// What the view shows: the camera, the drawn model, the selection, the hover and the pointer.
#[derive(Default, Clone, Debug, PartialEq)]
// Input state is naturally a set of independent flags.
#[allow(clippy::struct_excessive_bools)]
pub struct ViewState {
    /// How this tab shows solids for this session.
    pub appearance: super::appearance::Appearance,
    /// Turns the raw pointer input of the view into gestures.
    pub recognizer: super::gesture::Recognizer,
    pub cursor_position: iced::Point,
    /// The pointer last moved over the view where no panel, menu or dialog covers it.
    pub pointer_free: bool,
    pub camera: Camera,
    /// The camera the hover was last computed with, `None` once the hover was cleared.
    pub hover_camera: Option<Camera>,
    /// The last move was skipped since the pointer had already moved on, so the hover is an
    /// earlier one's.
    pub hover_behind: bool,
    /// The sketch regions the hover was last computed with.
    pub hover_regions: super::sketch_regions::ShownRegions,
    pub hovered: Option<TopoName>,
    /// The piece under the pointer, which alone of the pieces of `hovered` draws hovered.
    pub hovered_piece: Option<(TopoName, Fingerprint)>,
    /// The faces of the body the hovered pick list entry stands for, whose edges draw hovered.
    pub hovered_body_faces: BTreeSet<TopoName>,
    pub selected: Shared<Picks>,
    /// Datum steps picked in plain selection or Measure, in the order they were picked.
    pub selected_datums: Vec<Uuid>,
    /// The instances selected as whole parts, in the order they were selected.
    pub selected_parts: Vec<Uuid>,
    /// The parts and assemblies selected as a whole inside placed assemblies, each as the
    /// instances from the shown assembly down to it, at least two.
    pub selected_inside: Vec<Vec<Uuid>>,
    /// The instances down to the part the hovered pick list entry stands for, whose edges draw
    /// hovered.
    pub hovered_inside: Option<Vec<Uuid>>,
    /// The bodies of the part Measure picked as a whole, in the order they were picked.
    pub picked_bodies: Vec<modeling_module::body::BodyId>,
    /// The sketch selected as a whole from its Design tree row, set by the application.
    pub selected_sketch: Option<Uuid>,
    /// True while the left button moved between press and release
    /// (drag = camera, click = pick).
    pub dragging: bool,
    /// Cursor position at the last left press, for the click-drag threshold.
    pub press_position: Option<iced::Point>,
    /// Keyboard modifiers, tracked for modifier-drag camera gestures.
    pub modifiers: iced::keyboard::Modifiers,
    /// Sketch that was active on the previous update, drives camera flips.
    pub last_active_sketch: Option<Uuid>,
    /// Resolved frame the camera was last aligned to, to realign when the
    /// active sketch's plane changes.
    pub last_sketch_frame: Option<modeling_module::operation::sketch::ResolvedFrame>,
    /// Picked regions of visible sketches, with their sketch step.
    pub picked_regions: Vec<(Uuid, RegionRef)>,
    /// Sketch and boundary of the region under the cursor.
    pub hovered_region: Option<(Uuid, Vec<CurveFragmentKey>)>,
    /// Picked curves of visible sketches, as sketch step and entity.
    pub picked_curves: Vec<(Uuid, Uuid)>,
    pub hovered_curve: Option<(Uuid, Uuid)>,
    pub picked_points: Vec<PointPick>,
    pub picked_snaps: Vec<SnapPick>,
    /// Snap point of the face or edge under the cursor, and whether the
    /// cursor is close enough to fill its marker.
    pub hovered_snap: Option<(SnapPoint, bool)>,
    /// The snap of `hovered_snap` as a click picks it, with the face it is picked from.
    pub hovered_snap_pick: Option<SnapPick>,
    /// Every snap the face under the cursor offers, shown as hollow markers.
    pub snap_candidates: Vec<glam::Vec3>,
    /// Point under the cursor while a field picks exact points.
    pub point_hover: Option<super::point_pick::PointCandidate>,
    /// Profiles of the sketches shown in the 3D view, each kept until the one of its changed sketch is found.
    pub sketch_profiles: Shared<Vec<super::sketch_picks::ShownProfile>>,
    /// The last build, for queries on its exact geometry.
    pub model: Option<SharedModel>,
    /// The model before a previewed draft whose edges are drawn and picked instead of `model`'s.
    pub before_draft: Option<SharedModel>,
    /// The mesh the view draws, made from `model`.
    pub mesh: Option<DrawnMesh>,
    /// World box around the model and visible sketches, `None` when empty.
    pub scene_bounds: SceneBounds,
    /// Whether the model had a body on the previous update, so the first
    /// body to appear gets framed.
    pub had_body: bool,
    /// The view drew the model it opened with, so a scene without a body frames no more.
    pub opened: bool,
    /// Plane or planar face under the cursor while choosing a sketch plane, the datum a click picks in plain selection and Measure.
    pub plane_hover: Option<PlaneCandidate>,
    /// Datum steps the user hid, which never pick.
    pub hidden_datums: Vec<Uuid>,
    /// Axis candidate under the cursor while an axis field picks.
    pub axis_hover: Option<super::axis_pick::AxisCandidate>,
    /// A typed change of the active sketch the view waits for, to zoom out when it leaves the free area.
    pub sketch_follow: Option<super::sketch_follow::SketchFollow>,
    /// The view height the last automatic framing left, another one is a zoom the user chose.
    pub framed_zoom: Option<f32>,
    /// The camera the last automatic framing left, another one is a view the user placed.
    pub framed_camera: Option<Camera>,
    /// The free part of the view the last automatic framing used, another one now is a dialog that opened or closed.
    pub framed_free: Option<iced::Rectangle>,
    /// The size of the view that camera was framed in.
    pub framed_size: iced::Size,
    /// The framed camera before a resized window moved it, and the size of the view it was framed
    /// in, which every further size starts from.
    pub before_resize: Option<(Camera, iced::Size)>,
    /// The view before the on-screen keyboard made the window lower, until the user moves it.
    pub before_keyboard: Option<super::keyboard_view::BeforeKeyboard>,
    /// The active sketch waits for the free part of the view to look onto its plane.
    pub sketch_view_pending: bool,
    /// The faces and edges of `selected` a pick in the view added, in the order picked, also
    /// ones dropped since.
    pub pick_order: Vec<OrderedPick>,
    /// The scene after a sketch waits to be framed for the model with that sketch.
    pub sketch_fit_pending: bool,
    /// The face or edge a click in the view picked last and where on it the click went.
    pub clicked: Option<(TopoName, glam::Vec3)>,
    /// The view cube face, edge or corner under the cursor.
    pub view_cube_hover: Option<CubeRegion>,
    /// Where a left press on the view cube went down, a drag from it orbits.
    pub view_cube_press: Option<iced::Point>,
    /// The camera turning to a clicked view, advanced every frame.
    pub view_animation: Option<ViewAnimation>,
    /// The projection outside sketch mode is orthographic.
    pub orthographic: bool,
    /// The view shown when the active sketch opened and whether it was orthographic on screen.
    pub view_before_sketch: Option<(SavedView, bool)>,
    /// The saved view a document opened with and the view it showed for it, saved again in its place until the user or another framing than the restore's moves the camera.
    pub restored: Option<(SavedView, SavedView)>,
    /// The camera when the touch gesture in progress began, restored when it is cancelled.
    pub gesture_start: Option<Camera>,
    /// The gesture being handled comes from a finger, also set by the application once a finger
    /// was the last pointer on the window.
    pub pointer_touch: bool,
    /// Where the last orbit turned.
    pub pivot: Option<super::navigation::OrbitPivot>,
    /// Where the dot of a grabbed pivot draws while its orbit runs.
    pub pivot_dot: Option<glam::Vec3>,
}

/// What the active tool, its handles and its previews need.
#[derive(Default, Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Tools {
    /// Preview point positions while dragging, consumed by the overlay.
    pub drag_preview: Vec<(Uuid, Point2D)>,
    /// Preview circle radii while dragging, keyed by entity.
    pub drag_radii: Vec<(Uuid, f64)>,
    /// In-progress drawing-tool clicks and rubber-band preview.
    pub tool_state: ToolState,
    /// Tool active on the previous update, a switch clears `tool_state`.
    pub last_tool: SketchTool,
    /// Selected sketch points and entities (Select tool).
    pub sketch_selection: Vec<SketchPick>,
    /// The sketch selection came from a box, which adds to a pick field instead of toggling.
    pub sketch_boxed: bool,
    /// A press held on the view, which draws a box once held on empty space.
    pub box_hold: Option<super::box_select::BoxHold>,
    pub box_drag: Option<super::box_select::BoxDrag>,
    /// Picks of the armed constraint, in pick order.
    pub constraint_picks: Vec<SketchPick>,
    /// Cursor on the sketch plane, snapped like a drawing click.
    pub sketch_cursor: Option<Point2D>,
    #[cfg(debug_driver)]
    pub driver_sketch_point: Option<DriverSketchPoint>,
    /// A dimension value grabbed by its pill.
    pub dimension_drag: Option<super::dimension_layout::DimensionDrag>,
    /// Sketch element under the cursor (Select tool).
    pub sketch_hover: Option<SketchPick>,
    /// The spline arm end under the cursor.
    pub arm_hover: Option<super::spline_arms::ArmEnd>,
    /// The spline picked last and where, which `Add point` adds one at.
    pub spline_pick: Option<(Uuid, Point2D)>,
    /// The curve a Trim or Extend click at the cursor acts on.
    pub edit_hit: Option<Uuid>,
    /// Curves of `sketch_region_curves` bounding the region under the cursor.
    pub sketch_region_hover: Vec<Uuid>,
    /// Profile of the active sketch while clicks pick regions, kept until the sketch changes.
    pub sketch_region_profile: Option<(Sketch, modeling_module::profile::Profile)>,
    /// Point grabbed by the Select tool while the button is down, and what its drag holds and broke.
    pub point_drag: Option<PointDrag>,
    /// Curve grabbed by the Select tool while the button is down, and what its drag broke.
    pub curve_drag: Option<CurveDrag>,
    /// True while a shape tool drags out its shape (press = first click,
    /// release = second) instead of panning the camera.
    pub tool_drag: bool,
    /// The calibration of a reference image in progress.
    pub calibration: Option<super::calibration::Calibration>,
    /// The free points and curves of the edited sketch show emphasized, with marks for how they move.
    pub show_free: bool,
    /// Sketches the walk solves as stored and as the last build walked them,
    /// mirrored for the application.
    pub walked_sketches: Shared<Vec<(Uuid, Sketch, Sketch)>>,
    /// The files the active sketch reads.
    pub sketch_files: modeling_module::inputs::HeldFiles,
    /// The model geometry the active sketch can snap onto.
    pub projectable: Option<Projectable>,
    /// Model vertices and edges a constraint pick can take, resolved into the
    /// sketch until a constraint on them stores them.
    pub model_picks: ModelSnaps,
    /// The automatic spot each dimension value of the active sketch took, which it keeps while that spot stays clear.
    pub dimension_spots: Vec<(Uuid, usize)>,
    /// The last layouts of those values.
    pub layouts: super::layout_memo::LayoutMemo,
    pub manipulator_hover: Option<super::manipulator::Handle>,
    pub manipulator_drag: Option<super::manipulator::Drag>,
    pub part_drag: Option<super::part_drag::PartDrag>,
    /// The part that can't move under the press of a drag that pans.
    pub held_press: Option<Uuid>,
    pub joint_handle_hover: Option<super::joint_handle::JointHandle>,
    /// The drag handle on the drafted step's number, placed from the last build.
    pub value_handle: Option<super::value_handle::ValueHandle>,
    pub value_handle_hover: bool,
    pub value_drag: Option<super::value_handle::ValueDrag>,
    /// The drag handles of the open pattern dialog or the arrows of the open Explode dialog.
    pub pattern_handles: Vec<super::value_handle::ValueHandle>,
    pub pattern_handle_hover: Option<super::value_handle::HandleTarget>,
    /// Whether the active sketch's regions built too slowly for a count drag to raise the count further.
    pub regions_slow: bool,
    /// The drafted fillet or chamfer an edge knob opened, which keeps the knob and follows its side until cleared.
    pub knob_draft: Option<(Uuid, super::value_handle::HandleShape)>,
    pub pick_list: Option<super::pick_list::PickList>,
    /// The sketch plane points under a drawing finger and of the point it places above it.
    pub touch_lift: Option<[Point2D; 2]>,
}

/// What a pick or a whole body is to the open step, which sets how it lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickRole {
    /// The step works on it or moves it.
    Picked,
    /// Stays as it is, or is what the step follows.
    Kept,
}

/// What the fields of a step whose picks differ in role hold, drawn by role whichever of them picks.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct StepPicks {
    /// Faces and edges, the kept ones first.
    pub on_model: Vec<(SelectedPick, PickRole)>,
    /// The sketch regions the step works on.
    pub regions: Vec<(Uuid, RegionRef)>,
    /// The sketch curves the step follows.
    pub curves: Vec<(Uuid, Uuid)>,
    /// The plane that stays.
    pub plane: Option<PlaneCandidate>,
}

/// What the application tells the view, set by the application and read by the view.
#[derive(Default, Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Inbox {
    /// Edge a hovered status line names, drawn hovered over the selection, set by the application.
    pub named: Option<TopoName>,
    /// The faces of `picked_bodies`, whose edges draw selected, set by the application.
    pub picked_body_faces: BTreeSet<TopoName>,
    /// The materials the open Material dialog previews, set by the application.
    pub material_preview: Option<super::scene_nodes::MaterialPreview>,
    /// Instances drawn with their outline in the hover color, set by the application.
    pub outlined_parts: Vec<Uuid>,
    /// While clicks pick whole parts in place of everything else, the parts picked, set by the application.
    pub part_picks: Option<super::part_picks::PartPicks>,
    /// The next drag draws a box from wherever it starts, set by the application's Box select.
    pub box_next: bool,
    /// A field that takes one pick picks, so no box draws, set by the application.
    pub single_pick: bool,
    /// The sketch whose loose ends show rings, set by the application.
    pub ringed_outline: Option<Uuid>,
    /// A dialog rewrites the edited sketch, so no drag takes hold of its points and curves, set by
    /// the application.
    pub sketch_held: bool,
    /// The field reads which step made a face, so a click on a thread picks its face alone, set by
    /// the application.
    pub thread_faces: bool,
    /// The edge field takes edges one by one, so a click on a face picks none, set by the application.
    pub single_edges: bool,
    /// A dimension whose value is being typed, with where its value sits.
    pub dimension_preview: Option<(SketchConstraint, Option<Point2D>)>,
    /// The box of the field typing a dimension, around the spot of its value in pixels, with
    /// the dimension it changes, `None` for a new one.
    pub dimension_field: Option<(Option<Uuid>, iced::Rectangle)>,
    /// The width in pixels of the field typing into a size of the shape being drawn, `None` while
    /// nothing is typed, set by the application.
    pub size_field: Option<f64>,
    /// The armed Dimension started from a complete selection and ends once placed, set by the application.
    pub dimension_from_selection: bool,
    /// Pixel widths of the dimension pills of the active sketch, set by the application.
    pub dimension_widths: Vec<(Uuid, f64)>,
    /// Width and height in pixels of the selection ruler's value pill, set by the application.
    pub ruler_pill: Option<(f64, f64)>,
    /// The boxes the constraint glyphs beside the selection cover on the sketch plane, set by the application.
    pub glyph_boxes: Vec<(Point2D, Point2D)>,
    /// Sketch elements drawn as hovered, those of the hovered constraint glyph.
    pub highlighted: Vec<SketchPick>,
    /// While clicks inside a region of the active sketch pick it, the curves they may take, set by the application.
    pub sketch_region_curves: Option<Vec<Uuid>>,
    /// While the active field takes curves and no points, set by the application.
    pub sketch_curves_only: bool,
    /// Step whose faces tint as a preview, with `true` for subtractive
    /// (red) instead of additive (green). Set by the application while a
    /// step's parameter panel is open.
    pub preview: Option<(Uuid, bool)>,
    /// The steps whose faces tint and whose sketches draw hovered, the one of the Design tree row
    /// under the pointer or else the selected ones, set by the application.
    pub step_highlight: BTreeSet<Uuid>,
    /// The body whose faces tint selected, the one of the selected Parts row, set by the
    /// application.
    pub selected_body: Option<modeling_module::body::BodyId>,
    /// The bodies whose edges show in the hover color, set by the application.
    pub outlined_bodies: Vec<modeling_module::body::BodyId>,
    /// The body whose faces tint hovered, the one of the Parts row under the pointer, set by
    /// the application.
    pub hovered_body: Option<modeling_module::body::BodyId>,
    /// What clicks pick right now (feature parameter panels set this).
    pub pick_mode: PickMode,
    /// A click on a placed part picks its face or edge at once, not the part first, set by the
    /// application.
    pub items_first: bool,
    /// The edges picked are for a fillet or chamfer, which takes every piece of one that was cut.
    pub picks_pieces: bool,
    /// The held picks are the edges of a fillet or chamfer.
    pub holds_pieces: bool,
    /// The picks of later steps that keep pieces of a cut edge from the open fillet or chamfer.
    pub later_picks: Vec<TopoRef>,
    /// The open pattern of placed parts and which of its values drag, set by the application.
    pub part_pattern: Option<(
        super::pattern_handles::PartPattern,
        Vec<modeling_module::operation::sketch_pattern::PatternValue>,
    )>,
    /// The instance whose faces snap picks pass over, the part of a joint's other snap.
    pub snaps_skip: Option<Uuid>,
    /// Instances that offer no snap under the pointer, set by the application. A click still picks
    /// one, so the application can say why it takes none there.
    pub snaps_refused: Vec<Uuid>,
    /// An image file picked for a draft, drawn until the project stores it.
    pub picked_image: Option<std::sync::Arc<project::Attachment>>,
    /// Image files of every open document, kept decoded while this view doesn't draw them.
    pub retained_images: std::collections::BTreeSet<project::AttachmentId>,
    /// An undo or redo changed the model, so a body it brings into an empty scene keeps the view.
    pub body_from_history: bool,
    /// The plane a plane field holds, drawn while it picks another, set by the application.
    pub held_plane: Option<PlaneCandidate>,
    /// The axes of the open step dialog, set by the application.
    pub shown_axes: Vec<ShownAxis>,
    /// The picked points of the open Datum and Align, marked in the view, set by the application.
    pub held_points: Vec<glam::Vec3>,
    /// The picked edges of the open Fillet, Chamfer, Flange or Convert to sheet while its field is idle and the edges the open Hole follows or refers to, drawn picked, set by the application.
    pub held_picks: Vec<SelectedPick>,
    /// The bodies the open step holds while a field takes whole bodies, with what each is to the
    /// step, set by the application.
    pub step_bodies: Vec<(modeling_module::body::BodyId, PickRole)>,
    /// The other picks of a step whose fields differ in role, set by the application.
    pub step_picks: StepPicks,
    /// Lines from those reference edges to the hole center, set by the application.
    pub guide_lines: Vec<[glam::Vec3; 2]>,
    /// Part of the view not covered by floating panels, in fractions of
    /// its size, `None` until the application reports it.
    pub free_frame: Option<iced::Rectangle>,
    /// The view's size in logical pixels, zero until the application reports it.
    pub view_size: iced::Size,
    /// A just opened dialog asking to frame the scene once if it reaches under a floating panel.
    pub fit_if_covered: Option<FitIfCovered>,
    /// The panels' areas, in fractions of the view's size, once the on-screen keyboard closed and
    /// the view from before it may come back.
    pub keyboard_closed: Option<Vec<iced::Rectangle>>,
    /// Floating panels over the sketch, in fractions of the view's size, which dimension values keep clear of.
    pub panel_covers: Vec<iced::Rectangle>,
    /// The unit whose round numbers drags and the ground grid use, set by the application.
    pub rounding: modeling_module::tool::sizes::Rounding,
    /// The suggestion bar while it shows over the sketch, in fractions of the view's size, which
    /// lifts the values that would lie under it on top of it.
    pub value_floor: Option<iced::Rectangle>,
    /// How far down the header covers the sketch, in fractions of the view's height.
    pub value_ceiling: f32,
    /// Height of the application's floating header, 0 until it is measured.
    pub header_height: f32,
    /// Height of the application's left column below the header, 0 until it is measured.
    pub column_height: f32,
    /// The instance, moved body or image showing the placement manipulator, set by the application.
    pub manipulator: Option<super::manipulator::Manipulator>,
    /// How each assembly part a drag may move moves, by the instances from the one the model places
    /// down to it, set by the application, empty while parts don't drag.
    pub part_motions: Vec<(Vec<Uuid>, super::part_drag::PartMotion)>,
    /// The selected part that moves by a joint showing its handles, set by the application.
    pub joint_handles: Option<super::joint_handle::JointHandles>,
    /// Which way the parts of the motion link in work move together, set by the application.
    pub way_arrows: Vec<super::joint_handle::WayArrow>,
    /// The arrows moving parts in the open Explode dialog, set by the application.
    pub arrows: Vec<super::value_handle::ValueHandle>,
    /// Lines from where the parts of an exploded view stand to where they show, each with a point at every corner, set by the application.
    pub trails: Vec<Vec<glam::Vec3>>,
    /// The axis field also takes the edges and faces of instances, set by the application.
    pub axis_on_parts: bool,
    /// An assembly animation plays, set by the application: a click or tap stops it and picks nothing.
    pub animating: bool,
    /// The number of the drafted step that takes typing, whose handle shows where the walk placed one, set by the application.
    pub handle_number: Option<modeling_module::number::Number>,
    /// F types into a number instead of framing the model, set by the application.
    pub fit_key_types: bool,
    /// The tool whose handle the selection shows, set by the application from the tool fits.
    pub handle_offer: Option<super::value_handle::SelectionTool>,
    /// Sections cutting the view together, set by the application.
    pub sections: Vec<modeling_module::section_view::SectionView>,
    /// What overlapping parts share, drawn in red, set by the application.
    pub interference: Option<std::sync::Arc<model_mesh::rich_mesh::GhostMesh>>,
    /// The part the Flat pattern tool lays flat, set by the application.
    pub flat_pattern: Option<Shared<super::flat_lines::FlatLines>>,
    /// Where a conflicting joint alone would place its part, drawn in red, set by the application.
    pub conflict: Option<std::sync::Arc<model_mesh::rich_mesh::GhostMesh>>,
    /// While sketching, the sketch plane cuts away the model in front of it, set by the application.
    pub sketch_slice: bool,
    /// Drawing and point drags snap to nothing, set by the application from the sketch dialog.
    pub snap_off: bool,
    /// The side count of the next polygon drawn, set by the application.
    pub polygon_sides: u32,
    /// Height the floating header covers at the top of the view, the view cube sits below it.
    pub top_inset: f32,
    /// Width a notch or rounded corners cover at the right of the view, the view cube sits left
    /// of it.
    pub right_inset: f32,
    /// The view cube draws at [`PHONE_VIEW_CUBE_SIZE`], set by the application.
    ///
    /// [`PHONE_VIEW_CUBE_SIZE`]: super::navigation::view_cube::PHONE_VIEW_CUBE_SIZE
    pub small_view_cube: bool,
    /// Whether the workspace shows a pick list for held presses, set by the application.
    pub pick_list_offered: bool,
    /// Whether a double tap on a placed part goes to the application, and a held press or right
    /// click on one opens its menu around the pick list, set by the application.
    pub placed_menu: bool,
    /// Where the application asks the pick list to open on the next update.
    pub pick_list_at: Option<iced::Point>,
    /// The application builds its controls at touch density, so the pointer
    /// picks edges and grabs handles from farther away.
    pub touch_density: bool,
    /// The user asked their system for less motion, so the camera jumps where it would fly.
    pub reduced_motion: bool,
}

/// The floating panels over the view when a dialog opens or closes, and the draft it opened.
#[derive(Debug, Clone, PartialEq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct FitIfCovered {
    /// The draft whose build the check waits for.
    pub draft: Option<Uuid>,
    /// The panels' areas in fractions of the view's size.
    pub covers: Vec<iced::Rectangle>,
    /// Also frames a scene that runs out of the view, and zooms out at a zoom the user chose when it is too large to pan into the free area.
    pub zoom_out: bool,
    /// Pans at the current zoom whenever the whole scene fits the free area there, so a framed zoom never grows.
    pub pan_first: bool,
    /// Also frames a scene that shows small, unless the user chose the zoom.
    pub zoom_in: bool,
    /// Checks only what the drafted step adds or removes, and nothing while it changes nothing.
    pub changed: bool,
    /// Checks only these points when there are any, also for running out of the view, and keeps a zoom the user chose that they don't fit.
    pub focus: Vec<glam::Vec3>,
    /// Also brings the arrows of the placement manipulator into the free area, zooming out where they and the scene don't fit.
    pub arrows: bool,
    /// Shows a restored view: leaves a scene larger than the view as it is, and saves what it frames as the restored view.
    pub restore: bool,
    /// Leaves a close-up, a zoom the user chose that the scene doesn't fit the free area at, as it is.
    pub keep_close_up: bool,
    /// Follows a change of the window's size: leaves a view the user placed as it is.
    pub resized: bool,
    /// Follows a dialog that closed: frames a view framed beside it again, zooming in too.
    pub closed: bool,
}

impl FitIfCovered {
    /// Whether a panel covers part of `screen` in a view of `bounds`.
    #[must_use]
    pub fn covers(&self, screen: iced::Rectangle, bounds: iced::Rectangle) -> bool {
        self.covers.iter().any(|cover| {
            screen.intersects(&iced::Rectangle {
                x: cover.x.mul_add(bounds.width, bounds.x),
                y: cover.y.mul_add(bounds.height, bounds.y),
                width: cover.width * bounds.width,
                height: cover.height * bounds.height,
            })
        })
    }
}

/// Minimum and maximum corner of a world-space box.
pub type SceneBounds = Option<(glam::Vec3, glam::Vec3)>;

/// Every point the view draws, and the box around them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawnPoints {
    pub points: Vec<glam::Vec3>,
    pub bounds: SceneBounds,
    /// Where `points` holds what the previewed draft adds or removes.
    pub changed: std::ops::Range<usize>,
}

/// An axis drawn as a dashed line through the scene, its arrow showing the direction it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownAxis {
    pub origin: glam::Vec3,
    pub direction: glam::Vec3,
}

/// A pick of the view as [`ViewState::pick_order`] keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderedPick {
    pub name: TopoName,
    /// Where a click hit the face, `None` for an edge or a box.
    pub at: Option<glam::Vec3>,
}

impl ViewState {
    /// Adds `pick` to the selection as the newest one, clicked `at`.
    pub fn select(&mut self, pick: SelectedPick, at: Option<glam::Vec3>) {
        let selected = &self.selected;
        self.pick_order
            .retain(|o| o.name != pick.name && selected.iter().any(|p| p.name == o.name));
        self.pick_order.push(OrderedPick {
            name: pick.name.clone(),
            at,
        });
        self.selected.insert(pick);
    }

    /// The selected face or edge picked last, where the selection's handle sits.
    #[must_use]
    pub fn last_pick(&self) -> Option<&SelectedPick> {
        self.in_pick_order().next_back().map(|(pick, _)| pick)
    }

    /// The selected faces and edges in the order picked, the ones no pick in the view added
    /// first, each with the point clicked on it.
    pub fn in_pick_order(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&SelectedPick, Option<glam::Vec3>)> {
        let place = |pick: &SelectedPick| self.pick_order.iter().position(|o| o.name == pick.name);
        let mut selected: Vec<_> = self.selected.iter().map(|p| (place(p), p)).collect();
        selected.sort_by_key(|(place, _)| *place);
        selected
            .into_iter()
            .map(|(place, pick)| (pick, place.and_then(|i| self.pick_order[i].at)))
    }

    /// The model clicks pick on, the one before the draft while a previewed draft picks edges.
    #[must_use]
    pub fn picks_model(&self) -> Option<&SharedModel> {
        self.before_draft.as_ref().or(self.model.as_ref())
    }

    /// Selects no part as a whole, neither an instance nor one inside a placed assembly.
    pub fn clear_parts(&mut self) {
        self.selected_parts.clear();
        self.selected_inside.clear();
    }

    /// Selects what the instances of `path` place as a whole and no other part.
    pub fn select_placed(&mut self, path: Vec<Uuid>) {
        self.clear_parts();
        match path[..] {
            [] => {}
            [instance] => self.selected_parts.push(instance),
            _ => self.selected_inside.push(path),
        }
    }
}

impl ModelingViewportState {
    /// Whether the piece `name` with `fingerprint` draws hovered.
    #[must_use]
    pub fn hover_is(&self, name: &TopoName, fingerprint: &Fingerprint) -> bool {
        self.view.hovered.as_ref() == Some(name)
            && self
                .view
                .hovered_piece
                .as_ref()
                .filter(|(piece, _)| piece == name)
                .is_none_or(|(_, piece)| piece == fingerprint)
    }

    /// Whether the edge `name` of `model` is one the application holds picked for the open dialog.
    #[must_use]
    pub fn pick_is(
        &self,
        pick: &SelectedPick,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        self.clicks(pick, name, fingerprint, model) || self.stands_repaired(pick, name, fingerprint)
    }

    /// Whether a click on the subshape `name` and `fingerprint` describe in `model` drops `pick`,
    /// which one the last build repaired to it gives way to.
    pub(crate) fn clicks(
        &self,
        pick: &SelectedPick,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        self.takes(pick, name, fingerprint, model, self.inbox.picks_pieces)
    }

    /// Whether `pick` stands for the subshape in `model`, with `pieces` standing for what a fillet or chamfer takes of a cut edge.
    fn takes(
        &self,
        pick: &SelectedPick,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
        pieces: bool,
    ) -> bool {
        if pieces && name.kind == SubshapeKind::Edge && name.is_piece_of_same(&pick.name) {
            if let Some(model) = model {
                let names = &model.0.names;
                let taken = names
                    .pick_pieces(&pick.reference(), &self.inbox.later_picks)
                    .taken;
                if !taken.is_empty() {
                    return (pick.name == *name && pick.fingerprint == *fingerprint)
                        || taken
                            .iter()
                            .filter_map(|piece| names.live_of(piece))
                            .any(|(_, at)| at == *fingerprint);
                }
            }
        }
        pick.stands_for(name, fingerprint, model)
    }

    /// Whether the edge `name` of `model` is one the application holds picked for the open dialog.
    #[must_use]
    pub fn holds(
        &self,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        (self.inbox.held_picks.iter()).any(|pick| {
            self.takes(pick, name, fingerprint, model, self.inbox.holds_pieces)
                || self.stands_repaired(pick, name, fingerprint)
        })
    }

    /// Takes the pick `existing` out of the selection, leaving the pieces beside `entry` it also
    /// stood for as picks of their own.
    pub(crate) fn unpick(&mut self, existing: &SelectedPick, entry: &SelectedPick) {
        self.view.selected.shift_remove(existing);
        let edges_of = (self.view.before_draft.as_ref()).or(self.view.model.as_ref());
        let Some(model) = edges_of.filter(|_| self.inbox.picks_pieces) else {
            return;
        };
        let names = &model.0.names;
        let taken = names
            .pick_pieces(&existing.reference(), &self.inbox.later_picks)
            .taken;
        let is_clicked =
            |piece: &&Shape| (names.live_of(piece)).is_some_and(|(_, at)| at == entry.fingerprint);
        if taken.len() < 2 || !taken.iter().any(is_clicked) {
            return;
        }
        let around = names.neighbors(&model.0.shape);
        let others: Vec<SelectedPick> = taken
            .into_iter()
            .filter(|piece| !is_clicked(piece))
            .filter_map(|piece| around.reference(piece))
            .map(|piece| SelectedPick {
                kind: piece.name.kind,
                name: piece.name,
                fingerprint: piece.fingerprint,
                planar: existing.planar,
                adjacency: piece.adjacency,
                thread: None,
            })
            .collect();
        self.view.selected.extend(others);
    }

    /// Whether `pick` stands for the subshape `name` and `fingerprint` describe in `model` or the last build found it again there.
    #[must_use]
    pub fn uses(
        &self,
        pick: &SelectedPick,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        pick.stands_for(name, fingerprint, model) || self.stands_repaired(pick, name, fingerprint)
    }

    /// Whether the last build repaired `pick` to the subshape `name` and `fingerprint` describe.
    fn stands_repaired(
        &self,
        pick: &SelectedPick,
        name: &TopoName,
        fingerprint: &Fingerprint,
    ) -> bool {
        (self.repaired_to(name, fingerprint).iter()).any(|from| pick.stores(from))
    }

    /// The lost references the last build repaired to the subshape `name` and `fingerprint` describe.
    pub(crate) fn repaired_to(&self, name: &TopoName, fingerprint: &Fingerprint) -> Vec<&TopoRef> {
        self.repairs()
            .filter(|(_, to)| to.name == *name && to.fingerprint == *fingerprint)
            .map(|(from, _)| from)
            .collect()
    }

    /// Takes `entry` out of the picks it was repaired for, leaving the other pieces each of them
    /// was cut into, `false` when it was repaired for none or a click replaces the only pick.
    pub(crate) fn unpick_repaired(&mut self, entry: &SelectedPick) -> bool {
        if !matches!(
            self.inbox.pick_mode,
            PickMode::Edges | PickMode::Faces | PickMode::Profiles
        ) {
            return false;
        }
        let lost: Vec<TopoRef> = (self.repaired_to(&entry.name, &entry.fingerprint))
            .into_iter()
            .filter(|from| self.view.selected.iter().any(|pick| pick.stores(from)))
            .cloned()
            .collect();
        if lost.is_empty() {
            return false;
        }
        let pieces: Vec<SelectedPick> = self
            .repairs()
            .filter(|(from, to)| lost.contains(from) && !entry.stores(to))
            .map(|(_, to)| SelectedPick {
                name: to.name.clone(),
                kind: to.name.kind,
                fingerprint: to.fingerprint,
                planar: true,
                adjacency: to.adjacency.clone(),
                thread: None,
            })
            .collect();
        let selected = &mut self.view.selected;
        selected.retain(|pick| !lost.iter().any(|from| pick.stores(from)) && pick != entry);
        selected.extend(pieces);
        true
    }

    /// The references the last build repaired, each with what it takes in its place.
    pub(crate) fn repairs(&self) -> impl Iterator<Item = &(TopoRef, TopoRef)> {
        let accepts = self.outbox.step_warnings.iter().flat_map(|w| &w.accept);
        accepts
            .filter_map(|accept| match accept {
                ModelingTransaction::ReplaceReferences { replacements, .. } => Some(replacements),
                _ => None,
            })
            .flatten()
    }

    /// Whether some pick of the selection or the picked snaps stands for `name` and `fingerprint` in `model`.
    #[must_use]
    pub fn is_selected(
        &self,
        name: &TopoName,
        fingerprint: &Fingerprint,
        model: Option<&SharedModel>,
    ) -> bool {
        let selected = &self.view.selected;
        (selected.iter()).any(|pick| self.pick_is(pick, name, fingerprint, model))
            || (self.view.picked_snaps.iter())
                .any(|snap| self.uses(&snap.pick, name, fingerprint, model))
    }

    /// The `model_picks` that the hover, the armed constraint's picks, a
    /// constraint they completed or the dimension being typed use.
    #[must_use]
    pub fn model_refs(&self) -> ModelSnaps {
        let refs: Vec<Uuid> = self
            .tools
            .constraint_picks
            .iter()
            .chain(&self.tools.sketch_hover)
            .map(|pick| match pick {
                SketchPick::Point(id) | SketchPick::Entity(id) => *id,
            })
            .chain(
                self.outbox
                    .iter()
                    .filter_map(|request| match request {
                        ViewRequest::Constraints(constraints) => Some(constraints),
                        _ => None,
                    })
                    .flatten()
                    .chain(self.inbox.dimension_preview.iter().map(|(c, _)| c))
                    .chain(
                        self.outbox
                            .iter()
                            .filter_map(|request| match request {
                                ViewRequest::DimensionPlaced(constraints, _) => Some(constraints),
                                _ => None,
                            })
                            .flatten(),
                    )
                    .flat_map(SketchConstraint::refs),
            )
            .collect();
        self.tools.model_picks.used_by(&refs)
    }

    /// The logical square the view cube draws in at the right edge of `bounds`.
    #[must_use]
    pub fn view_cube_rect(&self, bounds: iced::Rectangle) -> iced::Rectangle {
        use super::navigation::view_cube::{cube_rect, PHONE_VIEW_CUBE_SIZE, VIEW_CUBE_SIZE};
        let size = if self.inbox.small_view_cube {
            PHONE_VIEW_CUBE_SIZE
        } else {
            VIEW_CUBE_SIZE
        };
        let rect = cube_rect(bounds, self.inbox.top_inset, size);
        iced::Rectangle {
            x: rect.x - self.inbox.right_inset,
            ..rect
        }
    }

    /// How far from an edge the pointer picks it.
    #[must_use]
    pub fn edge_pick_radius(&self) -> f32 {
        if self.inbox.touch_density {
            super::picking::TOUCH_EDGE_PICK_RADIUS
        } else {
            super::picking::EDGE_PICK_RADIUS
        }
    }

    /// Whether a click on a thread picks all of it. Fillet and Chamfer take its edges and faces one
    /// by one, to say why they can't, and a path runs along its edges.
    #[must_use]
    pub fn picks_whole_threads(&self) -> bool {
        let edges = matches!(
            self.inbox.pick_mode,
            PickMode::Edges | PickMode::CurvesAndEdges
        );
        !(self.inbox.thread_faces || edges)
    }

    /// The thread `hit` belongs to where a click picks all of it, else `hit` itself.
    #[must_use]
    pub fn whole_thread(
        &self,
        mesh: &model_mesh::rich_mesh::RichMesh,
        hit: super::picking::PickHit,
    ) -> super::picking::PickHit {
        if self.picks_whole_threads() {
            super::picking::whole_thread(mesh, hit)
        } else {
            hit
        }
    }

    /// Whether drawing and point drags snap: not while the dialog turns it off or the command key is held.
    #[must_use]
    pub fn snaps(&self) -> bool {
        !self.inbox.snap_off && !self.view.modifiers.command() && !self.view.modifiers.logo()
    }

    /// How much larger the handles on a selected assembly part draw, one and a half times under touch density.
    #[must_use]
    pub fn handle_scale(&self) -> f32 {
        if self.inbox.touch_density {
            1.5
        } else {
            1.0
        }
    }

    /// How much larger `manipulator` draws.
    #[must_use]
    pub fn manipulator_scale(&self, manipulator: &super::manipulator::Manipulator) -> f32 {
        if manipulator.touch_sized {
            self.handle_scale()
        } else {
            1.0
        }
    }

    /// How far from a handle a press grabs it, wider for a finger and under touch density.
    pub(super) fn grab_px(&self, touch: bool) -> f32 {
        if touch || self.inbox.touch_density {
            super::manipulator::TOUCH_GRAB_PX
        } else {
            super::manipulator::GRAB_PX
        }
    }

    /// Whether a handle a press can drag lies within `reach` of `at` in a view of `bounds`.
    #[must_use]
    pub fn handle_within(&self, at: iced::Point, bounds: iced::Rectangle, reach: f32) -> bool {
        let camera = &self.view.camera;
        self.inbox.manipulator.is_some_and(|m| {
            let scale = self.manipulator_scale(&m);
            super::manipulator::handle_at(camera, bounds, &m, at, reach, scale).is_some()
        }) || self.inbox.joint_handles.is_some_and(|h| {
            h.handle_at(camera, bounds, at, reach, self.handle_scale())
                .is_some()
        }) || (self.tools.value_handle.iter())
            .chain(&self.tools.pattern_handles)
            .any(|h| h.grabs(camera, bounds, at, reach))
    }

    /// Drops a point or curve drag without committing it, ending its press. `false` when neither is live.
    pub fn cancel_sketch_drag(&mut self) -> bool {
        if !self.view.dragging {
            return false;
        }
        let point = self.tools.point_drag.take().is_some();
        if !point && self.tools.curve_drag.take().is_none() {
            return false;
        }
        self.tools.drag_preview.clear();
        self.tools.drag_radii.clear();
        self.release_pointer();
        true
    }

    /// Drops the box being dragged, ending its press. `false` when none is.
    pub fn cancel_box(&mut self) -> bool {
        if self.tools.box_drag.take().is_none() {
            return false;
        }
        self.inbox.box_next = false;
        self.release_pointer();
        true
    }

    /// Drops a part drag without committing it, ending its press. `false` when none is live.
    pub fn cancel_part_drag(&mut self) -> bool {
        if self.tools.part_drag.is_none() {
            return false;
        }
        self.release_pointer();
        true
    }

    /// Drops a manipulator drag, ending its press, and returns the placement it started from.
    pub fn cancel_manipulator_drag(&mut self) -> Option<modeling_module::placement::Placement> {
        let start = self.tools.manipulator_drag.as_ref()?.start;
        self.outbox
            .withdraw(|r| matches!(r, ViewRequest::ManipulatorMoved(_)));
        self.release_pointer();
        Some(start)
    }

    /// Drops a handle drag, ending its press. `false` when no handle drag is live or dropped.
    pub fn cancel_value_drag(&mut self) -> bool {
        if self.tools.value_drag.is_none()
            && !self
                .outbox
                .withdraw(|r| matches!(r, ViewRequest::ValueDragDropped))
        {
            return false;
        }
        self.outbox
            .withdraw(|r| matches!(r, ViewRequest::ValueDragged(_)));
        self.release_pointer();
        true
    }

    /// Ends every press and drag in progress, for a view that misses their release.
    pub fn release_pointer(&mut self) {
        self.view.recognizer.reset();
        if let Some(pivot) = &mut self.view.pivot {
            pivot.held = false;
        }
        self.view.dragging = false;
        self.view.press_position = None;
        self.tools.manipulator_drag = None;
        self.tools.value_drag = None;
        self.tools.part_drag = None;
        self.tools.held_press = None;
        self.tools.box_hold = None;
        self.tools.box_drag = None;
        self.tools.pick_list = None;
    }

    /// Clears what the pointer highlights, once a finger lifts.
    pub fn clear_hover(&mut self) {
        self.view.hover_camera = None;
        self.view.hovered = None;
        self.view.hovered_piece = None;
        self.view.hovered_inside = None;
        self.view.hovered_region = None;
        self.view.hovered_curve = None;
        self.view.hovered_snap = None;
        self.view.hovered_snap_pick = None;
        self.view.snap_candidates.clear();
        self.view.point_hover = None;
        self.view.plane_hover = None;
        self.view.axis_hover = None;
        self.tools.sketch_hover = None;
        self.tools.arm_hover = None;
        self.tools.sketch_region_hover.clear();
        self.tools.manipulator_hover = None;
        self.tools.value_handle_hover = false;
        self.tools.pattern_handle_hover = None;
        self.tools.joint_handle_hover = None;
        self.view.view_cube_hover = None;
    }

    /// Drops the highlight of the model, as below a handle a press would grab.
    pub(super) fn clear_model_hover(&mut self) {
        self.view.hovered = None;
        self.view.hovered_piece = None;
        self.view.hovered_region = None;
        self.view.hovered_curve = None;
    }

    /// Frames the whole scene. An empty scene keeps the view.
    pub fn fit_all(&mut self) {
        self.view.view_animation = None;
        self.fit_camera_to_scene();
    }

    fn fit_camera_to_scene(&mut self) {
        if let Some((min, max)) = self.view.scene_bounds {
            let frame = self.fit_frame();
            self.view.camera.fit(min, max, frame);
            self.note_framed();
            self.view.framed_free = Some(frame);
        }
    }

    /// Notes the camera as the one an automatic framing chose.
    pub(super) fn note_framed(&mut self) {
        self.view.framed_zoom = Some(self.view.camera.view_height());
        self.view.framed_camera = Some(self.view.camera.clone());
        self.view.framed_size = self.inbox.view_size;
        self.view.before_resize = None;
    }

    /// The camera still shows the view and the zoom the last automatic framing chose.
    #[must_use]
    pub fn view_is_framed(&self) -> bool {
        self.zoom_is_framed()
            && self.view.framed_camera.as_ref().is_some_and(|framed| {
                self.view_of(framed)
                    .same_as(&self.view_of(&self.view.camera))
            })
    }

    /// The camera still shows what framing chose for another free part of the view than the one now.
    pub(super) fn framed_beside_dialog(&self) -> bool {
        self.view_is_framed() && self.view.framed_free.is_some_and(|f| f != self.fit_frame())
    }

    /// The camera still shows the zoom the last automatic framing chose.
    #[must_use]
    pub fn zoom_is_framed(&self) -> bool {
        self.framed_at(&self.view.camera)
    }

    /// `camera` shows the zoom the last automatic framing chose.
    pub(super) fn framed_at(&self, camera: &Camera) -> bool {
        self.view
            .framed_zoom
            .is_some_and(|zoom| (camera.view_height() / zoom - 1.0).abs() < 1e-3)
    }

    /// Starts panning at the current zoom so `screen`, the scene's box on
    /// screen, moves into the free part of the view or covers it where larger.
    pub fn pan_into_free_frame(&mut self, screen: iced::Rectangle, bounds: iced::Rectangle) {
        let iced::Vector { x: dx, y: dy } = self.free_frame_shift(screen, bounds);
        let Some((min, max)) = self.view.scene_bounds.filter(|_| dx != 0.0 || dy != 0.0) else {
            return;
        };
        let scale = self
            .view
            .camera
            .world_per_pixel_at((min + max) / 2.0, bounds.height);
        let from = self.view.camera.clone();
        self.view.camera.pan(-dx * scale, dy * scale);
        self.view.framed_camera = Some(self.view.camera.clone());
        self.view.framed_size = self.inbox.view_size;
        self.view.framed_free = Some(self.fit_frame());
        self.view.before_resize = None;
        self.animate_to(from);
    }

    /// How far on the screen `screen` has to move to lie in the free part of the view.
    pub(super) fn free_frame_shift(
        &self,
        screen: iced::Rectangle,
        bounds: iced::Rectangle,
    ) -> iced::Vector {
        let free = self.free_screen_rect(bounds);
        let shift = |lo: f32, size: f32, free_lo: f32, free_size: f32| {
            let (hi, free_hi) = (lo + size, free_lo + free_size);
            if size <= free_size {
                (free_lo - lo).max(0.0) + (free_hi - hi).min(0.0)
            } else {
                (free_lo - lo).min(0.0) + (free_hi - hi).max(0.0)
            }
        };
        iced::Vector::new(
            shift(screen.x, screen.width, free.x, free.width),
            shift(screen.y, screen.height, free.y, free.height),
        )
    }

    /// The part of the screen the floating panels leave free.
    #[must_use]
    pub fn free_rect(&self, bounds: iced::Rectangle) -> iced::Rectangle {
        let frame = self.fit_frame();
        iced::Rectangle {
            x: frame.x.mul_add(bounds.width, bounds.x),
            y: frame.y.mul_add(bounds.height, bounds.y),
            width: frame.width * bounds.width,
            height: frame.height * bounds.height,
        }
    }

    /// The part of the screen a fit fills, inside the free frame.
    #[must_use]
    pub fn free_screen_rect(&self, bounds: iced::Rectangle) -> iced::Rectangle {
        let frame = self.fit_frame();
        let (width, height) = (frame.width * bounds.width, frame.height * bounds.height);
        iced::Rectangle {
            x: frame.center_x().mul_add(bounds.width, bounds.x) - width * FIT_FILL / 2.0,
            y: frame.center_y().mul_add(bounds.height, bounds.y) - height * FIT_FILL / 2.0,
            width: width * FIT_FILL,
            height: height * FIT_FILL,
        }
    }

    fn fit_frame(&self) -> iced::Rectangle {
        self.inbox.free_frame.unwrap_or(iced::Rectangle {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        })
    }

    /// Starts turning the camera to look along `yaw` and `pitch`, ending with the scene framed.
    /// A `straight` view onto a cube face is orthographic until the next orbit.
    pub fn orient(&mut self, (yaw, pitch): (f32, f32), straight: bool) {
        let from = self.view.camera.clone();
        let distance = self.view.camera.distance();
        (
            self.view.camera.yaw,
            self.view.camera.pitch,
            self.view.camera.roll,
        ) = (yaw, pitch, 0.0);
        self.view.camera.set_distance(distance);
        if self.view.last_active_sketch.is_none() {
            let orthographic = straight || self.view.orthographic;
            self.view.camera.set_orthographic(orthographic);
        }
        self.animate_from(from);
    }

    /// Starts moving the camera to frame the whole scene, keeping the view direction.
    pub fn fit_animated(&mut self) {
        let from = self.view.camera.clone();
        self.animate_from(from);
    }

    /// Frames the scene from the camera's direction and animates there from `from`.
    fn animate_from(&mut self, from: Camera) {
        self.fit_camera_to_scene();
        self.animate_to(from);
    }

    /// Starts moving the camera from `from` to where it is now.
    pub(super) fn animate_to(&mut self, from: Camera) {
        let to = std::mem::replace(&mut self.view.camera, from.clone());
        self.view.view_animation = Some(ViewAnimation::new(from, to));
    }

    /// Orbits the camera, returning from an orthographic cube face view to the chosen projection.
    pub fn orbit(&mut self, yaw: f32, pitch: f32) {
        self.view.camera.rotate(yaw, pitch);
        self.return_to_projection();
    }

    /// Orbits the camera around `pivot` like [`Self::orbit`].
    pub fn orbit_around(&mut self, pivot: glam::Vec3, yaw: f32, pitch: f32) {
        self.view.camera.rotate_around(pivot, yaw, pitch);
        self.return_to_projection();
    }

    fn return_to_projection(&mut self) {
        if self.view.last_active_sketch.is_none()
            && self.view.camera.is_orthographic() != self.view.orthographic
        {
            let view = &mut *self.view;
            view.camera.set_orthographic(view.orthographic);
            view.camera.clip_to(view.scene_bounds);
        }
    }

    /// Moves the camera along a turn started by [`Self::orient`] to where it is at `now`.
    pub fn animate_view(&mut self, now: iced::time::Instant) {
        let Some(animation) = &mut self.view.view_animation else {
            return;
        };
        let (camera, done) = if self.inbox.reduced_motion {
            (animation.end().clone(), true)
        } else {
            animation.camera_at(now)
        };
        self.view.camera = Camera {
            aspect: self.view.camera.aspect,
            ..camera
        };
        let view = &mut *self.view;
        view.camera.clip_to(view.scene_bounds);
        if done {
            self.view.view_animation = None;
        }
    }

    /// Whether the sketch draws and picks through the model: while it is
    /// selected, and while a field picks sketch geometry, which ignores the model.
    #[must_use]
    pub fn sees_through(&self, sketch: Uuid) -> bool {
        matches!(
            self.inbox.pick_mode,
            PickMode::Regions
                | PickMode::Sections
                | PickMode::Curves
                | PickMode::CurvesAndEdges
                | PickMode::Points
                | PickMode::ExactPoints
                | PickMode::Center
                | PickMode::Axis
        ) || self.view.selected_sketch == Some(sketch)
    }

    /// Drops Measure's picks.
    pub fn clear_measure_picks(&mut self) {
        self.view.selected = Shared::default();
        self.view.selected_datums.clear();
        self.view.picked_snaps.clear();
        self.view.clear_parts();
        self.view.picked_bodies.clear();
        self.inbox.picked_body_faces.clear();
    }

    fn measure_picks(&self) -> usize {
        self.view.selected.len()
            + self.view.selected_datums.len()
            + self.view.picked_snaps.len()
            + self.view.selected_parts.len()
            + self.view.selected_inside.len()
            + self.view.picked_bodies.len()
    }

    /// Clears Measure's picks once it holds two, so the next pick starts a new measurement, like Fusion.
    pub fn start_measurement_after_pair(&mut self) {
        if self.inbox.pick_mode == PickMode::Measure && self.measure_picks() >= 2 {
            self.clear_measure_picks();
        }
    }

    /// Picks `body` into Measure, or drops it when it is picked beside another pick.
    pub fn toggle_measured_body(&mut self, body: modeling_module::body::BodyId) {
        self.toggle_measured(body, |view| &mut view.picked_bodies);
    }

    /// Picks the instance `part` into Measure as a whole, or drops it when it is picked beside another pick.
    pub fn toggle_measured_part(&mut self, part: Uuid) {
        self.toggle_measured(part, |view| &mut view.selected_parts);
    }

    /// Picks what the instances of `path` place into Measure as a whole, or drops it when it is
    /// picked beside another pick.
    pub fn toggle_measured_placed(&mut self, path: Vec<Uuid>) {
        match path[..] {
            [] => {}
            [instance] => self.toggle_measured_part(instance),
            _ => self.toggle_measured(path, |view| &mut view.selected_inside),
        }
    }

    fn toggle_measured<T: PartialEq>(
        &mut self,
        item: T,
        picked: impl Fn(&mut ViewState) -> &mut Vec<T>,
    ) {
        let others = self.measure_picks() > 1;
        let held = picked(&mut self.view).iter().position(|p| *p == item);
        match held {
            Some(index) if others => {
                picked(&mut self.view).remove(index);
            }
            Some(_) => {}
            None => {
                self.start_measurement_after_pair();
                picked(&mut self.view).push(item);
            }
        }
    }

    /// The instance a click on `name` takes as a whole, in plain selection before its faces and edges.
    #[must_use]
    pub fn part_click_target(&self, name: &TopoName) -> Option<Uuid> {
        let step = name.step;
        if self.inbox.pick_mode == PickMode::Parts {
            return (name.tag == NameTag::Inserted).then_some(step);
        }
        (self.inbox.pick_mode == PickMode::Normal
            && !self.inbox.items_first
            && self.view.last_active_sketch.is_none()
            && name.tag == NameTag::Inserted
            && !self.view.selected_parts.contains(&step)
            && !(self.view.selected_inside.iter()).any(|path| name.placed_by(path))
            && !self
                .view
                .selected
                .iter()
                .any(|p| p.name.tag == NameTag::Inserted && p.name.step == step))
        .then_some(step)
    }

    /// Returns to the default view direction and frames the scene.
    pub fn fit_default_view(&mut self) {
        self.default_direction();
        self.fit_all();
    }

    fn default_direction(&mut self) {
        let view = &mut *self.view;
        view.camera.default_perspective();
        view.camera.set_orthographic(view.orthographic);
    }

    /// The camera to save for the user, in sketch mode the view from before the sketch.
    #[must_use]
    pub fn saved_view(&self) -> SavedView {
        if let (Some(_), Some((view, _))) =
            (self.view.last_active_sketch, self.view.view_before_sketch)
        {
            return view;
        }
        let view = self.view_of(&self.view.camera);
        match self.view.restored {
            Some((stored, shown)) if shown.same_as(&view) => stored,
            _ => view,
        }
    }

    /// `camera` as a view to save.
    #[must_use]
    pub fn view_of(&self, camera: &Camera) -> SavedView {
        SavedView {
            face_view: camera.is_orthographic()
                && !self.view.orthographic
                && self.view.last_active_sketch.is_none(),
            ..view_of(camera, self.view.orthographic, self.inbox.view_size)
        }
    }

    /// The view a document without a saved view opens with: the scene framed from the default direction, in perspective.
    #[must_use]
    pub fn default_view(&self) -> SavedView {
        let mut camera = self.view.camera.clone();
        camera.default_perspective();
        if let Some((min, max)) = self.view.scene_bounds {
            camera.fit(min, max, self.fit_frame());
        }
        view_of(&camera, false, self.inbox.view_size)
    }

    /// Shows `view` in place of framing the first body, as much of it as it showed across, and in a smaller view fits the scene clear of `covers`.
    pub fn restore_view(&mut self, view: &SavedView, covers: Vec<iced::Rectangle>) {
        self.view.orthographic = view.orthographic;
        self.view.had_body = true;
        self.view.restored = None;
        if self.view.last_active_sketch.is_some() {
            self.view.view_before_sketch = Some((*view, view.orthographic || view.face_view));
            return;
        }
        let size = self.inbox.view_size;
        let Some([width, height]) = view
            .window
            .filter(|_| size.width > 0.0 && size.height > 0.0)
        else {
            self.show_view(view);
            return;
        };
        // The view keeps its height in the world, so only a narrower shape needs more of it.
        let scale = ((width / height) / (size.width / size.height)).max(1.0);
        self.show_view(&SavedView {
            distance: view.distance * scale,
            ..*view
        });
        self.view.restored = Some((*view, self.view_of(&self.view.camera)));
        if size.width + WINDOW_SLACK_PX < width || size.height + WINDOW_SLACK_PX < height {
            self.inbox.fit_if_covered = Some(FitIfCovered {
                covers,
                zoom_out: true,
                pan_first: true,
                restore: true,
                ..FitIfCovered::default()
            });
        }
    }

    /// Moves the camera, and the view kept for after a sketch, with the scene when `rotation`,
    /// then `translation`, moves it, so the moved scene shows as before.
    pub fn move_view(&mut self, rotation: glam::Quat, translation: glam::Vec3) {
        let view = &mut *self.view;
        view.view_animation = None;
        view.restored = None;
        view.camera.moved_by(rotation, translation);
        let before = view.before_resize.as_mut().map(|(camera, _)| camera);
        for framed in view.framed_camera.iter_mut().chain(before) {
            framed.moved_by(rotation, translation);
        }
        if let Some((saved, _)) = &mut view.view_before_sketch {
            let target = rotation * glam::Vec3::from_array(saved.target) + translation;
            saved.target = target.to_array();
            (saved.yaw, saved.pitch, saved.roll) =
                crate::viewport::camera::turned(saved.yaw, saved.pitch, saved.roll, rotation);
        }
    }

    /// Shows what `camera` shows of a scene, moved with it as [`Self::move_view`] moves it, in
    /// place of framing the first body, as a part edited in place takes over its assembly's view.
    pub fn adopt_view(
        &mut self,
        camera: &Camera,
        orthographic: bool,
        rotation: glam::Quat,
        translation: glam::Vec3,
    ) {
        let view = &mut *self.view;
        let aspect = view.camera.aspect;
        view.camera = camera.clone();
        view.camera.aspect = aspect;
        view.orthographic = orthographic;
        view.had_body = true;
        self.move_view(rotation, translation);
    }

    /// The view on screen as a named view keeps it: its camera and where the window showed it.
    #[must_use]
    pub fn named_view(&self) -> (SavedView, ViewPlace) {
        let camera = &self.view.camera;
        let size = self.inbox.view_size;
        let whole = iced::Rectangle::with_size(size);
        let free = self.free_rect(whole);
        let shift = camera.lens_shift;
        let aim = iced::Point::new(
            shift.x.mul_add(0.5, 0.5) * size.width,
            shift.y.mul_add(-0.5, 0.5) * size.height,
        );
        let place = ViewPlace {
            frame: (free != whole).then_some([free.x, free.y, free.width, free.height]),
            aim: (aim.distance(free.center()) > AIM_SLACK_PX).then_some([aim.x, aim.y]),
        };
        (self.view_of(camera), place)
    }

    /// Turns the camera to the named `view` saved at `place`, from the view's direction and in
    /// its projection.
    ///
    /// In a window of the size it was saved in whose free area still holds the frame, it draws
    /// as it did. Else the middle of the frame moves to the middle of the free area now, and the
    /// view zooms out, never in, until it shows as much across and down as the frame did at the
    /// point it looks at and every corner of the scene the frame showed.
    pub fn recall_view(&mut self, view: &SavedView, place: ViewPlace) {
        if self.view.last_active_sketch.is_some() {
            return;
        }
        let from = self.view.camera.clone();
        self.view.orthographic = view.orthographic;
        self.view.had_body = true;
        self.view.restored = None;
        let size = self.inbox.view_size;
        let window = iced::Rectangle::with_size(size);
        let saved = view
            .window
            .filter(|[w, h]| *w > 0.0 && *h > 0.0)
            .map_or(size, |[w, h]| iced::Size::new(w, h));
        let frame = place
            .frame
            .filter(|[_, _, w, h]| *w > 0.0 && *h > 0.0)
            .map_or_else(
                || iced::Rectangle::with_size(saved),
                |[x, y, width, height]| iced::Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
            );
        let aim = place.aim.map_or_else(|| frame.center(), iced::Point::from);
        let free = self.free_rect(window);
        self.show_view(view);
        if (size.width - saved.width).abs() <= WINDOW_SLACK_PX
            && (size.height - saved.height).abs() <= WINDOW_SLACK_PX
            && holds(free, frame)
        {
            self.view.camera.aim_at(aim, size);
        } else if free.width > 0.0 && free.height > 0.0 && saved.height > 0.0 {
            let mut then = self.view.camera.clone();
            then.aim_at(aim, saved);
            let shows = |camera: &Camera, corner: glam::Vec3, window, area: iced::Rectangle| {
                camera
                    .world_to_screen(corner.to_array().map(f64::from), window)
                    .is_some_and(|at| holds(area, iced::Rectangle::new(at, iced::Size::ZERO)))
            };
            let kept: Vec<glam::Vec3> = self
                .view
                .scene_bounds
                .map(|(min, max)| {
                    [min.x, max.x].into_iter().flat_map(move |x| {
                        [min.y, max.y]
                            .into_iter()
                            .flat_map(move |y| [min.z, max.z].map(|z| glam::Vec3::new(x, y, z)))
                    })
                })
                .into_iter()
                .flatten()
                .filter(|c| shows(&then, *c, iced::Rectangle::with_size(saved), frame))
                .collect();
            let across = frame.width / free.width;
            let down = frame.height / free.height;
            let mut scale = (across.max(down) * size.height / saved.height).max(1.0);
            for _ in 0..RECALL_STEPS {
                self.show_view(&SavedView {
                    distance: view.distance * scale,
                    ..*view
                });
                // Pixels now per pixel of the saved window, at the point the camera looks at.
                let pixels = size.height / (saved.height * scale);
                let camera = &mut self.view.camera;
                camera.aim_at(free.center() + (aim - frame.center()) * pixels, size);
                if kept.iter().all(|c| shows(camera, *c, window, free)) {
                    break;
                }
                scale *= RECALL_STEP;
            }
        }
        self.animate_to(from);
    }

    /// Keeps the view on screen to show again when the sketch ends.
    pub fn enter_sketch(&mut self) {
        self.view.sketch_fit_pending = false;
        self.view.view_before_sketch =
            Some((self.saved_view(), self.view.camera.is_orthographic()));
    }

    /// Turns back to the view from before the sketch, framing the scene, or to the default view.
    pub fn leave_sketch(&mut self) {
        self.turn_back();
        self.fit_all();
    }

    /// Shows the view from before the sketch, or the default one, without framing the scene.
    pub(super) fn turn_back(&mut self) {
        match self.view.view_before_sketch.take() {
            Some((view, orthographic)) => self.show_view(&SavedView {
                orthographic,
                ..view
            }),
            None => self.default_direction(),
        }
    }

    fn show_view(&mut self, view: &SavedView) {
        self.view.view_animation = None;
        self.view.camera.set_orthographic(false);
        self.view.camera.target = glam::Vec3::from_array(view.target);
        (
            self.view.camera.yaw,
            self.view.camera.pitch,
            self.view.camera.roll,
        ) = (view.yaw, view.pitch, view.roll);
        self.view
            .camera
            .set_distance(crate::viewport::camera::from_saved_distance(view.distance));
        self.view
            .camera
            .set_orthographic(view.orthographic || view.face_view);
        let frame = self.fit_frame();
        let view = &mut *self.view;
        view.camera.center_in(frame);
        view.camera.clip_to(view.scene_bounds);
        view.framed_zoom = None;
    }

    /// Switches between orthographic and perspective projection. Sketch mode keeps its orthographic view.
    pub fn toggle_projection(&mut self) {
        self.choose_projection(!self.view.camera.is_orthographic());
    }

    /// Chooses and shows the orthographic projection, else the perspective one, outside sketch mode.
    pub fn choose_projection(&mut self, orthographic: bool) {
        if self.view.last_active_sketch.is_some() {
            return;
        }
        self.view.orthographic = orthographic;
        let view = &mut *self.view;
        view.view_animation = None;
        view.camera.set_orthographic(orthographic);
        view.camera.clip_to(view.scene_bounds);
    }

    /// The planes cutting the view: the sliced sketch's plane, else the sections'.
    #[must_use]
    pub fn clip(&self, mesh: &model_mesh::rich_mesh::RichMesh) -> scene::clip::Clip {
        use scene::clip::{section_clip, Clip};
        if let Some(frame) = self
            .view
            .last_sketch_frame
            .as_ref()
            .filter(|_| self.inbox.sketch_slice)
        {
            return Clip::slice(frame);
        }
        Clip::of(
            self.inbox
                .sections
                .iter()
                .filter_map(|s| section_clip(s, mesh)),
        )
    }

    /// Looks straight onto the active sketch's plane again after orbiting away.
    pub fn look_at_sketch(&mut self) {
        if let Some(frame) = self.view.last_sketch_frame.clone() {
            self.align_to_sketch(&frame);
        }
    }

    /// Looks straight onto `frame`, framing the scene or centering the origin of an empty one.
    pub fn align_to_sketch(&mut self, frame: &modeling_module::operation::sketch::ResolvedFrame) {
        let view = &mut *self.view;
        view.view_animation = None;
        view.camera.align_to(frame, view.scene_bounds);
        if self.view.scene_bounds.is_some() {
            self.fit_camera_to_scene();
        } else {
            self.frame_empty_sketch();
        }
    }

    /// Centers the camera's target in the free area, at the zoom of an empty sketch.
    pub(super) fn frame_empty_sketch(&mut self) {
        if let Some(height) = self.empty_sketch_height() {
            self.view.camera.projection = super::camera::Projection::Orthographic { height };
        }
        let frame = self.fit_frame();
        self.view.camera.center_in(frame);
        self.note_framed();
    }

    /// The view height at which the shorter side of the free area spans
    /// [`EMPTY_SKETCH_SPAN`], fewer millimeters where it has fewer pixels.
    fn empty_sketch_height(&self) -> Option<f32> {
        let frame = self.fit_frame();
        let shorter = (frame.width * self.inbox.view_size.width)
            .min(frame.height * self.inbox.view_size.height);
        (shorter > 0.0).then(|| {
            let span =
                (shorter * EMPTY_SKETCH_MM_PER_PX).clamp(EMPTY_SKETCH_SPAN.0, EMPTY_SKETCH_SPAN.1);
            span / shorter * self.inbox.view_size.height
        })
    }
}

/// How much smaller a view may be than the one a view was saved in and still count as the same size.
const WINDOW_SLACK_PX: f32 = 0.5;

/// How far the point the camera looks at may lie from the center of the free area and still count
/// as in it.
const AIM_SLACK_PX: f32 = 0.05;

/// How much a recall zooms out at a time while a corner of the scene its view showed is out of the
/// free area, and how often at most, which is about seven times as far.
const RECALL_STEP: f32 = 1.02;
const RECALL_STEPS: usize = 100;

/// Where a named view showed in the window it was saved in, in logical pixels of that window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewPlace {
    /// The free area (x, y, width, height), `None` for the whole view.
    pub frame: Option<[f32; 4]>,
    /// Where the point the camera looks at lay, `None` for the center of the free area.
    pub aim: Option<[f32; 2]>,
}

/// Whether `inner` lies in `area`, up to the slack of a window's size.
fn holds(area: iced::Rectangle, inner: iced::Rectangle) -> bool {
    inner.x >= area.x - WINDOW_SLACK_PX
        && inner.y >= area.y - WINDOW_SLACK_PX
        && inner.x + inner.width <= area.x + area.width + WINDOW_SLACK_PX
        && inner.y + inner.height <= area.y + area.height + WINDOW_SLACK_PX
}

/// Millimeters the shorter side of the free area spans in an empty sketch, at least and at most.
const EMPTY_SKETCH_SPAN: (f32, f32) = (100.0, 200.0);

/// Millimeters per pixel of an empty sketch between those spans.
const EMPTY_SKETCH_MM_PER_PX: f32 = 0.25;

fn view_of(camera: &Camera, orthographic: bool, window: iced::Size) -> SavedView {
    SavedView {
        target: camera.target.to_array(),
        yaw: camera.yaw,
        pitch: camera.pitch,
        roll: camera.roll,
        distance: camera.saved_distance(),
        orthographic,
        window: (window.width > 0.0 && window.height > 0.0)
            .then_some([window.width, window.height]),
        face_view: false,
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
    /// Edges, and flat faces where no edge is near.
    Rim,
    /// Faces, and shown datum planes where the model leaves them free.
    FacesOrDatums,
    /// Regions of visible sketches.
    Regions,
    /// Regions of visible sketches, and the Point of one without a region.
    Sections,
    /// Regions of visible sketches and planar faces.
    Profiles,
    /// Curves of visible sketches.
    Curves,
    /// Curves of visible sketches and edges.
    CurvesAndEdges,
    /// Points of visible sketches, or points on planar faces.
    Points,
    /// Points of visible sketches, circular edges and planar faces.
    Center,
    /// Points of visible sketches, corners and the centers of circular edges.
    ExactPoints,
    /// Origin planes, datum planes, and planar faces are pickable as a sketch plane.
    Plane,
    /// Like [`Self::Plane`], with curved faces too.
    PlanesOrFaces,
    /// Sketch lines, straight and circular edges, faces with an axis, datum planes and the origin axes.
    Axis,
    /// Whole instances, each click adding one to `selected_parts` or taking it out.
    Parts,
    /// Corners of the own model, where its edges end.
    Corners,
    /// Snap points of faces and edges, on own parts and instances.
    Snaps,
    /// Snap points of the part's own faces and edges, and with `planes` also shown datum and
    /// origin planes where the model leaves them free.
    PartSnaps {
        planes: bool,
    },
    /// Faces and edges of own parts and instances, or a snap point once the cursor is near it.
    Measure,
    /// Points on a reference image's plane, for calibrating its scale.
    Calibrate,
}

impl PickMode {
    /// Whether the origin planes show and pick, beside datum planes and faces or snaps.
    #[must_use]
    pub const fn offers_planes(self) -> bool {
        self.picks_planes() || matches!(self, Self::PartSnaps { planes: true })
    }

    /// Whether faces of a body pick on their own, so they light under the cursor also where the
    /// whole body is lit.
    pub(super) const fn picks_on_lit_bodies(self) -> bool {
        self.offers_planes() || matches!(self, Self::PartSnaps { .. })
    }

    /// Whether a click picks a plane or a face standing for one, and nothing else.
    pub(super) const fn picks_planes(self) -> bool {
        matches!(self, Self::Plane | Self::PlanesOrFaces)
    }

    /// Whether a face picks beside the planes.
    pub(super) const fn takes_face(self, planar: bool) -> bool {
        planar || matches!(self, Self::PlanesOrFaces)
    }
}

/// A face or edge picked for its snap point.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapPick {
    pub pick: SelectedPick,
    pub point: SnapPoint,
    /// The face an edge, vertex or circle snap was picked from.
    pub on: Option<SelectedPick>,
}

/// The instance `pick` lies on, `None` on the model's own geometry, and its
/// reference in the names of the part it lies on.
#[must_use]
pub fn part_reference(pick: &SelectedPick, built: &BuiltModel) -> Option<(Option<Uuid>, TopoRef)> {
    let name = &pick.name;
    if name.tag != NameTag::Inserted {
        return Some((None, pick.reference()));
    }
    let occurrence = built.occurrences.iter().find(|o| o.id == name.step)?;
    // An instance's references name its source's topology.
    let source = |n: &TopoName| n.parents.first().cloned();
    Some((
        Some(name.step),
        TopoRef {
            name: source(name)?,
            selector: RefSelector::Single,
            fingerprint: pick
                .fingerprint
                .transformed(&occurrence.placement.inverse()),
            adjacency: pick.adjacency.iter().filter_map(source).collect(),
        },
    ))
}

/// The pick showing the stored `reference` on `instance`, or on the model itself without one, `None` when
/// `built` lacks the instance.
fn stored_pick(
    instance: Option<Uuid>,
    reference: &TopoRef,
    built: &BuiltModel,
) -> Option<SelectedPick> {
    let Some(instance) = instance else {
        return Some(SelectedPick {
            name: reference.name.clone(),
            kind: reference.name.kind,
            fingerprint: reference.fingerprint,
            planar: true,
            adjacency: reference.adjacency.clone(),
            thread: None,
        });
    };
    let occurrence = built.occurrences.iter().find(|o| o.id == instance)?;
    Some(SelectedPick {
        name: placed_name(instance, &reference.name),
        kind: reference.name.kind,
        fingerprint: (occurrence.placed_reference(reference).fingerprint)
            .transformed(&occurrence.placement),
        planar: true,
        adjacency: reference
            .adjacency
            .iter()
            .map(|n| placed_name(instance, n))
            .collect(),
        thread: None,
    })
}

/// The model whose names references on `instance` use, `None` when `built` lacks the instance.
fn part_model(instance: Option<Uuid>, built: &BuiltModel) -> Option<&BuiltModel> {
    instance.map_or(Some(built), |instance| {
        built
            .occurrences
            .iter()
            .find(|o| o.id == instance)
            .map(|o| &*o.source)
    })
}

/// The vertex at end `end` of the edge `edge` names in `model`, 0 for its first vertex.
pub(super) fn vertex_at(model: &BuiltModel, edge: &TopoRef, end: u8) -> Option<TopoRef> {
    let (first, last) = model.names.resolve_single(edge)?.as_edge()?.endpoints()?;
    let vertex = Shape::from_vertex(if end == 0 { &first } else { &last });
    Some(TopoRef {
        name: model.names.name_of(&vertex)?.clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&vertex),
        adjacency: Vec::new(),
    })
}

fn placed_name(instance: Uuid, name: &TopoName) -> TopoName {
    TopoName {
        step: instance,
        kind: name.kind,
        tag: NameTag::Inserted,
        parents: vec![name.clone()],
    }
}

impl SnapPick {
    /// The picked snap in the names of the part it lies on, with its instance.
    fn geometry(
        &self,
        built: &BuiltModel,
    ) -> Option<(Option<Uuid>, SnapGeometry, Option<TopoRef>)> {
        let (instance, reference) = part_reference(&self.pick, built)?;
        let mut on = match &self.on {
            Some(face) => Some(part_reference(face, built)?.1),
            None => None,
        };
        let at = match self.point.kind {
            SnapKind::FaceCenter => SnapGeometry::FaceCenter(reference),
            SnapKind::CircleCenter => SnapGeometry::CircleCenter(reference),
            SnapKind::CylinderAxis => SnapGeometry::CylinderAxis(reference),
            // A cylinder end keeps the cylinder it was picked from as its own face.
            SnapKind::CylinderEnd => SnapGeometry::CylinderEnd {
                face: Box::new(on.take()?),
                rim: reference,
            },
            SnapKind::SphereCenter => SnapGeometry::SphereCenter(reference),
            SnapKind::EdgeMidpoint => SnapGeometry::EdgeMidpoint(reference),
            SnapKind::EdgeEnd(end) => SnapGeometry::Vertex {
                vertex: Box::new(vertex_at(part_model(instance, built)?, &reference, end)?),
                edge: reference,
            },
        };
        Some((instance, at, on))
    }

    /// The vertex a corner of the own model lies on, `None` for any other snap.
    #[must_use]
    pub fn vertex(&self, built: &BuiltModel) -> Option<TopoRef> {
        match self.geometry(built)? {
            (None, SnapGeometry::Vertex { vertex, .. }, _) => Some(*vertex),
            _ => None,
        }
    }

    /// The pick of the corner `vertex` names in the own model, `None` when `built` lacks it.
    #[must_use]
    pub fn of_vertex(vertex: &TopoRef, built: &BuiltModel) -> Option<Self> {
        let shape = built.names.resolve_single(vertex)?;
        let (edge, end) = built.shape.edges().find_map(|edge| {
            let ends: [_; 2] = edge.endpoints()?.into();
            let end = ends
                .iter()
                .position(|v| Shape::from_vertex(v).is_same(shape))?;
            Some((Shape::from_edge(&edge), u8::from(end == 1)))
        })?;
        let (x, y, z) = shape.as_vertex()?.get_coordinates();
        let edge = built.names.reference(&edge, &built.shape)?;
        Some(Self {
            pick: SelectedPick {
                name: edge.name,
                kind: SubshapeKind::Edge,
                fingerprint: edge.fingerprint,
                planar: true,
                adjacency: edge.adjacency,
                thread: None,
            },
            point: SnapPoint {
                kind: SnapKind::EdgeEnd(end),
                at: glam::Vec3::new(x as f32, y as f32, z as f32),
            },
            on: None,
        })
    }

    /// The joint snap on the picked instance. `None` when `built` lacks the
    /// instance or the pick lies on the model's own geometry.
    #[must_use]
    pub fn snap(&self, built: &BuiltModel) -> Option<Snap> {
        let (Some(instance), at, on) = self.geometry(built)? else {
            return None;
        };
        let part = built.occurrences.iter().find(|o| o.id == instance)?;
        let on = on.map(|face| part.stored_reference(&face));
        let at = at.map(|r| part.stored_reference(r));
        Some(Snap::new(instance, at, on).picked_in(built))
    }

    /// The snap as an Align of the part keeps it, `None` on an instance.
    #[must_use]
    pub fn align_pick(&self, built: &BuiltModel) -> Option<AlignPick> {
        let (None, at, on) = self.geometry(built)? else {
            return None;
        };
        Some(AlignPick::new(at, on, &built.names, &built.shape))
    }

    /// The picked snap's frame in `built`, `None` when its part or geometry is gone.
    #[must_use]
    pub fn frame(&self, built: &BuiltModel) -> Option<Isometry3<f64>> {
        let (instance, at, on) = self.geometry(built)?;
        let on = on.as_ref();
        let Some(instance) = instance else {
            return frame_at(&built.names, &built.shape, &at, on, FaceNormal::Outward).ok();
        };
        let part = built.occurrences.iter().find(|o| o.id == instance)?;
        let at = at.map(|r| part.stored_reference(r));
        let on = on.map(|face| part.stored_reference(face));
        part.frame_at(&at, on.as_ref(), FaceNormal::Outward).ok()
    }

    /// The pick showing a stored snap, `None` when `built` lacks its instance or geometry.
    #[must_use]
    pub fn of(snap: &Snap, built: &BuiltModel) -> Option<Self> {
        let snap = &snap.settled(built);
        let frame = snap.frame(built)?;
        Self::shown(
            Some(snap.instance),
            &snap.at,
            snap.on.as_ref(),
            &frame,
            built,
        )
    }

    /// The pick showing a stored pick of an Align, `None` when `built` lacks its geometry.
    #[must_use]
    pub fn of_align(pick: &AlignPick, built: &BuiltModel) -> Option<Self> {
        let frame = pick.frame(&built.names, &built.shape).ok()?;
        Self::shown(None, &pick.at, pick.on.as_deref(), &frame, built)
    }

    /// The pick of the snap `at` picked from `on`, which lies at `frame`.
    fn shown(
        instance: Option<Uuid>,
        at: &SnapGeometry,
        on: Option<&TopoRef>,
        frame: &Isometry3<f64>,
        built: &BuiltModel,
    ) -> Option<Self> {
        let (kind, reference) = match at {
            SnapGeometry::FaceCenter(r) => (SnapKind::FaceCenter, r),
            SnapGeometry::CircleCenter(r) => (SnapKind::CircleCenter, r),
            SnapGeometry::CylinderAxis(r) => (SnapKind::CylinderAxis, r),
            SnapGeometry::CylinderEnd { rim, .. } => (SnapKind::CylinderEnd, rim),
            SnapGeometry::SphereCenter(r) => (SnapKind::SphereCenter, r),
            SnapGeometry::EdgeMidpoint(r) => (SnapKind::EdgeMidpoint, r),
            SnapGeometry::Vertex { vertex, edge } => {
                let model = part_model(instance, built)?;
                let part = built.occurrences.iter().find(|o| Some(o.id) == instance);
                let placed = part.map_or_else(|| edge.clone(), |part| part.placed_reference(edge));
                let end = (0..2).find(|end| {
                    vertex_at(model, &placed, *end)
                        .is_some_and(|v| v.name == vertex.name || v.name.untwins_to(&vertex.name))
                })?;
                (SnapKind::EdgeEnd(end), edge)
            }
            SnapGeometry::Origin { .. } => return None,
        };
        // A rounded circle shows as the one that took its place.
        let source = part_model(instance, built)?;
        let rounded = source.names.rounded_rim(reference);
        let rounded = rounded.and_then(|rim| source.names.reference(rim.circle, &source.shape));
        let reference = rounded.as_ref().unwrap_or(reference);
        let on = match at {
            SnapGeometry::CylinderEnd { face, .. } => Some(&**face),
            _ => on,
        };
        let on = match on {
            Some(face) => Some(stored_pick(instance, face, built)?),
            None => None,
        };
        let at = frame.translation.vector;
        let at = glam::Vec3::new(at.x as f32, at.y as f32, at.z as f32);
        Some(Self {
            pick: stored_pick(instance, reference, built)?,
            point: SnapPoint { kind, at },
            on,
        })
    }
}

/// A picked point: a sketch point, a spot on a planar model face, or a corner or circle center.
#[derive(Debug, Clone, PartialEq)]
pub enum PointPick {
    Sketch {
        sketch: Uuid,
        point: Uuid,
    },
    /// Boxed: a face pick dwarfs the other variant.
    Face {
        face: Box<SelectedPick>,
        at: [f64; 3],
        /// The round edge whose center `at` is.
        round: Option<Box<SelectedPick>>,
    },
    /// A corner or the center of a circular edge.
    Model {
        point: PointRef,
    },
}

impl PointPick {
    /// The point as steps store it, `None` for a spot on a face.
    #[must_use]
    pub fn reference(&self) -> Option<PointRef> {
        match self {
            Self::Sketch { sketch, point } => Some(PointRef::SketchPoint {
                sketch: *sketch,
                point: *point,
            }),
            Self::Model { point } => Some(point.clone()),
            Self::Face { .. } => None,
        }
    }

    /// The pick showing the stored `point`.
    #[must_use]
    pub fn of(point: &PointRef) -> Self {
        match point {
            PointRef::SketchPoint { sketch, point } => Self::Sketch {
                sketch: *sketch,
                point: *point,
            },
            point => Self::Model {
                point: point.clone(),
            },
        }
    }
}
