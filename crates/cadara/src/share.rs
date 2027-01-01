//! Share, the button at the right end of the tabs, where people and AI assistants get into a
//! project (`docs/specs/ux-core.md` section 5.5). In a browser, where no assistant connects, it
//! opens the box that invites people.

#[cfg(not(target_arch = "wasm32"))]
use crate::assistants::{self, News};
use crate::home::ActiveTab;
use crate::session_boxes::BoxMessage;
use crate::{App, Message};
use icara::floating::FLOATING_HEIGHT;
use icara::focus::Part;
use icara::theme::{self, TEXT_BODY};
use icara::Icon;
#[cfg(not(target_arch = "wasm32"))]
use iced::widget::text;
use iced::widget::{container, row, space};
use iced::{Element, Fill};
use std::path::Path;

texts::area!(words, "sharing");

/// Most width of what the button says beside its icon.
const MAX_LABEL: f32 = 230.0;
#[cfg(not(target_arch = "wasm32"))]
const MENU_WIDTH: f32 = 340.0;

/// What the button shows.
struct Says {
    icon: Icon,
    label: String,
    /// What a screen reader says for it.
    name: String,
    /// Something waits for the person.
    calls: bool,
    /// An assistant works.
    works: bool,
}

impl App {
    /// The project on screen, which people would be invited to.
    fn shared_path(&self) -> Option<&Path> {
        match self.active_tab {
            ActiveTab::Document => self.tab().map(|tab| tab.path.as_path()),
            ActiveTab::Projects => self.home_view.project_path(),
        }
    }

    fn share_says(&self) -> Says {
        let quiet = Says {
            icon: Icon::Person,
            label: words::sharing_share().to_owned(),
            name: words::sharing_share().to_owned(),
            calls: false,
            works: false,
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use assistants::words as assistant;
            let news = |label: String, says: &str, calls, works| Says {
                icon: Icon::Assistant,
                label,
                name: words::sharing_share_news(says),
                calls,
                works,
            };
            match self.assistants.news() {
                News::Quiet => quiet,
                News::Asks(name) => {
                    let says = assistant::assistants_asks(name);
                    news(says.clone(), &says, true, false)
                }
                News::Works(name) => {
                    let says = assistant::assistants_works(&name);
                    news(name, &says, false, true)
                }
                News::Several(count) => {
                    let says = assistant::assistants_several(count);
                    news(says.clone(), &says, false, true)
                }
                News::Done(name) => {
                    let says = assistant::assistants_is_done(name);
                    news(says.clone(), &says, true, false)
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        quiet
    }

    /// What a press on the button does, `None` where there is nothing to share.
    fn share_press(&self) -> Option<Message> {
        if cfg!(target_arch = "wasm32") {
            // The menu would hold this line alone.
            let path = self.shared_path()?.to_path_buf();
            return Some(Message::SessionBox(BoxMessage::Invite(path)));
        }
        Some(Message::ToggleShare)
    }

    /// The tab bar with Share at its right end, each made a part of the page by `part`.
    pub(crate) fn tabs_with_share<'a>(
        &'a self,
        part: impl Fn(Part, Element<'a, Message>) -> Element<'a, Message>,
    ) -> Element<'a, Message> {
        let share = self.share_button().map(|share| part(Part::Share, share));
        row![container(part(Part::Tabs, self.tab_bar())).width(Fill)]
            .push(share)
            .align_y(iced::Center)
            .into()
    }

    fn share_button(&self) -> Option<Element<'_, Message>> {
        let press = self.share_press()?;
        let says = self.share_says();
        let open = self.share_open;
        let label = row![
            icara::inline_icon(says.icon, 16.0),
            icara::ellipsized(says.label, TEXT_BODY, MAX_LABEL),
        ]
        .push(says.works.then(dot))
        .spacing(6)
        .align_y(iced::Center);
        let button = icara::button(label)
            .padding([4, 10])
            .name(says.name)
            .on_press(press);
        let button = if says.calls {
            button.style(|_, _| theme::armed_style(theme::RADIUS_MD))
        } else {
            button.style(move |_, status| theme::button_style(status, open, 1.2, theme::RADIUS_MD))
        };
        let around = iced::Padding::ZERO.left(8).bottom(4);
        Some(container(button).padding(around).into())
    }

    /// Whether there is something to share on the page on screen.
    pub(crate) fn shares(&self) -> bool {
        self.share_press().is_some()
    }

    /// The round button among the floating ones of a small window, as wide with every news.
    pub(crate) fn round_share_button(&self) -> Option<Element<'_, Message>> {
        let press = self.share_press()?;
        let says = self.share_says();
        let icon = container(icara::inline_icon(says.icon, 20.0)).center_x(20);
        let button = if says.calls {
            icara::floating_accent_button(icon, Some(press))
        } else {
            icara::floating_button(icon, self.share_open, Some(press))
        };
        let button = button.name(says.name);
        let badge = container(says.works.then(dot))
            .align_right(FLOATING_HEIGHT)
            .padding(iced::Padding::ZERO.top(4).right(4));
        Some(icara::shield(iced::widget::stack![button, badge]))
    }

