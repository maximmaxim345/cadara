//! The Parts panel: one row per connected solid of the own body, then one
//! per inserted document.

use crate::design_panel::{MenuTarget, RenameTarget, RENAME_FIELD};
use crate::{App, Message};
use icara::menu_item;
use modeling_module::body::PartId;
use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::state::ModelingViewportState;

impl App {
    /// The part's given name, `Part N` by creation order for bodies, or the insert's title.
    pub(crate) fn part_title(&self, part: &PartId) -> String {
        match part {
            PartId::Body(id) => {
                if let Some(name) = self.persistent().body_name(id) {
                    return name.to_string();
                }
                self.parts()
                    .into_iter()
                    .find_map(|(p, number)| (p == *part).then_some(number))
                    .map_or_else(String::new, |number| format!("Part {number}"))
            }
            PartId::Insert(step) => self
                .step(*step)
                .map_or_else(String::new, |step| self.step_title(&step)),
        }
    }

    /// Parts at the cursor with the creation number of bodies, zero for inserts.
    fn parts(&self) -> Vec<(PartId, u32)> {
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.parts)
            .unwrap_or_default()
    }

    pub(crate) fn parts_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, scrollable, text};

        let hidden = &self.session().hidden_parts;
        let mut rows = column![];
        let parts = self.parts();
        if parts.is_empty() {
            rows = rows.push(
                container(
                    text("No parts yet")
                        .size(14)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
        }
        for (part, _) in parts {
            let insert = match &part {
                PartId::Insert(step) => self.step(*step).and_then(|s| match s.operation {
                    ModelingOperation::Insert(insert) => Some(insert),
                    _ => None,
                }),
                PartId::Body(_) => None,
            };
            let name: icara::tree_row::NameCell<'_, Message> = match &self.renaming {
                Some(renaming) if renaming.target == RenameTarget::Part(part.clone()) => {
                    icara::tree_row::NameCell::Editor(icara::commit_outside(
                        icara::inline_text(
                            RENAME_FIELD,
                            &renaming.text,
                            Message::RenameInput,
                            Message::CommitRename,
                        ),
                        Message::CommitRename,
                        Message::Escape,
                    ))
                }
                _ => insert.as_ref().map_or_else(
                    || self.part_title(&part).into(),
                    |insert| {
                        icara::tree_row::NameCell::Noted(
                            self.part_title(&part),
                            format!("from {}", self.insert_source_name(insert)),
                        )
                    },
                ),
            };
            let eye = icara::eye_toggle(
                hidden.contains(&part),
                Some(Message::TogglePartVisibility(part.clone())),
            );
            let trailing = if insert.as_ref().is_some_and(|i| i.grounded) {
                row![icara::icon(icara::Icon::Pin, 14.0, icara::theme::INK), eye]
                    .spacing(6)
                    .align_y(iced::Alignment::Center)
                    .into()
            } else {
                eye
            };
            rows = rows.push(
                icara::tree_row(
                    if insert.is_some() {
                        icara::RowIcon::Linked(icara::Icon::Cube)
                    } else {
                        icara::RowIcon::Icon(icara::Icon::Cube)
                    },
                    name,
                    Some(trailing),
                    icara::RowState::Normal,
                    false,
                )
                .selected(self.part_selected.as_ref() == Some(&part))
                .on_press(Message::SelectPart(part.clone()))
                .on_double_click(Message::StartRename(RenameTarget::Part(part.clone())))
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Part(part.clone()), at)),
            );
        }
        rows = rows.push(icara::link_button(
            "+ Insert",
            self.draft()
                .is_none()
                .then_some(Message::AddStep(crate::StepKind::Insert)),
        ));
        let body = scrollable(container(rows).padding(iced::Padding {
            left: icara::timeline::GUTTER,
            ..iced::Padding::ZERO
        }));
        icara::collapsible_panel(
            "Parts",
            self.parts_collapsed,
            Message::TogglePartsPanel,
            body,
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Mirrors a part picked in the viewport into the Parts panel.
    pub(crate) fn sync_part_selection(&mut self) {
        let viewport = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.selected_part);
        if let Some(step) = viewport {
            self.part_selected = Some(PartId::Insert(step));
        } else if matches!(self.part_selected, Some(PartId::Insert(_))) {
            self.part_selected = None;
        }
    }

    /// Entries of a part's row menu.
    pub(crate) fn part_menu_items(&self, part: PartId) -> Vec<icara::MenuItem<Message>> {
        let hidden = self.session().hidden_parts.contains(&part);
        vec![
            menu_item(
                "Rename",
                Some(Message::StartRename(RenameTarget::Part(part.clone()))),
            ),
            menu_item(
                if hidden { "Show" } else { "Hide" },
                Some(Message::TogglePartVisibility(part.clone())),
            ),
            menu_item(
                "Export\u{2026}",
                Some(Message::Export(crate::export::ExportMessage::Open(Some(
                    part,
                )))),
            ),
        ]
    }
}
