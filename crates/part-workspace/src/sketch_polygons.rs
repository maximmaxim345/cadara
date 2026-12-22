//! Sketch polygons: the side count of the next one and the Polygon dialog with its live preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::numbers::Field;
use modeling_module::operation::sketch::{Sketch, SketchChange};
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::operation::sketch_polygon::{PolygonFit, PolygonPart, DEFAULT_SIDES};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::session_data::{PolygonDraft, SessionChange, SketchTool};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

const SIDES_FIELD: &str = "polygon-sides";

#[derive(Debug, Clone, Copy)]
pub enum PolygonMessage {
    Edit(Uuid),
    Fit(PolygonFit),
    TakeControl,
    Accept,
    Cancel,
}

/// "Polygon 2", numbered in the order the sketch stores them.
pub fn polygon_name(sketch: &Sketch, id: Uuid) -> String {
    let number = sketch
        .polygons
        .iter()
        .position(|(i, _)| *i == id)
        .unwrap_or(sketch.polygons.len())
        + 1;
    format!("Polygon {number}")
}

impl PartWorkspace {
    /// The open polygon dialog.
    pub(crate) fn polygon_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v PolygonDraft> {
        Self::session(cx).sketch_polygon.as_ref()
    }

    /// Hands the polygon tool and dialog what the viewport and the drawn changes asked for. Runs after every message.
    pub(crate) fn catch_up_polygons(
        &mut self,
        cx: &mut Cx<'_>,
        drained: &[(Uuid, SketchChange)],
        clicked: bool,
    ) {
        Self::remember_drawn_sides(cx, drained);
        Self::sync_polygon_dialog(cx);
        if clicked && drained.is_empty() {
            self.name_kept_polygon(cx);
        }
        let sides = cx.shared.polygon_sides.unwrap_or(DEFAULT_SIDES);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.polygon_sides = sides);
    }

    /// Makes the side count of a polygon the tool drew the next polygon's, for the user.
    fn remember_drawn_sides(cx: &mut Cx<'_>, drawn: &[(Uuid, SketchChange)]) {
        let Some(sides) = drawn.iter().find_map(|(_, change)| match change {
            SketchChange::SetPolygon { polygon, .. } => Some(polygon.sides),
            _ => None,
        }) else {
            return;
        };
        if cx.shared.polygon_sides == Some(sides) {
            return;
        }
        cx.shared.polygon_sides = Some(sides);
        let root = storage::layout::projects_root();
        if let Err(e) = workspace_kit::ui::library::set_polygon_sides(&root, sides) {
            cx.request(workspace::Request::FileError(format!(
                "Saving the polygon side count failed. {e}"
            )));
        }
    }

    /// Says why a Trim or Extend click on a polygon's geometry changed nothing.
    fn name_kept_polygon(&mut self, cx: &Cx<'_>) {
        let verb = match Self::session(&cx.read()).active_tool {
            SketchTool::Trim => "trim",
            SketchTool::Extend => "extend",
            _ => return,
        };
        let hit = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.tools.edit_hit);
        let Some((_, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let Some((polygon, _)) = hit.and_then(|id| sketch.polygon_of(id)) else {
            return;
        };
        self.notify(
            icara::pointer::tap_word(&format!(
                "{} keeps its sides whole. Double-click it and Take control to {verb} them.",
                polygon_name(&sketch, polygon)
            ))
            .into_owned(),
        );
    }

    /// Says that deleting part of a polygon deleted it whole.
    pub(crate) fn notify_deleted_polygon(&mut self, sketch: &Sketch, picks: &[SketchPick]) {
        let polygon = picks.iter().find_map(|pick| {
            let (SketchPick::Entity(id) | SketchPick::Point(id)) = *pick;
            match sketch.polygon_of(id)? {
                (_, PolygonPart::Center) => None,
                (polygon, _) => Some(polygon),
            }
        });
        if let Some(polygon) = polygon {
            self.notify(format!(
                "Deleted {} whole. Take control in its dialog first to delete single sides.",
                polygon_name(sketch, polygon)
            ));
        }
    }

    pub(crate) fn update_sketch_polygon(&mut self, cx: &mut Cx<'_>, message: PolygonMessage) {
        match message {
            PolygonMessage::Edit(id) => Self::edit_polygon(cx, id),
            PolygonMessage::Fit(fit) => Self::change_polygon(cx, |edit| edit.polygon.fit = fit),
            PolygonMessage::TakeControl => self.take_control(cx),
            PolygonMessage::Accept => {
                if self.polygon_blocker(&cx.read()).is_none() {
                    let dropped = Self::polygon_pattern_drops(&cx.read());
                    Self::close_polygon_dialog(cx);
                    if !dropped.is_empty() {
                        self.notify(dropped.join(" "));
                    }
                }
            }
            PolygonMessage::Cancel => {
                if let Some(history) = Self::polygon_draft(&cx.read()).map(|e| e.history) {
                    Self::commit_session(cx, SessionChange::RevertDraft(history));
                }
                Self::close_polygon_dialog(cx);
            }
        }
    }

    pub(super) fn edit_polygon(cx: &mut Cx<'_>, id: Uuid) {
        if Self::polygon_draft(&cx.read()).is_some()
            || Self::pattern_draft(&cx.read()).is_some()
            || Self::fillet_draft(&cx.read()).is_some()
            || Self::transform_draft(&cx.read()).is_some()
        {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let Some(polygon) = sketch.polygon(id).copied() else {
            return;
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_selection.clear();
            });
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        Self::commit_session(
            cx,
            SessionChange::SetSketchPolygon(Some(PolygonDraft {
                id,
                polygon,
                opened: polygon,
                sides_text: None,
                history,
                preview_from: None,
            })),
        );
    }

    /// Changes the open dialog, previewing its polygon in the sketch when that changed.
    fn change_polygon(cx: &mut Cx<'_>, change: impl FnOnce(&mut PolygonDraft)) {
        let Some(before) = Self::polygon_draft(&cx.read()).cloned() else {
            return;
        };
        let mut edit = before.clone();
        change(&mut edit);
        if edit.polygon != before.polygon {
            Self::write_polygon(cx, edit);
        } else if edit != before {
            Self::commit_session(cx, SessionChange::SetSketchPolygon(Some(edit)));
        }
    }

    /// The dialog's preview step taken back, so the next change replaces it.
    fn drop_polygon_preview(cx: &mut Cx<'_>, edit: &PolygonDraft) {
        if edit
            .preview_from
            .is_some_and(|at| Self::draft(&cx.read()).is_some_and(|d| d.history.len() == at + 1))
        {
            Self::commit_session(cx, SessionChange::UndoDraft);
        }
    }

    /// Writes the dialog's polygon into the draft in place of its previous preview, so side counts passed on the way delete nothing.
    fn write_polygon(cx: &mut Cx<'_>, mut edit: PolygonDraft) {
        Self::drop_polygon_preview(cx, &edit);
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let changed = sketch.polygon(edit.id) != Some(&edit.polygon);
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        edit.preview_from = changed.then(|| {
            Self::edit_sketch(
                cx,
                step,
                vec![SketchChange::SetPolygon {
                    id: edit.id,
                    polygon: edit.polygon,
                }],
            );
            history
        });
        Self::commit_session(cx, SessionChange::SetSketchPolygon(Some(edit)));
    }

    /// Keeps what the dialog changed and turns the polygon into plain geometry, as one undo step.
    fn take_control(&self, cx: &mut Cx<'_>) {
        if self.polygon_blocker(&cx.read()).is_some() {
            return;
        }
        let Some(edit) = Self::polygon_draft(&cx.read()).cloned() else {
            return;
        };
        Self::drop_polygon_preview(cx, &edit);
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let mut changes = Vec::new();
        let mut sketch = sketch;
        if sketch.polygon(edit.id) != Some(&edit.polygon) {
            let set = SketchChange::SetPolygon {
                id: edit.id,
                polygon: edit.polygon,
            };
            sketch.apply_change(set.clone());
            changes.push(set);
        }
        changes.extend(sketch.take_control_changes(edit.id, Uuid::new_v4));
        Self::edit_sketch(cx, step, changes);
        Self::close_polygon_dialog(cx);
    }

    fn close_polygon_dialog(cx: &mut Cx<'_>) {
        if Self::polygon_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchPolygon(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted.clear());
    }

    /// Whether the open polygon dialog's polygon or typed text differ from what it opened with.
    pub(crate) fn polygon_changed(cx: &ViewCx<'_>) -> bool {
        Self::polygon_draft(cx)
            .is_some_and(|edit| edit.polygon != edit.opened || edit.sides_text.is_some())
    }

    /// Why the polygon dialog cannot be accepted, `None` when it can.
    pub(crate) fn polygon_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let edit = Self::polygon_draft(cx)?;
        if edit
            .sides_text
            .as_ref()
            .is_some_and(|text| self.parse_field(cx, Field::PolygonSides, text).is_none())
        {
            return Some("Fix the values first.");
        }
        let (_, sketch) = Self::active_sketch(cx)?;
        let solved = modeling_module::operation::sketch_solve::solve_sketch(&sketch, None);
        (solved.status != sketch_solver::SolveStatus::Converged)
            .then_some("This would over define the sketch.")
    }

    /// The sketch the open polygon dialog started from, while its preview changed it.
    fn polygon_opened<'v>(cx: &ViewCx<'v>) -> Option<(&'v PolygonDraft, &'v Sketch)> {
        let edit = Self::polygon_draft(cx)?;
        edit.preview_from?;
        let opened = Self::draft(cx)?.history.get(edit.history)?;
        match &opened.snapshot.operation {
            ModelingOperation::Sketch(opened) => Some((edit, opened)),
            _ => None,
        }
    }

    /// The patterns the dialog's side count removes with the line, direction or center it drops, one sentence each.
    fn polygon_pattern_drops(cx: &ViewCx<'_>) -> Vec<String> {
        let (Some((edit, opened)), Some((_, now))) =
            (Self::polygon_opened(cx), Self::active_sketch(cx))
        else {
            return Vec::new();
        };
        let gone = |line: Uuid| now.entity(line).is_none();
        opened
            .patterns
            .iter()
            .filter(|(id, _)| now.pattern(*id).is_none())
            .map(|(id, pattern)| {
                let name = crate::sketch_patterns::pattern_name(opened, *id, &pattern.kind);
                let what = match &pattern.kind {
                    PatternKind::Mirror { axis } if gone(*axis) => Some("mirror line is a side"),
                    PatternKind::Linear { first, .. } if gone(first.direction) => {
                        Some("direction is a side")
                    }
                    PatternKind::Linear {
                        second: Some(row), ..
                    } if gone(row.direction) => Some("second direction is a side"),
                    PatternKind::Circular { center, .. }
                        if now.point_position(*center).is_none() =>
                    {
                        Some("center is a corner")
                    }
                    _ => None,
                };
                let sides = edit.polygon.sides;
                what.map_or_else(
                    || format!("{sides} sides removes {name} with the sides it drops."),
                    |what| format!("{sides} sides removes {name}, whose {what} it drops."),
                )
            })
            .collect()
    }

    /// What the dialog's side count takes away with the sides and corners it drops, `None` when nothing.
    fn polygon_drops(cx: &ViewCx<'_>) -> Option<String> {
        let (edit, opened) = Self::polygon_opened(cx)?;
        let (step, now) = Self::active_sketch(cx)?;
        let mut lines = Self::polygon_pattern_drops(cx);
        let mut names: Vec<String> = opened
            .constraints
            .iter()
            .filter(|(id, _)| now.constraints.iter().all(|(i, _)| i != id))
            .map(|(id, _)| Self::conflict_name(cx, step, opened, *id))
            .collect();
        if let Some(last) = names.pop() {
            let names = if names.is_empty() {
                last
            } else {
                format!("{} and {last}", names.join(", "))
            };
            lines.push(format!(
                "{} sides removes {names} with the sides it drops.",
                edit.polygon.sides
            ));
        }
        (!lines.is_empty()).then(|| lines.join(" "))
    }

    /// Remembers what Sides held before typing into it, unless typing into it already started.
    pub(crate) fn note_polygon_typing(&mut self, cx: &ViewCx<'_>) {
        if self.polygon_typing.is_none() {
            self.polygon_typing =
                Self::polygon_draft(cx).map(|edit| (edit.polygon.sides, edit.sides_text.clone()));
        }
    }

    /// A digit typed outside text fields while the dialog is open: replaces Sides with `text` and opens its field for more.
    pub(crate) fn type_polygon_key(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        Self::polygon_draft(&cx.read())?;
        self.note_polygon_typing(&cx.read());
        self.update_number_text(cx, Field::PolygonSides, text.to_string());
        self.polygon_focused = true;
        cx.request(workspace::Request::ShowDialogInputs);
        let id = iced::widget::Id::new(SIDES_FIELD);
        Some(
            icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id)),
        )
    }

    /// Esc while typing into Sides: puts back what it held when typing started.
    pub(crate) fn cancel_polygon_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some((sides, text)) = self.polygon_typing.take() else {
            return false;
        };
        Self::change_polygon(cx, |edit| {
            edit.polygon.sides = sides;
            edit.sides_text = text;
        });
        true
    }

    /// The text of the open dialog's Sides field.
    pub(crate) fn polygon_sides_text(cx: &ViewCx<'_>) -> Option<String> {
        Self::polygon_draft(cx).map(|edit| {
            edit.sides_text
                .clone()
                .unwrap_or_else(|| edit.polygon.sides.to_string())
        })
    }

    /// Takes typed text of the dialog's Sides field, previewing the count when it is one.
    pub(crate) fn polygon_sides_input(&self, cx: &mut Cx<'_>, text: String) {
        let parsed = self.parse_field(&cx.read(), Field::PolygonSides, &text);
        // Parsing only accepts whole numbers from 3 to 100.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sides = parsed.map(|value| value as u32);
        Self::change_polygon(cx, |edit| {
            edit.sides_text = Some(text);
            if let Some(sides) = sides {
                edit.polygon.sides = sides;
            }
        });
    }

    /// Shows the open polygon's geometry, closing the dialog once its sketch is left. Runs after every message.
    fn sync_polygon_dialog(cx: &mut Cx<'_>) {
        if Self::polygon_draft(&cx.read()).is_some()
            && Self::session(&cx.read())
                .active_sketch
                .is_none_or(|id| !Self::drafting(&cx.read(), id))
        {
            Self::close_polygon_dialog(cx);
            return;
        }
        let Some(edit) = Self::polygon_draft(&cx.read()).cloned() else {
            return;
        };
        let picks: Vec<SketchPick> = edit
            .polygon
            .parts(edit.id)
            .into_iter()
            .map(|(id, _)| SketchPick::Entity(id))
            .collect();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.highlighted = picks;
                s.tools.sketch_selection.clear();
                s.tools.sketch_boxed = false;
            });
    }

    /// Polygon messages of the debug driver, `None` for names they don't take.
    #[cfg(debug_driver)]
    pub(crate) fn debug_polygon_message(cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        let open = Self::polygon_draft(cx).is_some();
        let message = |m| Some(Message::SketchPolygon(m));
        match head {
            "editpoly" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                let (id, _) = sketch.polygons.get(arg.parse::<usize>().ok()?)?;
                message(PolygonMessage::Edit(*id))
            }
            "polyfit" if open => message(PolygonMessage::Fit(match arg {
                "in" => PolygonFit::Inscribed,
                "out" => PolygonFit::Circumscribed,
                _ => return None,
            })),
            "polycontrol" if open => message(PolygonMessage::TakeControl),
            "value" if open && arg.starts_with("sides=") => {
                Some(Message::Number(crate::numbers::NumberMessage::NumberText(
                    Field::PolygonSides,
                    arg["sides=".len()..].into(),
                )))
            }
            _ => None,
        }
    }

    /// The polygons of the active sketch and the open dialog, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn polygon_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return String::new();
        };
        let polygons: Vec<String> = sketch
            .polygons
            .iter()
            .map(|(id, p)| {
                format!(
                    "{} center={} sides={} fit={:?}",
                    polygon_name(&sketch, *id),
                    p.center,
                    p.sides,
                    p.fit
                )
            })
            .collect();
        let dialog = Self::polygon_draft(cx).map(|e| {
            format!(
                "dialog sides={} fit={:?} text={:?} blocker={:?} drops={:?}",
                e.polygon.sides,
                e.polygon.fit,
                e.sides_text,
                self.polygon_blocker(cx),
                Self::polygon_drops(cx)
            )
        });
        format!(
            "polygons=[{}] next_sides={} {dialog:?}",
            polygons.join("; "),
            cx.shared.polygon_sides.unwrap_or(DEFAULT_SIDES)
        )
    }

    /// The polygon dialog in place of the Sketch dialog.
    pub(crate) fn polygon_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use icara::caption;
        use iced::widget::{column, row};

        let edit = Self::polygon_draft(cx)?;
        let (step, sketch) = Self::active_sketch(cx)?;
        let prompt = self
            .polygon_blocker(cx)
            .unwrap_or("Set the values, then Accept.");
        let message = Message::SketchPolygon;
        let fit = |label, value| {
            icara::segment_button(
                label,
                edit.polygon.fit == value,
                Some(message(PolygonMessage::Fit(value))),
            )
        };
        let blocked = self.polygon_blocker(cx).is_some();
        let body = column![
            self.number_field(
                cx,
                Field::PolygonSides,
                "Sides",
                Self::polygon_sides_text(cx).unwrap_or_default(),
                Some(Message::Number(crate::numbers::NumberMessage::Submit)),
                Some(iced::widget::Id::new(SIDES_FIELD)),
            ),
            caption(
                "Fit",
                row![
                    fit("Inscribed", PolygonFit::Inscribed),
                    fit("Circumscribed", PolygonFit::Circumscribed),
                ]
            ),
            icara::tooltip(
                icara::segment_button(
                    "Take control",
                    false,
                    (!blocked).then_some(message(PolygonMessage::TakeControl)),
                ),
                "Turns the polygon into plain lines with their constraints.",
            ),
        ]
        .spacing(8);
        let body = column![
            iced::widget::container(icara::prompt_line(prompt, self.prompt_blink.is_some()))
                .padding(iced::Padding::default().bottom(8)),
            Self::step(cx, step).map(|step| {
                let mut lines = self.status_lines(cx, &step, |_| false);
                lines.extend(Self::polygon_drops(cx).map(icara::StatusLine::warning));
                lines.extend(self.note_lines(cx, &step));
                icara::status_block(lines)
            }),
            body
        ];
        let hints = self.number_hints(
            cx,
            [(Field::PolygonSides, "Sides", Self::polygon_sides_text(cx))],
        );
        Some(
            icara::Dialog::new(polygon_name(&sketch, edit.id), body)
                .hint(hints)
                .actions(
                    ("Cancel", Some(message(PolygonMessage::Cancel))),
                    (
                        "Accept",
                        (!blocked).then_some(message(PolygonMessage::Accept)),
                    ),
                ),
        )
    }
}
