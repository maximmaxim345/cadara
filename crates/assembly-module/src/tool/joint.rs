//! The Joint dialog without UI: its snap inputs, its motion axis and its default name, the
//! snaps it refuses and what blocks its Accept.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::{BuiltAssembly, JointError};
use crate::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use crate::number::{axis_index, Number};
use crate::session::{DraftItem, SessionChange};
use crate::swing::Swing;
use crate::tool::{ItemTool, Writes};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::{SnapError, SnapGeometry};
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;
use uuid::Uuid;

/// What the Joint dialog keeps beside its draft between actions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JointDialog {
    /// The user chose the motion axis, which no longer follows the second snap.
    pub axis_chosen: bool,
    /// The user chose `flip`, which picks leave alone from then on.
    pub flip_chosen: bool,
    /// The last pick set `flip` for a ball in a socket.
    pub flip_as_drawn: bool,
}

/// Why the Joint dialog refuses a picked snap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapRefusal {
    /// The other snap is on the instance `instance` too.
    SamePart { instance: Uuid },
    /// The snap is on the copy `copy`, and the other one on a copy as well.
    BothCopies { copy: Uuid },
}

impl SnapRefusal {
    /// The notice saying why, `name` naming the instance as the view does.
    #[must_use]
    pub fn message(self, name: &str) -> String {
        match self {
            Self::SamePart { .. } => {
                format!("Both snaps would be on {name}. Pick this one on another part.")
            }
            Self::BothCopies { .. } => format!(
                "{name} is a copy like the other part, and copies hold still. Pick this one on another part."
            ),
        }
    }
}

/// What blocks Accept of a joint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointBlocker {
    FirstSnap,
    SecondSnap,
    /// Both snaps are on one instance.
    SamePart,
    /// The build could not join the parts, which the dialog's status names.
    Failed,
}

impl JointBlocker {
    /// The line under the dialog naming the pick it needs, empty when the status names the error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::FirstSnap => "Click a snap on the first part.",
            Self::SecondSnap => "Click a snap on the part to join it to.",
            Self::SamePart => "Pick a snap on another part.",
            Self::Failed => "",
        }
    }
}

/// A snap input of the Joint dialog, or a joint input of the Motion link dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapField {
    First,
    Second,
}

impl SnapField {
    /// The field of a joint's snap at `index`, 0 for the first.
    #[must_use]
    pub const fn at(index: usize) -> Self {
        if index == 0 {
            Self::First
        } else {
            Self::Second
        }
    }

    /// Its place, 0 for the first.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::First => 0,
            Self::Second => 1,
        }
    }

    /// What the Joints row and the Joint dialog say when the build found this snap by its position.
    #[must_use]
    pub fn found_by_position(self) -> String {
        format!("{} was found by its position, check it.", self.label())
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::First => "Snap 1",
            Self::Second => "Snap 2",
        }
    }

    #[must_use]
    pub const fn prompt(self) -> &'static str {
        match self {
            Self::First => "Click a face, edge or circle on the first part.",
            Self::Second => "Click a face, edge or circle on the part to join it to.",
        }
    }

    #[must_use]
    pub fn snap(self, joint: &Joint) -> Option<&Snap> {
        match self {
            Self::First => joint.first.as_deref(),
            Self::Second => joint.second.as_deref(),
        }
    }

    /// The change putting `snap` into this field.
    #[must_use]
    pub fn change(self, snap: Option<Snap>) -> JointChange {
        let snap = snap.map(Box::new);
        match self {
            Self::First => JointChange::SetFirst(snap),
            Self::Second => JointChange::SetSecond(snap),
        }
    }

    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

/// The joint axis a snap gets unless the user chose one: along an edge for edge and vertex snaps.
#[must_use]
pub const fn default_axis(snap: &Snap) -> JointAxis {
    match snap.at {
        SnapGeometry::EdgeMidpoint(_) | SnapGeometry::Vertex { .. } => JointAxis::Y,
        _ => JointAxis::Z,
    }
}

