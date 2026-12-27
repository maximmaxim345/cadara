//! The Size of the hole and thread dialogs, whose open list of screws and inserts takes the keys, and the hole's Fit.

use crate::design_panel::{StepMessage, TreeKey};
use crate::numbers::{NumberMessage, Unit};
use crate::params::DraftMessage;
use crate::sketch::SketchMessage;
use crate::thread_dialog::ThreadEdit;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use icara::focus::Direction;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::hole_size::{
    HoleFit, HoleShape, HoleSize, HoleStandard, MetricSize, ISO_METRIC,
};
use modeling_module::operation::thread_step::{ThreadSize, ThreadStep};
use modeling_module::operation::ModelingOperation;
use workspace::{DialogPlace, Read};
use workspace_kit::analysis::{AnalysisMessage, SectionMessage};

texts::area!(pub(crate) words, "hole");

const LIST: iced::widget::Id = iced::widget::Id::new("hole-sizes");

/// The open list of the Size field.
#[derive(Debug)]
pub struct SizeList {
    /// The group whose sizes it lists.
    standard: HoleStandard,
    /// The entry Enter picks, Custom first, `None` in a group without the size of the hole until
    /// one is marked.
    marked: Option<usize>,
    /// The digits typed to find a size.
    typed: String,
}

impl SizeList {
    /// The size the entry `index` stands for, `None` for Custom.
    fn size(&self, index: usize) -> Option<(HoleStandard, &'static str)> {
        let names = self.standard.designations();
        Some((self.standard, *names.get(index.checked_sub(1)?)?))
    }

    /// Lists the sizes of `standard`, marking the one of `hole` among them.
    fn list(&mut self, standard: HoleStandard, hole: &Hole) {
        self.standard = standard;
        self.marked = chosen_size(hole, standard);
        self.typed.clear();
    }

    /// Marks the first size whose diameter starts with the digits typed so far and `text`, or
    /// with `text` alone once none does.
    fn find(&mut self, text: &str) {
        let text = text.replace(',', ".");
        for typed in [format!("{}{text}", self.typed), text] {
            let found = self
                .standard
                .designations()
                .iter()
                .position(|name| name.trim_start_matches('M').starts_with(&typed));
            if let Some(i) = found {
                self.marked = Some(i + 1);
                self.typed = typed;
                return;
            }
        }
    }
}

