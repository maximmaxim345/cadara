//! Buttons of the design language: pills, segments, toolbar and link buttons.

use crate::density;
use crate::focus::{stop, Role};
use crate::hit_area::touch_wide;
use crate::icon::{inline_icon, Icon};
use crate::theme::{
    armed_style, button_style, ACCENT, ACCENT_INK, ACTIVE_FILL, AUTOMATIC_INK, DANGER, DIMMED_INK,
    HOVER_FILL, INK, OUTLINE, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_TINY, TOOL_ICON,
};
use iced::widget::{container, text};
use iced::{Background, Border, Element, Length, Padding, Shadow, Theme};
use std::borrow::Cow;
use std::rc::Rc;

pub use iced::widget::button::{Status, Style};

/// The style of a button in each status.
type SharedStyle<'a> = Rc<dyn Fn(&Theme, Status) -> Style + 'a>;

/// A button of the design language around `content`, disabled until it gets a message.
///
/// Every button of the app is one of these, built like iced's button of the same name. Once it
/// has a name it is a [`stop`](crate::focus::stop()) for the keyboard, which those built from a
/// label name after it.
#[allow(clippy::struct_excessive_bools)]
pub struct Button<'a, Message> {
    inner: iced::widget::Button<'a, Message>,
    name: Cow<'a, str>,
    role: Role,
    active: bool,
    greyed_too: bool,
    spoken: bool,
    takes_enter: bool,
    on_press: Option<Message>,
    on_ring: Option<Message>,
    /// Its style, which the ring takes the corners from.
    look: Option<SharedStyle<'a>>,
}

/// A bare [`Button`], for a look none of the others here has.
pub fn button<'a, Message>(content: impl Into<Element<'a, Message>>) -> Button<'a, Message> {
    Button {
        inner: iced::widget::button(content),
        name: Cow::Borrowed(""),
        role: Role::Button,
        active: false,
        greyed_too: false,
        spoken: false,
        takes_enter: false,
        on_press: None,
        on_ring: None,
        look: None,
    }
}

impl<'a, Message> Button<'a, Message> {
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.inner = self.inner.width(width);
        self
    }

    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.inner = self.inner.height(height);
        self
    }

    #[must_use]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.inner = self.inner.padding(padding);
        self
    }

    /// Sends `message` when pressed.
    #[must_use]
    pub fn on_press(self, message: Message) -> Self {
        self.on_press_maybe(Some(message))
    }

    /// Sends `message` when pressed, disabled when `None`.
    #[must_use]
    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }

    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self {
        self.look = Some(Rc::new(style));
        self
    }

    /// Names the button for the keyboard, where it shows no label, shares it with another or
    /// changes it when pressed.
    #[must_use]
    pub fn name(mut self, name: impl Into<Cow<'a, str>>) -> Self {
        self.name = name.into();
        self
    }

    /// Names the button to a screen reader only, where the keyboard has another way to do the same.
    pub(crate) fn spoken(mut self, name: impl Into<Cow<'a, str>>) -> Self {
        self.spoken = true;
        self.name(name)
    }

    /// Keeps the button in the keyboard's reach while greyed.
    pub(crate) const fn greyed_too(mut self, greyed_too: bool) -> Self {
        self.greyed_too = greyed_too;
        self
    }

    /// Lets Enter press the button also in a dialog Enter accepts.
    pub(crate) const fn takes_enter(mut self, takes_enter: bool) -> Self {
        self.takes_enter = takes_enter;
        self
    }

    /// Marks the button as the chosen one of its area, where the ring goes first, or the entry
    /// whose submenu is open.
    pub(crate) const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Sends `message` when the button gets the ring.
    pub(crate) fn on_ring_maybe(mut self, message: Option<Message>) -> Self {
        self.on_ring = message;
        self
    }

    /// Lets the keyboard reach the button also while it is greyed, for a tip that says why.
    #[must_use]
    pub const fn explains(mut self) -> Self {
        self.greyed_too = true;
        self
    }

    /// Makes the button turn something on or off, which is on while `checked`.
    pub(crate) const fn check(mut self, checked: bool) -> Self {
        self.role = Role::Check;
        self.active = checked;
        self
    }

    /// Makes the button one choice of a row, `active` while it is the chosen one.
    #[must_use]
    pub const fn choice(mut self, active: bool) -> Self {
        self.role = Role::Choice;
        self.active = active;
        self
    }
}

