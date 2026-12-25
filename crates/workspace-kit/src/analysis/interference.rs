//! The Interference tool: lists the placed parts of an assembly that overlap
//! and draws what they share.

use crate::analysis::{Analysis, AnalysisMessage};
use assembly_module::interference::{Check, Kept, Overlap};
use model_mesh::mesh_cache::SharedModel;
use model_mesh::rich_mesh::GhostMesh;
use modeling_module::expression::Units;
use modeling_module::occurrence::Occurrence;
use modeling_workspace::viewport::state::ModelingViewportState;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

/// Checks comparing pairs away from the drawing thread.
#[cfg(not(target_arch = "wasm32"))]
static CHECKING: AtomicUsize = AtomicUsize::new(0);

/// Whether a check still compares pairs.
#[cfg(debug_driver)]
pub fn checking() -> bool {
    CHECKING.load(Ordering::SeqCst) > 0
}

#[derive(Debug, Clone, Copy)]
pub enum InterferenceMessage {
    /// The pointer entered the row of a pair, or left the rows.
    Hover(Option<[Uuid; 2]>),
    /// A press on the row of a pair.
    Select([Uuid; 2]),
    Stop,
    Again,
}

/// What holds a check back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A dialog is open in place of the panel.
    Drafting,
    /// A part or a joint handle is being dragged.
    Dragging,
    /// The view still draws the parts of an exploded view apart.
    Apart,
}

/// The open Interference panel.
#[derive(Debug, Clone, Default)]
pub struct InterferenceTool {
    /// The parts selected when it opened.
    chosen: Vec<Uuid>,
    check: Option<Arc<Check>>,
    /// The model `check` runs on.
    checked: Option<SharedModel>,
    held: Option<Hold>,
    hovered: Option<[Uuid; 2]>,
    selected: Option<[Uuid; 2]>,
    /// How many pairs of `check` were compared when its overlaps were last drawn.
    drawn: Option<usize>,
    /// The first result since the panel opened or came back from behind a draft shows.
    framed: bool,
}

/// One row of the panel.
struct Row {
    parts: [Uuid; 2],
    /// `None` when the kernel can't compare the pair.
    volume: Option<f64>,
}

impl InterferenceTool {
    /// The overlapping pairs, largest first, then the pairs the kernel can't compare.
    fn rows(&self) -> Vec<Row> {
        let Some(check) = &self.check else {
            return Vec::new();
        };
        let mut rows: Vec<Row> = check
            .pairs()
            .into_iter()
            .filter_map(|pair| match pair.overlap? {
                Overlap::Interference { volume, .. } => Some(Row {
                    parts: pair.parts,
                    volume: Some(volume),
                }),
                Overlap::Failed => Some(Row {
                    parts: pair.parts,
                    volume: None,
                }),
                Overlap::Clear | Overlap::Contact => None,
            })
            .collect();
        rows.sort_by(|a, b| match (a.volume, b.volume) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
        rows
    }

    /// The pair whose parts are outlined: the hovered row's, else the selected one's.
    const fn outlined(&self) -> Option<[Uuid; 2]> {
        match self.hovered {
            Some(pair) => Some(pair),
            None => self.selected,
        }
    }
}

/// The parts of `model` the check takes and the part it checks against, from the parts `chosen` when it opened.
fn scope(model: &SharedModel, chosen: &[Uuid]) -> (Vec<Occurrence>, Option<Uuid>) {
    // An assembly with all its parts hidden shows nothing.
    let visible = |o: &&Occurrence| o.leaves().iter().any(|leaf| leaf.shown);
    let shown = model.0.occurrences.iter().filter(visible).cloned();
    match chosen {
        [one] if shown.clone().any(|o| o.id == *one) => (shown.collect(), Some(*one)),
        [] | [_] => (shown.collect(), None),
        many => (shown.filter(|o| many.contains(&o.id)).collect(), None),
    }
}

/// Starts checking the parts of `model` chosen by `chosen` on a build thread, which the web lacks.
fn start(model: &SharedModel, chosen: &[Uuid], kept: &mut Kept) -> Arc<Check> {
    let (parts, against) = scope(model, chosen);
    let check = Arc::new(Check::new(parts, against, kept));
    #[cfg(not(target_arch = "wasm32"))]
    if !check.done() {
        struct Running;
        impl Drop for Running {
            fn drop(&mut self) {
                CHECKING.fetch_sub(1, Ordering::SeqCst);
            }
        }
        CHECKING.fetch_add(1, Ordering::SeqCst);
        let running = Running;
        // Closing the panel, the tab or the document drops the check, which ends the thread after its pair.
        let check = Arc::downgrade(&check);
        crate::background::spawner().spawn(Box::new(move || {
            let _running = running;
            while check.upgrade().is_some_and(|check| check.step()) {
                crate::background::wake();
            }
        }));
    }
    check
}

/// The panel's first line, naming what `check` checks, `None` with fewer than two parts to check.
fn scope_line(
    check: &Check,
    chosen: &[Uuid],
    part_name: &impl Fn(Uuid) -> String,
) -> Option<String> {
    let parts = check.parts();
    match chosen {
        [one] if parts.len() > 1 && parts.iter().any(|p| p.id == *one) => Some(format!(
            "Checks {} against the {} other shown parts.",
            part_name(*one),
            parts.len() - 1
        )),
        _ if parts.len() < 2 => None,
        [] | [_] => Some(format!("Checks the {} shown parts.", parts.len())),
        _ => Some(format!("Checks the {} selected parts.", parts.len())),
    }
}

impl Analysis {
    /// Whether the Interference panel is open.
    #[must_use]
    pub const fn interfering(&self) -> bool {
        self.interference.is_some()
    }

