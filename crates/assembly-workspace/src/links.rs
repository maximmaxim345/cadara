//! Motion links between joints: picking their joints, the Motion link dialog and the rows under
//! the joints they move.

use crate::boundary::{DraftMessage, Message, RowMessage};
use crate::dialogs::Number;
use crate::joints::SnapField;
use crate::panels::{with_tip, RowTarget};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::units::with_unit;

use assembly_module::gears::{GearPair, Misfit};
use assembly_module::joint::JointKind;
use assembly_module::motion_link::{LinkedValue, MotionLink};
use assembly_module::number::Number as JointNumber;
use assembly_module::session::DraftItem;
use assembly_module::tool::motion_link::LinkTeeth;
use modeling_module::expression::Units;
use modeling_module::number::Unit;
use modeling_workspace::viewport::joint_handle::WayArrow;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// The label of a joint field of the Motion link dialog.
const fn field_label(field: SnapField) -> &'static str {
    match field {
        SnapField::First => "Joint 1",
        SnapField::Second => "Joint 2",
    }
}

/// What the joint field asks for while it picks.
pub const fn link_prompt(field: SnapField) -> &'static str {
    match field {
        SnapField::First => "Click a joint in the Joints panel, or a part it moves.",
        SnapField::Second => "Click the joint to link it to, or a part it moves.",
    }
}

/// How far a side moves, with its unit: "360°" or "10 mm".
fn per_text(units: Units, side: &LinkedValue) -> String {
    with_unit(units, side.number.unit(), side.per)
}

/// "20 and 40 teeth".
fn teeth_text([first, second]: [u32; 2]) -> String {
    format!("{first} and {second} teeth")
}

/// How far a turn of a gear slides the rack it runs on.
fn rolls_text(units: Units, per: f64) -> String {
    let per = with_unit(units, Unit::Millimeter, per);
    format!("one turn of the gear moves the rack {per}")
}

/// What a link says whose gears have other teeth than its numbers came from, or whose gear slides
/// its rack by `rack` now.
fn changed_text(units: Units, was: [u32; 2], now: [u32; 2], rack: Option<f64>) -> String {
    if let Some(per) = rack {
        return format!("The teeth changed. Now {}.", rolls_text(units, per));
    }
    let [first, second] = was;
    format!(
        "The gears have {} now, this link is for {first} and {second}.",
        teeth_text(now)
    )
}

/// What keeps the teeth of two gears from meshing, with its numbers.
fn misfit_text(units: Units, misfit: Misfit) -> String {
    let length = |value| with_unit(units, Unit::Millimeter, value);
    match misfit {
        Misfit::Tilted(angle) => format!(
            "The axes of the gears are {} off parallel, so their teeth can't mesh.",
            with_unit(units, Unit::Degree, angle)
        ),
        Misfit::Modules([first, second]) => format!(
            "The gears have modules of {} and {}. Teeth mesh only with the same module.",
            length(first),
            length(second)
        ),
        Misfit::Distance { is, needed } => format!(
            "The axes of the gears are {} apart. Their teeth need {}.",
            length(is),
            length(needed)
        ),
        Misfit::FromRack { is, .. } if is <= 0.0 => {
            "The gear lies behind the teeth of the rack, so they can't mesh.".into()
        }
        Misfit::FromRack { is, needed } => format!(
            "The axis of the gear is {} from the middle of the rack's teeth. Its teeth need {}.",
            length(is),
            length(needed)
        ),
        Misfit::Apart(gap) if gap <= 0.0 => {
            "The gears only touch at their ends, so their teeth don't meet.".into()
        }
        Misfit::Apart(gap) => format!(
            "The gears are {} apart along their axes, so their teeth don't meet.",
            length(gap)
        ),
    }
}