impl<'a, Message: Clone + 'a> From<Button<'a, Message>> for Element<'a, Message> {
    fn from(button: Button<'a, Message>) -> Self {
        let mut inner = button.inner.on_press_maybe(button.on_press.clone());
        let look = button
            .look
            .unwrap_or_else(|| Rc::new(iced::widget::button::primary));
        let corners = Rc::clone(&look);
        inner = inner.style(move |theme, status| look(theme, status));
        stop(inner, button.name, button.role)
            .active(button.active)
            .greyed_too(button.greyed_too)
            .spoken(button.spoken)
            .takes_enter(button.takes_enter)
            .on_press_maybe(button.on_press.map(|message| move || message.clone()))
            .on_ring_maybe(button.on_ring.map(|message| move || message.clone()))
            .radius(move |theme| corners(theme, Status::Active).border.radius)
            .into()
    }
}

/// Pill-shaped labelled button, the default control of panels.
pub fn pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    button(touch_wide(text(label.clone()).size(TEXT_BODY), 10.0))
        .name(label)
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}

/// A pill drawn like [`pill_button`], lettered in `ink` and outlined in `outline`, which lets presses and hover through to what lies below it.
pub fn passive_pill<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    ink: iced::Color,
    outline: iced::Color,
) -> Element<'a, Message> {
    container(text(label).size(TEXT_BODY))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .style(move |_theme| {
            let style = button_style(Status::Active, false, 1.2, RADIUS_MD);
            container::Style {
                background: style.background,
                border: Border {
                    color: outline,
                    ..style.border
                },
                text_color: Some(ink),
                shadow: style.shadow,
                snap: false,
            }
        })
        .into()
}

/// A [`pill_button`] as wide as with the longest of `labels`, for a button whose label changes
/// between them.
pub fn steady_pill_button<'a, Message: Clone + 'a>(
    label: &'a str,
    labels: &[&str],
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let widths = labels.iter().map(|l| crate::text_width(l, TEXT_BODY));
    let width = widths.fold(0.0, f32::max).ceil();
    button(text(label).size(TEXT_BODY).width(width).center())
        .name(label)
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}

/// A pill drawn like [`pill_button`] holding `parts` in a row, such as values typed into apart.
pub fn joined_pill<'a, Message: 'a>(
    parts: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        iced::widget::Row::with_children(parts)
            .spacing(2)
            .align_y(iced::Alignment::Center),
    )
    .padding([2.0, 6.0])
    .style(|_theme| {
        let style = button_style(Status::Active, false, 1.2, RADIUS_MD);
        container::Style {
            background: style.background,
            border: style.border,
            text_color: Some(style.text_color),
            shadow: style.shadow,
            snap: false,
        }
    })
    .into()
}

/// A value inside a [`joined_pill`] on one line, outlined in [`ACCENT`] when `ready` for typing.
pub fn joined_value<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    ready: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let label = label.into_fragment();
    let value = button(
        text(label.clone())
            .size(TEXT_BODY)
            .wrapping(text::Wrapping::None),
    )
    .name(label)
    .padding([density::padding(2.0, density::line(TEXT_BODY) + 4.0), 4.0])
    .on_press(on_press)
    .style(move |_theme, status| Style {
        background: matches!(status, Status::Hovered | Status::Pressed)
            .then_some(Background::Color(HOVER_FILL)),
        text_color: INK,
        border: if ready {
            Border {
                color: ACCENT,
                width: 2.0,
                radius: RADIUS_SM.into(),
            }
        } else {
            Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    });
    crate::hit_area(value)
}

/// A [`pill_button`] whose label reads as a secondary value, in [`DIMMED_INK`].
pub fn quiet_pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    pill_button(label, on_press).style(|_theme, status| Style {
        text_color: DIMMED_INK,
        ..button_style(status, false, 1.2, RADIUS_MD)
    })
}