    pub(crate) fn toggle_share(&mut self) {
        let open = !self.share_open;
        self.close_menus();
        self.tab_strip.switcher = false;
        self.tab_strip.menu = None;
        self.home.recent_open = false;
        #[cfg(not(target_arch = "wasm32"))]
        if open && self.open_quiet_request() {
            return;
        }
        self.share_open = open;
    }

    /// What becomes of `message` while the menu is open: Esc only closes it.
    pub(crate) fn share_menu_takes(&mut self, message: &Message) -> Option<iced::Task<Message>> {
        use crate::home::HomeMessage;
        let escapes = match self.active_tab {
            ActiveTab::Document => matches!(message, Message::Escape),
            ActiveTab::Projects => matches!(message, Message::Home(HomeMessage::Escape)),
        };
        (escapes && std::mem::take(&mut self.share_open)).then(iced::Task::none)
    }

    /// Never open in a browser.
    #[cfg(target_arch = "wasm32")]
    pub(crate) const fn share_menu(&self) -> Option<Element<'_, Message>> {
        None
    }

    /// The menu under the button, on a small window above the round one, while it is open.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn share_menu(&self) -> Option<Element<'_, Message>> {
        use assistants::{words as assistant, Action};
        use iced::widget::{column, mouse_area};
        use workspace_kit::view_frame::FLOAT_MARGIN;
        if !self.share_open {
            return None;
        }
        let path = self.shared_path();
        let title = path.map_or_else(
            || words::sharing_work_together().to_owned(),
            |path| words::sharing_share_project(workspace_kit::ui::library::project_name(path)),
        );
        // A tab shows one document, and people and assistants get all of the project.
        let whole = path.map(|_| {
            let says = text(words::sharing_whole_project());
            says.size(theme::TEXT_SMALL).color(theme::DIMMED_INK)
        });
        let invite = path.map(|path| Message::SessionBox(BoxMessage::Invite(path.to_path_buf())));
        let (label, says) = match path {
            None => (words::sharing_invite(), words::sharing_invite_no_project()),
            Some(path) if self.offers_session(path) => {
                (words::sharing_invite(), words::sharing_invite_hint())
            }
            Some(_) => (words::sharing_session(), words::sharing_session_hint()),
        };
        let lines = self.assistant_lines();
        let body = iced::widget::Column::from_iter(lines)
            .push(entry(Icon::Person, label, says, invite))
            .push(entry(
                Icon::Assistant,
                assistant::assistants_connect(),
                assistant::assistants_connect_hint(),
                Some(Message::Assistant(Action::Open)),
            ))
            .spacing(6);
        let page = self.page();
        let width = MENU_WIDTH.min(2.0f32.mul_add(-FLOAT_MARGIN, page.window.width));
        let title = column![icara::heading(title)].push(whole).spacing(4);
        let body = iced::widget::scrollable(body).width(Fill);
        let panel = container(column![title, body].spacing(6))
            .style(theme::panel_style)
            .padding(12)
            .width(width);
        let list = icara::shield(icara::focus::dropdown(panel, 0, Message::ToggleShare));
        let around = iced::Padding::new(8.0);
        let placed = if page.tabs() {
            let top = icara::tab::STRIP_TOP_PADDING + crate::tabs::STRIP_HEIGHT + 4.0;
            container(list).padding(around.top(top))
        } else {
            let bottom = page.layout().bottom;
            let around = iced::Padding::new(FLOAT_MARGIN).bottom(bottom);
            container(list).align_bottom(Fill).padding(around)
        };
        let page = container(space()).width(Fill).height(Fill);
        Some(
            iced::widget::stack![
                mouse_area(page).on_press(Message::ToggleShare),
                placed.align_right(Fill).height(Fill),
            ]
            .into(),
        )
    }
}

/// A line of the menu with what it leads to, greyed without a message.
#[cfg(not(target_arch = "wasm32"))]
fn entry<'a>(
    icon: Icon,
    label: &'static str,
    says: &'static str,
    message: Option<Message>,
) -> Element<'a, Message> {
    let hint = text(says).size(theme::TEXT_SMALL);
    let hint = if message.is_some() {
        hint.color(theme::DIMMED_INK)
    } else {
        hint
    };
    let words = iced::widget::column![text(label).size(theme::TEXT_ROW), hint].spacing(2);
    let line = row![icara::inline_icon(icon, 22.0), words.width(Fill)]
        .spacing(12)
        .align_y(iced::Center);
    icara::button(line)
        .style(|_, status| theme::button_style(status, false, 0.0, theme::RADIUS_SM))
        .padding(8)
        .width(Fill)
        .name(label)
        .on_press_maybe(message)
        .into()
}

/// Says that somebody is at work.
fn dot<'a>() -> Element<'a, Message> {
    container(space().width(8).height(8))
        .style(|_| container::Style {
            background: Some(iced::Background::Color(theme::ACCENT_FILL)),
            border: iced::border::rounded(4),
            ..container::Style::default()
        })
        .into()
}
