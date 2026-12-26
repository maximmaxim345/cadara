//! The Interference panel, and its debug driver messages and dump.

#[cfg(debug_driver)]
use super::rows::Found;
use super::rows::{length, Row};
use super::{same_pair, Hold, InterferenceMessage, LISTED};
use crate::analysis::{Analysis, AnalysisMessage};
use assembly_module::interference::{Check, PieceId};
use iced::widget::{column, container, mouse_area, row, scrollable, text};
use modeling_module::expression::Units;

/// The panel's first line, naming what `check` checks, `None` with fewer than two parts to check.
fn scope_line(
    check: &Check,
    chosen: &[PieceId],
    part_name: &impl Fn(&PieceId) -> String,
) -> Option<String> {
    let parts = check.parts();
    match chosen {
        [one] if parts.len() > 1 && parts.iter().any(|p| p.id == *one) => Some(format!(
            "Checks {} against the {} other shown parts.",
            part_name(one),
            parts.len() - 1
        )),
        _ if parts.len() < 2 => None,
        [] | [_] => Some(format!("Checks the {} shown parts.", parts.len())),
        _ => Some(format!("Checks the {} selected parts.", parts.len())),
    }
}

impl Analysis {
    /// The Interference panel where `layout` places it, naming parts with `part_name`, `building`
    /// while the model to check is not there yet.
    pub fn interference_panel(
        &self,
        layout: &workspace::Layout,
        units: Units,
        building: bool,
        part_name: impl Fn(&PieceId) -> String,
    ) -> Option<icara::Dialog<'_, AnalysisMessage>> {
        let tool = self.interference.as_ref()?;
        if tool.held == Some(Hold::Apart) {
            let line = "Checks once the parts stand together again.";
            return Some(dialog(column![note(line)].into(), None));
        }
        let check = tool.check.as_deref();
        let scope = check.and_then(|c| scope_line(c, &tool.chosen, &part_name));
        let mut body = column![].spacing(6);
        let Some((check, scope)) = check.zip(scope) else {
            body = body.push(note(if building {
                "The model is building"
            } else {
                "Show two parts to check them."
            }));
            return Some(dialog(body.into(), None));
        };
        let limit = &self.interference_limit;
        body = body.push(note(scope)).push(
            icara::value_field("Gaps below", limit.text(units), units.length.suffix())
                .on_input(|text| AnalysisMessage::Interference(InterferenceMessage::Limit(text)))
                .error(limit.error()),
        );
        let (done, total) = check.progress();
        let running = !check.done() && !check.stopped();
        if tool.held.is_some() {
            body = body.push(note("Checks again when the part is let go."));
        } else if running {
            body = body.push(note(format!("Checking pair {} of {total}.", done + 1)));
        } else if !check.done() {
            body = body.push(note(format!("Stopped after {done} of {total} pairs.")));
        }
        let mut rest = column![];
        if tool.held.is_none() {
            let size = (limit.millimeters > 0.0).then(|| length(limit.millimeters, units));
            // The parts of an Assembly are mostly printed one by one.
            let fuses = !tool.checks_instances();
            let mut lines = Vec::new();
            for list in 0..4 {
                let found = tool.rows.iter().filter(|row| row.found.order() == list);
                let count = found.count();
                let folds = list == TOUCHING && tool.folds_touching();
                if let Some(line) = heading(list, count, size.as_deref(), check.done(), fuses) {
                    let line = container(text(line)).padding([4, 0]);
                    lines.push(if list == TOUCHING {
                        fold_line(line, folds)
                    } else {
                        line.into()
                    });
                }
                if folds {
                    continue;
                }
                let listed = tool.listed().filter(|row| row.found.order() == list);
                lines.extend(listed.map(|row| {
                    let selected = tool.selected.as_ref();
                    let selected = selected.is_some_and(|pair| same_pair(pair, &row.parts));
                    let pair = Some(Box::new(row.parts.clone()));
                    mouse_area(pair_row(row, selected, units, &part_name))
                        .on_enter(AnalysisMessage::Interference(InterferenceMessage::Hover(
                            pair,
                        )))
                        .on_exit(AnalysisMessage::Interference(InterferenceMessage::Hover(
                            None,
                        )))
                        .into()
                }));
                if count > LISTED {
                    lines.push(note(format!("and {} more", grouped(count - LISTED))).into());
                }
            }
            if layout.dialog.is_sheet() {
                let below = lines.split_off(lines.len().min(SHORT_SHEET_LINES));
                body = body.push(column(lines));
                rest = column(below);
            } else {
                let height = icara::density::height(LISTS_HEIGHT);
                body = body.push(container(scrollable(column(lines))).max_height(height));
            }
        }
        let action = if running {
            Some(("Stop", InterferenceMessage::Stop))
        } else if (!check.done() || check.broke_down()) && tool.held.is_none() {
            Some(("Check again", InterferenceMessage::Again))
        } else {
            None
        };
        // A short sheet would else end at the size field, above the lists.
        Some(dialog(column![icara::short_end(body), rest].into(), action))
    }

    /// The message a debug driver `interference` argument names: nothing toggles the panel,
    /// `hover:N` and `select:N` name the Nth row counted from 0, `gap:TEXT` types the size,
    /// `touching` folds or unfolds the touching pairs.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn interference_debug(&self, arg: &str) -> Option<AnalysisMessage> {
        let row = |n: &str| {
            let tool = self.interference.as_ref()?;
            Some(Box::new(
                tool.rows.get(n.parse::<usize>().ok()?)?.parts.clone(),
            ))
        };
        let (action, value) = arg.split_once(':').unwrap_or((arg, ""));
        Some(AnalysisMessage::Interference(match action {
            "" => return Some(AnalysisMessage::ToggleInterference),
            "stop" => InterferenceMessage::Stop,
            "again" => InterferenceMessage::Again,
            "unhover" => InterferenceMessage::Hover(None),
            "hover" => InterferenceMessage::Hover(Some(row(value)?)),
            "select" => InterferenceMessage::Select(row(value)?),
            "gap" => InterferenceMessage::Limit(value.into()),
            "touching" => InterferenceMessage::FoldTouching,
            _ => return None,
        }))
    }

    /// The open Interference panel's pairs, for `dump`.
    #[cfg(debug_driver)]
    pub fn interference_dump(&self, part_name: impl Fn(&PieceId) -> String) -> Option<String> {
        let tool = self.interference.as_ref()?;
        let check = tool.check.as_deref();
        let (done, total) = check.map_or((0, 0), Check::progress);
        let limit = self.interference_limit.millimeters;
        let mut lists = [const { Vec::new() }; 3];
        for row in &*tool.rows {
            let names = format!("{}+{}", part_name(&row.parts[0]), part_name(&row.parts[1]));
            let (list, row) = match row.found {
                Found::Overlap(volume) => (0, format!("{names}:{volume:.6}")),
                Found::Failed => (0, format!("{names}:failed")),
                Found::Gap(gap) if gap.least < gap.distance => {
                    (1, format!("{names}:at most {:.6}", gap.distance))
                }
                Found::Gap(gap) => (1, format!("{names}:{:.6}", gap.distance)),
                Found::Touching(_) => (2, names),
            };
            lists[list].push(row);
        }
        let [overlaps, gaps, touching] = lists.map(|list| list.join(", "));
        Some(format!(
            "debug dump interference: parts={} pairs={done}/{total} compared={} running={} \
             stopped={} held={} overlaps=[{overlaps}] limit={limit} gaps=[{gaps}] \
             touching=[{touching}] folded={} hovered={} selected={}",
            check.map_or(0, |c| c.parts().len()),
            check.map_or(0, Check::compared),
            check.is_some_and(|c| !c.done() && !c.stopped()),
            check.is_some_and(Check::stopped),
            tool.held.is_some(),
            tool.folds_touching(),
            tool.hovered.is_some(),
            tool.selected.is_some(),
        ))
    }
}

