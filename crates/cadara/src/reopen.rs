//! Reopening the documents closed in this session, and the menu of the tab bar that offers it.

use crate::home::words;
use crate::tabs::{Shown, Tab, TabMessage};
use crate::{App, Message};
use std::path::{Path, PathBuf};

/// A document whose tab was closed in this session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTab {
    path: PathBuf,
    document: project::DocumentId,
    data: project::DataId,
    /// Where the tab sat in the tab bar.
    index: usize,
}

/// The open menu of the tab bar.
#[derive(Debug, Clone)]
pub struct TabMenu {
    /// The data of the tab it opened on, `None` beside the document tabs.
    tab: Option<Shown>,
    position: iced::Point,
}

impl App {
    /// Remembers that the tab of `data` at `index` was closed.
    pub(crate) fn note_closed(
        &mut self,
        path: PathBuf,
        (document, data): (project::DocumentId, project::DataId),
        index: usize,
    ) {
        self.forget_closed(&path, data);
        self.tab_strip.closed.push(ClosedTab {
            path,
            document,
            data,
            index,
        });
    }

    /// Drops the closed document of `data`, which has a tab again.
    pub(crate) fn forget_closed(&mut self, path: &Path, data: project::DataId) {
        self.tab_strip
            .closed
            .retain(|closed| closed.path != path || closed.data != data);
    }

    /// Points the closed documents of the project at `from` to `to`.
    pub(crate) fn follow_closed(&mut self, from: &Path, to: &Path) {
        for closed in &mut self.tab_strip.closed {
            if closed.path == from {
                closed.path = to.to_path_buf();
            }
        }
    }

    /// Follows closed data that moved into another document of an open project.
    pub(crate) fn follow_closed_owners(&mut self) {
        let mut closed = std::mem::take(&mut self.tab_strip.closed);
        for closed in &mut closed {
            let view = self.project_view_of(&closed.path);
            if let Some(owner) = view.and_then(|view| view.owner_of(closed.data)) {
                closed.document = owner;
            }
        }
        self.tab_strip.closed = closed;
    }

    /// Index of the document closed last that is still there, as far as a closed project's card tells.
    fn next_closed(&self) -> Option<usize> {
        self.tab_strip.closed.iter().rposition(|closed| {
            self.project_view_of(&closed.path).map_or_else(
                || {
                    self.home_listing.project(&closed.path).is_some_and(|card| {
                        // One not read yet may hold it, which opening it shows.
                        card.documents.read().is_none_or(|documents| {
                            documents.iter().any(|entry| entry.id == closed.document)
                        })
                    })
                },
                |view| view.owner_of(closed.data).is_some(),
            )
        })
    }

    /// Opens the document closed last at its old place in the tab bar, passing over those deleted since.
    pub(crate) fn reopen_closed(&mut self) {
        while let Some(next) = self.next_closed() {
            let closed = self.tab_strip.closed.remove(next);
            let folder_gone = self.project_view_of(&closed.path).is_none()
                && !storage::fs::store().exists(&closed.path);
            if folder_gone {
                continue;
            }
            // Says itself why the project doesn't open.
            if !self.ensure_open(&closed.path) {
                break;
            }
            let document = self
                .project_view_of(&closed.path)
                .and_then(|view| view.owner_of(closed.data));
            if let Some(document) = document {
                self.open_data_at(&closed.path, document, closed.data, closed.index);
                break;
            }
        }
        self.release_unused_projects();
    }

    /// Opens the menu of the tab at `index`, or of the tab bar beside the document tabs.
    pub(crate) fn open_tab_menu(&mut self, index: Option<usize>, position: iced::Point) {
        let tab = index
            .and_then(|index| self.tabs.get(index))
            .map(Tab::home_key);
        self.tab_strip.menu = Some(TabMenu { tab, position });
    }

    /// The menu of the tab bar as a layer over the whole window, `None` while it is closed.
    pub(crate) fn tab_menu(&self) -> Option<iced::Element<'_, Message>> {
        let menu = self.tab_strip.menu.as_ref()?;
        let on = menu
            .tab
            .as_ref()
            .and_then(|key| self.tabs.iter().position(|tab| tab.has_home(key)));
        // Browsers keep both keys for their own tabs.
        let primary = (!cfg!(target_arch = "wasm32")).then(icara::modifiers::primary_name);
        let mut items = Vec::new();
        if let Some(index) = on {
            let close = icara::menu_item(
                texts::common::common_close(),
                Some(Message::Tab(TabMessage::Close(index))),
            );
            items.push(match primary.filter(|_| self.active_doc == Some(index)) {
                Some(primary) => close.shortcut(format!("{primary}+W")),
                None => close,
            });
        }
        let reopen = self.next_closed().map(|_| Message::Tab(TabMessage::Reopen));
        let detail = match (&reopen, primary) {
            (None, _) => Some(words::projects_nothing_closed().to_string()),
            (Some(_), Some(primary)) => Some(format!("{primary}+Shift+T")),
            (Some(_), None) => None,
        };
        let entry = icara::menu_item(words::projects_reopen(), reopen);
        items.push(match detail {
            Some(detail) => entry.detail(detail),
            None => entry,
        });
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            menu.position
                .x
                .clamp(0.0, (self.window.width - icara::menu::MENU_WIDTH).max(0.0)),
            menu.position
                .y
                .clamp(0.0, (self.window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            Message::HoverMenu,
            Message::Tab(TabMessage::CloseMenu),
        ))
    }

    /// The last row of the document switcher's list, which has no tabs to open a menu on.
    pub(crate) fn reopen_row(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        let next = self.next_closed().map(|_| Message::Tab(TabMessage::Reopen));
        let greyed = next.is_none();
        let reason = greyed.then(|| {
            text(words::projects_nothing_closed())
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DIMMED_INK)
        });
        let label =
            column![text(words::projects_reopen()).size(icara::theme::TEXT_ROW)].push(reason);
        let row = icara::button(label)
            .style(move |_theme, status| {
                let style = icara::theme::button_style(status, false, 0.0, icara::theme::RADIUS_SM);
                if greyed {
                    iced::widget::button::Style {
                        text_color: icara::theme::ink(false),
                        ..style
                    }
                } else {
                    style
                }
            })
            .padding([icara::density::padding(6.0, 18.0), 8.0])
            .width(iced::Length::Fill)
            .on_press_maybe(next);
        column![
            iced::widget::container(icara::hairline(icara::theme::SEPARATOR)).padding([4, 8]),
            icara::finger_tap(row),
        ]
        .into()
    }
}