impl PartWorkspace {
    /// The Size, Fit and Threaded rows of the hole dialog, with Fit and Threaded only when they apply.
    pub(crate) fn hole_size_rows<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
        hole: &Hole,
    ) -> iced::Element<'a, Message> {
        let fit = listed_size(hole)
            .filter(|size| size.standard == HoleStandard::IsoMetric)
            .map(|size| size.fit);
        let size = self.size_list_field(cx, operation);
        if fit.is_none() && hole.thread.is_none() {
            return size;
        }
        let fits = fit.map(|fit| {
            let segment = |label, value| {
                icara::segment_button(
                    label,
                    fit == value,
                    Some(Message::Draft(DraftMessage::SetHoleFit(value))),
                )
            };
            caption(
                "Fit",
                iced::widget::row![
                    segment("Close", HoleFit::Close),
                    segment("Normal", HoleFit::Normal),
                    segment("Loose", HoleFit::Loose),
                    segment("Tap drill", HoleFit::TapDrill),
                ],
            )
        });
        let threaded = icara::checkbox("Threaded", hole.thread.is_some(), |on| {
            Message::Draft(DraftMessage::SetHoleThreaded(on))
        });
        // Side by side and closer on a phone, so Diameter shows without scrolling.
        let on_phone = matches!(cx.layout.dialog, DialogPlace::Bottom { .. });
        let fit_and_thread: iced::Element<'a, Message> = if on_phone {
            iced::widget::row![]
                .push(fits)
                .push(threaded)
                .spacing(12)
                .align_y(iced::alignment::Vertical::Bottom)
                .wrap()
                .into()
        } else {
            iced::widget::column![]
                .push(fits)
                .push(threaded)
                .spacing(3)
                .into()
        };
        iced::widget::column![size, fit_and_thread]
            .extend(self.printable_rows(cx, operation, hole))
            .spacing(if on_phone { 1 } else { 3 })
            .into()
    }

    /// The Size field of a hole or a thread, listing what each size gives it.
    pub(crate) fn size_list_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        let length = |value| {
            format!(
                "{} {}",
                Self::value_text(cx, Unit::Millimeter, value),
                Self::units(cx).suffix(Unit::Millimeter)
            )
        };
        let hole = match operation {
            ModelingOperation::Hole(hole) => Some(hole),
            _ => None,
        };
        let listed = self.size_list.as_ref().map_or_else(
            || hole.map_or(HoleStandard::IsoMetric, hole_standard),
            |list| list.standard,
        );
        let fit = hole
            .and_then(listed_size)
            .filter(|size| size.standard == HoleStandard::IsoMetric)
            .map_or(HoleFit::Normal, |size| size.fit);
        let pick = |size| Message::Draft(pick_size(operation, size));
        let mut choices = vec![icara::Choice {
            label: "Custom".into(),
            detail: String::new(),
            on_pick: pick(None),
        }];
        if hole.is_some() {
            choices.extend(listed.designations().into_iter().map(|name| {
                let numbers = HoleSize::new(listed, name, fit).numbers();
                icara::Choice {
                    label: name.into(),
                    detail: numbers.map_or_else(String::new, |numbers| length(numbers.diameter)),
                    on_pick: pick(Some((listed, name))),
                }
            }));
        } else {
            choices.extend(ISO_METRIC.iter().map(|row: &MetricSize| icara::Choice {
                label: row.designation.into(),
                detail: length(row.thread().pitch),
                on_pick: pick(Some((HoleStandard::IsoMetric, row.designation))),
            }));
        }
        let (chosen, hint) = match operation {
            ModelingOperation::Hole(hole) => (chosen_size(hole, listed), size_hint(hole)),
            ModelingOperation::Thread(thread) => (
                Some(chosen_thread_size(thread)),
                self.wide_hole_hint(cx).unwrap_or_else(|| {
                    let sized = "Coarse pitch, as on bought screws and nuts.";
                    let custom = "Pick a screw size, or enter the numbers below.";
                    thread.size.as_ref().map_or(custom, |_| sized).into()
                }),
            ),
            _ => (Some(0), String::new()),
        };
        let field = icara::choice_field(
            "Size",
            choices,
            chosen,
            self.size_list.is_some(),
            Message::ToggleSizeList,
            LIST,
        );
        let field = match hole {
            Some(hole) => field
                .shown(listed_size(hole).map(|size| match size.standard {
                    HoleStandard::IsoMetric => size.designation.clone(),
                    _ => size.to_string(),
                }))
                .tabs(
                    size_groups(hole)
                        .iter()
                        .map(|standard| icara::ChoiceTab {
                            label: tab_label(*standard),
                            active: *standard == listed,
                            on_pick: Message::ListSizes(*standard),
                        })
                        .collect(),
                ),
            None => field,
        };
        field
            .marked(self.size_list.as_ref().and_then(|list| list.marked))
            .hint(hint)
            .into()
    }

    /// Opens or closes the list of the Size field, scrolled to the size of the draft.
    pub(crate) fn toggle_size_list(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.size_list.take().is_some() {
            return iced::Task::none();
        }
        self.end_typing(cx);
        let (standard, marked) = match Self::draft(&cx.read()).map(|d| &d.item.operation) {
            Some(ModelingOperation::Hole(hole)) => {
                let standard = hole_standard(hole);
                (standard, chosen_size(hole, standard))
            }
            Some(ModelingOperation::Thread(thread)) => {
                (HoleStandard::IsoMetric, Some(chosen_thread_size(thread)))
            }
            _ => return iced::Task::none(),
        };
        self.size_list = Some(SizeList {
            standard,
            marked,
            typed: String::new(),
        });
        self.show_marked_size()
    }

    /// Shows the sizes of `standard` in the open list.
    pub(crate) fn list_sizes(
        &mut self,
        cx: &ViewCx<'_>,
        standard: HoleStandard,
    ) -> iced::Task<Message> {
        if let (Some(list), Some(hole)) = (&mut self.size_list, Self::drafted_hole(cx)) {
            list.list(standard, &hole);
        }
        self.show_marked_size()
    }

    /// The keys the open list takes from the dialog behind it, `None` for what is no key of it.
    pub(crate) fn size_list_key(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        let list = self.size_list.as_mut()?;
        match message {
            Message::Confirm => {
                let Some(marked) = list.marked else {
                    return Some(iced::Task::none());
                };
                let size = list.size(marked);
                let operation = Self::draft(&cx.read()).map(|d| d.item.operation.clone());
                if let Some(operation) = operation {
                    self.update_params(cx, &pick_size(&operation, size));
                }
                return Some(iced::Task::none());
            }
            Message::Number(NumberMessage::TypeKey(text)) => list.find(text),
            Message::Step(StepMessage::TreeKey(TreeKey::Up)) => {
                list.marked = Some(list.marked.unwrap_or(0).saturating_sub(1));
                list.typed.clear();
            }
            Message::Step(StepMessage::TreeKey(TreeKey::Down)) => {
                let sizes = list.standard.designations().len();
                list.marked = Some(list.marked.map_or(0, |marked| (marked + 1).min(sizes)));
                list.typed.clear();
            }
            Message::Number(NumberMessage::TabKey(direction)) => {
                let standard = list.standard;
                let groups =
                    Self::drafted_hole(&cx.read()).map_or(ROUND_GROUPS, |hole| size_groups(&hole));
                let at = groups.iter().position(|s| *s == standard);
                let next = match (direction, at) {
                    (Direction::Forward, Some(at)) => groups.get(at + 1).or_else(|| groups.first()),
                    (Direction::Forward, None) => groups.first(),
                    (Direction::Back, at) => at
                        .and_then(|at| at.checked_sub(1))
                        .map_or_else(|| groups.last(), |at| groups.get(at)),
                };
                return Some(
                    next.map_or_else(iced::Task::none, |next| self.list_sizes(&cx.read(), *next)),
                );
            }
            Message::Step(StepMessage::TreeKey(_))
            | Message::DimensionKey
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction
                | SketchMessage::ToggleShowConstraints,
            )
            | Message::Analysis(
                AnalysisMessage::ToggleMeasure
                | AnalysisMessage::ToggleProjection
                | AnalysisMessage::Section(SectionMessage::Toggle),
            ) => {}
            _ => return None,
        }
        Some(self.show_marked_size())
    }

    /// Scrolls the open list to its marked entry.
    fn show_marked_size(&self) -> iced::Task<Message> {
        let Some(list) = &self.size_list else {
            return iced::Task::none();
        };
        let y = icara::choice_offset(
            list.marked.unwrap_or(0),
            list.standard.designations().len() + 1,
        );
        iced::widget::operation::scroll_to(
            LIST,
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }
}

