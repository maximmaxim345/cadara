//! The Flat pattern dialog, its texts and its dump.

use super::sheet::About;
use super::{k_factor, FlatMessage, FlatTool, Row};
use crate::{Message, PartWorkspace, ViewCx};
use model_io::flat::unfold::{Bend, DoubtKind, Unfolded};
use model_io::path2;
use modeling_module::body::PartId;
use std::borrow::Cow;
use workspace_kit::export::{counted, first_gaps, gaps_of_part, ExportError, OwnPart};
use workspace_kit::ui::numbers::{format_significant, format_value, size_text};

/// Why a K factor is no number the sheet can be laid flat with.
const K_HINT: &str = "Enter a K factor from 0 to 1, like 0.44.";
/// What stands by the file while the rollback marker is not at the end.
const ROLLED_BACK: &str = "Shows the part as rolled back, later steps are missing.";
/// Height of the bend rows before they scroll.
const ROWS_SHOWN: f32 = 5.0 * icara::tree_row::ROW_HEIGHT;

/// The line of `count` doubts of a `kind`. `others` says that other lines tell of material too.
fn doubt_text(
    cx: &ViewCx<'_>,
    kind: DoubtKind,
    count: usize,
    thickness: f64,
    others: bool,
) -> String {
    let unit = PartWorkspace::units(cx).length;
    match kind {
        DoubtKind::Wider(by) => format!(
            "{} up to {} {} wider on one side of the sheet. The file has the larger size.",
            counted(
                count,
                "opening across a bend is",
                "openings across a bend are"
            ),
            format_significant(by / unit.millimeters(), 2),
            unit.suffix()
        ),
        DoubtKind::Slanted => format!(
            "{} not go straight through. The file has the shape on the side of the base face.",
            counted(count, "opening does", "openings do")
        ),
        DoubtKind::SlantedRim => "The rim is not square to the sheet. The file has the outline \
                                  on the side of the base face."
            .into(),
        DoubtKind::AtRim => format!(
            "{} out at the rim, which the file doesn't show.",
            counted(
                count,
                "opening on the other side runs",
                "openings on the other side run"
            )
        ),
        DoubtKind::Shared => format!(
            "{} to an opening on the other side that another one leads to as well. Check the \
             shape in the file.",
            counted(count, "opening leads", "openings lead")
        ),
        DoubtKind::NoRelief => format!(
            "Two bends meet {}. Cut a relief of about {}.",
            if count == 1 {
                "here".to_owned()
            } else {
                format!("in {count} places")
            },
            PartWorkspace::length_text(cx, thickness)
        ),
        DoubtKind::PastRim => "Material past the edge is left out.".into(),
        DoubtKind::Thinner => "The sheet is thinner here, which the file doesn't show.".into(),
        DoubtKind::Volume { left_out, told } => {
            if others && !told && left_out.abs() < 0.005 {
                return "The other notes don't add up to the material of the part. Check the \
                        outline."
                    .into();
            }
            let share = format_significant(100.0 * left_out.abs(), 2);
            let differs = if left_out > 0.0 {
                format!("The flat sheet leaves out {share} % of the part.")
            } else {
                format!("The flat sheet has {share} % more material than the part.")
            };
            let why = match (told, others) {
                (true, _) => "The other notes say why.",
                (false, true) => "The other notes don't explain all of it, check the outline.",
                (false, false) => "Check the outline.",
            };
            format!("{differs} {why}")
        }
        DoubtKind::OtherPieces(pieces) => format!(
            "{} not joined to this one left out.",
            counted(pieces, "piece", "pieces")
        ),
    }
}

impl PartWorkspace {
    /// `value` millimeters in the document's unit, with it.
    fn length_text(cx: &ViewCx<'_>, value: f64) -> String {
        let unit = Self::units(cx).length;
        format!("{} {}", size_text(unit, value), unit.suffix())
    }

    /// The size of the flat sheet, like `96.52 x 30 mm`.
    fn flat_size(cx: &ViewCx<'_>, sheet: &Unfolded) -> String {
        let [low, high] = path2::bounds(&sheet.flat.cut).unwrap_or_default();
        format!(
            "{} x {}",
            size_text(Self::units(cx).length, high[0] - low[0]),
            Self::length_text(cx, high[1] - low[1])
        )
    }