/// The changes moving `joint` onto `axis`, its offset along the old axis carried over to the new
/// one, and those across it where the joint slides by them.
#[must_use]
pub fn switch_axis(joint: &Joint, axis: JointAxis) -> [JointChange; 2] {
    let mut offset = [0.0; 3];
    offset[axis_index(axis)] = joint.offset[axis_index(joint.axis)];
    if joint.kind.slides_across() {
        for (axis, across) in axis.across().into_iter().zip(joint.across()) {
            offset[axis_index(axis)] = across;
        }
    }
    [JointChange::SetAxis(axis), JointChange::SetOffset(offset)]
}

/// The changes undoing the shifts across the axis and the tilt of `joint`, which no field shows
/// once it is a `kind`.
fn leave_kind(joint: &Joint, kind: JointKind) -> Vec<JointChange> {
    let mut changes = Vec::new();
    let mut leave = |numbers: [Number; 2], change| {
        let typed = numbers
            .into_iter()
            .filter(|number| joint.expressions.get(*number).is_some());
        changes.extend(typed.map(|number| JointChange::SetExpression(number, None)));
        changes.push(change);
    };
    if joint.kind.slides_across() && !kind.slides_across() {
        let mut offset = [0.0; 3];
        let along = axis_index(joint.axis);
        offset[along] = joint.offset[along];
        leave(
            [Number::Across(0), Number::Across(1)],
            JointChange::SetOffset(offset),
        );
    }
    if joint.kind.swings() && !kind.swings() {
        leave(
            [Number::Tilt, Number::Direction],
            JointChange::SetSwing(Swing::default()),
        );
    }
    changes
}

#[must_use]
pub const fn kind_label(kind: JointKind) -> &'static str {
    match kind {
        JointKind::Rigid => "Rigid",
        JointKind::Revolute => "Revolute",
        JointKind::Slider => "Slider",
        JointKind::Cylindrical => "Cylindrical",
        JointKind::Planar => "Planar",
        JointKind::Ball => "Ball",
    }
}

/// The `N` of a joint named `<Kind> N`.
#[must_use]
pub fn joint_number(name: &str, kind: JointKind) -> Option<u32> {
    name.strip_prefix(kind_label(kind))?
        .strip_prefix(' ')?
        .parse()
        .ok()
}

/// `<Kind> N`, numbered past every joint of `assembly` already named `<Kind> N`.
#[must_use]
pub fn next_joint_name(assembly: &Assembly, kind: JointKind) -> String {
    let label = kind_label(kind);
    let last = assembly
        .joints()
        .iter()
        .filter_map(|j| joint_number(&j.name, kind))
        .max()
        .unwrap_or(0);
    format!("{label} {}", last + 1)
}

#[must_use]
pub const fn edit_joint(joint: &Joint, change: JointChange) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint {
        id: joint.id,
        change,
    }
}

/// The edits making `changes` to `joint`, in order.
fn edits(
    joint: &Joint,
    changes: impl IntoIterator<Item = JointChange>,
) -> Vec<AssemblyTransaction> {
    changes.into_iter().map(|c| edit_joint(joint, c)).collect()
}

/// The edge an edge or vertex snap runs along.
#[must_use]
pub const fn snap_edge(snap: &Snap) -> Option<&TopoRef> {
    match &snap.at {
        SnapGeometry::EdgeMidpoint(edge) | SnapGeometry::Vertex { edge, .. } => Some(edge),
        _ => None,
    }
}