/// A [`pill_button`] outlined and lettered in [`DANGER`], for something at fault.
pub fn alert_pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    pill_button(label, on_press).style(|_theme, status| {
        let style = button_style(status, false, 1.2, RADIUS_MD);
        Style {
            text_color: DANGER,
            border: Border {
                color: DANGER,
                ..style.border
            },
            ..style
        }
    })
}

/// Height of a [`link_button`], for a row that keeps its place while it has none.
#[must_use]
pub fn link_height() -> f32 {
    let line = density::line(TEXT_BODY);
    TEXT_BODY.mul_add(1.3, 2.0 * density::padding(2.0, line))
}

fn link_button_style(_theme: &Theme, status: Status) -> Style {
    let mut style = button_style(status, false, 0.0, RADIUS_SM);
    if status != Status::Disabled {
        style.text_color = ACCENT_INK;
    }
    style
}

/// Borderless small text button, for secondary actions at the end of a list.
pub fn link_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    link(text(label.clone()).size(TEXT_BODY), label, on_press)
}

fn link<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    name: std::borrow::Cow<'a, str>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button(touch_wide(content, 6.0))
        .name(name)
        .style(link_button_style)
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .on_press_maybe(on_press)
}

/// A [`link_button`] that shows and hides what follows it, with a chevron that says which.
pub fn disclosure_link<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    open: bool,
    on_toggle: Message,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let chevron = if open {
        crate::Icon::ChevronUp
    } else {
        crate::Icon::ChevronDown
    };
    let content = iced::widget::row![
        text(label.clone()).size(TEXT_BODY),
        crate::inline_icon(chevron, 10.0)
    ];
    let content = content.spacing(4).align_y(iced::Alignment::Center);
    link(content, label, Some(on_toggle))
}

/// A [`link_button`] as wide as the list it stands in, with `value` in grey at its end. A long
/// label ends in an ellipsis before it.
pub fn valued_link_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    value: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let content = iced::widget::row![
        iced::widget::container(crate::ellipsized(&*label, TEXT_BODY, f32::INFINITY))
            .width(Length::Fill),
        text(value)
            .size(crate::theme::TEXT_SMALL)
            .color(crate::theme::DIMMED_INK)
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    button(content)
        .name(label)
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .width(Length::Fill)
        .on_press_maybe(on_press)
}

/// The line that folds the rows under it away, a [`link_button`] with a chevron. `None` greys it.
pub fn fold_line<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    open: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let chevron = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icon_link_button(chevron, label, on_press)
}

/// A [`link_button`] with `glyph` before its label.
pub fn icon_link_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let content = iced::widget::row![
        inline_icon(glyph, 14.0),
        text(label.clone()).size(TEXT_BODY)
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    button(content)
        .name(label)
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .on_press_maybe(on_press)
}

/// A [`link_button`] with a chevron, for opening a menu under it.
pub fn menu_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let content = iced::widget::row![
        text(label.clone()).size(TEXT_BODY),
        inline_icon(Icon::ChevronDown, 10.0)
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    button(touch_wide(content, 6.0))
        .name(label)
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .on_press_maybe(on_press)
}

/// A [`pill_button`] with a chevron, for opening a menu.
pub fn pill_menu_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let content = iced::widget::row![
        text(label).size(TEXT_BODY),
        inline_icon(Icon::ChevronDown, 10.0)
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    button(content)
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}

const ICON_PILL_GLYPH: f32 = 16.0;
/// Drawn width of an [`icon_pill_button`].
pub const ICON_PILL_WIDTH: f32 = 32.0;

/// A [`pill_button`] showing `glyph`, such as a close cross.
pub fn icon_pill_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button(inline_icon(glyph, ICON_PILL_GLYPH))
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([
            density::padding(4.0, ICON_PILL_GLYPH),
            density::padding((ICON_PILL_WIDTH - ICON_PILL_GLYPH) / 2.0, ICON_PILL_GLYPH),
        ])
        .on_press_maybe(on_press)
}

