//! Dragging parts in the view along the motion their joints leave them.

use crate::dialogs::{axis_index, edit_joint_unbinding, edit_placement, Number, UNITS};
use crate::overlay::OFFSET_FROM_PX;
use crate::{AssemblyWorkspace, Cx, Message, ViewCx};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointChange, Limits};
use assembly_module::session::{DraftItem, SessionChange};
use modeling_module::number::Unit;
use modeling_workspace::viewport::joint_handle::{JointHandle, JointHandles, SLIDE_FROM_PX};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::part_drag::{PartDrag, PartMotion};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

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
                ..
            },
            PartMotion::Joint {
                joint: other,
                turns: other_turns,
                slides: other_slides,
                angle_deg: other_angle,
                offset: other_offset,
                ..
            },
        ) => {
            (joint, turns, slides, angle_deg, offset)
                == (other, other_turns, other_slides, other_angle, other_offset)
        }
        _ => a == b,
    }
}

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
                Self::selected_instance(cx)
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
        Some(JointHandles {
            instance,
            motion: PartMotion::Joint {
                joint: joint.id,
                axis: self.built(cx)?.joint_axis(joint.id)?,
                turns: false,
                slides: true,
                angle_deg: joint.angle_deg,
                offset: joint.offset[axis_index(joint.axis)],
                angle_range: range(joint.limits.angle, !joint.kind.turns()),
                offset_range: range(joint.limits.offset, !joint.kind.slides()),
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
                        ViewRequest::PartDropped(drag) if offsets(drag) => Some(drag.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return iced::Task::none();
        };
        let edits = Self::drag_edits(&cx.read(), &drag);
        if Self::session(&cx.read()).drag.is_some() {
            Self::commit_session(cx, SessionChange::Drag(None));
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
        if cancelled {
            Self::apply_part_drag(cx);
        }
        cancelled
    }

    /// Whether presses in the view reach the parts: no dialog, field, menu, Measure, Section or animation takes them.
    pub(crate) fn parts_take_presses(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.field.is_none()
            && self.picker.is_none()
            && self.menu.is_none()
            && self.export.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
            && self.animation.is_none()
    }

    /// How each part that can move drags, none while a dialog, field, menu or analysis takes presses.
    fn part_motions(&self, cx: &ViewCx<'_>) -> Vec<(Uuid, PartMotion)> {
        match self.built(cx) {
            Some(built) if self.parts_take_presses(cx) => {
                let assembly = Self::assembly(cx);
                assembly
                    .instances()
                    .iter()
                    .filter_map(|instance| {
                        let motion = match built.freedom(instance.id) {
                            Freedom::Held => return None,
                            Freedom::Free { root } => PartMotion::Free { root },
                            Freedom::Joint {
                                joint,
                                axis,
                                turns,
                                slides,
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
                                }
                            }
                        };
                        Some((instance.id, motion))
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Previews the live part drag in the session, and commits a released one as one undo step.
    pub(crate) fn apply_part_drag(cx: &mut Cx<'_>) {
        let (live, dropped) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let dropped = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::PartDropped(drag) => Some(drag.clone()),
                        _ => None,
                    })
                    .pop();
                (s.tools.part_drag.clone(), dropped)
            })
            .unwrap_or_default();
        let shown = Self::session(&cx.read()).drag.clone();
        if let Some(drag) = dropped {
            let edits = Self::drag_edits(&cx.read(), &drag);
            Self::commit(cx, |data, cb| {
                for edit in edits {
                    data.apply_persistent(edit, cb);
                }
                if shown.is_some() {
                    data.apply_session(SessionChange::Drag(None), cb);
                }
            });
            return;
        }
        let dragged = live.and_then(|drag| {
            let read = cx.read();
            let edits = Self::drag_edits(&read, &drag);
            let mut item = match drag.motion {
                PartMotion::Free { root } => {
                    DraftItem::Instance(Self::assembly(&read).instance(root)?.clone())
                }
                PartMotion::Joint { joint, .. } => DraftItem::Joint(
                    Self::draft_joint(&read)
                        .filter(|j| j.id == joint)
                        .or_else(|| Self::assembly(&read).joint(joint))?
                        .clone(),
                ),
            };
            for edit in edits {
                item.apply_edit(edit);
            }
            Some(item)
        });
        if dragged != shown {
            Self::commit_session(cx, SessionChange::Drag(dragged));
        }
    }

    /// The edits `drag` makes to the stored placement or joint, none while it moved nothing.
    fn drag_edits(cx: &ViewCx<'_>, drag: &PartDrag) -> Vec<AssemblyTransaction> {
        let assembly = Self::assembly(cx);
        match drag.motion {
            PartMotion::Free { root } => {
                let Some(instance) = assembly.instance(root) else {
                    return Vec::new();
                };
                if drag.shift.iter().all(|c| *c == 0.0) {
                    return Vec::new();
                }
                let mut placement = instance.placement;
                for (at, by) in placement.translation.iter_mut().zip(drag.shift) {
                    *at += by;
                }
                edit_placement(instance, placement)
            }
            PartMotion::Joint { joint, .. } => {
                if let Some(drafted) = Self::draft_joint(cx).filter(|j| j.id == joint) {
                    return offset_dragged(drafted, drag.offset);
                }
                assembly.joint(joint).map_or_else(Vec::new, |j| {
                    edit_joint_unbinding(j, j.dragged(drag.angle_deg, drag.offset))
                })
            }
        }
    }

    /// The dragged part's stored values beside the cursor.
    pub(crate) fn part_drag_label<'a, M: 'a>(cx: &ViewCx<'_>) -> Option<iced::Element<'a, M>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let drag = state.tools.part_drag.as_ref()?;
        // The offset arrow's drag reads its value in the arrow's value box.
        if Self::draft(cx).is_some() {
            return None;
        }
        let text = |unit, value| workspace_kit::ui::numbers::value_text(UNITS, unit, value);
        let label = match drag.motion {
            PartMotion::Free { .. } => {
                let moved = drag.shift.iter().map(|c| c * c).sum::<f64>().sqrt();
                format!("Moved {} mm", text(Unit::Millimeter, moved))
            }
            PartMotion::Joint {
                turns,
                slides,
                angle_range,
                offset_range,
                ..
            } => {
                let turns = turns && drag.handle != Some(JointHandle::Slide);
                let slides = slides && drag.handle != Some(JointHandle::Turn);
                let angle = format!(
                    "Angle {}\u{b0}{}",
                    text(Unit::Degree, drag.angle_deg),
                    held_at(drag.angle_deg, angle_range)
                );
                let offset = format!(
                    "Offset {} mm{}",
                    text(Unit::Millimeter, drag.offset),
                    held_at(drag.offset, offset_range)
                );
                match (turns, slides) {
                    (true, true) => format!("{angle}  {offset}"),
                    (true, false) => angle,
                    _ => offset,
                }
            }
        };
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
}