/// The faces of `instance`'s source that touch the stored `edge`, as an instance stores them.
#[must_use]
pub fn faces_along(model: &BuiltModel, instance: Uuid, edge: &TopoRef) -> Vec<TopoRef> {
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

/// The snap inputs of `joint` whose point its part in `model` no longer has, and what is gone.
fn lost_snaps(joint: &Joint, model: &BuiltModel) -> Vec<(SnapField, SnapError)> {
    let lost = |field: SnapField| {
        let snap = field.snap(joint)?;
        let part = model.occurrences.iter().find(|o| o.id == snap.instance)?;
        Some((field, snap.frame_on(part).err()?))
    };
    let fields = [SnapField::First, SnapField::Second].into_iter();
    fields.filter_map(lost).collect()
}

impl ItemTool<'_> {
    /// Whether a joint can be added: no dialog is open and there are two instances to join.
    #[must_use]
    pub fn can_add_joint(&self) -> bool {
        self.draft().is_none()
            && self.assembly.instances().len() + self.assembly.patterns().len() >= 2
    }

    /// A new Rigid joint, joining the origins of the two parts `selected` holds, a grounded one or
    /// a copy second so the other moves onto it. `None` unless [`Self::can_add_joint`].
    #[must_use]
    pub fn new_joint(&self, selected: &[Uuid]) -> Option<Joint> {
        if !self.can_add_joint() {
            return None;
        }
        let (first, second) = self.selected_origins(selected).unzip();
        let seeded = first.is_some();
        Some(Joint {
            id: Uuid::new_v4(),
            name: next_joint_name(self.assembly, JointKind::Rigid),
            first: first.map(Box::new),
            second: second.map(Box::new),
            flip: seeded,
            together: self.assembly.solves_together(),
            ..Joint::default()
        })
    }

    fn selected_origins(&self, selected: &[Uuid]) -> Option<(Snap, Snap)> {
        let [a, b] = selected[..] else {
            return None;
        };
        // A copy holds still like a grounded part.
        let held = [a, b].map(|id| self.assembly.instance(id).is_none_or(|i| i.grounded));
        if [a, b]
            .iter()
            .all(|id| self.assembly.instance(*id).is_none())
        {
            return None;
        }
        let (first, second) = if held[0] && !held[1] { (b, a) } else { (a, b) };
        let origin =
            |instance| Snap::new(instance, SnapGeometry::Origin { axis: WorldAxis::Z }, None);
        Some((origin(first), origin(second)))
    }

    /// The committed joint `id` to open in the dialog, `None` while a dialog is open.
    #[must_use]
    pub fn joint_to_edit(&self, id: Uuid) -> Option<Joint> {
        if self.draft().is_some() {
            return None;
        }
        self.assembly.joint(id).cloned()
    }

    /// Opens the dialog of the committed joint `id`, `None` while a dialog is open. Its angle and
    /// offset are those at which `built`, the build without a dialog, has the joint: a loop may
    /// have turned it since they were stored, and opening the dialog moves nothing.
    #[must_use]
    pub fn open_joint(&self, id: Uuid, built: Option<&BuiltAssembly>) -> Option<Writes> {
        let joint = self.joint_to_edit(id)?;
        let stands = built.filter(|_| self.assembly.solves_together());
        let stands = stands.map_or_else(Vec::new, |built| built.standing(&joint));
        let mut writes = Self::open(DraftItem::Joint(joint.clone()), false, false);
        for change in stands {
            writes.session(SessionChange::EditDraft(edit_joint(&joint, change)));
        }
        Some(writes)
    }

    /// [`Self::open_joint`] with the snaps whose point is gone from their part in `built` empty,
    /// and the first of them, which the dialog picks into.
    #[must_use]
    pub fn open_joint_dialog(
        &self,
        id: Uuid,
        built: Option<&BuiltAssembly>,
    ) -> Option<(Writes, Option<SnapField>)> {
        let mut writes = self.open_joint(id, built)?;
        let joint = self.assembly.joint(id)?;
        let lost = built.map_or_else(Vec::new, |built| lost_snaps(joint, &built.model));
        for (field, _) in &lost {
            let empty = edit_joint(joint, field.change(None));
            writes.session(SessionChange::EditDraft(empty));
        }
        Some((writes, lost.first().map(|(field, _)| *field)))
    }

    /// What the committed joint lost in `model`, for each snap the dialog opened empty because of
    /// it ([`Self::open_joint_dialog`]) and has no pick for yet.
    #[must_use]
    pub fn lost_snap_errors(&self, model: &BuiltModel) -> Vec<JointError> {
        let draft = self.joint();
        let Some((draft, joint)) = draft.and_then(|d| Some((d, self.assembly.joint(d.id)?))) else {
            return Vec::new();
        };
        let empty = |field: SnapField| field.snap(draft).is_none();
        if !empty(SnapField::First) && !empty(SnapField::Second) {
            return Vec::new();
        }
        let lost = lost_snaps(joint, model).into_iter();
        let mut errors: Vec<JointError> = Vec::new();
        for (_, error) in lost.filter(|(field, _)| empty(*field)) {
            let error = JointError::from(error);
            if !errors.contains(&error) {
                errors.push(error);
            }
        }
        errors
    }

    /// Why `field` of the drafted joint takes no snap on `instance`: the other snap is on it too, or
    /// both would be on copies.
    #[must_use]
    pub fn snap_refusal(&self, field: SnapField, instance: Uuid) -> Option<SnapRefusal> {
        let other = field.other().snap(self.joint()?)?.instance;
        let copy = |id| self.assembly.instance(id).is_none();
        if other == instance {
            Some(SnapRefusal::SamePart { instance })
        } else {
            (copy(instance) && copy(other)).then_some(SnapRefusal::BothCopies { copy: instance })
        }
    }

    /// The edits putting `snap` into `field` of the drafted joint. The motion axis follows the
    /// second snap until the user chooses one, and so does `flip` for a ball in a socket, `model`
    /// being the one the snap was picked on.
    ///
    /// # Errors
    ///
    /// Refuses a snap as [`Self::snap_refusal`] says.
    pub fn pick_snap(
        &self,
        dialog: &mut JointDialog,
        model: Option<&BuiltModel>,
        field: SnapField,
        snap: Snap,
    ) -> Result<Vec<AssemblyTransaction>, SnapRefusal> {
        let Some(joint) = self.joint() else {
            return Ok(Vec::new());
        };
        if let Some(refusal) = self.snap_refusal(field, snap.instance) {
            return Err(refusal);
        }
        let axis = default_axis(&snap);
        let mut changes = vec![field.change(Some(snap))];
        if field == SnapField::Second && !dialog.axis_chosen && joint.axis != axis {
            changes.extend(switch_axis(joint, axis));
        }
        if !dialog.flip_chosen {
            let mut picked = joint.clone();
            picked.apply_change(changes[0].clone());
            let drawn = model.and_then(|m| picked.flip_as_drawn(&m.occurrences));
            let flip = drawn.unwrap_or(joint.flip && !dialog.flip_as_drawn);
            dialog.flip_as_drawn = drawn == Some(true);
            if flip != joint.flip {
                changes.push(JointChange::SetFlip(flip));
            }
        }
        Ok(edits(joint, changes))
    }

    /// The edit picking the snap of `field` again where it lies in `model`. That settles a
    /// repaired snap, gives one saved by an older build what it lacks and a turned one the frame
    /// of its geometry. None when it is as picked.
    #[must_use]
    pub fn pick_snap_again(
        &self,
        field: SnapField,
        model: &BuiltModel,
    ) -> Vec<AssemblyTransaction> {
        let stored = self.joint().and_then(|j| Some((j, field.snap(j)?)));
        let Some((joint, stored)) = stored else {
            return Vec::new();
        };
        let fresh = Snap {
            oriented: true,
            turned: None,
            ..stored.picked_in(model)
        };
        if fresh == *stored {
            return Vec::new();
        }
        vec![edit_joint(joint, field.change(Some(fresh)))]
    }

    /// The edit putting the edge snap of `field` on the other face along its edge, none for
    /// another snap or an edge with one face.
    #[must_use]
    pub fn on_other_face(&self, field: SnapField, model: &BuiltModel) -> Vec<AssemblyTransaction> {
        let turned = |stored: &Snap| {
            let snap = stored.settled(model);
            let current = snap.on.as_ref().map(|on| &on.name);
            let other = faces_along(model, snap.instance, snap_edge(&snap)?)
                .into_iter()
                .find(|face| Some(&face.name) != current)?;
            let turned = Snap {
                on: Some(other),
                turned: None,
                ..snap
            }
            .picked_in(model);
            // Only the face is new, an edge that was repaired still has to be checked.
            Some(Snap {
                on: turned.on,
                turned: None,
                ..stored.clone()
            })
        };
        let snap = self
            .joint()
            .and_then(|j| Some((j, field.snap(j).and_then(turned)?)));
        snap.map(|(joint, snap)| edit_joint(joint, field.change(Some(snap))))
            .into_iter()
            .collect()
    }

    /// The edit emptying `field` of the drafted joint.
    #[must_use]
    pub fn clear_snap(&self, field: SnapField) -> Vec<AssemblyTransaction> {
        match self.joint() {
            Some(joint) if field.snap(joint).is_some() => edits(joint, [field.change(None)]),
            _ => Vec::new(),
        }
    }

    /// The edits giving the drafted joint the motion `kind`. A joint keeps its default name in
    /// step with its type until the user renames it.
    #[must_use]
    pub fn with_kind(&self, kind: JointKind) -> Vec<AssemblyTransaction> {
        let Some(joint) = self.joint().filter(|j| j.kind != kind) else {
            return Vec::new();
        };
        let mut changes = vec![JointChange::SetKind(kind)];
        changes.extend(leave_kind(joint, kind));
        let committed = self.assembly.joint(joint.id);
        let default = |kind| match committed {
            Some(c) if c.kind == kind => c.name.clone(),
            _ => next_joint_name(self.assembly, kind),
        };
        if committed.is_none_or(|c| joint_number(&c.name, c.kind).is_some())
            && joint.name == default(joint.kind)
        {
            changes.push(JointChange::Rename(default(kind)));
        }
        edits(joint, changes)
    }

    /// The edits moving the drafted joint onto `axis`, which from now on stays the user's choice.
    #[must_use]
    pub fn with_axis(&self, dialog: &mut JointDialog, axis: JointAxis) -> Vec<AssemblyTransaction> {
        let Some(joint) = self.joint() else {
            return Vec::new();
        };
        dialog.axis_chosen = true;
        if joint.axis == axis {
            return Vec::new();
        }
        edits(joint, switch_axis(joint, axis))
    }

    /// The edit turning the drafted joint's first part around, from now on the user's choice.
    #[must_use]
    pub fn flipped(&self, dialog: &mut JointDialog) -> Vec<AssemblyTransaction> {
        dialog.flip_chosen = true;
        self.joint().map_or_else(Vec::new, |joint| {
            edits(joint, [JointChange::SetFlip(!joint.flip)])
        })
    }

    /// What blocks Accept of the drafted joint, reading the errors of `built`, a build with the
    /// draft. `None` when nothing does or no Joint dialog is open.
    #[must_use]
    pub fn joint_blocker(&self, built: Option<&BuiltAssembly>) -> Option<JointBlocker> {
        let joint = self.joint()?;
        let (Some(first), Some(second)) = (&joint.first, &joint.second) else {
            return Some(if joint.first.is_none() {
                JointBlocker::FirstSnap
            } else {
                JointBlocker::SecondSnap
            });
        };
        if first.instance == second.instance {
            return Some(JointBlocker::SamePart);
        }
        built
            .is_some_and(|b| b.joint_errors.iter().any(|(j, _)| *j == joint.id))
            .then_some(JointBlocker::Failed)
    }
}
