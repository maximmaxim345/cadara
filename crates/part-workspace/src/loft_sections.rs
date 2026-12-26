//! The sections of the open loft as a list, which puts them in another order.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use iced::widget::{column, container, mouse_area, row, scrollable};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::ModelingOperation;
use uuid::Uuid;
use workspace::Read;

const LIST_SCROLL: iced::widget::Id = iced::widget::Id::new("loft-sections");

/// Height of the list in a floating dialog, which doesn't scroll itself. The last row shows cut in half.
const FLOATING_HEIGHT: f32 = 194.0;

const POINT_INSIDE: &str = "A point can only be the first or the last section";

/// What the rows of the list keep while the dialog is open.
#[derive(Debug, Clone, Default)]
pub struct LoftRows {
    selected: Option<Uuid>,
    hovered: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum LoftMessage {
    Select(Uuid),
    /// The pointer entered or left the row at this place.
    Hover(usize, bool),
    /// An arrow of the row at `from`, `later` for the one down.
    Shift {
        from: usize,
        later: bool,
    },
    ShiftSelected(bool),
    /// A dragged row let go in the gap above the row `gap`.
    Drop {
        from: usize,
        gap: usize,
    },
    EdgeScroll(f32),
}

/// Where an arrow puts the section at `from`, or why it can't. A point goes to the far end, the only other place it can take.
fn arrow_target(loft: &Loft, from: usize, later: bool) -> Result<usize, &'static str> {
    let last = loft.sections.len().saturating_sub(1);
    if from >= last && later {
        return Err("This is the last section");
    }
    if from == 0 && !later {
        return Err("This is the first section");
    }
    let to = match (is_point(loft, from), later) {
        (true, true) => last,
        (true, false) => 0,
        (false, true) => from + 1,
        (false, false) => from - 1,
    };
    loft.reordered(from, to).map(|_| to).ok_or(POINT_INSIDE)
}

/// Where the row `from` lands when it is let go in the gap above the row `gap`.
const fn drop_target(from: usize, gap: usize) -> usize {
    if gap > from {
        gap - 1
    } else {
        gap
    }
}

fn is_point(loft: &Loft, at: usize) -> bool {
    loft.sections
        .get(at)
        .is_some_and(|sketch| loft.point_of(*sketch).is_some())
}

