//! Dragging parts in the view along the motion their joints leave them.

use crate::dialogs::{
    axis_index, edit_joint_unbinding, edit_placement, value_with_unit, Number, UNITS,
};
use crate::overlay::OFFSET_FROM_PX;
use crate::{AssemblyWorkspace, Cx, Message, ViewCx};
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BallFrame;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, Limits};
use assembly_module::linkage::{JointValue, LinkageDrag};
use assembly_module::number::{Number as Bound, Numbered};
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::swing::{BallTurn, Swing};
use modeling_module::number::Unit;
use modeling_module::occurrence::{isometry, placement};
use modeling_workspace::viewport::joint_handle::{JointHandles, SLIDE_FROM_PX};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::part_drag::{AcrossMotion, BallMotion, PartDrag, PartMotion};
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::{Isometry3, Point3, Vector3};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::ui::numbers::value_text;

/// A part dragged through the loops that hold it.
#[derive(Debug, Clone)]
pub struct LinkageDragged {
    /// The drag the joints follow, as far as they did.
    drag: PartDrag,
    /// Takes a point of the dragged copy to the part it copies.
    to_part: Isometry3<f64>,
    solved: LinkageDrag,
    /// Where the part's own joint stood at the start.
    from: JointValue,
    /// The joints as stored when the drag started.
    joints: Vec<Joint>,
}

/// Whether `a` and `b` start a drag from the same stored values, whatever their axis.
fn same_start(a: &PartMotion, b: &PartMotion) -> bool {
    match (a, b) {
        (
            PartMotion::Joint {
                joint,
                turns,
                slides,
                angle_deg,
                offset,
                across,
                ball,
                ..
            },
            PartMotion::Joint {
                joint: other,
                turns: other_turns,
                slides: other_slides,
                angle_deg: other_angle,
                offset: other_offset,
                across: other_across,
                ball: other_ball,
                ..
            },
        ) => {
            (joint, turns, slides, angle_deg, offset)
                == (other, other_turns, other_slides, other_angle, other_offset)
                && across.map(|a| a.offsets) == other_across.map(|a| a.offsets)
                && ball.map(|b| b.swing_deg) == other_ball.map(|b| b.swing_deg)
        }
        _ => a == b,
    }
}

/// How far, in millimeters and radians, a part has to be off its stored placement to count as moved.
const ROOT_MOVED: f64 = 1e-6;

/// The lowest and highest value `limits` let a drag reach, infinite where unlimited or `off`.
fn range(limits: Limits, off: bool) -> [f64; 2] {
    let limits = if off { Limits::default() } else { limits };
    [
        limits.min.unwrap_or(f64::NEG_INFINITY),
        limits.max.unwrap_or(f64::INFINITY),
    ]
}

/// " (minimum)" or " (maximum)" after a dragged value that reached that end of `range`.
#[allow(
    clippy::float_cmp,
    reason = "a drag held at a limit takes the limit itself"
)]
pub fn held_at(value: f64, [low, high]: [f64; 2]) -> &'static str {
    if value == high {
        " (maximum)"
    } else if value == low {
        " (minimum)"
    } else {
        ""
    }
}

/// The edit setting `joint`'s offset along its axis to `offset`, none when it keeps it.
#[allow(
    clippy::float_cmp,
    reason = "a drag that ends where it started hands back the stored offset itself"
)]
fn offset_dragged(joint: &Joint, offset: f64) -> Vec<AssemblyTransaction> {
    let mut shifted = joint.offset;
    shifted[axis_index(joint.axis)] = offset;
    if shifted == joint.offset {
        return Vec::new();
    }
    edit_joint_unbinding(joint, vec![JointChange::SetOffset(shifted)])
}

/// The numbers of a joint about `axis` a drag sets, each with its value and the range that holds it.
fn joint_label(
    axis: JointAxis,
    values: impl IntoIterator<Item = (Number, f64, [f64; 2])>,
) -> String {
    let shown: Vec<String> = values
        .into_iter()
        .map(|(number, value, range)| {
            let text = value_with_unit(number.unit(), value);
            format!("{} {text}{}", number.label(axis), held_at(value, range))
        })
        .collect();
    shown.join("  ")
}