impl AssemblyWorkspace {
    /// Opens a new motion link of `from`, else of what is selected: a joint row, or the joints that
    /// move the selected parts.
    pub(crate) fn add_link(&mut self, cx: &mut Cx<'_>, from: Option<Uuid>) {
        let read = cx.read();
        let selected = from.or_else(|| self.selected_joint(&read));
        let from: Vec<Uuid> = selected.map_or_else(
            || {
                let parts = (cx.viewport.state)
                    .plugin_state::<ModelingViewportState>()
                    .map_or_default(|s| s.view.selected_parts.clone());
                let joints = parts
                    .iter()
                    .filter_map(|part| self.moved_by_joint(&read, *part));
                joints.collect()
            },
            |joint| vec![joint],
        );
        let built = self.built(&read);
        let Some(link) = Self::tool(&read).new_link(&from, built.as_deref()) else {
            return;
        };
        let empty = [SnapField::First, SnapField::Second]
            .into_iter()
            .find(|field| link.motion.sides[field.index()].is_none());
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::MotionLink(link), true, false);
        if let Some(field) = empty {
            self.activate_field(&cx.read(), field);
        }
    }

    /// Opens the dialog of a committed motion link.
    pub(crate) fn edit_link(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some(link) = Self::tool(&cx.read()).link_to_edit(id) else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::MotionLink(link), false, false);
    }

    /// The joint whose motion moves `part`: the one that places it, else the one that places the
    /// part it is fixed to.
    fn moved_by_joint(&self, cx: &ViewCx<'_>, part: Uuid) -> Option<Uuid> {
        let built = self.built(cx)?;
        let assembly = Self::assembly(cx);
        let mut at = part;
        // Each step goes one joint nearer to the ground, so there are no more than joints.
        for _ in 0..=built.joint_moves.len() {
            let (id, _) = built
                .joint_moves
                .iter()
                .find(|(_, moved)| *moved == Some(at))?;
            let joint = assembly.joint(*id)?;
            if joint.kind != JointKind::Rigid {
                return Some(*id);
            }
            let snaps = [joint.first.as_deref()?, joint.second.as_deref()?];
            at = (snaps.iter())
                .map(|snap| snap.instance)
                .find(|on| *on != at)?;
        }
        None
    }

    /// Takes a part clicked in the view while a joint field picks as the joint that moves it.
    pub(crate) fn sync_link_field(&mut self, cx: &mut Cx<'_>) {
        if self.field.is_none() || Self::draft_link(&cx.read()).is_none() {
            return;
        }
        let Some(part) = Self::selected_instance(&cx.read()) else {
            return;
        };
        Self::select_instance(&cx.read(), None);
        if let Some(joint) = self.moved_by_joint(&cx.read(), part) {
            self.pick_link_joint(cx, joint);
        } else {
            let name = Self::instance_name(&cx.read(), part);
            cx.request(workspace::Request::Notice(format!(
                "No joint moves {name}. Pick another part."
            )));
        }
    }

    /// Puts `joint` into the picking joint field, then moves on to the empty one.
    pub(crate) fn pick_link_joint(&mut self, cx: &mut Cx<'_>, joint: Uuid) {
        let Some(field) = self.field else {
            return;
        };
        let read = cx.read();
        let built = self.built(&read);
        let picked = Self::tool(&read).pick_linked(field.index(), joint, built.as_deref());
        let edits = match picked {
            Ok(edits) => edits,
            Err(refusal) => {
                cx.request(workspace::Request::Notice(refusal.message()));
                return;
            }
        };
        self.numbers.clear();
        self.edit_draft(cx, None, edits);
        let other = field.other();
        let empty = Self::draft_link(&cx.read())
            .is_some_and(|link| link.motion.sides[other.index()].is_none());
        if empty {
            self.activate_field(&cx.read(), other);
        } else {
            self.deactivate_field(&cx.read());
        }
    }

    pub(crate) fn set_linked_number(
        &mut self,
        cx: &mut Cx<'_>,
        field: SnapField,
        number: JointNumber,
    ) {
        let read = cx.read();
        let built = self.built(&read);
        let edits = Self::tool(&read).with_linked_number(field.index(), number, built.as_deref());
        self.numbers.clear();
        self.edit_draft(cx, None, edits);
    }

    pub(crate) fn toggle_link_reverse(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let edits = Self::tool(&read).link_reversed(self.built(&read).as_deref());
        self.edit_draft(cx, None, edits);
    }

    pub(crate) fn use_teeth(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let edits = Self::tool(&read).with_teeth_used(self.built(&read).as_deref());
        self.numbers.clear();
        self.edit_draft(cx, None, edits);
    }

    pub(crate) fn interlock_teeth(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let edits = Self::tool(&read).interlocked(self.built(&read).as_deref());
        self.edit_draft(cx, None, edits);
    }

    /// Gives the committed motion link `id` the numbers of its gears' new teeth as one undo step.
    pub(crate) fn update_link(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some(built) = self.standing(cx) else {
            return;
        };
        let changed = Self::tool(&cx.read()).new_teeth(id, &built);
        Self::commit_writes(cx, changed.into_iter().collect());
    }

    /// The gears both joints of the drafted motion link turn, or a gear and its rack.
    fn drafted_gears(&self, cx: &ViewCx<'_>) -> Option<GearPair> {
        self.built(cx)?.gear_pair(&Self::draft_link(cx)?.motion)
    }

    /// What the dialog of a motion link says about its gears: where its numbers come from, and
    /// what keeps the teeth from meshing or runs them against each other.
    pub(crate) fn gear_lines(&self, cx: &ViewCx<'_>) -> Vec<icara::StatusLine<'static, Message>> {
        use icara::StatusLine;
        let link = Self::draft_link(cx);
        let Some((link, built)) = link.zip(self.built(cx)) else {
            return Vec::new();
        };
        let pair = built.gear_pair(&link.motion);
        let rack = pair.as_ref().and_then(GearPair::rack_per_turn);
        let rolls = rack.map(|per| rolls_text(Self::units(cx), per));
        let teeth = LinkTeeth::of(&link.motion, &built).map(|teeth| match teeth {
            LinkTeeth::Used(teeth) => StatusLine::info(rolls.map_or_else(
                || format!("Set from the gears' {}.", teeth_text(teeth)),
                |rolls| format!("Set from the teeth: {rolls}."),
            )),
            LinkTeeth::Unused(teeth) => StatusLine::info(rolls.map_or_else(
                || format!("The gears have {}.", teeth_text(teeth)),
                |rolls| format!("By the teeth, {rolls}."),
            ))
            .action("Use them", Some(Message::Draft(DraftMessage::UseTeeth))),
            LinkTeeth::Changed { was, now } => {
                StatusLine::warning(changed_text(Self::units(cx), was, now, rack))
                    .action("Update", Some(Message::Draft(DraftMessage::UseTeeth)))
            }
        });
        let fit = pair.and_then(|pair| match pair.misfit() {
            Some(misfit) => Some(StatusLine::warning(misfit_text(Self::units(cx), misfit))),
            None if link.motion.reversed == pair.rolls_reversed() => None,
            None => {
                let second = rack.map_or("second gear", |_| "rack");
                let against = format!("The teeth push the {second} the other way.");
                let flip = Message::Draft(DraftMessage::ToggleReverse);
                Some(StatusLine::warning(against).action("Flip", Some(flip)))
            }
        });
        teeth.into_iter().chain(fit).collect()
    }

    /// Which pick or fix the motion link draft still needs, `None` when it can be accepted.
    pub(crate) fn link_blocker(&self, cx: &ViewCx<'_>) -> Option<String> {
        let blocker = Self::tool(cx).link_blocker(self.built(cx).as_deref())?;
        Some(blocker.message().into())
    }

    pub(crate) fn motion_link_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        link: &MotionLink,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        let mut fields = column![].spacing(6);
        for field in [SnapField::First, SnapField::Second] {
            let side = link.motion.sides[field.index()];
            let joint = side.and_then(|side| Self::assembly(cx).joint(side.joint));
            let name =
                side.map(|_| joint.map_or_else(|| "Deleted joint".into(), |j| j.name.clone()));
            fields = fields.push(
                icara::selection_field(field_label(field), name, "Pick a joint")
                    .active(self.field == Some(field))
                    .on_activate(Message::Draft(DraftMessage::Activate(field)))
                    .on_clear(Message::Draft(DraftMessage::Clear(field))),
            );
            if let (Some(side), Some(joint)) = (side, joint) {
                if joint.motions().len() > 1 {
                    let motion = |number: JointNumber| {
                        icara::segment_button(
                            number.label(joint.axis),
                            side.number == number,
                            Some(Message::Draft(DraftMessage::SetLinked(field, number))),
                        )
                    };
                    fields = fields.push(row![
                        motion(JointNumber::Angle),
                        motion(JointNumber::Offset)
                    ]);
                }
            }
        }
        for field in [SnapField::First, SnapField::Second] {
            if let Some(side) = link.motion.sides[field.index()] {
                fields = fields.push(self.number_field(cx, Number::per(field, side.number)));
            }
        }
        fields = fields.push(row![icara::segment_button(
            "Flip",
            link.motion.reversed,
            Some(Message::Draft(DraftMessage::ToggleReverse))
        )]);
        if let Some(pair) = self.drafted_gears(cx) {
            let interlocked = pair.interlocked();
            let press = (interlocked == Some(false)).then_some(DraftMessage::Interlock);
            let note = (interlocked == Some(true)).then(|| {
                text("The teeth interlock.")
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DISABLED_INK)
            });
            fields = fields.push(
                row![icara::pill_button(
                    "Interlock teeth",
                    press.map(Message::Draft)
                )]
                .push(note)
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        fields.into()
    }

    /// What the row of `link` warns about: its gears have other teeth than its numbers came from.
    pub(crate) fn changed_teeth(&self, cx: &ViewCx<'_>, link: &MotionLink) -> Option<String> {
        link.motion.teeth?;
        let built = self.built(cx)?;
        let rack = built.gear_pair(&link.motion)?.rack_per_turn();
        match LinkTeeth::of(&link.motion, &built)? {
            LinkTeeth::Changed { was, now } => Some(changed_text(Self::units(cx), was, now, rack)),
            LinkTeeth::Used(_) | LinkTeeth::Unused(_) => None,
        }
    }

    /// Why the motion link `id` holds nothing.
    pub(crate) fn link_error(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let built = self.built(cx)?;
        let error = built.link_errors.iter().find(|(link, _)| *link == id);
        error.map(|(_, e)| e.to_string())
    }

    /// What the row of `link` under `joint` notes, the joint on its other side, and its tip: how far
    /// they move together.
    fn link_notes(cx: &ViewCx<'_>, link: &MotionLink, joint: Uuid) -> Option<(String, String)> {
        let [first, second] = link.motion.both()?;
        let [own, other] = if first.joint == joint {
            [first, second]
        } else {
            [second, first]
        };
        let units = Self::units(cx);
        let ratio = format!("{} per {}", per_text(units, &own), per_text(units, &other));
        if own.joint == other.joint {
            return Some((ratio.clone(), ratio));
        }
        let name = &Self::assembly(cx).joint(other.joint)?.name;
        Some((format!("with {name}"), format!("{ratio} of {name}")))
    }

    /// The row of `link` under `joint`, which it moves, or below all without one.
    pub(crate) fn link_row<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        link: &MotionLink,
        joint: Option<Uuid>,
    ) -> iced::Element<'a, Message> {
        let id = link.id;
        let target = RowTarget::MotionLink(id);
        let keyed = target.clone();
        let drafted = Self::draft_link(cx).is_some_and(|link| link.id == id);
        let error = self.link_error(cx, id);
        let warning = (self.changed_teeth(cx, link)).filter(|_| error.is_none());
        let (note, ratio) = joint
            .and_then(|joint| Self::link_notes(cx, link, joint))
            .unzip();
        let updatable = warning.is_some() && !drafted;
        // `Update` leaves no room for the note.
        let note = note.filter(|_| !updatable);
        // The first of its two rows takes the name typed.
        let first = (link.motion.sides.iter().flatten())
            .map(|side| side.joint)
            .find(|joint| Self::assembly(cx).joint(*joint).is_some());
        let name = match note {
            note if joint.is_none() || first == joint => {
                self.name_cell(&target, link.name.clone(), note)
            }
            Some(note) => icara::NameCell::Noted(link.name.clone(), note),
            None => link.name.clone().into(),
        };
        let row = icara::tree_row(icara::RowIcon::Icon(icara::Icon::MotionLink), name)
            .error(error.is_some())
            .warning(warning.is_some())
            .state(if drafted {
                icara::RowState::Draft
            } else {
                icara::RowState::Normal
            })
            .selected(self.selected_joint(cx) == Some(id))
            .on_press(Message::Row(RowMessage::SelectJoint(id)))
            .on_double_click(Message::Row(RowMessage::EditLink(id)))
            .on_key(move |key| crate::panels::row_key(&keyed, key))
            .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
        let row = if joint.is_some() { row.child() } else { row };
        let row = if updatable {
            let free = Self::draft(cx).is_none() && self.picker.is_none();
            row.trailing(iced::Element::from(icara::link_button(
                "Update",
                free.then_some(Message::Row(RowMessage::UpdateLink(id))),
            )))
        } else {
            row
        };
        iced::widget::mouse_area(with_tip(row, error.or(warning).or(ratio)))
            .on_enter(Message::Row(RowMessage::HoverJoint(Some(id))))
            .on_exit(Message::Row(RowMessage::HoverJoint(None)))
            .into()
    }

    /// The parts the joints of `link` move.
    pub(crate) fn linked_parts(&self, cx: &ViewCx<'_>, link: &MotionLink) -> Vec<Uuid> {
        let sides = link.motion.sides.iter().flatten();
        sides
            .filter_map(|side| self.moved_by(cx, side.joint))
            .collect()
    }

    /// Which way the parts of `link` move together: Joint 1 as its value grows, Joint 2 as it
    /// follows.
    pub(crate) fn way_arrows(&self, cx: &ViewCx<'_>, link: &MotionLink) -> Vec<WayArrow> {
        let Some(built) = self.built(cx) else {
            return Vec::new();
        };
        let signs = [1.0, link.motion.sign()];
        let sides = link.motion.sides.iter().zip(signs);
        let arrow = |(side, sign): (&Option<LinkedValue>, f64)| {
            let side = side.as_ref()?;
            let axis = built.joint_axis(side.joint)?;
            let corners = self.moved_corners(
                cx,
                side.joint,
                modeling_module::persistent_data::BuiltModel::bounding_box,
            );
            let along = (axis * nalgebra::Vector3::z() * sign).cast::<f32>();
            let along = glam::Vec3::new(along.x, along.y, along.z);
            let from = axis.translation.vector.cast::<f32>();
            let from = glam::Vec3::new(from.x, from.y, from.z);
            let (low, high) = corners
                .iter()
                .fold((glam::Vec3::MAX, glam::Vec3::MIN), |(low, high), corner| {
                    (low.min(*corner), high.max(*corner))
                });
            if corners.is_empty() {
                return None;
            }
            let middle = low.midpoint(high);
            let turns = side.number == JointNumber::Angle;
            let past = |corner: &glam::Vec3| {
                let off = *corner - if turns { from } else { middle };
                let ahead = off.dot(along);
                if turns {
                    (off - along * ahead).length()
                } else {
                    ahead.abs()
                }
            };
            let furthest = corners.iter().map(past).fold(0.0, f32::max);
            Some(WayArrow {
                at: if turns {
                    from + along * (middle - from).dot(along)
                } else {
                    middle
                },
                along,
                turns,
                reach: furthest * 0.4,
                clear_of: None,
            })
        };
        let mut arrows: Vec<WayArrow> = sides.filter_map(arrow).collect();
        if let [first, second] = &mut arrows[..] {
            first.clear_of = Some(second.nearest_to(first.at));
            second.clear_of = Some(first.nearest_to(second.at));
        }
        arrows
    }
}