/// The size of `hole`, `None` also for one this version doesn't list.
fn listed_size(hole: &Hole) -> Option<&HoleSize> {
    hole.size.as_ref().filter(|size| size.numbers().is_some())
}

/// The message that sizes `operation` for `size`, or makes it a custom one.
fn pick_size(
    operation: &ModelingOperation,
    size: Option<(HoleStandard, &'static str)>,
) -> DraftMessage {
    match operation {
        ModelingOperation::Thread(_) => {
            DraftMessage::Thread(ThreadEdit::Size(size.map(|(_, name)| name)))
        }
        _ => DraftMessage::SetHoleSize(size),
    }
}

/// The entry of the Size field's list that `thread` has, Custom first.
fn chosen_thread_size(thread: &ThreadStep) -> usize {
    let row = thread.size.as_ref().and_then(ThreadSize::row);
    row.and_then(|row| ISO_METRIC.iter().position(|r| r == row))
        .map_or(0, |i| i + 1)
}

/// The group of the size `hole` has, for a custom one the first its shape fits.
fn hole_standard(hole: &Hole) -> HoleStandard {
    listed_size(hole).map_or_else(
        || match HoleShape::of(&hole.kind) {
            HoleShape::Round => HoleStandard::IsoMetric,
            HoleShape::Hexagon => HoleStandard::HexNut,
            HoleShape::DShaft => HoleStandard::DShaft,
        },
        |size| size.standard,
    )
}

const ROUND_GROUPS: &[HoleStandard] = &[
    HoleStandard::IsoMetric,
    HoleStandard::HeatSetInsert,
    HoleStandard::WoodScrew,
    HoleStandard::HexNut,
];

const ON_CYLINDER_GROUPS: &[HoleStandard] = &[
    HoleStandard::IsoMetric,
    HoleStandard::HeatSetInsert,
    HoleStandard::WoodScrew,
];

/// The groups the list of `hole` has tabs for, no nuts on a round face and none for a D, whose
/// sizes are all shafts.
fn size_groups(hole: &Hole) -> &'static [HoleStandard] {
    match HoleShape::of(&hole.kind) {
        HoleShape::Round if hole.on_cylinder().is_some() => ON_CYLINDER_GROUPS,
        HoleShape::Round | HoleShape::Hexagon => ROUND_GROUPS,
        HoleShape::DShaft => &[],
    }
}

