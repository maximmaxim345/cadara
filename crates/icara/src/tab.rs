//! Document tabs: rounded-top outlined tabs.

use crate::button::{self, button};
use crate::focus::{stop, Role};
use crate::theme::{
    ghost_button_style, ACCENT, ACTIVE_FILL, INK, OUTLINE, PANEL, RADIUS_LG, STRIP, TEXT_ROW,
};
use iced::border::Radius;
use iced::keyboard::{key::Named, Key};
use iced::widget::{container, text};
use iced::{Background, Border, Element, Shadow, Theme};

/// Height of a tab above the edge of the content below it.
pub const TAB_HEIGHT: f32 = 32.0;
/// How far the active tab reaches down, covering the outline of the content below.
const SEAM: f32 = 2.0;
const TAB_BORDER: f32 = 1.5;

/// Sits a tab on the content below, the active one painting out its own bottom edge.
fn seated<'a, Message: 'a>(
    tab: impl Into<Element<'a, Message>>,
    active: bool,
) -> Element<'a, Message> {
    use iced::widget::{column, space, stack};
    if !active {
        return container(tab).height(TAB_HEIGHT).into();
    }
    let patch = container(space().width(iced::Length::Fill).height(SEAM)).style(|_theme| {
        container::Style {
            background: Some(Background::Color(PANEL)),
            ..container::Style::default()
        }
    });
    let patch = container(patch).padding(iced::Padding {
        left: TAB_BORDER,
        right: TAB_BORDER,
        ..iced::Padding::ZERO
    });
    container(stack![
        tab.into(),
        column![space().height(iced::Length::Fill), patch]
    ])
    .height(TAB_HEIGHT + SEAM)
    .into()
}

/// A document tab. The active tab reads as raised (lighter fill).
pub fn tab<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let name = label.into_fragment();
    let label = container(text(name.clone()).size(TEXT_ROW).color(INK)).center_y(TAB_HEIGHT);
    let button = button(label)
        .name(name)
        .active(active)
        .style(move |_theme, status| button::Style {
            background: Some(Background::Color(match status {
                _ if active => PANEL,
                button::Status::Hovered | button::Status::Pressed => PANEL,
                _ => ACTIVE_FILL,
            })),
            text_color: INK,
            border: Border {
                color: OUTLINE,
                width: TAB_BORDER,
                radius: Radius::default().top_left(RADIUS_LG).top_right(RADIUS_LG),
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding([0, 16])
        .height(iced::Length::Fill)
        .on_press_maybe(on_press);
    seated(crate::hit_area(button), active)
}

/// Narrowest a [`document_tab`] shrinks to without touch density.
const MIN_WIDTH: f32 = 120.0;
/// Width of the close button of a [`document_tab`] without touch density.
const CLOSE_WIDTH: f32 = 24.0;

/// How much wider the close button of a [`document_tab`] is under touch density.
fn close_growth() -> f32 {
    crate::density::width(CLOSE_WIDTH) - CLOSE_WIDTH
}

/// Narrowest a [`document_tab`] shrinks to before the strip scrolls, with room for the wider
/// close button under touch density.
#[must_use]
pub fn min_width() -> f32 {
    MIN_WIDTH + close_growth()
}

/// Widest a [`document_tab`] grows to.
pub const TAB_MAX_WIDTH: f32 = 240.0;

/// `label` shortened to about `max` characters by eliding its middle.
#[must_use]
pub(crate) fn ellipsize_middle(label: &str, max: usize) -> String {
    let count = label.chars().count();
    if count <= max || max < 5 {
        return label.to_string();
    }
    let keep = max - 3;
    let head: String = label.chars().take(keep - keep / 2).collect();
    let tail: String = label.chars().skip(count - keep / 2).collect();
    format!("{head}...{tail}")
}

/// A closable document tab, built with [`document_tab`].
pub struct DocumentTab<'a, Message> {
    label: String,
    lead: Option<Element<'a, Message>>,
    kept: bool,
    active: bool,
    width: f32,
    drop_target: bool,
    on_press: Message,
    on_enter: Option<Message>,
    on_exit: Option<Message>,
    on_ring: Option<Message>,
    on_key_press: Option<Message>,
    alike: usize,
    on_close: Message,
    on_menu: Option<Box<dyn Fn(iced::Point) -> Message + 'a>>,
}

/// A document tab that sends `on_press` on mouse down so a drag can start, on a finger tap,
/// and when a finger drags it, and `on_close` from its close button or a middle click.
#[must_use]
pub fn document_tab<'a, Message>(
    label: impl Into<String>,
    on_press: Message,
    on_close: Message,
) -> DocumentTab<'a, Message> {
    DocumentTab {
        label: label.into(),
        lead: None,
        kept: false,
        active: false,
        width: TAB_MAX_WIDTH,
        drop_target: false,
        on_press,
        on_enter: None,
        on_exit: None,
        on_ring: None,
        on_key_press: None,
        alike: 0,
        on_close,
        on_menu: None,
    }
}

impl<'a, Message> DocumentTab<'a, Message> {
    /// Shows `lead` before the label, like a document preview.
    #[must_use]
    pub fn lead(mut self, lead: impl Into<Element<'a, Message>>) -> Self {
        self.lead = Some(lead.into());
        self
    }

    /// Marks the label with a pencil while the document keeps an open draft.
    #[must_use]
    pub const fn kept(mut self, kept: bool) -> Self {
        self.kept = kept;
        self
    }

    /// Raises the tab with a lighter fill.
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Sets the tab width, eliding the middle of labels that do not fit.
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Outlines the tab as the place a dragged item drops into.
    #[must_use]
    pub const fn drop_target(mut self, drop_target: bool) -> Self {
        self.drop_target = drop_target;
        self
    }

