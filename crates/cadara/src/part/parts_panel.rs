//! The Parts panel: one row per connected solid of the own body.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::design_panel::{MenuTarget, RenameTarget, StepMessage, RENAME_FIELD};
use crate::part::selection::PickField;
use crate::ui::library::Hidden;

use icara::menu_item;
use modeling_module::body::PartId;
use modeling_module::operation::{pattern::PatternSource, ModelingOperation};
use modeling_module::session_data::SessionChange;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Panel messages, see `PartWorkspace::update_panels`.
#[derive(Debug, Clone)]
pub enum PanelMessage {
    ToggleStepVisibility(Uuid),
    ToggleDesignPanel,
    TogglePartsPanel,
    TogglePartVisibility(modeling_module::body::PartId),
    SelectPart(modeling_module::body::PartId),
    ToggleParamsPanel,
}

impl PartWorkspace {
    /// The part's given name, or the default name of its body.
    pub(crate) fn part_title(cx: &ViewCx<'_>, part: &PartId) -> String {
        let PartId::Body(id) = part;
        if let Some(name) = Self::persistent(cx).body_name(id) {
            return name.to_string();
        }
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.model)
            .and_then(|model| {
                model
                    .0
                    .bodies
                    .iter()
                    .find(|b| b.id == *id)
                    .map(modeling_module::body::Body::default_name)
            })
            .unwrap_or_default()
    }

    /// Parts at the cursor with the part number of bodies.
    pub(crate) fn parts(cx: &ViewCx<'_>) -> Vec<(PartId, u32)> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.parts)
            .unwrap_or_default()
    }

    /// The steps and parts of `hidden` whose step the document still has.
    fn existing(cx: &ViewCx<'_>, mut hidden: Hidden) -> Hidden {
        let steps = Self::steps(cx);
        let exists = |id: &uuid::Uuid| steps.iter().any(|s| s.id == *id);
        hidden.step_visibility.retain(|id, _| exists(id));
        hidden.parts.retain(|PartId::Body(id)| exists(&id.step));
        hidden
    }

    /// Saves what is hidden in the document on screen to the library state.
    pub(crate) fn remember_hidden(cx: &mut Cx<'_>) {
        let session = Self::session(&cx.read());
        let hidden = Self::existing(
            &cx.read(),
            Hidden {
                step_visibility: session.step_visibility.clone(),
                parts: session.hidden_parts.clone(),
            },
        );
        let root = crate::ui::library::projects_root();
        if let Err(e) = crate::ui::library::set_hidden(&root, cx.document, hidden) {
            cx.request(workspace::Request::FileError(format!(
                "Saving what is hidden failed. {e}"
            )));
        }
    }

    /// Hides what the user hid in the document on screen when last open.
    pub(crate) fn restore_hidden(cx: &mut Cx<'_>) {
        let root = crate::ui::library::projects_root();
        let Some(stored) = crate::ui::library::load_state(&root)
            .hidden
            .remove(&cx.document)
        else {
            return;
        };
        let stored = Self::existing(&cx.read(), stored);
        Self::commit(cx, |data, cb| {
            let session = &data.session_data;
            for (id, shown) in &stored.step_visibility {
                if session.step_visibility.get(id) != Some(shown) {
                    data.apply_session(SessionChange::SetStepVisibility(*id, Some(*shown)), cb);
                }
            }
            for part in stored.parts.difference(&session.hidden_parts) {
                data.apply_session(SessionChange::TogglePartVisibility(part.clone()), cb);
            }
        });
    }

    pub(crate) fn parts_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, scrollable, text};

        let hidden = &Self::session(cx).hidden_parts;
        let mut rows = column![];
        let parts = Self::parts(cx);
        if parts.is_empty() {
            rows = rows.push(
                container(
                    text("No parts yet")
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
        }
        for (part, _) in parts {
            let name: icara::NameCell<'_, Message> = match &self.renaming {
                Some(renaming) if renaming.target == RenameTarget::Part(part.clone()) => {
                    icara::NameCell::Editor(icara::commit_outside(
                        icara::inline_text(
                            RENAME_FIELD,
                            &renaming.text,
                            |text| Message::Step(StepMessage::RenameInput(text)),
                            Message::Step(StepMessage::CommitRename),
                        ),
                        Message::Step(StepMessage::CommitRename),
                        Message::Escape,
                    ))
                }
                _ => Self::part_title(cx, &part).into(),
            };
            let eye = icara::eye_toggle(
                hidden.contains(&part),
                Some(Message::Panel(PanelMessage::TogglePartVisibility(
                    part.clone(),
                ))),
            );
            rows = rows.push(
                icara::tree_row(icara::RowIcon::Icon(icara::Icon::Cube), name)
                    .trailing(iced::Element::from(eye))
                    .selected(self.part_row_selected(cx, &part))
                    .on_press(Message::Panel(PanelMessage::SelectPart(part.clone())))
                    .on_double_click(Message::Step(StepMessage::StartRename(RenameTarget::Part(
                        part.clone(),
                    ))))
                    .on_right_press(move |at| {
                        Message::OpenMenu(MenuTarget::Part(part.clone()), at)
                    }),
            );
        }
        let body = scrollable(container(rows).padding(iced::Padding {
            left: icara::timeline::GUTTER,
            ..iced::Padding::ZERO
        }));
        icara::collapsible_panel(
            "Parts",
            cx.shared.parts_collapsed,
            Message::Panel(PanelMessage::TogglePartsPanel),
            None,
            body,
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Whether `part` shows selected.
    fn part_row_selected(&self, cx: &ViewCx<'_>, part: &PartId) -> bool {
        match part {
            PartId::Body(body) if self.active_field == Some(PickField::Bodies) => Self::draft(cx)
                .is_some_and(|d| match &d.step.operation {
                    ModelingOperation::Pattern(p) => matches!(
                        p.source(),
                        PatternSource::Bodies { bodies, .. } if bodies.contains(body)
                    ),
                    _ => false,
                }),
            PartId::Body(body) => self.body_selected.as_ref() == Some(body),
        }
    }

    /// Entries of a part's row menu.
    pub(crate) fn part_menu_items(cx: &ViewCx<'_>, part: PartId) -> Vec<icara::MenuItem<Message>> {
        let hidden = Self::session(cx).hidden_parts.contains(&part);
        vec![
            menu_item(
                "Rename",
                Some(Message::Step(StepMessage::StartRename(RenameTarget::Part(
                    part.clone(),
                )))),
            ),
            menu_item(
                if hidden { "Show" } else { "Hide" },
                Some(Message::Panel(PanelMessage::TogglePartVisibility(
                    part.clone(),
                ))),
            ),
            menu_item(
                "Export\u{2026}",
                Some(Message::Export(crate::part::export::ExportMessage::Open(
                    Some(part),
                ))),
            ),
        ]
    }

    /// Side panel messages: collapsing the panels, and hiding or selecting parts and steps.
    pub(crate) fn update_panels(&mut self, cx: &mut Cx<'_>, message: PanelMessage) {
        match message {
            PanelMessage::ToggleDesignPanel => {
                cx.shared.design_collapsed = !cx.shared.design_collapsed;
            }
            PanelMessage::TogglePartsPanel => {
                cx.shared.parts_collapsed = !cx.shared.parts_collapsed;
            }
            PanelMessage::ToggleParamsPanel => {
                cx.shared.params_collapsed = !cx.shared.params_collapsed;
            }
            PanelMessage::TogglePartVisibility(part) => {
                self.menu = None;
                Self::commit_session(cx, SessionChange::TogglePartVisibility(part));
                Self::remember_hidden(cx);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body))
                if self.active_field == Some(PickField::Bodies) =>
            {
                self.pick_body_row(cx, &body);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body)) => {
                self.clear_parameter_selection();
                self.body_selected = Some(body);
            }
            PanelMessage::ToggleStepVisibility(step_id) => {
                let change = Self::session(&cx.read())
                    .toggle_step_visibility(Self::persistent(&cx.read()).steps(), step_id);
                Self::commit_session(cx, change);
                Self::remember_hidden(cx);
            }
        }
    }
}