/// The entry `hole` has in the list of `standard`, Custom first, `None` for a size of another one.
fn chosen_size(hole: &Hole, standard: HoleStandard) -> Option<usize> {
    let Some(size) = listed_size(hole) else {
        return Some(0);
    };
    let names = standard.designations();
    let entry = names.iter().position(|name| *name == size.designation)?;
    (size.standard == standard).then_some(entry + 1)
}

/// The tab of `standard` over the list.
const fn tab_label(standard: HoleStandard) -> &'static str {
    match standard {
        HoleStandard::IsoMetric => "Screw",
        HoleStandard::HeatSetInsert => "Insert",
        HoleStandard::WoodScrew => "Wood",
        HoleStandard::HexNut => "Nut",
        HoleStandard::DShaft => "Shaft",
    }
}

/// Where the numbers of a sized hole come from: the standard only of those that have its value.
fn size_hint(hole: &Hole) -> String {
    let Some(size) = listed_size(hole) else {
        return hole.thread.as_ref().map_or_else(
            || {
                match HoleShape::of(&hole.kind) {
                    HoleShape::Round if hole.on_cylinder().is_some() => {
                        words::hole_size_round_face()
                    }
                    HoleShape::Round => words::hole_size_flat_face(),
                    HoleShape::Hexagon => "Pick a nut to fill the numbers below.",
                    HoleShape::DShaft => "Pick a shaft to fill the numbers below.",
                }
                .into()
            },
            |thread| format!("{thread} thread in a hole of its own diameter."),
        );
    };
    match size.standard {
        HoleStandard::IsoMetric => metric_hint(hole, size),
        HoleStandard::HeatSetInsert => insert_hint(hole),
        HoleStandard::WoodScrew => wood_screw_hint(hole, size),
        HoleStandard::HexNut => nut_hint(hole),
        HoleStandard::DShaft => "Common shaft, with 0.25 mm play for a print.".into(),
    }
}

fn nut_hint(hole: &Hole) -> String {
    let play = "ISO 4032 nut, with 0.3 mm play for a print.";
    match (&hole.extent, hole.size_depth()) {
        (ExtrudeExtent::Blind { depth }, Some(filled)) if !near(*depth, filled) => {
            format!("{play} Depth changed by hand.")
        }
        _ => play.into(),
    }
}