    /// Opens the Interference panel on the parts selected in `viewport`, or closes it when it is open.
    pub(crate) fn toggle_interference(&mut self, viewport: &viewport::Viewport) {
        if self.close_interference(viewport) {
            return;
        }
        self.close_measure(viewport);
        self.hide_section_panel(viewport);
        let chosen = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.view.selected_parts.clone());
        self.interference = Some(InterferenceTool {
            chosen,
            ..InterferenceTool::default()
        });
    }

    /// Closes the Interference panel and stops its check, `false` when it was not open.
    pub fn close_interference(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = self.interference.take() else {
            return false;
        };
        if let Some(check) = &tool.check {
            check.stop();
            check.keep(&mut self.interference_kept);
        }
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.interference = None);
        true
    }

    /// Esc unselects the selected row, then closes the panel, `false` when it was not open.
    pub fn escape_interference(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = &mut self.interference else {
            return false;
        };
        if tool.selected.take().is_none() {
            self.close_interference(viewport);
        }
        true
    }

    /// Whether the open Interference panel shows the first result since it opened, or since it
    /// came back from behind a draft, which frames the view beside it once.
    #[must_use]
    pub fn interference_framed(&self) -> Option<bool> {
        self.interference.as_ref().map(|tool| tool.framed)
    }

    /// The parts of the hovered or selected row, which the view outlines.
    #[must_use]
    pub fn interference_outlined(&self) -> Option<[Uuid; 2]> {
        self.interference.as_ref()?.outlined()
    }

    /// How many rows the open Interference panel lists and whether it shows a result, so it
    /// measures itself again when either changes.
    #[must_use]
    pub fn interference_layout(&self) -> Option<(usize, bool)> {
        let tool = self.interference.as_ref()?;
        if tool.held.is_some() {
            return Some((0, false));
        }
        Some((
            tool.rows().len(),
            tool.check.as_ref().is_some_and(|c| c.done()),
        ))
    }

    /// The parts of the selected row.
    #[must_use]
    pub fn interference_selected(&self) -> Option<[Uuid; 2]> {
        self.interference.as_ref()?.selected
    }

    pub(crate) fn update_interference(
        &mut self,
        viewport: &viewport::Viewport,
        message: InterferenceMessage,
    ) {
        let Some(tool) = self.interference.as_mut() else {
            return;
        };
        match message {
            InterferenceMessage::Hover(pair) => tool.hovered = pair,
            InterferenceMessage::Select(pair) if tool.selected == Some(pair) => {
                tool.selected = None;
            }
            InterferenceMessage::Select(pair) => tool.selected = Some(pair),
            InterferenceMessage::Stop => {
                if let Some(check) = &tool.check {
                    check.stop();
                }
            }
            InterferenceMessage::Again => {
                if let Some(check) = tool.check.take() {
                    check.keep(&mut self.interference_kept);
                }
                tool.checked = None;
                self.sync_interference(viewport, None);
            }
        }
    }

    /// Checks again once the model `viewport` shows changed, unless `held`, and draws the
    /// overlaps found.
    pub fn sync_interference(&mut self, viewport: &viewport::Viewport, held: Option<Hold>) {
        let Some(tool) = &mut self.interference else {
            return;
        };
        let Some(model) = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.view.model.clone())
        else {
            return;
        };
        tool.held = held;
        if held.is_none() && model != tool.checked {
            if let Some(check) = tool.check.take() {
                check.stop();
                check.keep(&mut self.interference_kept);
            }
            tool.check = model
                .as_ref()
                .map(|model| start(model, &tool.chosen, &mut self.interference_kept));
            tool.checked = model;
            tool.drawn = None;
        }
        let landed = tool.check.as_ref().is_some_and(|c| c.done() || c.stopped());
        tool.framed = held != Some(Hold::Drafting) && (tool.framed || (held.is_none() && landed));
        let Some(check) = &tool.check else {
            return;
        };
        let drawn = held.is_none().then(|| check.compared());
        if drawn == tool.drawn {
            return;
        }
        tool.drawn = drawn;
        let solids: Vec<occara::shape::Shape> = if held.is_some() {
            Vec::new()
        } else {
            check
                .pairs()
                .into_iter()
                .filter_map(|pair| match pair.overlap? {
                    Overlap::Interference { solid, .. } => Some(solid),
                    _ => None,
                })
                .collect()
        };
        if check.done() && held.is_none() {
            let rows = tool.rows();
            tool.selected = tool
                .selected
                .filter(|pair| rows.iter().any(|r| r.parts == *pair && r.volume.is_some()));
        }
        let mesh = (!solids.is_empty()).then(|| Arc::new(GhostMesh::of(&solids)));
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.interference = mesh);
    }

    /// The Interference panel, naming parts with `part_name`, `building` while the model to check is not there yet.
    pub fn interference_panel(
        &self,
        units: Units,
        building: bool,
        part_name: impl Fn(Uuid) -> String,
    ) -> Option<icara::Dialog<'_, AnalysisMessage>> {
        use iced::widget::{column, text};
        let tool = self.interference.as_ref()?;
        let note = |line: String| {
            text(line)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
        };
        if tool.held == Some(Hold::Apart) {
            let line = "Checks once the parts stand together again.";
            return Some(dialog(column![note(line.into())].spacing(6), None));
        }
        let check = tool.check.as_deref();
        let scope = check.and_then(|c| scope_line(c, &tool.chosen, &part_name));
        let mut body = column![].spacing(6);
        let Some((check, scope)) = check.zip(scope) else {
            let line = if building {
                "The model is building"
            } else {
                "Show two parts to check them."
            };
            body = body.push(note(line.into()));
            return Some(dialog(body, None));
        };
        body = body.push(note(scope));
        let (done, total) = check.progress();
        let running = !check.done() && !check.stopped();
        let status = if tool.held.is_some() {
            Some("Checks again when the part is let go.".to_string())
        } else if running {
            Some(format!("Checking pair {} of {total}.", done + 1))
        } else if !check.done() {
            Some(format!("Stopped after {done} of {total} pairs."))
        } else {
            None
        };
        let rows = if tool.held.is_some() {
            Vec::new()
        } else {
            tool.rows()
        };
        if let Some(status) = status {
            body = body.push(note(status));
        } else {
            let overlapping = rows.iter().filter(|r| r.volume.is_some()).count();
            body = body.push(text(match overlapping {
                0 => "No parts overlap.".to_string(),
                1 => "1 pair overlaps.".to_string(),
                n => format!("{n} pairs overlap."),
            }));
            let touching = check
                .pairs()
                .iter()
                .filter(|p| matches!(p.overlap, Some(Overlap::Contact)))
                .count();
            match touching {
                0 => {}
                1 => body = body.push(note("1 pair touches without overlapping.".into())),
                n => body = body.push(note(format!("{n} pairs touch without overlapping."))),
            }
        }
        if !rows.is_empty() {
            body = body.push(row_list(rows, tool.selected, units, &part_name));
        }
        let action = if running {
            Some(("Stop", InterferenceMessage::Stop))
        } else if !check.done() && tool.held.is_none() {
            Some(("Check again", InterferenceMessage::Again))
        } else {
            None
        };
        Some(dialog(body, action))
    }

    /// The message a debug driver `interference` argument names: nothing toggles the panel,
    /// `hover:N` and `select:N` name the Nth row counted from 0.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn interference_debug(&self, arg: &str) -> Option<AnalysisMessage> {
        let row = |n: &str| {
            let rows = self.interference.as_ref()?.rows();
            Some(rows.get(n.parse::<usize>().ok()?)?.parts)
        };
        let (action, n) = arg.split_once(':').unwrap_or((arg, ""));
        Some(match action {
            "" => AnalysisMessage::ToggleInterference,
            "stop" => AnalysisMessage::Interference(InterferenceMessage::Stop),
            "again" => AnalysisMessage::Interference(InterferenceMessage::Again),
            "unhover" => AnalysisMessage::Interference(InterferenceMessage::Hover(None)),
            "hover" => AnalysisMessage::Interference(InterferenceMessage::Hover(Some(row(n)?))),
            "select" => AnalysisMessage::Interference(InterferenceMessage::Select(row(n)?)),
            _ => return None,
        })
    }

    /// The open Interference panel's pairs, for `dump`.
    #[cfg(debug_driver)]
    pub fn interference_dump(&self, part_name: impl Fn(Uuid) -> String) -> Option<String> {
        let tool = self.interference.as_ref()?;
        let check = tool.check.as_deref();
        let (done, total) = check.map_or((0, 0), Check::progress);
        let rows: Vec<String> = tool
            .rows()
            .iter()
            .map(|row| {
                let names = format!("{}+{}", part_name(row.parts[0]), part_name(row.parts[1]));
                row.volume
                    .map_or_else(|| format!("{names}:failed"), |v| format!("{names}:{v:.6}"))
            })
            .collect();
        let touching = check.map_or(0, |c| {
            c.pairs()
                .iter()
                .filter(|p| matches!(p.overlap, Some(Overlap::Contact)))
                .count()
        });
        Some(format!(
            "debug dump interference: parts={} pairs={done}/{total} compared={} running={} \
             stopped={} held={} overlaps=[{}] touching={touching} hovered={} selected={}",
            check.map_or(0, |c| c.parts().len()),
            check.map_or(0, Check::compared),
            check.is_some_and(|c| !c.done() && !c.stopped()),
            check.is_some_and(Check::stopped),
            tool.held.is_some(),
            rows.join(", "),
            tool.hovered.is_some(),
            tool.selected.is_some(),
        ))
    }
}