    /// The Flat pattern dialog.
    pub(crate) fn flat_pattern_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use iced::widget::{column, row, text};
        let tool = self.flat_pattern.as_ref()?;
        let send = Message::FlatPattern;
        let sheet = tool.sheet();
        let mut body = column![].spacing(8);
        if let Some(part) = &tool.body {
            let name = Self::part_title(cx, &PartId::Body(part.clone()));
            // The size comes first, so the short sheet of a phone shows it.
            let (label, line) = sheet.map_or_else(
                || ("Part".to_owned(), name.clone()),
                |sheet| {
                    let thickness = Self::length_text(cx, sheet.thickness);
                    let size = Self::flat_size(cx, sheet);
                    (
                        format!("Flat size of {name}"),
                        format!("{size}, {thickness} thick"),
                    )
                },
            );
            let line = text(line).size(icara::theme::TEXT_BODY);
            body = body.push(icara::caption(label, line));
        }
        let picked = if tool.base.is_some() {
            "Picked face"
        } else {
            "Largest flat"
        };
        let summary = (!tool.picking).then_some(picked);
        let mut base = icara::selection_field("Base face", summary.map(Into::into), "Pick a face")
            .active(tool.picking)
            .on_activate(send(FlatMessage::PickBase));
        if tool.base.is_some() {
            base = base.on_clear(send(FlatMessage::ClearBase));
        }
        body = body.push(base);
        let ready = self.landed_sheet(cx).is_some();
        // Above the K factor, so the short sheet of a phone shows it.
        body = body.push(
            row![
                icara::pill_button("Export DXF", ready.then(|| send(FlatMessage::Export))),
                icara::checkbox("Bend lines", cx.shared.bend_lines, move |on| {
                    send(FlatMessage::BendLines(on))
                }),
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center),
        );
        if Self::rolled_back(cx) {
            let missing = icara::StatusLine::warning(ROLLED_BACK);
            body = body.push(icara::status_block(vec![missing]));
        }
        body = body.push(
            icara::value_field("K factor", tool.k_text.as_str(), "")
                .on_input(move |text| send(FlatMessage::KFactor(text)))
                .on_submit(send(FlatMessage::SubmitKFactor))
                .on_blur(send(FlatMessage::LeaveKFactor))
                .on_escape(Message::Escape)
                .error(k_factor(&tool.k_text).is_none().then_some(K_HINT)),
        );
        let bends: Vec<Option<&Bend>> = match (&tool.shown, sheet) {
            (_, Some(sheet)) => sheet.bends.iter().map(Some).collect(),
            (Some(_), None) => Vec::new(),
            (None, None) => vec![None; tool.bends],
        };
        if !bends.is_empty() {
            body = body.push(bend_rows(cx, &bends, tool.selected));
        }
        let prompt = tool.picking.then(|| {
            icara::prompt_line(
                if tool.body.is_some() {
                    "Pick a flat face that stays where it is."
                } else {
                    "Pick a flat face of the part to lay flat."
                },
                false,
            )
        });
        let below = column![icara::status_block(self.flat_lines(cx, tool))].push(prompt);
        let no_sheet = if tool.picking {
            "Pick a base face first"
        } else {
            "The part is not laid flat yet"
        };
        let body = icara::option_help(body, crate::option_help::FLAT_PATTERN)
            .greyed("Export DXF", no_sheet);
        Some(
            icara::Dialog::new("Flat pattern", body)
                .hint(Some(below))
                .hold(&"flat pattern")
                .actions(
                    ("Cancel", Some(send(FlatMessage::Cancel))),
                    (
                        "Accept",
                        (ready && cx.read_only.is_none()).then(|| send(FlatMessage::Accept)),
                    ),
                ),
        )
    }

    /// What the dialog says of the last result and what it waits for.
    fn flat_lines<'a>(
        &self,
        cx: &ViewCx<'_>,
        tool: &FlatTool,
    ) -> Vec<icara::StatusLine<'a, Message>> {
        use icara::StatusLine;
        let unit = Self::units(cx).length;
        let mut lines = Vec::new();
        lines.extend(tool.failed.clone().map(StatusLine::error));
        lines.extend(
            cx.read_only.map(|why| {
                StatusLine::info(format!("{} The choices here are not saved.", why.text))
            }),
        );
        let Some(part) = &tool.body else {
            return lines;
        };
        match self.landed_model(cx) {
            None if self.cache.building(cx.data) => {
                lines.push(StatusLine::info("The model is still building."));
            }
            None => lines.push(StatusLine::error(ExportError::Failed.to_string())),
            Some(shown) if shown.model().body(part).is_none() => {
                let gone = "This part is gone. Pick a face of another one.";
                lines.push(StatusLine::error(gone).action(
                    "Pick again",
                    (!tool.picking).then_some(Message::FlatPattern(FlatMessage::PickBase)),
                ));
                return lines;
            }
            Some(shown) => {
                let gaps = gaps_of_part(&OwnPart {
                    view: cx.view,
                    data: cx.data,
                    steps: Self::persistent(cx),
                    built: shown.model(),
                    units: Self::units(cx),
                    whole: false,
                });
                lines.extend(first_gaps(gaps).into_iter().map(StatusLine::warning));
            }
        }
        let Some(laid) = &tool.shown else {
            // The field says what is wrong with a K factor.
            let waits = lines.len() == usize::from(cx.read_only.is_some());
            if waits && k_factor(&tool.k_text).is_some() {
                lines.push(StatusLine::info("Laying the part flat."));
            }
            return lines;
        };
        let doubts = laid.problems.iter();
        let doubts = doubts.filter(|problem| matches!(problem.about, About::Doubt(..)));
        let noted = (laid.sheet.as_ref()).is_ok_and(|sheet| !sheet.flat.notes.is_empty());
        let others = noted || doubts.count() > 1;
        for (n, problem) in laid.problems.iter().enumerate() {
            let again = tool.base.is_some() && !tool.picking;
            let again = again.then_some(Message::FlatPattern(FlatMessage::PickBase));
            let line = match &problem.about {
                About::Refused(error) => {
                    StatusLine::error(error.text(unit)).action("Pick again", again)
                }
                About::Repaired(by) => {
                    let check = format!("The base face was repaired from its {by}, check it.");
                    StatusLine::warning(check).action("Pick again", again)
                }
                About::Doubt(kind, count) => {
                    let thickness = tool.sheet().map_or(0.0, |sheet| sheet.thickness);
                    StatusLine::warning(doubt_text(cx, *kind, *count, thickness, others))
                }
            };
            let hover = |row| Message::FlatPattern(FlatMessage::Hover(row));
            lines.push(if problem.marks.is_empty() {
                line
            } else {
                line.on_hover(hover(Some(Row::Problem(n))), hover(None))
            });
        }
        if let Ok(sheet) = &laid.sheet {
            lines.extend(workspace_kit::export::flat_notes(&sheet.flat, unit));
            if k_factor(&tool.k_text).is_some_and(|k| k.get() > 0.5) {
                lines.push(StatusLine::info(
                    "Tables that follow DIN 6935 give twice the K factor. Halve a value taken \
                     from one.",
                ));
            }
        }
        // Errors first, then warnings, then what needs nothing done.
        lines.sort_by_key(|line| match line.level() {
            icara::StatusLevel::Error => 0,
            icara::StatusLevel::Warning => 1,
            icara::StatusLevel::Info => 2,
        });
        lines
    }

    /// Why no flat pattern opens in History, whose states take no choices, `None` elsewhere.
    pub(crate) fn history_tip(cx: &ViewCx<'_>) -> Option<Cow<'static, str>> {
        let history = workspace::ReadOnly::HISTORY;
        (cx.read_only == Some(&history)).then_some(history.text)
    }

    /// The Flat pattern tool of the Inspect group, greyed with `blocker` as its tip.
    pub(crate) fn flat_pattern_tool(
        &self,
        cx: &ViewCx<'_>,
        blocker: Option<&'static str>,
    ) -> icara::Tool<Message> {
        let empty = Self::shown_model(cx).is_none_or(|model| model.bodies.is_empty());
        let blocker = blocker.or_else(|| empty.then_some("Make a body first"));
        let blocker = blocker.map(Cow::Borrowed).or_else(|| Self::history_tip(cx));
        icara::Tool::new(
            icara::Icon::FlatPattern,
            "Flat pattern",
            self.flat_pattern.is_some(),
            blocker
                .is_none()
                .then_some(Message::FlatPattern(FlatMessage::Toggle)),
        )
        .tip(blocker)
        .help(Some(crate::tool_help::FLAT_PATTERN))
        .search_names(&["sheet metal", "unfold", "unbend", "k factor", "development"])
        .fit(icara::Fit::Partial)
    }

    /// The message of `msg flatpattern` with `arg`, and of `msg flatpattern:dxf:<path>`.
    #[cfg(debug_driver)]
    pub(crate) fn flat_pattern_debug(arg: &str) -> Option<Message> {
        let (action, value) = arg.split_once(':').unwrap_or((arg, ""));
        Some(Message::FlatPattern(match action {
            "" => FlatMessage::Toggle,
            "base" => FlatMessage::PickBase,
            "largest" => FlatMessage::ClearBase,
            "k" => FlatMessage::SetKFactor(value.into()),
            "bendlines" => FlatMessage::BendLines(value != "off"),
            "hover" => FlatMessage::Hover(Some(Row::Bend(value.parse().ok()?))),
            "hoverline" => FlatMessage::Hover(Some(Row::Problem(value.parse().ok()?))),
            "unhover" => FlatMessage::Hover(None),
            "select" => FlatMessage::Select(value.parse().ok()?),
            "dxf" => FlatMessage::ExportTo(value.into()),
            _ => return None,
        }))
    }

    /// The open dialog and what its part looks like flat, for `dump`.
    #[cfg(debug_driver)]
    pub(crate) fn flat_pattern_dump(&self, cx: &ViewCx<'_>) -> Option<String> {
        let tool = self.flat_pattern.as_ref()?;
        let part = tool.body.as_ref().map_or_else(
            || "none".into(),
            |body| Self::part_title(cx, &PartId::Body(body.clone())),
        );
        let shown = |sheet: &Unfolded| {
            let bends: Vec<String> = (sheet.bends.iter())
                .map(|bend| format!("{} radius {:.3}", bend_name(bend), bend.radius))
                .collect();
            format!(
                "size={:?} thickness={:.3} bends=[{}]",
                Self::flat_size(cx, sheet),
                sheet.thickness,
                bends.join(", ")
            )
        };
        let sheet = tool.shown.as_ref().map(|laid| {
            let sheet = laid.sheet.as_ref();
            sheet.map_or_else(|_| "refused".into(), shown)
        });
        let missing = Self::rolled_back(cx).then(|| icara::StatusLine::warning(ROLLED_BACK));
        let lines: Vec<String> = (missing.iter().chain(&self.flat_lines(cx, tool)))
            .map(|line| {
                let level = match line.level() {
                    icara::StatusLevel::Error => "error",
                    icara::StatusLevel::Warning => "warning",
                    icara::StatusLevel::Info => "info",
                };
                format!("{level}: {}", line.message())
            })
            .collect();
        Some(format!(
            "debug dump flat pattern: part={part:?} base={} picking={} k={:?} bendlines={} \
             file={:?} ready={} lit={:?} {} lines={lines:?}",
            if tool.base.is_some() {
                "picked"
            } else {
                "largest"
            },
            tool.picking,
            tool.k_text,
            cx.shared.bend_lines,
            self.flat_file_name(cx).unwrap_or_default(),
            self.landed_sheet(cx).is_some(),
            tool.lit(),
            sheet.unwrap_or_else(|| "none".into()),
        ))
    }
}