/// The slides across the axis of `joint`, along `directions` as built, it leaves a part, and the
/// values they start from.
pub fn across_motion(joint: &Joint, directions: [Vector3<f64>; 2]) -> AcrossMotion {
    AcrossMotion {
        directions,
        offsets: joint.across(),
        ranges: joint.limits.across.map(|limits| range(limits, false)),
    }
}

/// The turns about its center the Ball `joint` leaves a part, and the tilt they start from.
const fn ball_motion(joint: &Joint, ball: BallFrame) -> BallMotion {
    let Swing {
        tilt_deg,
        direction_deg,
    } = joint.swing;
    BallMotion {
        frame: ball.frame,
        reversed: ball.reversed,
        swing_deg: [tilt_deg, direction_deg],
    }
}

/// Where `drag` rolled the part of the Ball `joint`, `None` for a drag that rolls nothing.
pub fn rolled(joint: &Joint, drag: &PartDrag) -> Option<BallTurn> {
    let PartMotion::Joint {
        ball: Some(ball), ..
    } = drag.motion
    else {
        return None;
    };
    if !drag.rolls() {
        return None;
    }
    let radius = (Vector3::from(drag.grabbed()) - ball.frame.translation.vector).norm();
    let snap = |from: f64, to: f64| drag.snapped_angle(from, to, radius).unwrap_or(to);
    Some(joint.rolled(&drag.roll, snap))
}

/// The numbers that turn a Ball joint at `turn`, each with the range that holds it.
fn ball_values(joint: &Joint, turn: BallTurn) -> [(Number, f64, [f64; 2]); 3] {
    let most = Limits {
        min: None,
        max: joint.limits.tilt,
    };
    let angle = range(joint.limits.angle, false);
    [
        (Number::Tilt, turn.swing.tilt_deg, range(most, false)),
        (
            Number::Direction,
            turn.swing.direction_deg,
            range(most, true),
        ),
        (Number::Angle, turn.angle_deg, angle),
    ]
}

impl LinkageDragged {
    /// The edits that store where the drag left the joints, and the placement of the part a
    /// group without a grounded part hangs on, which solving its loops may have moved.
    fn edits(&self, assembly: &Assembly) -> Vec<AssemblyTransaction> {
        let joints = self.solved.changed().into_iter().flat_map(|value| {
            assembly.joint(value.joint).map_or_else(Vec::new, |joint| {
                edit_joint_unbinding(joint, joint.moved_to(&value))
            })
        });
        let root = self.solved.root().and_then(|(root, at)| {
            let instance = assembly.instance(root)?;
            let stored = isometry(&instance.resolved(assembly.parameters()).0.placement);
            let by = stored.inverse() * at;
            let moved =
                by.translation.vector.amax() > ROOT_MOVED || by.rotation.angle() > ROOT_MOVED;
            moved.then(|| edit_placement(instance, placement(&at)))
        });
        joints.chain(root.into_iter().flatten()).collect()
    }
}

impl AssemblyWorkspace {
    /// Lets the view drag the parts that can move, and shows the joint handles of the selected part
    /// that moves by a joint, or the offset arrow of the open joint dialog.
    pub(crate) fn sync_part_motions(&self, cx: &ViewCx<'_>) {
        // History moves nothing, so it offers no drag and no handle.
        let motions = if cx.read_only {
            Vec::new()
        } else {
            self.part_motions(cx)
        };
        let hidden = &Self::session(cx).hidden;
        let handles = self
            .offset_handle(cx)
            .filter(|_| !cx.read_only)
            .or_else(|| {
                Self::selected_part(cx)
                    .filter(|id| !hidden.contains(id))
                    .and_then(|id| motions.iter().find(|(i, _)| *i == id))
                    .filter(|(_, motion)| matches!(motion, PartMotion::Joint { .. }))
                    .map(|(instance, motion)| JointHandles {
                        instance: *instance,
                        motion: *motion,
                        slide_from_px: SLIDE_FROM_PX,
                    })
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.part_motions != motions {
                    s.inbox.part_motions = motions;
                }
                if handles.is_none() {
                    s.tools.joint_handle_hover = None;
                }
                if s.inbox.joint_handles != handles {
                    s.inbox.joint_handles = handles;
                }
            });
    }

