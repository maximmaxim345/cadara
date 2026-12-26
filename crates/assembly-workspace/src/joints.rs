//! Joints between instances: picking their snaps in the view, the face an
//! edge snap sits on, and what the Joint dialog says about them. The joint fields of the Motion
//! link dialog pick by the same field state.

use crate::dialogs::{edit_joint, Number, LIMITS};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::interference::PieceId;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::tool::joint::{JointBlocker, SnapRefusal};
use model_mesh::rich_mesh::GhostMesh;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, SnapPick};
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

pub use assembly_module::tool::joint::SnapField;

/// The edge an edge or vertex snap runs along.
const fn snap_edge(snap: &Snap) -> Option<&TopoRef> {
    match &snap.at {
        SnapGeometry::EdgeMidpoint(edge) | SnapGeometry::Vertex { edge, .. } => Some(edge),
        _ => None,
    }
}

/// The faces of `instance`'s source that touch the stored `edge`, as an instance stores them.
fn faces_along(model: &BuiltModel, instance: Uuid, edge: &TopoRef) -> Vec<TopoRef> {
    let Some(part) = model.occurrences.iter().find(|o| o.id == instance) else {
        return Vec::new();
    };
    let source = &part.source;
    let Some(edge) = source.names.resolve_single(&part.placed_reference(edge)) else {
        return Vec::new();
    };
    source
        .shape
        .faces()
        .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
        .filter_map(|f| source.names.reference(&Shape::from_face(&f), &source.shape))
        .map(|face| part.stored_reference(&face))
        .collect()
}

/// The corners of a box around a shape, tight or loose.
type BoxOf = fn(&modeling_module::persistent_data::BuiltModel) -> Option<([f64; 3], [f64; 3])>;

