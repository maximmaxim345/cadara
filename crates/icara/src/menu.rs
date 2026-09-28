//! Context menus: a floating list of actions opened at the cursor.

use crate::theme::{panel_style, DISABLED_INK, HOVER_FILL, INK};
use iced::widget::{button, column, container, mouse_area, row, space, text};
use iced::{Background, Border, Element, Length, Point, Shadow};

/// Height of one menu row, fixed so submenus line up with their parent.
pub const ROW_HEIGHT: f32 = 28.0;
/// Width of a menu and of each of its submenus.
pub const MENU_WIDTH: f32 = 210.0;

/// One entry of a [`context_menu`].
#[derive(Debug, Clone)]
pub struct MenuItem<Message> {
    label: String,
    shortcut: Option<String>,
    on_press: Option<Message>,
    submenu: Vec<Self>,
}

/// A menu entry running `on_press`, disabled when `None`.
pub fn menu_item<Message>(
    label: impl Into<String>,
    on_press: Option<Message>,
) -> MenuItem<Message> {
    MenuItem {
        label: label.into(),
        shortcut: None,
        on_press,
        submenu: Vec::new(),
    }
}

impl<Message> MenuItem<Message> {
    /// Shows a keyboard shortcut hint at the right edge.
    #[must_use]
    pub fn shortcut(mut self, hint: impl Into<String>) -> Self {
        self.shortcut = Some(hint.into());
        self
    }

    /// Opens `items` next to this entry while it is hovered.
    #[must_use]
    pub fn submenu(mut self, items: Vec<Self>) -> Self {
        self.submenu = items;
        self
    }
}

fn row_style(enabled: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(Background::Color(HOVER_FILL)),
        text_color: if enabled { INK } else { DISABLED_INK },
        border: Border {
            radius: 6.0.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

fn list<'a, Message: Clone + 'a>(
    items: &[MenuItem<Message>],
    on_hover: &dyn Fn(Option<usize>) -> Message,
) -> Element<'a, Message> {
    let rows = items.iter().enumerate().map(|(index, item)| {
        let enabled = item.on_press.is_some() || !item.submenu.is_empty();
        let ink = if enabled { INK } else { DISABLED_INK };
        let trailing = if item.submenu.is_empty() {
            item.shortcut.clone().unwrap_or_default()
        } else {
            "\u{203a}".to_string()
        };
        let content = row![
            text(item.label.clone()).size(13).color(ink),
            space().width(Length::Fill),
            text(trailing).size(12).color(DISABLED_INK),
        ]
        .align_y(iced::Alignment::Center);
        let entry = button(content)
            .style(row_style(enabled))
            .padding([4, 10])
            .width(Length::Fill)
            .height(ROW_HEIGHT)
            .on_press_maybe(item.on_press.clone());
        let hovered = if item.submenu.is_empty() {
            None
        } else {
            Some(index)
        };
        mouse_area(entry).on_enter(on_hover(hovered)).into()
    });
    container(column(rows))
        .style(panel_style)
        .padding(4)
        .width(MENU_WIDTH)
        .into()
}

/// A context menu at `position` in window coordinates, dismissed by a press outside it.
pub fn context_menu<'a, Message: Clone + 'a>(
    position: Point,
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: impl Fn(Option<usize>) -> Message + 'a,
    on_dismiss: Message,
) -> Element<'a, Message> {
    let mut layers = iced::widget::stack![mouse_area(
        container(space()).width(Length::Fill).height(Length::Fill)
    )
    .on_press(on_dismiss.clone())
    .on_right_press(on_dismiss)];
    layers = layers.push(
        iced::widget::pin(list(items, &on_hover))
            .x(position.x)
            .y(position.y),
    );
    if let Some(index) = open_submenu {
        #[allow(clippy::cast_precision_loss, reason = "menus have a handful of rows")]
        let row_offset = index as f32;
        if let Some(parent) = items.get(index).filter(|i| !i.submenu.is_empty()) {
            layers = layers.push(
                iced::widget::pin(list(&parent.submenu, &|_| on_hover(Some(index))))
                    .x(position.x + MENU_WIDTH - 6.0)
                    .y(ROW_HEIGHT.mul_add(row_offset, position.y)),
            );
        }
    }
    layers.into()
}