fn note<'a>(line: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(line)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DISABLED_INK)
}

/// The line over the list of [`Found::order`] `list`, that none was found only once the check is
/// `done`. `size` is the one gaps lie below, `None` when gaps are not listed. Pairs that touch
/// become one part in a print of all when it `fuses` them.
fn heading(
    list: usize,
    count: usize,
    size: Option<&str>,
    done: bool,
    fuses: bool,
) -> Option<String> {
    let many = grouped(count);
    Some(match (list, count) {
        (0, 0) if done => "No parts overlap.".into(),
        (0, 1) => "1 pair overlaps.".into(),
        (0, 2..) => format!("{many} pairs overlap."),
        (2, 0) if done => format!("No gaps below {}.", size?),
        (2, 1) => format!("1 gap below {}.", size?),
        (2, 2..) => format!("{many} gaps below {}.", size?),
        (TOUCHING, 1) if fuses => "1 pair touches. Printed together it fuses.".into(),
        (TOUCHING, 2..) if fuses => format!("{many} pairs touch. Printed together they fuse."),
        (TOUCHING, 1) => "1 pair touches.".into(),
        (TOUCHING, 2..) => format!("{many} pairs touch."),
        _ => return None,
    })
}

/// `n` with a comma between its thousands.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let groups = digits.as_bytes().rchunks(3).rev();
    let groups: Vec<_> = groups.map(String::from_utf8_lossy).collect();
    groups.join(",")
}