impl AssemblyWorkspace {
    /// Opens a new joint dialog picking its first snap, or joining the origins of two selected parts.
    pub(crate) fn add_joint(&mut self, cx: &mut Cx<'_>) {
        if !Self::tool(&cx.read()).can_add_joint() {
            return;
        }
        self.picker = None;
        self.close_analysis(&cx.read());
        let selected = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.view.selected_parts.clone());
        let Some(joint) = Self::tool(&cx.read()).new_joint(&selected) else {
            return;
        };
        let seeded = joint.first.is_some();
        self.open_draft(cx, DraftItem::Joint(joint), true, false);
        if seeded {
            Self::select_instance(&cx.read(), None);
        } else {
            self.activate_field(&cx.read(), SnapField::First);
        }
    }

    /// Opens the dialog of a committed joint.
    pub(crate) fn edit_joint(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let shown = self.cache.shown_landed(read.view, self.data);
        let built = self.built(&read).filter(|_| shown);
        let Some(writes) = Self::tool(&read).open_joint(id, built.as_deref()) else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_dialog(cx, true, writes);
        self.joint_dialog.axis_chosen = true;
        self.joint_dialog.flip_chosen = true;
    }

    /// Sends snap picks in the view to `field`, the draft's own snaps showing as markers. A joint
    /// field of a motion link takes the parts the view selects.
    pub(crate) fn activate_field(&mut self, cx: &ViewCx<'_>, field: SnapField) {
        if Self::draft_link(cx).is_some() {
            self.field = Some(field);
            return;
        }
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
        let refused = self.snaps_refused(cx, field);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Snaps;
                s.view.selected = Shared::default();
                s.view.clear_parts();
                s.view.picked_snaps = picks;
                s.inbox.snaps_skip = skip;
                s.inbox.snaps_refused = refused;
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

    /// The copies whose snaps `field` refuses, which offer none.
    fn snaps_refused(&self, cx: &ViewCx<'_>, field: SnapField) -> Vec<Uuid> {
        let tool = Self::tool(cx);
        let refused = |id: &Uuid| {
            let refusal = tool.snap_refusal(field, *id);
            matches!(refusal, Some(SnapRefusal::BothCopies { .. }))
        };
        self.built(cx).map_or_default(|built| {
            let copies = built.copies.iter().map(|c| c.id);
            copies.filter(refused).collect()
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
                s.inbox.snaps_refused.clear();
                s.view.hovered_snap = None;
                s.view.hovered_snap_pick = None;
                s.view.snap_candidates.clear();
            });
    }

    /// Takes a snap clicked in the view into the active field, then moves on to the empty one.
    pub(crate) fn sync_field(&mut self, cx: &mut Cx<'_>) {
        let Some(field) = self
            .field
            .filter(|_| Self::draft_link(&cx.read()).is_none())
        else {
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
        let refused = self.snaps_refused(&cx.read(), field);
        if state.inbox.snaps_skip != skip || state.inbox.snaps_refused != refused {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.snaps_skip = skip;
                    s.inbox.snaps_refused = refused;
                });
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
        let edits = if let Some(snap) = snap {
            let read = cx.read();
            let picked =
                Self::tool(&read).pick_snap(&mut self.joint_dialog, model.as_deref(), field, snap);
            match picked {
                Ok(edits) => edits,
                Err(refusal) => {
                    let (SnapRefusal::SamePart { instance }
                    | SnapRefusal::BothCopies { copy: instance }) = refusal;
                    let name = Self::instance_name(&cx.read(), instance);
                    cx.request(workspace::Request::Notice(refusal.message(&name)));
                    self.activate_field(&cx.read(), field);
                    return;
                }
            }
        } else {
            let unpicked = |snap: &Snap| {
                clicked.is_none()
                    && model
                        .as_deref()
                        .and_then(|m| SnapPick::of(snap, m))
                        .is_some_and(|pick| !state.view.picked_snaps.contains(&pick))
            };
            // A click on the other field's marker picks a snap on that field's part.
            if let Some(other) = field.other().snap(&joint).filter(|other| unpicked(other)) {
                let refusal = SnapRefusal::SamePart {
                    instance: other.instance,
                };
                let name = Self::instance_name(&cx.read(), other.instance);
                cx.request(workspace::Request::Notice(refusal.message(&name)));
                self.activate_field(&cx.read(), field);
                return;
            }
            // A click on the field's own marker picks its snap again, which settles a repaired
            // snap, gives one saved by an older build what it lacks and a turned one the frame of
            // its geometry. Others unpick nothing.
            let picked_again = field.snap(&joint).filter(|stored| unpicked(stored));
            let picked_again = picked_again.and_then(|stored| {
                let fresh = Snap {
                    oriented: true,
                    turned: None,
                    ..stored.picked_in(model.as_deref()?)
                };
                (fresh != *stored).then_some(fresh)
            });
            let Some(fresh) = picked_again else {
                self.activate_field(&cx.read(), field);
                return;
            };
            let change = field.change(Some(fresh));
            vec![edit_joint(&joint, change)]
        };
        self.edit_draft(cx, None, edits);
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
        let read = cx.read();
        let edits = if Self::draft_link(&read).is_some() {
            Self::tool(&read).clear_linked(field.index())
        } else if Self::draft_joint(&read).is_some() {
            Self::tool(&read).clear_snap(field)
        } else {
            return;
        };
        self.edit_draft(cx, None, edits);
        self.activate_field(&cx.read(), field);
    }

    /// Puts the edge snap of `field` on the other face along its edge.
    pub(crate) fn use_other_face(&mut self, cx: &mut Cx<'_>, field: SnapField) {
        let Some(joint) = Self::draft_joint(&cx.read()).cloned() else {
            return;
        };
        let Some(stored) = field.snap(&joint).cloned() else {
            return;
        };
        let Some(model) = Self::shown_model(&cx.read()) else {
            return;
        };
        let snap = stored.settled(&model);
        let (Some(edge), current) = (snap_edge(&snap), snap.on.as_ref().map(|on| &on.name)) else {
            return;
        };
        let Some(other) = faces_along(&model, snap.instance, edge)
            .into_iter()
            .find(|face| Some(&face.name) != current)
        else {
            return;
        };
        let turned = Snap {
            on: Some(other),
            turned: None,
            ..snap
        }
        .picked_in(&model);
        // Only the face is new, an edge that was repaired still has to be checked.
        let snap = Snap {
            on: turned.on,
            turned: None,
            ..stored
        };
        self.edit_draft(cx, None, vec![edit_joint(&joint, field.change(Some(snap)))]);
        if let Some(active) = self.field {
            self.activate_field(&cx.read(), active);
        }
    }

    pub(crate) fn set_joint_kind(&mut self, cx: &mut Cx<'_>, kind: JointKind) {
        let edits = Self::tool(&cx.read()).with_kind(kind);
        // A text typed for a number the new motion resets would put it back.
        self.numbers.clear();
        self.edit_draft(cx, None, edits);
    }

    pub(crate) fn set_joint_axis(&mut self, cx: &mut Cx<'_>, axis: JointAxis) {
        if Self::draft_joint(&cx.read()).is_none() {
            return;
        }
        let edits = Self::tool(&cx.read()).with_axis(&mut self.joint_dialog, axis);
        self.numbers.clear();
        self.edit_draft(cx, None, edits);
    }

    pub(crate) fn toggle_joint_flip(&mut self, cx: &mut Cx<'_>) {
        let edits = Self::tool(&cx.read()).flipped(&mut self.joint_dialog);
        self.edit_draft(cx, None, edits);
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
        // Unchecking the last one folds no row away.
        cx.shared.limits_open = true;
        self.numbers.retain(|n, _| {
            *n != number.limited() && (!LIMITS.contains(n) || n.limited() != number.limited())
        });
        if bound.take().is_none() {
            *bound = self
                .closing_value(&cx.read(), number.limited())
                .or_else(|| number.limited().get(&item));
            self.number_target = Some(number);
        } else if icara::focus::shown().is_some() {
            // The ring stays on its box, where a digit checks it again.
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

    /// What a snap chip shows: the part, where on it, and "moves" for the part the joint moves,
    /// with the length of its end a cut keeps, the part's instance number and all after it.
    pub(crate) fn snap_summary(
        &self,
        cx: &ViewCx<'_>,
        joint: &Joint,
        field: SnapField,
    ) -> Option<(String, usize)> {
        let snap = field.snap(joint)?;
        let at = snap.at.label();
        let name = Self::instance_name(cx, snap.instance);
        let moves = self.moved_by(cx, joint.id) == Some(snap.instance)
            && field.other().snap(joint).is_some();
        let summary = if moves {
            format!("{name}: {at}, moves")
        } else {
            format!("{name}: {at}")
        };
        let kept = summary.len() - name.len() + number_suffix(&name).len();
        Some((summary, kept))
    }

    /// The name of the face an edge or vertex snap of `field` sits on, by where it faces in its part.
    pub(crate) fn snap_face_name(
        cx: &ViewCx<'_>,
        joint: &Joint,
        field: SnapField,
    ) -> Option<String> {
        let model = Self::shown_model(cx)?;
        let snap = field.snap(joint)?.settled(&model);
        let on = snap.on.as_ref()?;
        let index = faces_along(&model, snap.instance, snap_edge(&snap)?)
            .iter()
            .position(|face| face.name == on.name)?;
        let part = (model.occurrences.iter()).find(|o| o.id == snap.instance)?;
        let normal = snap
            .frame_on(part)
            .ok()
            .map(|frame| part.placement.inverse() * frame * nalgebra::Vector3::z());
        Some(normal.map_or_else(
            || format!("face {}", index + 1),
            |n| format!("the {} face", facing(n)),
        ))
    }

    /// Says that the build seated a boss in a hole, which Flip turns out of it. It says nothing of
    /// a joint that seats none, which can be right too, like a bolt whose head lies on the rim.
    pub(crate) fn seat_note(&self, cx: &ViewCx<'_>, joint: &Joint) -> Option<&'static str> {
        let seated = self.built(cx)?.seated.contains(&joint.id) && !joint.flip;
        seated.then_some(modeling_module::snap::SEATED)
    }

    /// What `joint` lets its parts do, like "Arm turns on Bracket".
    pub(crate) fn motion_note(&self, cx: &ViewCx<'_>, joint: &Joint) -> Option<String> {
        let parts = [joint.first.as_deref()?, joint.second.as_deref()?].map(|snap| snap.instance);
        let [moved, on] = match self.moved_by(cx, joint.id) {
            Some(moved) if moved == parts[1] => [parts[1], parts[0]],
            _ => parts,
        };
        let does = match joint.kind {
            JointKind::Rigid => "is fixed to",
            JointKind::Revolute => "turns on",
            JointKind::Slider => "slides on",
            JointKind::Cylindrical => "turns and slides on",
            JointKind::Planar => "slides and turns flat on",
            JointKind::Ball => "swivels on",
        };
        let [moved, on] = [moved, on].map(|part| Self::instance_name(cx, part));
        let seated = self.seat_note(cx, joint);
        let seated = seated.map_or_default(|note| format!(". {note}"));
        Some(format!("{moved} {does} {on}{seated}"))
    }

    /// Which pick or fix the joint draft still needs, `None` when it can be accepted.
    pub(crate) fn joint_blocker(&self, cx: &ViewCx<'_>) -> Option<String> {
        let blocker = Self::tool(cx).joint_blocker(None).or_else(|| {
            (!self.drafted_joint_errors(cx).is_empty()).then_some(JointBlocker::Failed)
        })?;
        Some(icara::pointer::tap_word(blocker.message()).into())
    }

    /// The errors of the drafted joint in the last build that held it. While a field picks, the
    /// view builds without the joint, so they hold only as long as the joint stands as it did then.
    pub(crate) fn drafted_joint_errors(&self, cx: &ViewCx<'_>) -> Vec<JointError> {
        let (Some(joint), Some(draft)) = (Self::draft_joint(cx), Self::draft(cx)) else {
            return Vec::new();
        };
        self.checked_now(cx)
            .or_else(|| self.checked_joint.clone())
            .filter(|(checked, _)| {
                checked.id == joint.id && (draft.draft.preview || checked == joint)
            })
            .map_or_default(|(_, errors)| errors)
    }

    /// Whether `built` holds the drafted joint. An edited joint keeps its id, so a build of the
    /// stored joint, which stands in while a slow build of the draft runs, is not one of the draft.
    fn holds_draft_joint(cx: &ViewCx<'_>, built: &BuiltAssembly) -> bool {
        Self::draft_joint(cx)
            .zip(built.drafted_joint.as_ref())
            .is_some_and(|(joint, held)| joint.id == held.id)
    }

    /// The drafted joint as the shown build holds it, with its errors there.
    fn checked_now(&self, cx: &ViewCx<'_>) -> Option<(Joint, Vec<JointError>)> {
        let built = self.built(cx).filter(|b| Self::holds_draft_joint(cx, b))?;
        let joint = built.drafted_joint.clone()?;
        let errors = built
            .joint_errors
            .iter()
            .filter(|(id, _)| *id == joint.id)
            .map(|(_, e)| e.clone())
            .collect();
        Some((joint, errors))
    }

    /// Notes the drafted joint and its errors whenever a build with it shows.
    fn note_checked_joint(&mut self, cx: &ViewCx<'_>) {
        if Self::draft_joint(cx).is_none() {
            self.checked_joint = None;
        } else if let Some(checked) = self.checked_now(cx) {
            self.checked_joint = Some(checked);
        }
    }

    /// The part of the drafted joint's first snap while it is grounded itself.
    pub(crate) fn grounded_first(cx: &ViewCx<'_>) -> Option<Uuid> {
        let first = Self::draft_joint(cx)?.first.as_ref()?.instance;
        let assembly = Self::assembly(cx);
        assembly.instance(first)?.grounded.then_some(first)
    }

    /// Joint snaps, preview and markers follow the open draft after every message.
    pub(crate) fn sync_joint_draft(&mut self, cx: &mut Cx<'_>) {
        self.note_checked_joint(&cx.read());
        let picking = self.field.is_some();
        if let Some(draft) = Self::draft(&cx.read()) {
            let joint = matches!(draft.draft.item, DraftItem::Joint(_));
            // Picking shows the parts where they are, so snaps stay under the cursor.
            if joint && draft.draft.preview == picking && !Self::preview_held(&cx.read()) {
                Self::commit_session(cx, SessionChange::SetDraftPreview(!picking));
            }
        }
        let pattern = self.pattern_outlined(&cx.read());
        let link = Self::draft_link(&cx.read()).cloned().or_else(|| {
            let hovered = self.hovered_joint?;
            Self::assembly(&cx.read()).motion_link(hovered).cloned()
        });
        let link_shown = link.clone();
        let outlined: Vec<Uuid> = match (Self::draft_joint(&cx.read()), self.hovered_joint) {
            _ if pattern.is_some() => pattern.unwrap_or_default(),
            (Some(joint), _) => self.moved_by(&cx.read(), joint.id).into_iter().collect(),
            _ if link.is_some() => link.map_or_default(|link| self.linked_parts(&cx.read(), &link)),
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
                .into_iter()
                .flatten()
                .filter_map(|piece| match piece {
                    PieceId::Instance(id) => Some(*id),
                    PieceId::Body(_) => None,
                })
                .collect(),
        };
        let arrows = link_shown.map_or_default(|link| self.way_arrows(&cx.read(), &link));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.outlined_parts != outlined {
                    s.inbox.outlined_parts = outlined;
                }
                if s.inbox.way_arrows != arrows {
                    s.inbox.way_arrows = arrows;
                }
            });
        self.sync_conflict_ghost(cx);
    }

    /// Shows where the drafted joint alone would place its part while it conflicts.
    fn sync_conflict_ghost(&mut self, cx: &Cx<'_>) {
        let wanted = Self::draft_joint(&cx.read()).and_then(|joint| {
            let built = self
                .built(&cx.read())
                .filter(|b| self.field.is_none() && Self::holds_draft_joint(&cx.read(), b))?;
            let (_, part, placement) = built.conflicts.iter().find(|(id, ..)| *id == joint.id)?;
            let occurrence = built.model.occurrences.iter().find(|o| o.id == *part)?;
            Some((occurrence.source.clone(), *placement))
        });
        let kept = match (&self.conflict_ghost, &wanted) {
            (Some(ghost), Some((source, placement))) => {
                Arc::ptr_eq(&ghost.source, source) && ghost.placement == *placement
            }
            (None, None) => true,
            _ => false,
        };
        if kept {
            return;
        }
        self.conflict_ghost = wanted.map(|(source, placement)| ConflictGhost {
            mesh: Arc::new(placed_ghost(&source.shape, &placement)),
            source,
            placement,
        });
        let mesh = self.conflict_ghost.as_ref().map(|g| g.mesh.clone());
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.conflict = mesh);
    }
}

