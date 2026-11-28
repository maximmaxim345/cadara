//! Sketch polygons: the side count of the next one and the Polygon dialog with its live preview.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::numbers::Field;
use modeling_module::operation::sketch::{Sketch, SketchChange};
use modeling_module::operation::sketch_polygon::{PolygonFit, PolygonPart};
use modeling_module::session_data::{PolygonDraft, SessionChange};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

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

    pub(crate) fn update_sketch_polygon(&self, cx: &mut Cx<'_>, message: PolygonMessage) {
        match message {
            PolygonMessage::Edit(id) => Self::edit_polygon(cx, id),
            PolygonMessage::Fit(fit) => Self::change_polygon(cx, |edit| edit.polygon.fit = fit),
            PolygonMessage::TakeControl => self.take_control(cx),
            PolygonMessage::Accept => {
                if self.polygon_blocker(&cx.read()).is_none() {
                    Self::close_polygon_dialog(cx);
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

    fn edit_polygon(cx: &mut Cx<'_>, id: Uuid) {
        if Self::polygon_draft(&cx.read()).is_some() || Self::pattern_draft(&cx.read()).is_some() {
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
        if sketch.polygon(edit.id) != Some(&edit.polygon) {
            changes.push(SketchChange::SetPolygon {
                id: edit.id,
                polygon: edit.polygon,
            });
        }
        changes.push(SketchChange::BreakPolygon { id: edit.id });
        Self::edit_sketch(cx, step, changes);
        Self::close_polygon_dialog(cx);
    }

    fn close_polygon_dialog(cx: &mut Cx<'_>) {
        if Self::polygon_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchPolygon(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.highlighted.clear());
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

    /// The text of the open dialog's Sides field.
    pub(crate) fn polygon_sides_text(cx: &ViewCx<'_>) -> Option<String> {
        Self::polygon_draft(cx).map(|edit| {
            edit.sides_text
                .clone()
                .unwrap_or_else(|| edit.polygon.sides.to_string())
        })
    }

    /// Takes typed text of the Sides field, previewing the count when it is one.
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

    /// Opens the polygon a double tap in the view asked for, and shows the open one's geometry. Runs after every message.
    pub(crate) fn sync_polygon_dialog(cx: &mut Cx<'_>) {
        let open = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.open_polygon.take())
            .flatten();
        if let Some(id) = open {
            Self::edit_polygon(cx, id);
        }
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
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.highlighted = picks);
    }

    /// Polygon messages of the debug driver, `None` for names they don't take.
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
            "value" if open && arg.starts_with("sides=") => Some(Message::Number(
                crate::part::numbers::NumberMessage::NumberText(
                    Field::PolygonSides,
                    arg["sides=".len()..].into(),
                ),
            )),
            _ => None,
        }
    }

    /// The polygons of the active sketch and the open dialog, for the debug driver.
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
                "dialog sides={} fit={:?} text={:?} blocker={:?}",
                e.polygon.sides,
                e.polygon.fit,
                e.sides_text,
                self.polygon_blocker(cx)
            )
        });
        format!("polygons=[{}] {dialog:?}", polygons.join("; "))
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
                Some(message(PolygonMessage::Accept)),
                None,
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
        let footer = icara::dialog_footer(
            ("Cancel", Some(message(PolygonMessage::Cancel))),
            (
                "Accept",
                (!blocked).then_some(message(PolygonMessage::Accept)),
            ),
        );
        let body = column![
            iced::widget::container(icara::prompt_line(prompt, self.prompt_blink.is_some()))
                .padding(iced::Padding::default().bottom(8)),
            Self::step(cx, step).map(|step| self.step_status(cx, &step)),
            body
        ];
        Some(icara::Dialog::new(polygon_name(&sketch, edit.id), body).footer(footer))
    }
}
