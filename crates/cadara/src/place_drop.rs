//! Dragging a document row from the Projects page onto an Assembly, through its tab.

use crate::explorer::Item;
use crate::home::{ActiveTab, HomeMessage};
use crate::tabs::Tab;
use crate::{App, Message};
use assembly_workspace::PickerMessage;
use project::DataId;
use workspace_kit::kinds::WorkspaceMessage;

/// How long a dragged row holds over an Assembly tab before the tab comes to the front.
const HOLD_DELAY: iced::time::Duration = iced::time::Duration::from_millis(500);

/// Where a dragged row would drop onto an Assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The tab at this index, which places the document beside its parts.
    Tab(usize),
    /// The free view of the tab on screen, which places the document under the cursor.
    View,
}

impl App {
    /// Where the dragged row would land now, with the data it places or why the target refuses it.
    pub(crate) fn landing(&self) -> Option<(Landing, Result<DataId, String>)> {
        let drag = self.home.drag.as_ref().filter(|d| d.moved)?;
        let (landing, index) = if let Some((over, _)) = &drag.over_tab {
            let index = self.tabs.iter().position(|t| t.shown() == *over)?;
            (Landing::Tab(index), index)
        } else if self.active_tab == ActiveTab::Document && drag.over_view {
            (Landing::View, self.active_doc?)
        } else {
            return None;
        };
        Some((landing, self.drop_source(index, &drag.item)?))
    }

    /// The data `item` places in the Assembly of tab `index`, or why that tab refuses it.
    fn drop_source(&self, index: usize, item: &Item) -> Option<Result<DataId, String>> {
        let tab = self.tabs.get(index)?;
        let view = self.project_view_of(&tab.path)?;
        if view
            .module_of(tab.data)
            .and_then(crate::workspaces::kind_of)
            != Some(crate::workspaces::ASSEMBLY)
        {
            return Some(Err("Only an assembly places parts".into()));
        }
        if self.home_view.project_path() != Some(tab.path.as_path()) {
            return Some(Err("Assemblies place documents of their own project".into()));
        }
        let source = match item {
            Item::Document(document) => view.open_document(*document).map(|d| d.primary()),
            Item::Part(data) => Some(*data),
            Item::Folder(_) => None,
        };
        let Some(source) = source else {
            return Some(Err("Drag a document to place it".into()));
        };
        if let (Item::Document(document), None) = (item, view.module_of(source)) {
            let name = view.open_document(*document)?.name().into_owned();
            return Some(Err(format!("{name} has nothing to place")));
        }
        if crate::workspaces::kinds().has_draft(view, tab.data) {
            return Some(Err(workspace_kit::views::open_dialog_tip().into()));
        }
        Some(assembly_workspace::placeable(view, tab.data, source).map(|()| source))
    }

    /// Notes the document tab at `index` that the dragged row entered or left.
    pub(crate) fn row_over_tab(&mut self, index: usize, entered: bool) {
        let (Some(tab), Some(drag)) = (self.tabs.get(index).map(Tab::shown), &mut self.home.drag)
        else {
            return;
        };
        if entered {
            drag.over_tab = Some((tab, iced::time::Instant::now()));
        } else if drag.over_tab.as_ref().is_some_and(|(over, _)| *over == tab) {
            drag.over_tab = None;
        }
    }

    /// Brings the Assembly tab the dragged row has held over long enough to the front.
    pub(crate) fn show_held_tab(&mut self) {
        let Some((Landing::Tab(index), Ok(_))) = self.landing() else {
            return;
        };
        let held = self
            .home
            .drag
            .as_ref()
            .and_then(|d| d.over_tab.as_ref())
            .is_some_and(|(_, since)| since.elapsed() >= HOLD_DELAY);
        let shown = self.active_tab == ActiveTab::Document && self.active_doc == Some(index);
        if held && !shown {
            self.switch_tab(index);
        }
    }

    /// Drops the dragged row onto the Assembly under it, `None` when the drag goes on to the folders.
    pub(crate) fn drop_on_assembly(&mut self) -> Option<iced::Task<Message>> {
        let landing = self.landing();
        let on_document = self.active_tab == ActiveTab::Document;
        if self.home.drag.is_none() || (landing.is_none() && !on_document) {
            return None;
        }
        self.home.drag = None;
        let message = match landing {
            Some((Landing::Tab(index), Ok(source))) => {
                self.switch_tab(index);
                PickerMessage::Insert(source)
            }
            Some((Landing::View, Ok(source))) => PickerMessage::InsertAt(source, self.home.cursor),
            _ => return Some(iced::Task::none()),
        };
        Some(self.update_workspace(
            WorkspaceMessage::of::<assembly_workspace::AssemblyWorkspace>(
                assembly_workspace::Message::Picker(message),
            ),
        ))
    }

    /// The view of `tab`, telling a dragged row where it is free of panels.
    pub(crate) fn row_drop_view<'a>(&self, tab: &'a Tab) -> iced::widget::MouseArea<'a, Message> {
        let area = iced::widget::mouse_area(icara::under_grabs(
            iced::widget::shader(tab.viewport.program(Message::ViewportChanged))
                .width(iced::Length::Fill)
                .height(iced::Length::Fill),
        ));
        if self.home.drag.as_ref().is_some_and(|d| d.moved) {
            area.on_enter(Message::Home(HomeMessage::DragOverView(true)))
                .on_exit(Message::Home(HomeMessage::DragOverView(false)))
        } else {
            area
        }
    }

    /// While a row from the Projects page drags over a document: follows the cursor and shows the row.
    pub(crate) fn row_drag_layer(&self) -> iced::Element<'_, Message> {
        use iced::widget::{mouse_area, space, stack};
        if !self.home.drag.as_ref().is_some_and(|d| d.moved) {
            return space().into();
        }
        stack![
            mouse_area(space().width(iced::Length::Fill).height(iced::Length::Fill))
                .on_move(|p| Message::Home(HomeMessage::CursorMoved(p)))
        ]
        .push(self.drag_ghost())
        .into()
    }
}