/// Compact borderless icon button for toolbar strips.
pub fn icon_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    icon_button_of(inline_icon(glyph, 18.0), on_press)
}

fn icon_button_of<'a, Message: Clone + 'a>(
    icon: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button(icon)
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, 18.0), density::padding(6.0, 18.0)])
        .on_press_maybe(on_press)
}

/// The [`icon_button`] that opens a panel while it is `folded` and folds it otherwise.
pub(crate) fn fold_button<'a, Message: Clone + 'a>(
    folded: bool,
    on_press: Message,
) -> Button<'a, Message> {
    let icon: Element<'a, Message> = if folded {
        crate::focus::said(
            crate::words::controls_folded(),
            inline_icon(Icon::ChevronDown, 18.0),
        )
    } else {
        inline_icon(Icon::ChevronUp, 18.0)
    };
    icon_button_of(icon, Some(on_press))
}

/// An [`icon_button`] at the end of a row, whose line and highlight show through until it is hovered.
pub fn row_icon_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    icon_button(glyph, on_press).style(|_theme, status| {
        let style = button_style(status, false, 0.0, RADIUS_SM);
        match status {
            Status::Active | Status::Disabled => Style {
                background: None,
                ..style
            },
            Status::Hovered | Status::Pressed => style,
        }
    })
}

/// Bare annotation icon rendered over the viewport, built with [`glyph_button`].
pub struct GlyphButton<Message> {
    glyph: Icon,
    selected: bool,
    alert: bool,
    muted: bool,
    name: String,
    on_press: Option<Message>,
}

/// What a finger may press for a [`glyph_button`] around it: a [`density::TOUCH_TARGET`] square with nothing drawn, for below every plate.
#[must_use]
pub fn glyph_reach<'a, Message: Clone + 'a>(on_press: Message) -> Element<'a, Message> {
    crate::hit_area(
        button(iced::widget::space().width(16).height(16))
            .style(|_theme, _status| Style::default())
            .padding([1, 4])
            .on_press(on_press),
    )
}

/// A clickable icon drawn as a plain marker, with no chrome until hovered or selected.
#[must_use]
pub const fn glyph_button<Message>(glyph: Icon, on_press: Option<Message>) -> GlyphButton<Message> {
    GlyphButton {
        glyph,
        selected: false,
        alert: false,
        muted: false,
        name: String::new(),
        on_press,
    }
}

impl<Message> GlyphButton<Message> {
    /// Names the button for the keyboard, which doesn't reach it without a name.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Shows the icon in [`DANGER`].
    #[must_use]
    pub const fn alert(mut self, alert: bool) -> Self {
        self.alert = alert;
        self
    }

    /// Shows the icon paler, in `AUTOMATIC_INK`.
    #[must_use]
    pub const fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

impl<'a, Message: Clone + 'a> From<GlyphButton<Message>> for Element<'a, Message> {
    fn from(glyph: GlyphButton<Message>) -> Self {
        let GlyphButton {
            glyph,
            selected,
            alert,
            muted,
            name,
            on_press,
        } = glyph;
        button(inline_icon(glyph, 16.0))
            .style(move |_theme, status| {
                let hovered = matches!(status, Status::Hovered | Status::Pressed);
                Style {
                    background: (selected || hovered).then_some(Background::Color(if selected {
                        ACTIVE_FILL
                    } else {
                        HOVER_FILL
                    })),
                    text_color: if alert {
                        DANGER
                    } else if muted {
                        AUTOMATIC_INK
                    } else {
                        INK
                    },
                    border: Border {
                        color: if alert { DANGER } else { OUTLINE },
                        width: if selected || alert { 1.0 } else { 0.0 },
                        radius: RADIUS_SM.into(),
                    },
                    shadow: Shadow::default(),
                    snap: false,
                }
            })
            .padding([1, 4])
            .name(name)
            .on_press_maybe(on_press)
            .into()
    }
}