/// The line over the touching pairs, which a press folds or unfolds.
fn fold_line(
    line: iced::widget::Container<'_, AnalysisMessage>,
    folds: bool,
) -> iced::Element<'_, AnalysisMessage> {
    let fold = AnalysisMessage::Interference(InterferenceMessage::FoldTouching);
    let chevron = if folds {
        icara::Icon::ChevronDown
    } else {
        icara::Icon::ChevronUp
    };
    let line = row![
        line.width(iced::Fill),
        icara::icon_button(chevron, Some(fold.clone())),
    ]
    .align_y(iced::Center);
    icara::tap_area(line).on_press(fold).into()
}

fn pair_row<'a>(
    row: &Row,
    selected: bool,
    units: Units,
    part_name: &impl Fn(&PieceId) -> String,
) -> iced::Element<'a, AnalysisMessage> {
    let name = format!(
        "{} and {}",
        part_name(&row.parts[0]),
        part_name(&row.parts[1])
    );
    icara::tree_row(
        icara::RowIcon::Icon(icara::Icon::Interference),
        icara::NameCell::Editor(icara::ellipsized(
            name.clone(),
            icara::theme::TEXT_ROW,
            f32::INFINITY,
        )),
    )
    .trailing(Some(
        text(row.found.value(units))
            .size(icara::theme::TEXT_ROW)
            .wrapping(text::Wrapping::None)
            .into(),
    ))
    .selected(selected)
    .control(name)
    .picks(true)
    .on_press(AnalysisMessage::Interference(InterferenceMessage::Select(
        Box::new(row.parts.clone()),
    )))
    .into()
}

/// The [`Found::order`](super::rows::Found::order) of the touching pairs.
const TOUCHING: usize = 3;

/// How many lines of the lists a short sheet shows, which scrolls as a whole.
const SHORT_SHEET_LINES: usize = 4;

/// Height of the lists before they scroll, ten rows.
const LISTS_HEIGHT: f32 = 10.0 * icara::tree_row::ROW_HEIGHT;

fn dialog<'a>(
    body: iced::Element<'a, AnalysisMessage>,
    action: Option<(&'static str, InterferenceMessage)>,
) -> icara::Dialog<'a, AnalysisMessage> {
    let close = AnalysisMessage::ToggleInterference;
    let footer = match action {
        Some((label, message)) => icara::dialog_footer(
            (label, Some(AnalysisMessage::Interference(message))),
            ("Close", Some(close)),
        ),
        None => icara::lone_footer(icara::pill_button("Close", Some(close))),
    };
    icara::Dialog::new("Interference", body).footer(footer)
}
