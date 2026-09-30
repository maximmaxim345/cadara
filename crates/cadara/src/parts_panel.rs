//! The Parts panel: one row per connected solid of the own body, then one
//! per inserted document.

use crate::design_panel::{MenuTarget, RenameTarget, RENAME_FIELD};
use crate::{App, Message};
use icara::menu_item;
use modeling_module::body::PartId;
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
        use iced::widget::{column, container, scrollable, text};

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
                _ => self.part_title(&part).into(),
            };
            rows = rows.push(
                icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Cube),
                    name,
                    Some(icara::eye_toggle(
                        hidden.contains(&part),
                        Some(Message::TogglePartVisibility(part.clone())),
                    )),
                    icara::RowState::Normal,
                    false,
                )
                .selected(self.part_selected.as_ref() == Some(&part))
                .on_press(Message::SelectPart(part.clone()))
                .on_double_click(Message::StartRename(RenameTarget::Part(part.clone())))
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Part(part.clone()), at)),
            );
        }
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