/// Size of a toolbar button under touch density, wider where its label needs it.
pub(crate) const TOUCH_TOOL: iced::Size = iced::Size::new(48.0, 52.0);
/// Least size of a tool strip's button under touch density, wider where its label needs it.
pub(crate) const STRIP_TOOL: iced::Size = iced::Size::new(40.0, 54.0);
/// Label size of a toolbar button under touch density.
const TOUCH_TOOL_LABEL: f32 = 11.0;

/// The label under a toolbar button's icon.
pub(crate) fn tool_label<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(tool_label_size())
}

fn tool_label_size() -> f32 {
    if density::touch() {
        TOUCH_TOOL_LABEL
    } else {
        TEXT_TINY
    }
}

/// Space beside the icon and label of a toolbar button.
const TOOL_SIDE: f32 = 5.0;

/// The width of a toolbar button labeled `label`, at least that of `touch_size` under touch density.
pub(crate) fn tool_width(label: &str, touch_size: iced::Size) -> f32 {
    let content = crate::text_width(label, tool_label_size()).max(TOOL_ICON);
    let least = if density::touch() {
        touch_size.width
    } else {
        0.0
    };
    2.0f32.mul_add(TOOL_SIDE, content).max(least)
}

/// Icon-over-label toolbar button. The text label keeps the icon
/// legible for users who do not know it yet.
pub fn labeled_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    tool_button(
        inline_icon(glyph, TOOL_ICON),
        tool_label(label.clone()).into(),
        Look::from_flags(false, active),
        on_press,
    )
    .name(label)
}

/// How a toolbar button shows its tool's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Normal,
    /// Pressed in, like a toggle that is on.
    Pressed,
    /// The armed tool, filled in the accent color.
    Armed,
}

impl Look {
    pub(crate) const fn from_flags(armed: bool, pressed: bool) -> Self {
        if armed {
            Self::Armed
        } else if pressed {
            Self::Pressed
        } else {
            Self::Normal
        }
    }
}

pub(crate) fn tool_button<'a, Message: Clone + 'a>(
    icon: Element<'a, Message>,
    label: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    sized_tool_button(icon, label, look, on_press, TOUCH_TOOL)
}

/// A [`tool_button`] drawn at least `touch_size` under touch density.
pub(crate) fn sized_tool_button<'a, Message: Clone + 'a>(
    icon: Element<'a, Message>,
    label: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
    touch_size: iced::Size,
) -> Button<'a, Message> {
    let content = iced::widget::column![icon, label]
        .align_x(iced::Alignment::Center)
        .spacing(1);
    let touch = density::touch();
    let content: Element<'a, Message> = if touch {
        iced::widget::container(
            iced::widget::column![
                content,
                iced::widget::space().width(2.0f32.mul_add(-TOOL_SIDE, touch_size.width))
            ]
            .align_x(iced::Alignment::Center),
        )
        .center_y(iced::Length::Fill)
        .into()
    } else {
        content.into()
    };
    let button = button(content)
        .style(move |_theme, status| match look {
            Look::Armed => armed_style(RADIUS_MD),
            Look::Pressed | Look::Normal => {
                button_style(status, look == Look::Pressed, 1.2, RADIUS_MD)
            }
        })
        .padding([3.0, TOOL_SIDE])
        .on_press_maybe(on_press);
    if touch {
        button.height(touch_size.height)
    } else {
        button
    }
}

/// How dark the label of a [`colored_segment_button`] is beside the color it takes, which is made for the view.
const LABEL_SHADE: f32 = 0.6;

/// A segment whose label is `color` darkened to read, like the X, Y and Z of an axis choice.
pub fn colored_segment_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    color: iced::Color,
    active: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let ink = iced::Color::from_rgb(
        color.r * LABEL_SHADE,
        color.g * LABEL_SHADE,
        color.b * LABEL_SHADE,
    );
    button(touch_wide(
        text(label.clone()).size(TEXT_BODY).color(ink),
        10.0,
    ))
    .name(label)
    .choice(active)
    .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
    .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
    .on_press_maybe(on_press)
}

/// One choice of a segmented control, squared so segments visually join.
pub fn segment_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    button(touch_wide(text(label.clone()).size(TEXT_BODY), 10.0))
        .name(label)
        .choice(active)
        .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}
