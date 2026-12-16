//! Joints between instances: picking their snaps in the view, the face an
//! edge snap sits on, and what the Joint dialog says about them.

use crate::assembly::dialogs::{axis_index, edit_joint, Number, LIMITS};
use crate::assembly::document::joint_number;
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use assembly_module::session::{DraftItem, SessionChange};
use model_mesh::snap::SnapKind;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, SnapPick};
use occara::shape::Shape;
use uuid::Uuid;

/// A snap input of the Joint dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapField {
    First,
    Second,
}

impl SnapField {
    /// The field of a joint's snap at `index`, 0 for the first.
    pub const fn at(index: usize) -> Self {
        if index == 0 {
            Self::First
        } else {
            Self::Second
        }
    }

    /// What the Joints row and the Joint dialog say when the build found this snap by its position.
    pub fn found_by_position(self) -> String {
        format!("{} was found by its position, check it.", self.label())
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::First => "Snap 1",
            Self::Second => "Snap 2",
        }
    }

    pub const fn prompt(self) -> &'static str {
        match self {
            Self::First => "Click a face, edge or circle on the first part.",
            Self::Second => "Click a face, edge or circle on the part to join it to.",
        }
    }

    pub fn snap(self, joint: &Joint) -> Option<&Snap> {
        match self {
            Self::First => joint.first.as_deref(),
            Self::Second => joint.second.as_deref(),
        }
    }

    fn change(self, snap: Option<Snap>) -> JointChange {
        let snap = snap.map(Box::new);
        match self {
            Self::First => JointChange::SetFirst(snap),
            Self::Second => JointChange::SetSecond(snap),
        }
    }

    const fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

/// The joint axis a snap gets unless the user chose one: along an edge for edge and vertex snaps.
pub const fn default_axis(snap: &Snap) -> JointAxis {
    match snap.at {
        SnapGeometry::EdgeMidpoint(_) | SnapGeometry::Vertex { .. } => JointAxis::Y,
        _ => JointAxis::Z,
    }
}

/// The changes moving `joint` onto `axis`, its offset along the old axis carried over to the new one.
const fn switch_axis(joint: &Joint, axis: JointAxis) -> [JointChange; 2] {
    let mut offset = [0.0; 3];
    offset[axis_index(axis)] = joint.offset[axis_index(joint.axis)];
    [JointChange::SetAxis(axis), JointChange::SetOffset(offset)]
}

/// Where on its part a snap sits, as its chip names it.
pub const fn at_label(at: &SnapGeometry) -> &'static str {
    match at {
        SnapGeometry::FaceCenter(_) => "face center",
        SnapGeometry::CircleCenter(_) => "circle center",
        SnapGeometry::EdgeMidpoint(_) => "edge midpoint",
        SnapGeometry::CylinderAxis(_) => "cylinder axis",
        SnapGeometry::CylinderEnd { .. } => "cylinder end",
        SnapGeometry::Vertex { .. } => "corner",
        SnapGeometry::Origin { .. } => "origin",
    }
}

/// What a snap candidate is, as its label in the view names it.
pub const fn kind_label(kind: SnapKind) -> &'static str {
    match kind {
        SnapKind::FaceCenter => "Face center",
        SnapKind::CircleCenter => "Circle center",
        SnapKind::CylinderAxis => "Cylinder axis",
        SnapKind::CylinderEnd => "Cylinder end",
        SnapKind::EdgeMidpoint => "Edge midpoint",
        SnapKind::EdgeEnd(_) => "Corner",
    }
}

/// The edge an edge or vertex snap runs along.
const fn snap_edge(snap: &Snap) -> Option<&TopoRef> {
    match &snap.at {
        SnapGeometry::EdgeMidpoint(edge) | SnapGeometry::Vertex { edge, .. } => Some(edge),
        _ => None,
    }
}

/// The faces of `instance`'s source that touch `edge`, as references in the source's names.
fn faces_along(model: &BuiltModel, instance: Uuid, edge: &TopoRef) -> Vec<TopoRef> {
    let Some(source) = model
        .occurrences
        .iter()
        .find(|o| o.id == instance)
        .map(|o| &o.source)
    else {
        return Vec::new();
    };
    let Some(edge) = source.names.resolve_single(edge) else {
        return Vec::new();
    };
    source
        .shape
        .faces()
        .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
        .filter_map(|f| source.names.reference(&Shape::from_face(&f), &source.shape))
        .collect()
}