/// Whether `hole` has the diameter its size fills, which only a table corrected since changes.
fn of_table(hole: &Hole) -> bool {
    let numbers = hole.size.as_ref().and_then(HoleSize::numbers);
    numbers.is_some_and(|numbers| near(hole.diameter(), numbers.diameter))
}

fn insert_hint(hole: &Hole) -> String {
    let filled = hole.size_depth();
    let (makers, depth) = match hole.extent {
        ExtrudeExtent::Blind { depth } if !filled.is_some_and(|filled| near(depth, filled)) => {
            ("Hole size from insert makers.", " Depth changed by hand.")
        }
        ExtrudeExtent::Blind { .. } => (
            "Hole size from insert makers, 1 mm deeper than the insert.",
            "",
        ),
        _ => ("Hole size from insert makers.", ""),
    };
    if of_table(hole) {
        format!("{makers}{depth}")
    } else {
        format!("Diameter differs from insert makers.{depth}")
    }
}

fn wood_screw_hint(hole: &Hole, size: &HoleSize) -> String {
    let relation = if of_table(hole) {
        "from"
    } else {
        "differs from"
    };
    let diameter = format!("Diameter {relation} drill charts");
    match hole.kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {
            format!("{diameter}.")
        }
        HoleKind::Counterbore { .. } => {
            format!("No standard counterbore for a {size}. Check its numbers.")
        }
        HoleKind::Countersink { .. } if same_recess(hole.kind, hole.countersink()) => {
            format!("{diameter}, countersink from DIN 7505 screws.")
        }
        HoleKind::Countersink { .. } => format!("{diameter}. Countersink changed by hand."),
    }
}

fn metric_hint(hole: &Hole, size: &HoleSize) -> String {
    let Some(row) = size.row() else {
        return String::new();
    };
    let standard = match size.fit {
        HoleFit::Close | HoleFit::Normal | HoleFit::Loose => "ISO 273",
        HoleFit::TapDrill => "ISO 2306",
    };
    let of_table = of_table(hole);
    let screw = &size.designation;
    let thread = hole.thread.as_ref().map(ToString::to_string);
    let ([recess, name], head, standard_kind) = match hole.kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {
            let thread = thread.map_or_else(String::new, |thread| format!("{thread} thread. "));
            let relation = if of_table { "from" } else { "differs from" };
            return format!("{thread}Diameter {relation} {standard}.");
        }
        HoleKind::Counterbore { .. } => (
            ["counterbore", "Counterbore"],
            row.counterbore.map(|_| "DIN 974-1 for ISO 4762 screws"),
            hole.counterbore(),
        ),
        HoleKind::Countersink { .. } => (
            ["countersink", "Countersink"],
            row.countersink.map(|_| "DIN 74 for ISO 10642 screws"),
            hole.countersink(),
        ),
    };
    let diameter = if of_table {
        thread.unwrap_or_else(|| standard.to_owned())
    } else {
        format!("Diameter differs from {standard}")
    };
    match head {
        None => format!("No standard {recess} for {screw}. Check its numbers."),
        Some(head) if same_recess(hole.kind, standard_kind) => {
            format!("{diameter}, {recess} from {head}.")
        }
        Some(_) => format!("{diameter}. {name} changed by hand."),
    }
}

/// Whether two holes have the same recess, whatever their diameter.
fn same_recess(a: HoleKind, b: HoleKind) -> bool {
    match (a, b) {
        (
            HoleKind::Counterbore {
                bore_diameter,
                bore_depth,
                ..
            },
            HoleKind::Counterbore {
                bore_diameter: diameter,
                bore_depth: depth,
                ..
            },
        ) => near(bore_diameter, diameter) && near(bore_depth, depth),
        (
            HoleKind::Countersink {
                sink_diameter,
                angle,
                ..
            },
            HoleKind::Countersink {
                sink_diameter: diameter,
                angle: other,
                ..
            },
        ) => near(sink_diameter, diameter) && near(angle, other),
        _ => false,
    }
}

/// Whether two sizes are equal but for the rounding of an expression or a unit.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}