/// The ghost of a part where a conflicting joint would place it.
#[derive(Debug)]
pub struct ConflictGhost {
    source: Arc<BuiltModel>,
    placement: nalgebra::Isometry3<f64>,
    mesh: Arc<GhostMesh>,
}

/// The ghost of `shape` placed by `placement`.
fn placed_ghost(shape: &Shape, placement: &nalgebra::Isometry3<f64>) -> GhostMesh {
    let mut ghost = GhostMesh::of(std::slice::from_ref(shape));
    let matrix = glam::DMat4::from_cols_slice(placement.to_homogeneous().as_slice()).as_mat4();
    let place = |v: &mut glam::Vec3| *v = matrix.transform_point3(*v);
    ghost.mesh.vertices.iter_mut().for_each(place);
    ghost.edges.iter_mut().flatten().for_each(place);
    ghost
}

/// The instance number ending `name`, " (2)" or " 2" with its space, else nothing.
fn number_suffix(name: &str) -> &str {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(open) = name.strip_suffix(')').and_then(|rest| rest.rfind(" (")) {
        if digits(&name[open + 2..name.len() - 1]) {
            return &name[open..];
        }
    }
    name.rfind(' ')
        .filter(|space| digits(&name[space + 1..]))
        .map_or("", |space| &name[space..])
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

/// The corners of the box `around` what the view shows of the part `occurrence` places.
pub fn box_corners(
    occurrence: &modeling_module::occurrence::Occurrence,
    around: BoxOf,
) -> Vec<glam::Vec3> {
    let Some((min, max)) = around(occurrence.shown_source()) else {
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