    /// Sends `message` when the cursor enters the tab.
    #[must_use]
    pub fn on_enter(mut self, message: Message) -> Self {
        self.on_enter = Some(message);
        self
    }

    /// Lets the keyboard reach the tab: Space and Enter send `message`, Delete and
    /// Backspace close it.
    #[must_use]
    pub fn on_key_press(mut self, message: Message) -> Self {
        self.on_key_press = Some(message);
        self
    }

    /// Tells the tab from the `alike` ones before it with the same label, for the keyboard.
    #[must_use]
    pub const fn alike(mut self, alike: usize) -> Self {
        self.alike = alike;
        self
    }

    /// Sends `message`, if any, when the tab gets the keyboard's ring.
    #[must_use]
    pub fn on_ring_maybe(mut self, message: Option<Message>) -> Self {
        self.on_ring = message;
        self
    }

    /// Sends `message` when the cursor leaves the tab.
    #[must_use]
    pub fn on_exit(mut self, message: Message) -> Self {
        self.on_exit = Some(message);
        self
    }

    /// Sends `message` of the pointer's position on a right press or a long press, for a menu there.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(iced::Point) -> Message + 'a) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }
}

impl<'a, Message: Clone + 'a> From<DocumentTab<'a, Message>> for Element<'a, Message> {
    fn from(tab: DocumentTab<'a, Message>) -> Self {
        let DocumentTab {
            label,
            lead,
            kept,
            active,
            width,
            drop_target,
            on_press,
            on_enter,
            on_exit,
            on_ring,
            on_key_press,
            alike,
            on_close,
            on_menu,
        } = tab;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "tab widths are small positive pixel counts"
        )]
        let max_chars = ((width - 70.0 - close_growth()) / 7.5).max(4.0) as usize;
        let name = match (&on_key_press, alike) {
            (None, _) => String::new(),
            (_, 0) => label.clone(),
            (_, alike) => format!("{label}, {}", alike + 1),
        };
        let close = button(crate::icon(crate::Icon::Close, 14.0, INK))
            .spoken(format!(
                "Close {}",
                if name.is_empty() { &label } else { &name }
            ))
            .style(|theme, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then_some(Background::Color(ACTIVE_FILL)),
                ..ghost_button_style(theme, status)
            })
            // The tab is too low for a taller button, so the button fills its height.
            .padding([
                if crate::density::touch() {
                    (TAB_HEIGHT - 14.0) / 2.0
                } else {
                    1.0
                },
                crate::density::padding((CLOSE_WIDTH - 14.0) / 2.0, 14.0),
            ])
            .on_press(on_close.clone());
        let content = iced::widget::row![]
            .push(lead)
            .push(kept.then(|| crate::icon(crate::Icon::Draft, 14.0, INK)))
            // The label takes what the others leave, so it never squeezes the close button.
            .push(
                container(
                    text(ellipsize_middle(&label, max_chars))
                        .size(TEXT_ROW)
                        .color(INK)
                        .wrapping(text::Wrapping::None),
                )
                .width(iced::Length::Fill)
                .clip(true),
            )
            .push(close)
            .spacing(6)
            .align_y(iced::Alignment::Center);
        let body = container(container(content).center_y(TAB_HEIGHT))
            .padding([0, 8])
            .width(width)
            .height(iced::Length::Fill)
            .style(move |_theme| container::Style {
                background: Some(Background::Color(if active { PANEL } else { ACTIVE_FILL })),
                text_color: Some(INK),
                border: Border {
                    color: if drop_target { ACCENT } else { OUTLINE },
                    width: TAB_BORDER,
                    radius: Radius::default().top_left(RADIUS_LG).top_right(RADIUS_LG),
                },
                shadow: Shadow::default(),
                snap: false,
            });
        let mut body = crate::tap_area(body)
            .on_press(on_press.clone())
            .on_finger_drag(on_press);
        if let Some(message) = on_menu {
            body = body.on_menu(message);
        }
        let mut area = iced::widget::mouse_area(body).on_middle_press(on_close.clone());
        if let Some(message) = on_enter {
            area = area.on_enter(message);
        }
        if let Some(message) = on_exit {
            area = area.on_exit(message);
        }
        let stop = stop(area, name, Role::Button)
            .active(active)
            .on_press_maybe(on_key_press.map(|message| move || message.clone()))
            .on_ring_maybe(on_ring.map(|message| move || message.clone()))
            .on_key(move |key| {
                matches!(key, Key::Named(Named::Delete | Named::Backspace))
                    .then(|| on_close.clone())
            })
            .radius(|_theme| Radius::default().top_left(RADIUS_LG).top_right(RADIUS_LG));
        seated(crate::hit_area(stop), active)
    }
}

/// Space above the tabs inside a [`tab_strip`].
pub const STRIP_TOP_PADDING: f32 = 6.0;

/// Style of the window-top strip the tabs sit on.
#[must_use]
pub(crate) fn tab_strip_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(STRIP)),
        border: Border::default(),
        shadow: Shadow::default(),
        text_color: Some(INK),
        snap: false,
    }
}

/// Full-width strip of `tabs` along the window top, above `content`.
///
/// Tabs sit flush on the top outline of `content`, which the active tab
/// covers so it merges into the content below.
pub fn tab_strip<'a, Message: 'a>(
    tabs: impl Into<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let strip = container(iced::widget::space().width(iced::Length::Fill))
        .height(STRIP_TOP_PADDING + TAB_HEIGHT)
        .style(tab_strip_style);
    let tabs = container(tabs).padding(iced::Padding {
        top: STRIP_TOP_PADDING,
        left: 8.0,
        right: 8.0,
        bottom: 0.0,
    });
    iced::widget::stack![iced::widget::column![strip, content.into()], tabs].into()
}