/// The rows of `rows`, the one of `selected` selected, scrolling past six.
fn row_list<'a>(
    rows: Vec<Row>,
    selected: Option<[Uuid; 2]>,
    units: Units,
    part_name: &impl Fn(Uuid) -> String,
) -> iced::Element<'a, AnalysisMessage> {
    use iced::widget::{column, container, mouse_area, scrollable, text};
    let suffix = units.length.suffix();
    let per_unit = units.length.millimeters();
    let mut list = column![];
    for row in rows {
        let pair = row.parts;
        let name = format!("{} and {}", part_name(pair[0]), part_name(pair[1]));
        let value = row.volume.map_or_else(
            || "Can't be checked".to_string(),
            |v| {
                format!(
                    "{} {suffix}\u{b3}",
                    crate::ui::numbers::format_significant(v / per_unit.powi(3), 6)
                )
            },
        );
        let item = icara::tree_row(
            icara::RowIcon::Icon(icara::Icon::Interference),
            icara::NameCell::Editor(icara::ellipsized(
                name.clone(),
                icara::theme::TEXT_ROW,
                f32::INFINITY,
            )),
        )
        .trailing(Some(
            text(value)
                .size(icara::theme::TEXT_ROW)
                .wrapping(text::Wrapping::None)
                .into(),
        ))
        .selected(selected == Some(pair))
        .control(name)
        .picks(true)
        .on_press(AnalysisMessage::Interference(InterferenceMessage::Select(
            pair,
        )));
        list = list.push(
            mouse_area(item)
                .on_enter(AnalysisMessage::Interference(InterferenceMessage::Hover(
                    Some(pair),
                )))
                .on_exit(AnalysisMessage::Interference(InterferenceMessage::Hover(
                    None,
                ))),
        );
    }
    container(scrollable(list))
        .max_height(icara::density::height(ROWS_SHOWN))
        .into()
}

/// Height of the list before it scrolls, six rows.
const ROWS_SHOWN: f32 = 6.0 * icara::tree_row::ROW_HEIGHT;

fn dialog<'a>(
    body: iced::widget::Column<'a, AnalysisMessage>,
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