    /// The arrow on the open joint's axis that drags its offset, pointing the way a growing offset
    /// moves the part the joint moves. None while a snap field picks, the joint plays or moves no part.
    pub(crate) fn offset_handle(&self, cx: &ViewCx<'_>) -> Option<JointHandles> {
        let joint =
            Self::draft_joint(cx).filter(|_| self.field.is_none() && self.animation.is_none())?;
        let instance = self.moved_by(cx, joint.id)?;
        let built = self.built(cx)?;
        let ball = built.joint_ball(joint.id);
        let axis = ball.map_or_else(
            || built.joint_axis(joint.id),
            |ball| Some(ball.slide_axis()),
        )?;
        Some(JointHandles {
            instance,
            motion: PartMotion::Joint {
                joint: joint.id,
                axis,
                turns: false,
                slides: true,
                angle_deg: joint.angle_deg,
                offset: joint.offset[axis_index(joint.axis)],
                angle_range: range(joint.limits.angle, !joint.kind.turns()),
                offset_range: range(joint.limits.offset, !joint.kind.slides()),
                across: None,
                ball: None,
            },
            slide_from_px: OFFSET_FROM_PX,
        })
    }

    /// The offset a live drag of the open joint sets, which its release takes into the draft.
    pub(crate) fn dragged_offset(cx: &ViewCx<'_>) -> Option<f64> {
        let joint = Self::draft_joint(cx)?.id;
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .tools
            .part_drag
            .as_ref()
            .filter(|d| matches!(d.motion, PartMotion::Joint { joint: j, .. } if j == joint))
            .map(|d| d.offset)
    }

    /// Drops the text typed into the Offset field once a drag of the offset arrow sets the offset.
    pub(crate) fn drop_typed_offset_under_drag(&mut self, cx: &ViewCx<'_>) {
        if Self::dragged_offset(cx).is_some() {
            self.numbers.remove(&Number::Offset);
        }
    }