/// The corners of a box around a shape, tight or loose.
type BoxOf = fn(&occara::shape::Shape) -> Option<([f64; 3], [f64; 3])>;

impl AssemblyWorkspace {
    /// Opens a new joint dialog picking its first snap, or joining the origins of two selected parts.
    pub(crate) fn add_joint(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_some() || Self::assembly(&cx.read()).instances().len() < 2 {
            return;
        }
        self.picker = None;
        self.close_analysis(&cx.read());
        let (first, second) = Self::selected_origins(&cx.read()).unzip();
        let seeded = first.is_some();
        let joint = Joint {
            id: Uuid::new_v4(),
            name: Self::next_joint_name(&cx.read(), JointKind::Rigid),
            first: first.map(Box::new),
            second: second.map(Box::new),
            flip: seeded,
            ..Joint::default()
        };
        self.open_draft(cx, DraftItem::Joint(joint), true, false);
        if seeded {
            Self::select_instance(&cx.read(), None);
        } else {
            self.activate_field(&cx.read(), SnapField::First);
        }
    }

    /// The origins of the two selected parts, a grounded one second so the other moves onto it.
    fn selected_origins(cx: &ViewCx<'_>) -> Option<(Snap, Snap)> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let [a, b] = state.view.selected_parts[..] else {
            return None;
        };
        let assembly = Self::assembly(cx);
        let (a_grounded, b_grounded) = (
            assembly.instance(a)?.grounded,
            assembly.instance(b)?.grounded,
        );
        let (first, second) = if a_grounded && !b_grounded {
            (b, a)
        } else {
            (a, b)
        };
        let origin =
            |instance| Snap::new(instance, SnapGeometry::Origin { axis: WorldAxis::Z }, None);
        Some((origin(first), origin(second)))
    }

    /// Opens the dialog of a committed joint.
    pub(crate) fn edit_joint(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        let Some(joint) = Self::assembly(&cx.read()).joint(id).cloned() else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::Joint(joint), false, false);
        self.axis_chosen = true;
    }

    /// Sends snap picks in the view to `field`, the draft's own snaps showing as markers.
    pub(crate) fn activate_field(&mut self, cx: &ViewCx<'_>, field: SnapField) {
        let Some(joint) = Self::draft_joint(cx) else {
            return;
        };
        self.field = Some(field);
        let model = Self::shown_model(cx);
        let picks: Vec<SnapPick> = [joint.first.as_deref(), joint.second.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|snap| SnapPick::of(snap, model.as_deref()?))
            .collect();
        self.shown_picks.clone_from(&picks);
        let skip = Self::snaps_skip(cx, joint, field);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Snaps;
                s.view.selected = Shared::default();
                s.view.selected_parts.clear();
                s.view.picked_snaps = picks;
                s.inbox.snaps_skip = skip;
            });
    }

    /// The part of the other field's snap, which picks into `field` pass over while another part
    /// shows.
    fn snaps_skip(cx: &ViewCx<'_>, joint: &Joint, field: SnapField) -> Option<Uuid> {
        let hidden = &Self::session(cx).hidden;
        field.other().snap(joint).map(|s| s.instance).filter(|&id| {
            Self::instances(cx)
                .iter()
                .any(|i| i.id != id && !hidden.contains(&i.id))
        })
    }

    pub(crate) fn deactivate_field(&mut self, cx: &ViewCx<'_>) {
        if self.field.take().is_none() {
            return;
        }
        self.shown_picks.clear();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Normal;
                s.view.picked_snaps.clear();
                s.inbox.snaps_skip = None;
                s.view.hovered_snap = None;
                s.view.hovered_snap_pick = None;
                s.view.snap_candidates.clear();
            });
    }

    /// Takes a snap clicked in the view into the active field, then moves on to the empty one.
    pub(crate) fn sync_field(&mut self, cx: &mut Cx<'_>) {
        let Some(field) = self.field else {
            return;
        };
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            self.deactivate_field(&cx.read());
            return;
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        if state.inbox.pick_mode != PickMode::Snaps {
            self.field = None;
            self.shown_picks.clear();
            return;
        }
        let skip = Self::snaps_skip(&cx.read(), &joint, field);
        if state.inbox.snaps_skip != skip {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.snaps_skip = skip);
        }
        if state.view.picked_snaps == self.shown_picks {
            return;
        }
        let clicked = state
            .view
            .picked_snaps
            .iter()
            .find(|p| !self.shown_picks.contains(p))
            .cloned();
        let model = state.view.model.as_ref().map(|m| m.0.clone());
        let snap = clicked
            .as_ref()
            .and_then(|pick| pick.snap(model.as_deref()?));
        let changes = if let Some(snap) = snap {
            if field.other().snap(&joint).map(|s| s.instance) == Some(snap.instance) {
                let name = Self::instance_name(&cx.read(), snap.instance);
                cx.request(workspace::Request::Notice(format!(
                    "Both snaps would be on {name}. Pick this one on another part."
                )));
                self.activate_field(&cx.read(), field);
                return;
            }
            let mut changes = vec![field.change(Some(snap.clone()))];
            if field == SnapField::Second && !self.axis_chosen && joint.axis != default_axis(&snap)
            {
                changes.extend(switch_axis(&joint, default_axis(&snap)));
            }
            changes
        } else {
            // A click on the field's own marker picks its snap again, so a snap saved before
            // `Snap::oriented` reads the face normal from then on. Other markers unpick nothing.
            let picked_again = field.snap(&joint).filter(|stored| {
                clicked.is_none()
                    && !stored.oriented
                    && model
                        .as_deref()
                        .and_then(|m| SnapPick::of(stored, m))
                        .is_some_and(|own| !state.view.picked_snaps.contains(&own))
            });
            let Some(stored) = picked_again else {
                self.activate_field(&cx.read(), field);
                return;
            };
            vec![field.change(Some(Snap {
                oriented: true,
                ..stored.clone()
            }))]
        };
        self.edit_draft(
            cx,
            None,
            changes.into_iter().map(|c| edit_joint(&joint, c)).collect(),
        );
        let joint = Self::draft_joint(&cx.read()).cloned().unwrap_or(joint);
        if field.other().snap(&joint).is_none() {
            self.activate_field(&cx.read(), field.other());
        } else {
            self.deactivate_field(&cx.read());
            self.joined_fit = true;
        }
    }

    /// Empties `field` and picks into it.
    pub(crate) fn clear_snap(&mut self, cx: &mut Cx<'_>, field: SnapField) {
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            return;
        };
        if field.snap(&joint).is_some() {
            self.edit_draft(cx, None, vec![edit_joint(&joint, field.change(None))]);
        }
        self.activate_field(&cx.read(), field);
    }

    /// Puts the edge snap of `field` on the other face along its edge.
    pub(crate) fn use_other_face(&mut self, cx: &mut Cx<'_>, field: SnapField) {
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            return;
        };
        let Some(snap) = field.snap(&joint).cloned() else {
            return;
        };
        let (Some(edge), Some(model)) = (snap_edge(&snap), Self::shown_model(&cx.read())) else {
            return;
        };
        let current = snap.on.as_ref().map(|on| on.name.clone());
        let Some(other) = faces_along(&model, snap.instance, edge)
            .into_iter()
            .find(|face| Some(&face.name) != current.as_ref())
        else {
            return;
        };
        let snap = Snap {
            on: Some(other),
            ..snap
        };
        self.edit_draft(cx, None, vec![edit_joint(&joint, field.change(Some(snap)))]);
        if let Some(active) = self.field {
            self.activate_field(&cx.read(), active);
        }
    }

    pub(crate) fn set_joint_kind(&mut self, cx: &mut Cx<'_>, kind: JointKind) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let DraftItem::Joint(joint) = &draft.draft.item else {
            return;
        };
        if joint.kind == kind {
            return;
        }
        let mut changes = vec![JointChange::SetKind(kind)];
        // A joint keeps its default name in step with its type until the user renames it.
        let read = cx.read();
        let committed = Self::assembly(&read).joint(joint.id);
        let default = |kind| match committed {
            Some(c) if c.kind == kind => c.name.clone(),
            _ => Self::next_joint_name(&read, kind),
        };
        if committed.is_none_or(|c| joint_number(&c.name, c.kind).is_some())
            && joint.name == default(joint.kind)
        {
            changes.push(JointChange::Rename(default(kind)));
        }
        let joint = joint.clone();
        self.edit_draft(
            cx,
            None,
            changes.into_iter().map(|c| edit_joint(&joint, c)).collect(),
        );
    }

    pub(crate) fn set_joint_axis(&mut self, cx: &mut Cx<'_>, axis: JointAxis) {
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            return;
        };
        self.axis_chosen = true;
        self.numbers.clear();
        if joint.axis != axis {
            let changes = switch_axis(&joint, axis);
            self.edit_draft(
                cx,
                None,
                changes.into_iter().map(|c| edit_joint(&joint, c)).collect(),
            );
        }
    }

    pub(crate) fn toggle_joint_flip(&mut self, cx: &mut Cx<'_>) {
        if let Some(joint) = Self::draft_joint(&cx.read()).cloned() {
            self.edit_draft(
                cx,
                None,
                vec![edit_joint(&joint, JointChange::SetFlip(!joint.flip))],
            );
        }
    }

    pub(crate) fn toggle_joint_limit(&mut self, cx: &mut Cx<'_>, number: Number) {
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            return;
        };
        let item = DraftItem::Joint(joint.clone());
        let mut limits = joint.limits;
        let Some(bound) = number.limit(&mut limits) else {
            return;
        };
        self.numbers.retain(|n, _| {
            *n != number.limited() && (!LIMITS.contains(n) || n.limited() != number.limited())
        });
        if bound.take().is_none() {
            *bound = number.limited().get(&item);
            self.number_target = Some(number);
        } else if self.number_target == Some(number) {
            self.number_target = None;
        }
        self.edit_draft(
            cx,
            None,
            vec![edit_joint(&joint, JointChange::SetLimits(limits))],
        );
    }

    /// The instance the build moved for the drafted or listed joint `id`.
    pub(crate) fn moved_by(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<Uuid> {
        self.built(cx)?
            .joint_moves
            .iter()
            .find(|(joint, _)| *joint == id)
            .and_then(|(_, moved)| *moved)
    }

    /// The corners of the box `around` the part the build moved for joint `id`, where the view shows them.
    pub(crate) fn moved_corners(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
        around: BoxOf,
    ) -> Vec<glam::Vec3> {
        let Some(built) = self.built(cx) else {
            return Vec::new();
        };
        let moved = self.moved_by(cx, id);
        built
            .model
            .occurrences
            .iter()
            .find(|o| Some(o.id) == moved)
            .map_or_else(Vec::new, |occurrence| box_corners(occurrence, around))
    }

    /// What a snap chip shows: the part, where on it, and "moves" for the part the joint moves.
    pub(crate) fn snap_summary(
        &self,
        cx: &ViewCx<'_>,
        joint: &Joint,
        field: SnapField,
    ) -> Option<String> {
        let snap = field.snap(joint)?;
        let at = at_label(&snap.at);
        let name = Self::instance_name(cx, snap.instance);
        let moves = self.moved_by(cx, joint.id) == Some(snap.instance)
            && field.other().snap(joint).is_some();
        Some(if moves {
            format!("{name}: {at}, moves")
        } else {
            format!("{name}: {at}")
        })
    }

    /// The name of the face an edge or vertex snap of `field` sits on, by where it faces in its part.
    pub(crate) fn snap_face_name(
        cx: &ViewCx<'_>,
        joint: &Joint,
        field: SnapField,
    ) -> Option<String> {
        let snap = field.snap(joint)?;
        snap_edge(snap)?;
        let on = snap.on.as_ref()?;
        let model = Self::shown_model(cx)?;
        let index = faces_along(&model, snap.instance, snap_edge(snap)?)
            .iter()
            .position(|face| face.name == on.name)?;
        let source = &model
            .occurrences
            .iter()
            .find(|o| o.id == snap.instance)?
            .source;
        let normal = modeling_module::snap::frame_at(
            &source.names,
            &source.shape,
            &snap.at,
            snap.on.as_ref(),
            snap.face_normal(),
        )
        .ok()
        .map(|frame| frame * nalgebra::Vector3::z());
        Some(normal.map_or_else(
            || format!("face {}", index + 1),
            |n| format!("the {} face", facing(n)),
        ))
    }

    /// Whether the build seated a boss in a hole, said only once both snaps are picked and one is a cylinder end.
    pub(crate) fn seat_note(&self, cx: &ViewCx<'_>, joint: &Joint) -> Option<&'static str> {
        let (Some(first), Some(second)) = (&joint.first, &joint.second) else {
            return None;
        };
        let ends = [first, second]
            .into_iter()
            .any(|snap| matches!(snap.at, SnapGeometry::CylinderEnd { .. }));
        let seated = self.built(cx)?.seated.contains(&joint.id);
        ends.then_some(if seated {
            "Seated in the hole"
        } else {
            "Not seated in a hole"
        })
    }

    /// Which pick or fix the joint draft still needs, `None` when it can be accepted.
    pub(crate) fn joint_blocker(&self, cx: &ViewCx<'_>, joint: &Joint) -> Option<String> {
        let (Some(first), Some(second)) = (&joint.first, &joint.second) else {
            return Some(
                icara::pointer::tap_word(if joint.first.is_none() {
                    "Click a snap on the first part."
                } else {
                    "Click a snap on the part to join it to."
                })
                .into(),
            );
        };
        if first.instance == second.instance {
            return Some("Pick a snap on another part.".into());
        }
        let failed = self
            .built(cx)
            .is_some_and(|b| b.joint_errors.iter().any(|(j, _)| *j == joint.id));
        // An empty reason blocks Accept without a line, the status block names the error.
        failed.then(String::new)
    }

    /// Joint snaps, preview and markers follow the open draft after every message.
    pub(crate) fn sync_joint_draft(&self, cx: &mut Cx<'_>) {
        let picking = self.field.is_some();
        if let Some(draft) = Self::draft(&cx.read()) {
            let joint = matches!(draft.draft.item, DraftItem::Joint(_));
            // Picking shows the parts where they are, so snaps stay under the cursor.
            if joint && draft.draft.preview == picking && !Self::preview_held(&cx.read()) {
                Self::commit_session(cx, SessionChange::SetDraftPreview(!picking));
            }
        }
        let outlined: Vec<Uuid> = match (Self::draft_joint(&cx.read()), self.hovered_joint) {
            (Some(joint), _) => self.moved_by(&cx.read(), joint.id).into_iter().collect(),
            (None, Some(hovered)) => {
                Self::assembly(&cx.read())
                    .joint(hovered)
                    .map_or_default(|j| {
                        [j.first.as_deref(), j.second.as_deref()]
                            .into_iter()
                            .flatten()
                            .map(|s| s.instance)
                            .collect()
                    })
            }
            (None, None) => self
                .analysis
                .interference_outlined()
                .map_or_default(Vec::from),
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.outlined_parts != outlined {
                    s.inbox.outlined_parts = outlined;
                }
            });
    }
}

/// The view a face with outward normal `n` faces most, as the view cube names it.
fn facing(n: nalgebra::Vector3<f64>) -> &'static str {
    let [x, y, z] = [n.x, n.y, n.z];
    if z.abs() >= x.abs() && z.abs() >= y.abs() {
        if z > 0.0 {
            "top"
        } else {
            "bottom"
        }
    } else if x.abs() >= y.abs() {
        if x > 0.0 {
            "right"
        } else {
            "left"
        }
    } else if y > 0.0 {
        "back"
    } else {
        "front"
    }
}

/// The corners of the box `around` the part `occurrence` places, where the view shows them.
pub fn box_corners(
    occurrence: &modeling_module::occurrence::Occurrence,
    around: BoxOf,
) -> Vec<glam::Vec3> {
    let Some((min, max)) = around(&occurrence.source.shape) else {
        return Vec::new();
    };
    (0..8)
        .map(|corner| {
            let pick = |axis: usize| {
                if corner >> axis & 1 == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            };
            let world = occurrence.placement * nalgebra::Point3::new(pick(0), pick(1), pick(2));
            glam::DVec3::new(world.x, world.y, world.z).as_vec3()
        })
        .collect()
}
