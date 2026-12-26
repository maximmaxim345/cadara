//! Where the joints of a flexible instance stand: its menu entries, the note of its Parts row and
//! the Positions dialog.

use crate::boundary::{DraftMessage, Message, RowMessage};
use crate::dialogs::{evaluate, Batch, Number as Field, FOLLOWED};
use crate::placed::edit_positions;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::flexible::{self, Flexible};
use assembly_module::joint::Joint;
use assembly_module::linkage::JointValue;
use assembly_module::motion_link::LinkError;
use assembly_module::number::{Number, Numbered};
use assembly_module::session::{AssemblyDraft, DraftItem};
use assembly_module::swing::BallTurn;
use assembly_module::AssemblyModule;
use modeling_module::expression::{Units, Values};
use project::DataId;
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::ui::numbers::value_text;
use workspace_kit::units::with_unit;

/// A number of a joint inside a flexible instance.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// The flexible instances from the placed assembly down to the one holding the joint.
    pub path: Vec<Uuid>,
    pub joint: Uuid,
    pub number: Number,
}

/// The numbers of a joint in dialog order.
const POSITIONS: [Number; 6] = [
    Number::Across(0),
    Number::Across(1),
    Number::Tilt,
    Number::Direction,
    Number::Angle,
    Number::Offset,
];

/// What the fields of the Positions dialog send.
#[derive(Debug, Clone)]
pub enum PositionMessage {
    Type(Position, String),
    Focus(Position),
    Blur(Position),
    /// Enter: keeps a typed value, else accepts the dialog.
    Submit,
    Reset(Position),
}

/// A joint of a placed assembly that can move, as the Positions dialog lists it.
pub struct Moving {
    path: Vec<Uuid>,
    /// The joint with the values of its document.
    own: Joint,
    /// The joint with the values of the instance.
    set: Joint,
    /// The joint's name, after those of the instances leading to it.
    pub name: String,
}

impl Moving {
    /// The numbers the joint leaves free, the shifts and turns in the order of the joint dialog.
    pub fn positions(&self) -> impl Iterator<Item = Position> + '_ {
        POSITIONS
            .into_iter()
            .filter(|number| self.own.frees(*number))
            .map(|number| Position {
                path: self.path.clone(),
                joint: self.own.id,
                number,
            })
    }

    /// The value of `number` in the document and for the instance.
    pub fn values(&self, number: Number) -> [f64; 2] {
        [&self.own, &self.set].map(|joint| joint.value(number).unwrap_or_default())
    }

    /// What the joint calls `number`.
    pub fn label(&self, number: Number) -> &'static str {
        self.own.label(number)
    }

    #[allow(clippy::float_cmp, reason = "an equal value builds the same")]
    fn differs(&self, number: Number) -> bool {
        let [own, set] = self.values(number);
        own != set
    }
}

/// What typed text reads as in the field of a joint.
struct Typed {
    /// The value the limits leave of it, `None` for a text left empty, which follows the document.
    value: Option<f64>,
    /// Whether a limit holds it.
    held: Option<String>,
}

pub const fn field(number: Number) -> Field {
    match number {
        Number::Position(i) => Field::Position(i),
        Number::Rotation(i) => Field::Rotation(i),
        Number::Offset => Field::Offset,
        Number::Angle => Field::Angle,
        Number::Across(i) => Field::Across(i),
        Number::Tilt => Field::Tilt,
        Number::Direction => Field::Direction,
        Number::Count => Field::Count,
        Number::Spacing => Field::Spacing,
    }
}

/// Whether a joint lies the same way at `a` and `b`, whole turns apart or not.
fn same_place(a: &JointValue, b: &JointValue) -> bool {
    let turned = [a, b].map(|at| {
        let turn = BallTurn {
            swing: at.swing,
            angle_deg: at.angle_deg,
        };
        turn.rotation()
    });
    let shifts = [Number::Offset, Number::Across(0), Number::Across(1)];
    turned[0].angle_to(&turned[1]).to_degrees() <= FOLLOWED
        && (shifts.iter()).all(|n| (a.get(*n) - b.get(*n)).abs() <= FOLLOWED)
}