    /// Takes a released drag of the open joint's offset arrow into the draft as one undo step,
    /// moving typing to the Offset, also away from a number field that kept the focus.
    pub(crate) fn apply_offset_drop(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let Some(joint) = Self::draft_joint(&cx.read()).map(|j| j.id) else {
            return iced::Task::none();
        };
        let Some(drag) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let offsets = |drag: &PartDrag| {
                    matches!(drag.motion, PartMotion::Joint { joint: j, .. } if j == joint)
                };
                s.outbox
                    .take(|request| match request {
                        ViewRequest::PartDropped(drag) if offsets(drag) => Some(PartDrag::clone(drag)),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return iced::Task::none();
        };
        let edits = self.drag_edits(&cx.read(), &drag);
        if !Self::session(&cx.read()).drag.is_empty() {
            Self::commit_session(cx, SessionChange::Drag(Vec::new()));
        }
        self.numbers.remove(&Number::Offset);
        self.number_target = Some(Number::Offset);
        self.override_target = None;
        self.typed_number = None;
        self.edit_draft(cx, None, edits);
        if self.focused_number.take().is_some() {
            return iced::advanced::widget::operate(
                iced::advanced::widget::operation::focusable::unfocus(),
            );
        }
        iced::Task::none()
    }

    /// Drops the live part drag, like Esc, once its part no longer moves the way the drag started.
    pub(crate) fn drop_stale_part_drag(&self, cx: &mut Cx<'_>) {
        let mut motions = self.part_motions(&cx.read());
        motions.extend(
            self.offset_handle(&cx.read())
                .map(|handle| (handle.instance, handle.motion)),
        );
        let stale = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.part_drag.as_ref().map(|d| (d.instance, d.motion))
            })
            .flatten()
            .is_some_and(|(instance, started)| {
                if let (PartMotion::Linkage { .. }, Some(linkage)) = (started, &self.linkage) {
                    let read = cx.read();
                    return !self.parts_take_presses(&read)
                        || linkage.joints != Self::assembly(&read).joints();
                }
                !motions
                    .iter()
                    .any(|(id, motion)| *id == instance && same_start(motion, &started))
            });
        if stale {
            Self::cancel_part_drag(cx);
        }
    }

    /// Puts the dragged part back and stores nothing. `false` when no part drag is live.
    pub(crate) fn cancel_part_drag(cx: &mut Cx<'_>) -> bool {
        let cancelled = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_part_drag)
            .unwrap_or(false);
        if cancelled && !Self::session(&cx.read()).drag.is_empty() {
            Self::commit_session(cx, SessionChange::Drag(Vec::new()));
        }
        cancelled
    }

    /// Whether presses in the view reach the parts: no dialog, field, menu, Measure, Section or animation takes them,
    /// and no exploded view shows them away from where they stand.
    pub(crate) fn parts_take_presses(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.field.is_none()
            && self.picker.is_none()
            && self.menu.is_none()
            && self.export.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
            && self.animation.is_none()
            && Self::session(cx).exploded.is_none()
    }

    /// How each part or copy that can move drags, none while a dialog, field, menu or analysis takes presses.
    fn part_motions(&self, cx: &ViewCx<'_>) -> Vec<(Uuid, PartMotion)> {
        match self.built(cx) {
            Some(built) if self.parts_take_presses(cx) => {
                let assembly = Self::assembly(cx);
                let instances = assembly.instances().iter().map(|i| i.id);
                instances
                    .chain(built.copies.iter().map(|copy| copy.id))
                    .filter_map(|id| {
                        let motion = match built.freedom(id) {
                            Freedom::Held => return None,
                            Freedom::Free { root } => PartMotion::Free { root },
                            Freedom::Linkage { joint } => PartMotion::Linkage { joint },
                            Freedom::Joint {
                                joint,
                                axis,
                                turns,
                                slides,
                                across,
                                ball,
                            } => {
                                let stored = assembly.joint(joint)?;
                                PartMotion::Joint {
                                    joint,
                                    axis,
                                    turns,
                                    slides,
                                    angle_deg: stored.angle_deg,
                                    offset: stored.offset[axis_index(stored.axis)],
                                    angle_range: range(stored.limits.angle, !stored.kind.turns()),
                                    offset_range: range(
                                        stored.limits.offset,
                                        !stored.kind.slides(),
                                    ),
                                    across: across.map(|along| across_motion(stored, along)),
                                    ball: ball.map(|ball| ball_motion(stored, ball)),
                                }
                            }
                        };
                        Some((id, motion))
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Previews the live part drag in the session, and commits a released one as one undo step.
    pub(crate) fn apply_part_drag(&mut self, cx: &mut Cx<'_>) {
        let (live, dropped) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let dropped = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::PartDropped(drag) => Some(PartDrag::clone(drag)),
                        _ => None,
                    })
                    .pop();
                (s.tools.part_drag.clone(), dropped)
            })
            .unwrap_or_default();
        self.follow_linkage(&cx.read(), dropped.as_ref().or(live.as_ref()));
        let shown = Self::session(&cx.read()).drag.clone();
        if let Some(drag) = dropped {
            let mut edits = self.drag_edits(&cx.read(), &drag);
            if let Some(built) = self.built(&cx.read()).filter(|_| !edits.is_empty()) {
                let stand = built.taken_along(Self::assembly(&cx.read()), &edits);
                edits.extend(stand);
            }
            self.linkage = None;
            Self::commit(cx, |data, cb| {
                for edit in edits {
                    data.apply_persistent(edit, cb);
                }
                if !shown.is_empty() {
                    data.apply_session(SessionChange::Drag(Vec::new()), cb);
                }
            });
            return;
        }
        let dragged = live.map_or_else(Vec::new, |drag| {
            let read = cx.read();
            let mut items = Self::dragged_items(&read, &drag);
            for edit in self.drag_edits(&read, &drag) {
                let id = match &edit {
                    AssemblyTransaction::EditInstance { id, .. }
                    | AssemblyTransaction::EditJoint { id, .. } => *id,
                    _ => continue,
                };
                if items.iter().all(|item| item.id() != id) {
                    let assembly = Self::assembly(&read);
                    items.extend(
                        (assembly.joint(id).cloned().map(DraftItem::Joint))
                            .or_else(|| assembly.instance(id).cloned().map(DraftItem::Instance)),
                    );
                }
                for item in &mut items {
                    item.apply_edit(edit.clone());
                }
            }
            items
        });
        if dragged != shown {
            Self::commit_session(cx, SessionChange::Drag(dragged));
        }
    }

    /// The item `drag` moves, as stored, none for a linkage, whose joints show once they move.
    fn dragged_items(cx: &ViewCx<'_>, drag: &PartDrag) -> Vec<DraftItem> {
        let assembly = Self::assembly(cx);
        let item = match drag.motion {
            PartMotion::Free { root } => assembly.instance(root).cloned().map(DraftItem::Instance),
            PartMotion::Joint { joint, .. } => Self::draft_joint(cx)
                .filter(|j| j.id == joint)
                .or_else(|| assembly.joint(joint))
                .cloned()
                .map(DraftItem::Joint),
            PartMotion::Linkage { .. } => None,
        };
        item.into_iter().collect()
    }

    /// Solves where the joints of the loops holding the dragged part go, `None` without such a drag.
    #[allow(
        clippy::float_cmp,
        reason = "one and the same drag keeps the point it grabbed"
    )]
    fn follow_linkage(&mut self, cx: &ViewCx<'_>, drag: Option<&PartDrag>) {
        let drag = drag.filter(|d| matches!(d.motion, PartMotion::Linkage { .. }));
        let Some(drag) = drag else {
            self.linkage = None;
            return;
        };
        if self
            .linkage
            .as_ref()
            .is_none_or(|l| l.drag.instance != drag.instance || l.drag.grabbed() != drag.grabbed())
        {
            self.linkage = self.built(cx).and_then(|built| {
                let (part, to_part) = built.pulled(drag.instance);
                let grabbed = to_part * Point3::from(drag.grabbed());
                let solved = LinkageDrag::new(&built, part, grabbed.coords.into())?;
                Some(LinkageDragged {
                    drag: drag.clone(),
                    to_part,
                    from: solved.own(),
                    solved,
                    joints: Self::assembly(cx).joints().to_vec(),
                })
            });
        } else if self.linkage.as_ref().is_some_and(|l| l.drag == *drag) {
            return;
        }
        let (Some(linkage), Some([eye, direction])) = (&mut self.linkage, drag.sight()) else {
            return;
        };
        linkage.drag = drag.clone();
        let eye = linkage.to_part * Point3::from(eye);
        let direction = linkage.to_part * Vector3::from(direction);
        linkage.solved.pull(eye.coords.into(), direction.into());
        let own = linkage.solved.own();
        let radius = linkage.solved.radius();
        let angle = drag.snapped_angle(linkage.from.angle_deg, own.angle_deg, radius);
        let offset = drag.snapped_offset(linkage.from.offset, own.offset);
        let across = [0, 1].map(|i| {
            let to = drag.snapped_offset(linkage.from.across[i], own.across[i])?;
            Some((Bound::Across(i), to))
        });
        let numbers = [
            angle.map(|to| (Bound::Angle, to)),
            offset.map(|to| (Bound::Offset, to)),
        ];
        (linkage.solved).snap(numbers.into_iter().chain(across).flatten());
    }

    /// The live drag through loops that `joint` places the dragged part in, with where it stands.
    pub(crate) fn linkage_value(&self, joint: Uuid) -> Option<JointValue> {
        self.linkage
            .as_ref()
            .map(|l| l.solved.own())
            .filter(|own| own.joint == joint)
    }

    /// Why the parts of a loop stay under a live drag, `None` while they follow it.
    fn linkage_waits(&self, cx: &ViewCx<'_>) -> Option<String> {
        let beyond = self.linkage.as_ref()?.solved.beyond()?;
        let joint = Self::assembly(cx).joint(beyond.joint)?;
        let side = if beyond.above { "maximum" } else { "minimum" };
        let limit = value_with_unit(beyond.number.unit(), beyond.limit);
        Some(format!("{} is past its {side}, {limit}", joint.name))
    }

    /// The edits `drag` makes to the stored placement or joints, none while it moved nothing.
    fn drag_edits(&self, cx: &ViewCx<'_>, drag: &PartDrag) -> Vec<AssemblyTransaction> {
        let assembly = Self::assembly(cx);
        match drag.motion {
            PartMotion::Free { root } => {
                let Some(instance) = assembly.instance(root) else {
                    return Vec::new();
                };
                if drag.shift.iter().all(|c| *c == 0.0) {
                    return Vec::new();
                }
                // Pulling a copy moves its part.
                let shift = self.built(cx).map_or_else(
                    || Vector3::from(drag.shift),
                    |built| built.pulled(drag.instance).1 * Vector3::from(drag.shift),
                );
                let mut placement = instance.placement;
                for (at, by) in placement.translation.iter_mut().zip(shift.iter()) {
                    *at += by;
                }
                edit_placement(instance, placement)
            }
            PartMotion::Joint { joint, .. } => {
                if let Some(drafted) = Self::draft_joint(cx).filter(|j| j.id == joint) {
                    return offset_dragged(drafted, drag.offset);
                }
                assembly.joint(joint).map_or_else(Vec::new, |j| {
                    let turn = rolled(j, drag);
                    let angle_deg = turn.map_or(drag.angle_deg, |turn| turn.angle_deg);
                    let mut changes = j.dragged(angle_deg, drag.offset);
                    changes.extend(j.slid_across(drag.across));
                    changes.extend(turn.and_then(|turn| j.swung(turn.swing)));
                    edit_joint_unbinding(j, changes)
                })
            }
            PartMotion::Linkage { .. } => self
                .linkage
                .as_ref()
                .map_or_else(Vec::new, |linkage| linkage.edits(assembly)),
        }
    }

    /// The dragged part's stored values beside the cursor.
    pub(crate) fn part_drag_label<'a, M: 'a>(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<iced::Element<'a, M>> {
        let label = self.part_drag_text(cx)?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        let at = state.view.cursor_position;
        Some(
            iced::widget::container(icara::tip(label))
                .padding(iced::Padding {
                    top: bounds.y + at.y + 18.0,
                    left: bounds.x + at.x + 14.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// What [`Self::part_drag_label`] reads.
    pub(crate) fn part_drag_text(&self, cx: &ViewCx<'_>) -> Option<String> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let drag = state.tools.part_drag.as_ref()?;
        // The offset arrow's drag reads its value in the arrow's value box.
        if Self::draft(cx).is_some() {
            return None;
        }
        Some(match drag.motion {
            PartMotion::Free { .. } => {
                let moved = drag.shift.iter().map(|c| c * c).sum::<f64>().sqrt();
                format!("Moved {} mm", value_text(UNITS, Unit::Millimeter, moved))
            }
            PartMotion::Joint {
                joint,
                angle_range,
                offset_range,
                across,
                ..
            } => {
                let joint = Self::assembly(cx).joint(joint)?;
                let axis = joint.axis;
                if let Some(turn) = rolled(joint, drag) {
                    return Some(joint_label(axis, ball_values(joint, turn)));
                }
                let angle = (drag.turns()).then_some((Number::Angle, drag.angle_deg, angle_range));
                let offset = (drag.slides()).then_some((Number::Offset, drag.offset, offset_range));
                let across = across.filter(|_| drag.slides_across()).map(|across| {
                    [0, 1].map(|i| (Number::Across(i), drag.across[i], across.ranges[i]))
                });
                let across = across.into_iter().flatten();
                joint_label(axis, angle.into_iter().chain(offset).chain(across))
            }
            PartMotion::Linkage { joint } => {
                if let Some(waits) = self.linkage_waits(cx) {
                    return Some(waits);
                }
                let own = self.linkage_value(joint)?;
                let joint = Self::assembly(cx).joint(joint)?;
                if joint.kind.swings() {
                    let turn = BallTurn {
                        swing: own.swing,
                        angle_deg: own.angle_deg,
                    };
                    return Some(joint_label(joint.axis, ball_values(joint, turn)));
                }
                let angle = (joint.kind.turns()).then_some((
                    Number::Angle,
                    own.angle_deg,
                    joint.limits.angle,
                ));
                let offset = (joint.kind.slides()).then_some((
                    Number::Offset,
                    own.offset,
                    joint.limits.offset,
                ));
                let across = joint.kind.slides_across().then(|| {
                    [0, 1].map(|i| (Number::Across(i), own.across[i], joint.limits.across[i]))
                });
                let across = across.into_iter().flatten();
                let values = angle.into_iter().chain(offset).chain(across);
                joint_label(
                    joint.axis,
                    values.map(|(number, value, limits)| (number, value, range(limits, false))),
                )
            }
        })
    }
}
