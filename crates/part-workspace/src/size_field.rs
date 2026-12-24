//! The Size and Fit of the hole dialog, whose open list of screws takes the keys.

use crate::design_panel::{StepMessage, TreeKey};
use crate::numbers::{NumberMessage, Unit};
use crate::params::DraftMessage;
use crate::sketch::SketchMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::hole_size::{HoleFit, HoleSize, ISO_METRIC};
use workspace::Read;
use workspace_kit::analysis::{AnalysisMessage, SectionMessage};

const LIST: iced::widget::Id = iced::widget::Id::new("hole-sizes");

/// The open list of the Size field.
#[derive(Debug, Default)]
pub struct SizeList {
    /// The entry Enter picks, Custom first.
    marked: usize,
    /// The digits typed to find a size.
    typed: String,
}

impl SizeList {
    /// Marks the first screw whose diameter starts with the digits typed so far and `text`, or
    /// with `text` alone once none does.
    fn find(&mut self, text: &str) {
        let text = text.replace(',', ".");
        for typed in [format!("{}{text}", self.typed), text] {
            let found = ISO_METRIC
                .iter()
                .position(|row| row.designation[1..].starts_with(&typed));
            if let Some(i) = found {
                self.marked = i + 1;
                self.typed = typed;
                return;
            }
        }
    }
}

impl PartWorkspace {
    /// The Size, Fit and Threaded rows of the hole dialog, the fit greyed for a hole of no standard size.
    pub(crate) fn hole_size_rows<'a>(
        &self,
        cx: &ViewCx<'_>,
        hole: &Hole,
    ) -> iced::Element<'a, Message> {
        let fit = listed_size(hole).map(|size| size.fit);
        let diameter = |value| {
            format!(
                "{} {}",
                Self::value_text(cx, Unit::Millimeter, value),
                Self::units(cx).suffix(Unit::Millimeter)
            )
        };
        let mut choices = vec![icara::Choice {
            label: "Custom".into(),
            detail: String::new(),
            on_pick: Message::Draft(DraftMessage::SetHoleSize(None)),
        }];
        choices.extend(ISO_METRIC.iter().map(|row| icara::Choice {
            label: row.designation.into(),
            detail: diameter(row.diameter(fit.unwrap_or(HoleFit::Normal))),
            on_pick: Message::Draft(DraftMessage::SetHoleSize(Some(row.designation))),
        }));
        let field = icara::choice_field(
            "Size",
            choices,
            chosen_size(hole),
            self.size_list.is_some(),
            Message::ToggleSizeList,
            LIST,
        )
        .marked(self.size_list.as_ref().map(|list| list.marked))
        .hint(size_hint(hole));
        let segment = |label, value| {
            icara::segment_button(
                label,
                fit == Some(value),
                fit.map(|_| Message::Draft(DraftMessage::SetHoleFit(value))),
            )
        };
        iced::widget::column![
            iced::Element::from(field),
            caption(
                "Fit",
                iced::widget::row![
                    segment("Close", HoleFit::Close),
                    segment("Normal", HoleFit::Normal),
                    segment("Loose", HoleFit::Loose),
                    segment("Tap drill", HoleFit::TapDrill),
                ],
            ),
            icara::checkbox_maybe(
                "Threaded",
                hole.thread.is_some(),
                (fit.is_some() || hole.thread.is_some())
                    .then_some(|on| Message::Draft(DraftMessage::SetHoleThreaded(on))),
            ),
        ]
        .spacing(3)
        .into()
    }

    /// Opens or closes the list of the Size field, scrolled to the size of the hole.
    pub(crate) fn toggle_size_list(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.size_list.take().is_some() {
            return iced::Task::none();
        }
        self.end_typing(cx);
        let Some(hole) = Self::drafted_hole(&cx.read()) else {
            return iced::Task::none();
        };
        self.size_list = Some(SizeList {
            marked: chosen_size(&hole),
            typed: String::new(),
        });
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
                let row = list
                    .marked
                    .checked_sub(1)
                    .map(|i| ISO_METRIC[i].designation);
                self.update_params(cx, &DraftMessage::SetHoleSize(row));
                return Some(iced::Task::none());
            }
            Message::Number(NumberMessage::TypeKey(text)) => list.find(text),
            Message::Step(StepMessage::TreeKey(TreeKey::Up)) => {
                list.marked = list.marked.saturating_sub(1);
                list.typed.clear();
            }
            Message::Step(StepMessage::TreeKey(TreeKey::Down)) => {
                list.marked = (list.marked + 1).min(ISO_METRIC.len());
                list.typed.clear();
            }
            Message::Number(NumberMessage::TabKey(_))
            | Message::Step(StepMessage::TreeKey(_))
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
        let y = icara::choice_offset(list.marked, ISO_METRIC.len() + 1);
        iced::widget::operation::scroll_to(
            LIST,
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }
}

/// The size of `hole`, `None` also for one this version doesn't list.
fn listed_size(hole: &Hole) -> Option<&HoleSize> {
    hole.size.as_ref().filter(|size| size.row().is_some())
}

/// The entry of the Size field's list that `hole` has, Custom first.
fn chosen_size(hole: &Hole) -> usize {
    hole.size
        .as_ref()
        .and_then(HoleSize::row)
        .and_then(|row| ISO_METRIC.iter().position(|r| r == row))
        .map_or(0, |i| i + 1)
}

/// Where the numbers of a sized hole come from: the standard only of those that have its value.
fn size_hint(hole: &Hole) -> String {
    let Some((size, row)) = hole.size.as_ref().and_then(|s| Some((s, s.row()?))) else {
        return hole.thread.as_ref().map_or_else(
            || "Pick a screw size to fill the numbers below.".into(),
            |thread| format!("{thread} thread in a hole of its own diameter."),
        );
    };
    let standard = match size.fit {
        HoleFit::Close | HoleFit::Normal | HoleFit::Loose => "ISO 273",
        HoleFit::TapDrill => "ISO 2306",
    };
    // Only a table corrected after the hole was saved gives another diameter.
    let of_table = near(hole.diameter(), row.diameter(size.fit));
    let screw = &size.designation;
    let thread = hole.thread.as_ref().map(ToString::to_string);
    let ([recess, name], head, standard_kind) = match hole.kind {
        HoleKind::Simple { .. } => {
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