/// Reads `text` as `number` of `joint`.
fn read(units: Units, joint: &Joint, number: Number, text: &str) -> Result<Typed, String> {
    if text.trim().is_empty() {
        return Ok(Typed {
            value: None,
            held: None,
        });
    }
    let typed = evaluate(units, field(number), text, &[])?;
    let mut held = joint.clone();
    held.set_value(number, typed);
    let value = held.value(number).unwrap_or(typed);
    let side = if typed > value { "maximum" } else { "minimum" };
    Ok(Typed {
        value: Some(value),
        held: ((typed - value).abs() > 1e-9).then(|| {
            format!(
                "Held at the {side}, {}.",
                with_unit(units, number.unit(), value)
            )
        }),
    })
}

/// `joint` of `assembly` at the values its expressions have.
fn resolved(assembly: &Assembly, joint: &Joint) -> Joint {
    joint
        .resolved(&Values::new(assembly.parameters()))
        .0
        .into_owned()
}

/// Adds the joints that can move of the assembly `source`, which the instances of `path` place,
/// with the values its document `own` and the instance `set` give them.
fn collect(
    cx: &ViewCx<'_>,
    source: DataId,
    [own, set]: [&Flexible; 2],
    (path, within): (&[Uuid], &str),
    moving: &mut Vec<Moving>,
) {
    let Some(document) = cx.view.open_data_by_id::<AssemblyModule>(source) else {
        return;
    };
    let assembly = document.persistent;
    let [own, set]: [Cow<'_, Assembly>; 2] = [own, set].map(|values| assembly.flexed(values));
    for joint in assembly.joints() {
        let frees = Number::JOINT.into_iter().any(|n| joint.frees(n));
        let (Some(of_own), Some(of_set)) = (own.joint(joint.id), set.joint(joint.id)) else {
            continue;
        };
        if frees {
            moving.push(Moving {
                path: path.to_vec(),
                own: resolved(&own, of_own),
                set: resolved(&set, of_set),
                name: if within.is_empty() {
                    joint.name.clone()
                } else {
                    format!("{within}, {}", joint.name)
                },
            });
        }
    }
    for instance in assembly.instances() {
        let positions = |of: &Assembly| of.instance(instance.id)?.flexible.clone();
        if let (Some(own), Some(set)) = (positions(&own), positions(&set)) {
            let path = [path, &[instance.id]].concat();
            let mut name =
                workspace_kit::documents::instance_name(cx.view, assembly.instances(), instance.id);
            if !within.is_empty() {
                name = format!("{within}, {name}");
            }
            collect(cx, instance.source, [&own, &set], (&path, &name), moving);
        }
    }
}

impl AssemblyWorkspace {
    /// Whether `source` is an assembly.
    fn is_assembly(cx: &ViewCx<'_>, source: DataId) -> bool {
        cx.view.open_data_by_id::<AssemblyModule>(source).is_some()
    }

    /// The joints `instance` moves for itself, or would once it is flexible.
    pub(crate) fn moving_joints(cx: &ViewCx<'_>, instance: &Instance) -> Vec<Moving> {
        let document = Flexible::default();
        let set = instance.flexible.as_ref().unwrap_or(&document);
        let mut moving = Vec::new();
        collect(
            cx,
            instance.source,
            [&document, set],
            (&[], ""),
            &mut moving,
        );
        moving
    }

    /// What the Parts row of a flexible `instance` says, with where its joints stand apart from its document.
    pub(crate) fn positions_note(&self, cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        instance.flexible.as_ref()?;
        let mut moved: Vec<(Number, f64)> = Vec::new();
        for joint in Self::moving_joints(cx, instance) {
            for position in joint.positions() {
                let at = self.stands_apart(cx, instance.id, &joint, &position);
                moved.extend(at.map(|at| (position.number, at)));
            }
        }
        let units = Self::units(cx);
        Some(match &moved[..] {
            [] => "flexible".into(),
            [(number, value)] => format!("flexible, {}", with_unit(units, number.unit(), *value)),
            several => format!("flexible, {} positions set", several.len()),
        })
    }

    /// The entries of the menu of instance `id` that make it flexible and set its positions, none for a part.
    pub(crate) fn position_items(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
    ) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;
        let Some(instance) = Self::assembly(cx).instance(id) else {
            return Vec::new();
        };
        if !Self::is_assembly(cx, instance.source) {
            return Vec::new();
        }
        let free = Self::draft(cx).is_none();
        let when = |message| free.then_some(Message::Row(message));
        let still = || {
            let source = Self::source_name(cx, instance.source);
            format!("No joint in {source} can move")
        };
        let moves = !Self::moving_joints(cx, instance).is_empty();
        let flexible = instance.flexible.is_some();
        let label = if flexible {
            "Make rigid"
        } else {
            "Make flexible"
        };
        let toggle = if !flexible && !moves {
            menu_item(label, None).detail(still())
        } else if !self.cache.shown_landed(cx.view, self.data) {
            // It stores how the parts joined to it lie on it, so it waits until that is known.
            menu_item(label, None).detail("The model is building")
        } else {
            menu_item(label, when(RowMessage::ToggleFlexible(id))).detail(if flexible {
                "Stands as in its own document"
            } else {
                "Its joints can move here too"
            })
        };
        let positions = match (flexible, moves) {
            (true, true) => menu_item("Positions", when(RowMessage::Positions(id))),
            (true, false) => menu_item("Positions", None).detail(still()),
            (false, _) => menu_item("Positions", None).detail("Make it flexible first"),
        };
        vec![toggle, positions]
    }

    /// Makes instance `id` flexible, standing as its document has it, or rigid again without its
    /// positions, as one undo step with what keeps the parts joined to it as they lie on it.
    pub(crate) fn toggle_flexible(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        Self::cancel_part_drag(cx);
        let read = cx.read();
        let Some(instance) = Self::assembly(&read).instance(id) else {
            return;
        };
        let flexible = instance.flexible.is_none();
        if flexible && Self::moving_joints(&read, instance).is_empty() {
            return;
        }
        let Some(built) = self.standing(cx) else {
            return;
        };
        let changes = Self::assembly(&cx.read()).switched(id, flexible, &built);
        Self::commit(cx, |data, cb| {
            for change in changes {
                data.apply_persistent(change, cb);
            }
        });
    }

    /// Opens the Positions dialog of the flexible instance `id`.
    pub(crate) fn edit_positions(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let Some(instance) = (Self::draft(&read).is_none())
            .then(|| Self::assembly(&read).instance(id).cloned())
            .flatten()
            .filter(|i| i.flexible.is_some() && !Self::moving_joints(&read, i).is_empty())
        else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::Instance(instance), false, true);
    }

    /// The name of `joint`, or of a motion link, inside `instance`, after those of the instances of
    /// `path` leading to it.
    pub(crate) fn joint_inside(
        cx: &ViewCx<'_>,
        instance: &Instance,
        path: &[Uuid],
        joint: Uuid,
    ) -> Option<String> {
        let open = |source| {
            Some(
                cx.view
                    .open_data_by_id::<AssemblyModule>(source)?
                    .persistent,
            )
        };
        let mut assembly = open(instance.source)?;
        let mut way = String::new();
        for inner in path {
            let name =
                workspace_kit::documents::instance_name(cx.view, assembly.instances(), *inner);
            way = format!("{way}{name}, ");
            assembly = open(assembly.instance(*inner)?.source)?;
        }
        let name = (assembly.joint(joint).map(|joint| &joint.name))
            .or_else(|| Some(&assembly.motion_link(joint)?.name))?;
        Some(format!("{way}{name}"))
    }

    /// Why the joints or motion links of `instance`, or of a flexible one in it, don't hold at its
    /// positions where they hold in their document.
    pub(crate) fn position_failure(&self, cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        let built = self.built(cx)?;
        let (path, failed) = (built.position_failures.iter())
            .find(|(path, _)| path.first() == Some(&instance.id))?;
        let inside = (path.iter()).try_fold(&built, |around, inner| around.inside(*inner))?;
        let name = Self::joint_inside(cx, instance, &path[1..], *failed)?;
        if inside.displacing.contains(failed) {
            return Some(format!(
                "{name} keeps a joint off its position. Give one of them another value or Reset it."
            ));
        }
        let conflicts = |others: &str| format!("It conflicts with {others}.");
        let limited = |limits: &str| format!("It can't hold within {limits}.");
        // They hold in their own document, so its way out would be the wrong one.
        let joint = (inside.joint_errors.iter()).find(|(joint, _)| joint == failed);
        let why = if let Some((_, error)) = joint {
            match error {
                JointError::Conflict(others) => conflicts(others),
                JointError::Limits(limits) => limited(limits),
                error => error.to_string(),
            }
        } else {
            match &(inside.link_errors.iter())
                .find(|(link, _)| link == failed)?
                .1
            {
                LinkError::Conflict(others) => conflicts(others),
                LinkError::Limits(limits) => limited(limits),
                error => error.to_string(),
            }
        };
        Some(format!(
            "{name} fails with these positions. {why} Give it another value or Reset it."
        ))
    }

    /// The joint `position` is of in the drafted instance.
    fn moving_joint(cx: &ViewCx<'_>, position: &Position) -> Option<(usize, Moving)> {
        let moving = Self::moving_joints(cx, Self::draft_instance(cx)?);
        moving
            .into_iter()
            .enumerate()
            .find(|(_, m)| m.path == position.path && m.own.id == position.joint)
    }

    /// Whether a position field of the open dialog holds text that is no value.
    pub(crate) fn has_invalid_position(&self, cx: &ViewCx<'_>) -> bool {
        let units = Self::units(cx);
        self.typed_positions.iter().any(|(position, text)| {
            Self::moving_joint(cx, position)
                .is_some_and(|(_, joint)| read(units, &joint.own, position.number, text).is_err())
        })
    }

    pub(crate) fn update_positions(
        &mut self,
        cx: &mut Cx<'_>,
        message: PositionMessage,
    ) -> iced::Task<Message> {
        match message {
            PositionMessage::Type(position, text) => self.type_position(cx, &position, text),
            PositionMessage::Focus(position) => self.typed_position = Some((position, false)),
            PositionMessage::Blur(position) => {
                self.typed_position.take_if(|(at, _)| *at == position);
                self.batch.end();
            }
            PositionMessage::Submit => {
                if let Some((_, true)) = self.typed_position.take() {
                    return iced::advanced::widget::operate(
                        iced::advanced::widget::operation::focusable::unfocus(),
                    );
                }
                self.accept_draft(cx);
            }
            PositionMessage::Reset(position) => self.reset_position(cx, &position),
        }
        iced::Task::none()
    }

    /// Types `text` into the field of `position`, moving the joint when it reads as a value.
    fn type_position(&mut self, cx: &mut Cx<'_>, position: &Position, text: String) {
        let Some((index, joint)) = Self::moving_joint(&cx.read(), position) else {
            return;
        };
        let units = Self::units(&cx.read());
        let typed = read(units, &joint.own, position.number, &text);
        let batch = Batch::Position(index, field(position.number));
        let [_, set] = joint.values(position.number);
        // The field shows its value rounded, so the shown text stands for the value itself.
        let shows = value_text(units, position.number.unit(), set) == text.trim();
        if let Ok(typed) = typed {
            let value = if shows && typed.held.is_none() {
                Some(set)
            } else {
                typed.value
            };
            self.set_position(cx, position, value, Some(batch));
        }
        self.typed_position = Some((position.clone(), true));
        self.typed_positions.insert(position.clone(), text);
        // The joints of its loop follow, away from what was typed for them before.
        let moving = Self::draft_instance(&cx.read())
            .map_or_else(Vec::new, |i| Self::moving_joints(&cx.read(), i));
        self.typed_positions.retain(|at, text| {
            let joint = moving
                .iter()
                .find(|m| m.path == at.path && m.own.id == at.joint);
            at == position
                || joint.is_some_and(|joint| {
                    read(units, &joint.own, at.number, text).map_or(true, |typed| {
                        let [own, set] = joint.values(at.number);
                        (typed.value.unwrap_or(own) - set).abs() <= FOLLOWED
                    })
                })
        });
    }

    /// Puts the joint of `position` back to where its document has it.
    fn reset_position(&mut self, cx: &mut Cx<'_>, position: &Position) {
        self.typed_positions.remove(position);
        self.set_position(cx, position, None, None);
    }

    /// Moves the joint of `position` to `value`, `None` back to where its document has it, and the
    /// joints of its loops with it. While `batch` goes on they start from where they stood before
    /// it, so what they end at does not depend on the text in between.
    fn set_position(
        &mut self,
        cx: &mut Cx<'_>,
        position: &Position,
        value: Option<f64>,
        batch: Option<Batch>,
    ) {
        let read = cx.read();
        let Some(draft) = Self::draft(&read) else {
            return;
        };
        let before = (draft.draft.history.last())
            .filter(|_| batch.is_some() && batch == self.batch.current())
            .map_or(&draft.draft.item, |checkpoint| &checkpoint.snapshot);
        let (DraftItem::Instance(before), DraftItem::Instance(now)) = (before, &draft.draft.item)
        else {
            return;
        };
        let Some(from) = &now.flexible else {
            return;
        };
        let edits = (self.moved_to(&read, before, position, value)).map_or_else(Vec::new, |to| {
            let mut edits = edit_positions(now.id, from, &to);
            edits.extend(self.set_again(&read, draft, position, &to, &edits));
            edits
        });
        self.edit_draft(cx, batch, edits);
    }

    /// The edit setting `position` to the value the draft has for it and `to` keeps, where the
    /// joints around hold it elsewhere, so that they follow it.
    fn set_again(
        &self,
        cx: &ViewCx<'_>,
        draft: &AssemblyDraft,
        position: &Position,
        to: &Flexible,
        edits: &[AssemblyTransaction],
    ) -> Option<AssemblyTransaction> {
        let Position {
            path,
            joint,
            number,
        } = position;
        let id = draft.draft.item.id();
        let value = to.get(path, *joint, *number);
        let (_, moving) = Self::moving_joint(cx, position)?;
        let asked = value.unwrap_or_else(|| moving.values(*number)[0]);
        let at = self.held_at(cx, id, position)?;
        let edit = AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetPosition(flexible::Position {
                path: path.clone(),
                joint: *joint,
                number: *number,
                value,
            }),
        };
        let set = edits.iter().chain(draft.positions()).any(|e| *e == edit);
        ((at - asked).abs() > FOLLOWED && !set).then_some(edit)
    }

    /// The data and the assembly that the flexible instances of `path` lead to from `source`, placed
    /// with `positions`.
    fn flexed_inside(
        cx: &ViewCx<'_>,
        source: DataId,
        positions: &Flexible,
        path: &[Uuid],
    ) -> Option<(DataId, Assembly)> {
        let document = cx.view.open_data_by_id::<AssemblyModule>(source)?;
        let around = document.persistent.flexed(positions);
        let Some((inner, path)) = path.split_first() else {
            return Some((source, around.into_owned()));
        };
        let inner = around.instance(*inner)?;
        Self::flexed_inside(cx, inner.source, inner.flexible.as_ref()?, path)
    }

    /// The positions of the flexible `instance` once the joint of `position` is at `value`, `None`
    /// back where its document has it, and the joints of its loops where they follow. A joint at
    /// the value of its document has no position.
    fn moved_to(
        &self,
        cx: &ViewCx<'_>,
        instance: &Instance,
        position: &Position,
        value: Option<f64>,
    ) -> Option<Flexible> {
        let Position {
            path,
            joint: moved,
            number: typed,
        } = position;
        let mut flexible = instance.flexible.clone()?;
        let inside = |positions| Self::flexed_inside(cx, instance.source, positions, path);
        let (source, around) = inside(&flexible)?;
        let (_, document) = inside(&Flexible::default())?;
        let in_document =
            |joint: Uuid, number| resolved(&document, document.joint(joint)?).value(number);
        let mut edited = around.joint(*moved)?.clone();
        edited.set_expression(*typed, None);
        edited.set_value(*typed, value.or_else(|| in_document(*moved, *typed))?);

        // The parts are the same before the instance is first built with positions.
        let parts: Option<Arc<BuiltAssembly>> = (self.built_inside(cx, instance.id, path))
            .or_else(|| self.cache.shown_ready(cx.view, source)?.output());
        let settled = |assembly: &Assembly, joint: &Joint| {
            (parts.as_ref()).map_or_else(Vec::new, |parts| assembly.settled(joint, parts))
        };
        let after = settled(&around, &edited);
        let near = |a: f64, b: f64| (a - b).abs() <= FOLLOWED;
        if value.is_none() && !after.is_empty() {
            let home = settled(&document, document.joint(*moved)?);
            let back = after.iter().all(|at| {
                home.iter()
                    .any(|home| home.joint == at.joint && same_place(at, home))
            });
            if back {
                for at in &after {
                    for number in Number::JOINT {
                        flexible.set(path, at.joint, number, None);
                    }
                }
                return Some(flexible);
            }
        }
        let own = (after.iter().find(|at| at.joint == *moved))
            .map_or_else(|| edited.value(*typed), |at| Some(at.get(*typed)))?;
        // The typed joint, and those of its loops that stand off the value they have so far.
        let mut set = vec![(*moved, *typed, own)];
        for at in &after {
            let joint = resolved(&around, around.joint(at.joint)?);
            for number in Number::JOINT.into_iter().filter(|n| joint.frees(*n)) {
                let to = at.get(number);
                if (at.joint, number) != (*moved, *typed) && !near(to, joint.value(number)?) {
                    set.push((at.joint, number, to));
                }
            }
        }
        for (joint, number, to) in set {
            let follows = in_document(joint, number).is_some_and(|own| near(own, to));
            flexible.set(path, joint, number, (!follows).then_some(to));
        }
        Some(flexible)
    }

    /// The build of the assembly the flexible instances of `path` place in `instance`.
    fn built_inside(
        &self,
        cx: &ViewCx<'_>,
        instance: Uuid,
        path: &[Uuid],
    ) -> Option<Arc<BuiltAssembly>> {
        let placed = self.built(cx)?.inside(instance)?.clone();
        path.iter().try_fold(placed, |built, inner| {
            let inner = built.inside(*inner)?;
            Some(Arc::clone(inner))
        })
    }

    /// Where the joints around the flexible `instance` hold the joint of `position`, `None` where
    /// they move none inside.
    fn held_at(&self, cx: &ViewCx<'_>, instance: Uuid, position: &Position) -> Option<f64> {
        self.built(cx).filter(|built| built.opens(instance))?;
        let built = self.built_inside(cx, instance, &position.path)?;
        Some(Self::stands_at(&built, position)?.0)
    }

    /// Where the joint of `position` stands in the flexible `instance`, `None` where its document
    /// has it.
    fn stands_apart(
        &self,
        cx: &ViewCx<'_>,
        instance: Uuid,
        joint: &Moving,
        position: &Position,
    ) -> Option<f64> {
        let [own, set] = joint.values(position.number);
        (self.held_at(cx, instance, position)).map_or_else(
            || joint.differs(position.number).then_some(set),
            |at| ((at - own).abs() > FOLLOWED).then_some(at),
        )
    }

    /// Where the joint of `position` stands in `built` and whether it closes a loop.
    fn stands_at(built: &BuiltAssembly, position: &Position) -> Option<(f64, bool)> {
        let stands = built.stands(position.joint)?.get(position.number);
        let closes = built.joint_moves.contains(&(position.joint, None));
        Some((stands, closes))
    }

    /// What the row of `position` says of the text typed in the open dialog.
    #[cfg(debug_driver)]
    pub(crate) fn position_note(
        &self,
        cx: &ViewCx<'_>,
        instance: &Instance,
        joint: &Moving,
        position: &Position,
    ) -> Option<String> {
        let stands = (self.built_inside(cx, instance.id, &position.path))
            .and_then(|built| Self::stands_at(&built, position));
        let units = Self::units(cx);
        let (_, error, held) = self.typed_in(units, joint, position, stands.map(|(at, _)| at));
        error.or(held)
    }

    /// The body of `instance`'s Positions dialog: a group per joint that can move.
    pub(crate) fn position_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        instance: &Instance,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, text};
        let source = Self::source_name(cx, instance.source);
        let landed = self.cache.shown_landed(cx.view, self.data);
        let units = Self::units(cx);
        let mut groups = column![].spacing(8);
        for joint in Self::moving_joints(cx, instance) {
            let built = self.built_inside(cx, instance.id, &joint.path);
            let mut fields = column![].spacing(4);
            for position in joint.positions() {
                let stands = (built.as_ref())
                    .and_then(|built| Self::stands_at(built, &position))
                    .filter(|(_, closes)| *closes || landed);
                let apart = (self.stands_apart(cx, instance.id, &joint, &position)).is_some();
                fields = fields.push(self.position_field(
                    units,
                    (&source, apart),
                    &joint,
                    position,
                    stands,
                ));
            }
            groups = groups
                .push(column![text(joint.name).size(icara::theme::TEXT_SMALL), fields].spacing(2));
        }
        groups.into()
    }

    /// The value the row of `position` shows and what it says of the text typed there: why it is no
    /// value, or what held it. `stands` is where the joint stands once the build shows it.
    fn typed_in(
        &self,
        units: Units,
        joint: &Moving,
        position: &Position,
        stands: Option<f64>,
    ) -> (f64, Option<String>, Option<String>) {
        let number = position.number;
        let [own, set] = joint.values(number);
        // A loop may hold a joint off a value its document stores.
        let set = (stands.filter(|at| (at - set).abs() > FOLLOWED)).unwrap_or(set);
        let text = self.typed_positions.get(position);
        let (error, held) = match text.map(|text| read(units, &joint.own, number, text)) {
            Some(Err(error)) => (Some(error), None),
            Some(Ok(typed)) => {
                let others = || {
                    let at = with_unit(units, number.unit(), set);
                    let off = (typed.value.unwrap_or(own) - set).abs() > FOLLOWED;
                    off.then(|| format!("Held at {at} by the other joints."))
                };
                (None, typed.held.clone().or_else(others))
            }
            None => (None, None),
        };
        (set, error, held)
    }

    /// The field of `position`, with whether the joint is apart from where its document `source`
    /// has it, and where it `stands` and whether it closes a loop, `None` while the build doesn't
    /// show it yet.
    fn position_field<'a>(
        &self,
        units: Units,
        (source, apart): (&str, bool),
        joint: &Moving,
        position: Position,
        stands: Option<(f64, bool)>,
    ) -> iced::Element<'a, Message> {
        let number = position.number;
        let [own, _] = joint.values(number);
        let shown = |value| value_text(units, number.unit(), value);
        let unit = units.suffix(number.unit());
        if let Some((value, true)) = stands {
            let what = match number {
                Number::Across(_) => joint.label(number).to_owned(),
                _ => joint.label(number).to_lowercase(),
            };
            let reason = format!("This joint closes a loop, so the other joints set its {what}.");
            let field = icara::value_field(joint.label(number), shown(value), unit);
            return icara::side_tooltip(field, reason);
        }
        let typing = (self.typed_position.as_ref()).is_some_and(|(at, _)| *at == position);
        let (set, error, held) = self.typed_in(units, joint, &position, stands.map(|(at, _)| at));
        // A text that reads as a value shows that value once its field lets go of the focus.
        let text = (self.typed_positions.get(&position))
            .filter(|_| typing || error.is_some())
            .cloned()
            .unwrap_or_else(|| shown(set));
        let own = apart.then(|| format!("In {source}: {}", with_unit(units, number.unit(), own)));
        let send = |message| Message::Draft(DraftMessage::Position(message));
        let reset = apart.then(|| send(PositionMessage::Reset(position.clone())));
        let typed = position.clone();
        let field = icara::value_field(joint.label(number), text, unit)
            .on_input(move |text| send(PositionMessage::Type(typed.clone(), text)))
            .on_focus(send(PositionMessage::Focus(position.clone())))
            .on_blur(send(PositionMessage::Blur(position)))
            .on_submit(send(PositionMessage::Submit))
            .error(error)
            .note(own)
            .caption(held);
        // A row with or without Reset, so the field keeps its focus when Reset comes.
        iced::widget::row![iced::Element::from(field)]
            .push(reset.map(|message| icara::link_button("Reset", Some(message))))
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
    }
}