impl PartWorkspace {
    pub(crate) fn drafted_loft<'v>(cx: &ViewCx<'v>) -> Option<&'v Loft> {
        match &Self::draft(cx)?.item.operation {
            ModelingOperation::Loft(loft) => Some(loft),
            _ => None,
        }
    }

    /// Whether the open dialog lists the sections of a loft.
    pub(crate) fn lists_sections(cx: &ViewCx<'_>) -> bool {
        Self::drafted_loft(cx).is_some_and(|loft| loft.sections.len() > 1)
    }

    /// The sketch of the row under the pointer, else of the selected one.
    pub(crate) fn pointed_section(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let loft = Self::drafted_loft(cx).filter(|_| Self::lists_sections(cx))?;
        // The row under the pointer may be gone after an undo, which sends no exit.
        let hovered = self.loft_rows.hovered.and_then(|at| loft.sections.get(at));
        let selected = || loft.sections.get(self.selected_section(loft)?);
        hovered.or_else(selected).copied()
    }

    /// Selects the next or the previous row, the outermost one while none is selected.
    pub(crate) fn step_section_row(&mut self, cx: &ViewCx<'_>, later: bool) -> iced::Task<Message> {
        let Some(loft) = Self::drafted_loft(cx) else {
            return iced::Task::none();
        };
        let last = loft.sections.len().saturating_sub(1);
        let at = match (self.selected_section(loft), later) {
            (None, true) => 0,
            (None, false) => last,
            (Some(at), true) => (at + 1).min(last),
            (Some(at), false) => at.saturating_sub(1),
        };
        self.loft_rows.selected = loft.sections.get(at).copied();
        self.show_selected(cx)
    }

    /// Scrolls the list to the selected row.
    #[allow(clippy::cast_precision_loss)]
    fn show_selected(&self, cx: &ViewCx<'_>) -> iced::Task<Message> {
        let loft = Self::drafted_loft(cx);
        let Some((loft, at)) = loft.and_then(|loft| Some((loft, self.selected_section(loft)?)))
        else {
            return iced::Task::none();
        };
        // At this share of the way every row lies inside the list, whatever its height.
        let y = at as f32 / loft.sections.len().saturating_sub(1).max(1) as f32;
        iced::widget::operation::snap_to(LIST_SCROLL, scrollable::RelativeOffset { x: 0.0, y })
    }

    fn selected_section(&self, loft: &Loft) -> Option<usize> {
        let selected = self.loft_rows.selected?;
        loft.sections.iter().position(|sketch| *sketch == selected)
    }

    pub(crate) fn update_loft_sections(
        &mut self,
        cx: &mut Cx<'_>,
        message: &LoftMessage,
    ) -> iced::Task<Message> {
        let Some(loft) = Self::drafted_loft(&cx.read()).cloned() else {
            return iced::Task::none();
        };
        match *message {
            LoftMessage::Select(sketch) => self.loft_rows.selected = Some(sketch),
            LoftMessage::Hover(at, true) => self.loft_rows.hovered = Some(at),
            LoftMessage::Hover(at, false) => {
                self.loft_rows.hovered.take_if(|hovered| *hovered == at);
            }
            LoftMessage::Shift { from, later } => {
                self.move_section(cx, &loft, from, arrow_target(&loft, from, later));
            }
            LoftMessage::ShiftSelected(later) => {
                if let Some(from) = self.selected_section(&loft) {
                    self.move_section(cx, &loft, from, arrow_target(&loft, from, later));
                    return self.show_selected(&cx.read());
                }
            }
            LoftMessage::Drop { from, gap } => {
                self.move_section(cx, &loft, from, Ok(drop_target(from, gap)));
            }
            LoftMessage::EdgeScroll(dy) => {
                let list = if Self::floats(&cx.read()) {
                    LIST_SCROLL
                } else {
                    icara::SHEET_INPUTS.into()
                };
                return iced::widget::operation::scroll_by(
                    list,
                    scrollable::AbsoluteOffset { x: 0.0, y: dy },
                );
            }
        }
        iced::Task::none()
    }

    /// Puts the section at `from` where `to` says and selects its row, or says why it stays.
    fn move_section(
        &mut self,
        cx: &mut Cx<'_>,
        loft: &Loft,
        from: usize,
        to: Result<usize, &'static str>,
    ) {
        self.loft_rows.selected = loft.sections.get(from).copied();
        match to.and_then(|to| loft.reordered(from, to).ok_or(POINT_INSIDE)) {
            Ok(sections) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Loft(loft) = op {
                    loft.sections = sections;
                }
            }),
            Err(reason) => self.notify(format!("{reason}.")),
        }
    }

    /// The rows of the section list as a dump shows them.
    #[cfg(debug_driver)]
    pub(crate) fn section_rows(&self, cx: &ViewCx<'_>) -> Option<String> {
        let loft = Self::drafted_loft(cx).filter(|_| Self::lists_sections(cx))?;
        let steps = Self::steps(cx);
        let row = |(at, sketch): (usize, &Uuid)| {
            let name = steps.iter().find(|step| step.id == *sketch);
            let name = name.map_or("Deleted sketch", |step| step.name.as_str());
            let point = if is_point(loft, at) { " point" } else { "" };
            let star = if self.loft_rows.selected == Some(*sketch) {
                "*"
            } else {
                ""
            };
            format!("\"{}. {name}{point}\"{star}", at + 1)
        };
        let rows: Vec<String> = loft.sections.iter().enumerate().map(row).collect();
        Some(rows.join(" "))
    }

    /// The sections in loft order from the second one on, with arrows that move a row and rows that can be dragged.
    pub(crate) fn section_list<'a>(
        &self,
        cx: &ViewCx<'_>,
        loft: &Loft,
    ) -> Option<iced::Element<'a, Message>> {
        if !Self::lists_sections(cx) {
            return None;
        }
        let steps = Self::steps(cx);
        let rows = loft
            .sections
            .iter()
            .enumerate()
            .map(|(at, sketch)| {
                let name = steps.iter().find(|step| step.id == *sketch);
                let label = |name: &str| format!("{}. {name}", at + 1);
                let point = is_point(loft, at);
                let cell = match name {
                    Some(step) if point => {
                        icara::NameCell::Noted(label(&step.name), "point".into())
                    }
                    Some(step) => label(&step.name).into(),
                    None => icara::NameCell::Struck(label("Deleted sketch")),
                };
                let row = icara::tree_row(
                    icara::RowIcon::Icon(if point {
                        icara::Icon::Point
                    } else {
                        icara::Icon::Sketch
                    }),
                    cell,
                )
                .error(name.is_none())
                .selected(self.loft_rows.selected == Some(*sketch))
                .trailing(iced::Element::from(row![
                    arrow(loft, at, false),
                    arrow(loft, at, true)
                ]))
                .on_press(Message::Loft(LoftMessage::Select(*sketch)));
                let row = mouse_area(row)
                    .on_enter(Message::Loft(LoftMessage::Hover(at, true)))
                    .on_exit(Message::Loft(LoftMessage::Hover(at, false)));
                (row.into(), icara::timeline::RailMark::Active)
            })
            .collect();
        let dragged = loft.clone();
        let list = icara::timeline(rows)
            .on_reorder(
                move |from, gap| icara::DropLine {
                    allowed: dragged
                        .reordered(from, drop_target(from, gap.rows_above))
                        .is_some(),
                    indent: 0.0,
                },
                |from, gap| {
                    Message::Loft(LoftMessage::Drop {
                        from,
                        gap: gap.rows_above,
                    })
                },
            )
            .rows_named(&loft.sections)
            .on_edge_scroll(|dy| Message::Loft(LoftMessage::EdgeScroll(dy)));
        Some(if Self::floats(cx) {
            container(scrollable(column![list]).id(LIST_SCROLL))
                .max_height(FLOATING_HEIGHT)
                .into()
        } else {
            list.into()
        })
    }

    /// Whether the dialog floats, so the list scrolls and not the dialog's inputs.
    fn floats(cx: &ViewCx<'_>) -> bool {
        matches!(
            Self::dialog_layout(cx).dialog,
            workspace::DialogPlace::Float { .. }
        )
    }
}

/// The arrow moving the section at `from`, greyed with the reason where it can't.
fn arrow<'a>(loft: &Loft, from: usize, later: bool) -> iced::Element<'a, Message> {
    let target = arrow_target(loft, from, later);
    let button = icara::row_icon_button(
        if later {
            icara::Icon::ChevronDown
        } else {
            icara::Icon::ChevronUp
        },
        target
            .is_ok()
            .then_some(Message::Loft(LoftMessage::Shift { from, later })),
    );
    let tip = match (target, later) {
        (Err(reason), _) => reason.into(),
        (Ok(to), _) if to.abs_diff(from) > 1 => format!(
            "Move to the {}. {POINT_INSIDE}",
            if later { "end" } else { "start" }
        ),
        (Ok(_), true) => "Move down (Alt+Down)".into(),
        (Ok(_), false) => "Move up (Alt+Up)".into(),
    };
    icara::tooltip(button, tip)
}