/// Like `90° up`, towards the viewer of the flat sheet.
fn bend_name(bend: &Bend) -> String {
    format!(
        "{}\u{b0} {}",
        format_value(bend.angle.to_degrees()),
        if bend.up { "up" } else { "down" }
    )
}

/// A row for each of `bends`, scrolling past [`ROWS_SHOWN`], with only its number while the
/// bend is still being worked out.
fn bend_rows<'a>(
    cx: &ViewCx<'_>,
    bends: &[Option<&Bend>],
    selected: Option<usize>,
) -> iced::Element<'a, Message> {
    use iced::widget::{column, container, mouse_area, text};
    let send = Message::FlatPattern;
    let rows = column(bends.iter().enumerate().map(|(n, bend)| {
        let icon = icara::RowIcon::Icon(icara::Icon::FlatPattern);
        let Some(bend) = bend else {
            return icara::tree_row(icon, format!("{}.", n + 1)).into();
        };
        let radius = PartWorkspace::length_text(cx, bend.radius);
        let row = icara::tree_row(icon, format!("{}. {}", n + 1, bend_name(bend)))
            .trailing(Some(
                text(format!("Inside radius {radius}"))
                    .size(icara::theme::TEXT_ROW)
                    .wrapping(text::Wrapping::None)
                    .into(),
            ))
            .selected(selected == Some(n))
            .on_press(send(FlatMessage::Select(n)));
        mouse_area(row)
            .on_enter(send(FlatMessage::Hover(Some(Row::Bend(n)))))
            .on_exit(send(FlatMessage::Hover(None)))
            .into()
    }));
    let list = container(icara::scrollable(rows)).max_height(icara::density::height(ROWS_SHOWN));
    icara::caption("Bends", list)
}
