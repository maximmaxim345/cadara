//! Hover tips.

use crate::icon::{icon, Icon};
use crate::theme::{panel_style, toolbar_group_style, ACCENT, AUTOMATIC_INK, INK, TEXT_SMALL};
use iced::widget::{container, row, text};
use iced::Element;

/// Shows `tip` in a small panel below `content` while it is hovered or held by a finger, or has the
/// keyboard's ring in the page beside every dialog.
pub fn tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let tip = tip.into_fragment();
    let hovered = crate::touch_tip::touch_tip(
        TipOf(tip.to_string()),
        hover_tip(
            content,
            tip.clone(),
            iced::widget::tooltip::Position::Bottom,
        ),
    );
    crate::press_tip::ring_tip(hovered, tip)
}

/// A [`tooltip`] right of `content`, for a dialog row whose tip would cover the controls below it or the panels left of the dialog.
///
/// Where the window has no room there, as in a bottom sheet, it opens above `content`, or below it at the top of the window.
pub fn side_tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let tip = tip.into_fragment();
    let hovered = crate::touch_tip::touch_tip_beside(
        TipOf(tip.to_string()),
        hover_tip(content, tip.clone(), iced::widget::tooltip::Position::Right),
        TIP_GAP,
    );
    crate::press_tip::ring_tip(hovered, tip)
}

/// What a tooltip reports to a widget operation's `custom`: the text of its tip, with the
/// bounds of what it is a tip of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipOf(pub String);

/// The whole `name` right of `content`, which shows it cut, or over `content` where the window has no room there.
pub(crate) fn name_tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    name: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let name = name.into_fragment();
    let hovered = crate::touch_tip::touch_tip(
        TipOf(name.to_string()),
        hover_tip(
            content,
            name.clone(),
            iced::widget::tooltip::Position::Right,
        ),
    );
    crate::press_tip::ring_tip(hovered, name)
}

/// A [`side_tooltip`] for a row of a side panel, right of the whole panel so it covers no other row.
pub fn row_tooltip<'a, Message: 'a>(
    row: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let tip = tip.into_fragment();
    let hovered = crate::touch_tip::touch_tip_beside(
        TipOf(tip.to_string()),
        hover_tip(row, tip.clone(), iced::widget::tooltip::Position::Right).gap(PANEL_GAP),
        PANEL_GAP,
    );
    crate::press_tip::ring_tip(hovered, tip)
}

/// Space between a tip and what it is about.
pub(crate) const TIP_GAP: f32 = 4.0;

/// Space between a row of a side panel and its tip, past the 12 px a [`crate::collapsible_panel`] leaves beside its rows.
const PANEL_GAP: f32 = 12.0 + TIP_GAP;

fn hover_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
    position: iced::widget::tooltip::Position,
) -> iced::widget::Tooltip<'a, Message> {
    iced::widget::tooltip(
        content,
        container(text(tip).size(TEXT_SMALL))
            .style(panel_style)
            .padding([4, 8]),
        position,
    )
    .gap(TIP_GAP)
}

/// Small outlined label that follows the cursor, naming what is under it.
pub fn tip<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(label).size(TEXT_SMALL))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// The size a [`tip`] reading `label` takes.
#[must_use]
pub fn tip_size(label: &str) -> iced::Size {
    let line = text::LineHeight::default().to_absolute(TEXT_SMALL.into());
    iced::Size::new(crate::text_width(label, TEXT_SMALL) + 12.0, line.0 + 4.0)
}

/// A [`tip`] showing `icons` in a row, such as the constraints a click adds, the muted ones in `AUTOMATIC_INK` like automatic glyphs.
pub fn icon_tip<'a, Message: 'a>(
    icons: impl IntoIterator<Item = (Icon, bool)>,
) -> container::Container<'a, Message> {
    container::Container::new(
        row(icons
            .into_iter()
            .map(|(i, muted)| icon(i, TIP_ICON, if muted { AUTOMATIC_INK } else { INK })))
        .spacing(4),
    )
    .style(toolbar_group_style)
    .padding([2, 6])
}

/// An [`icon_tip`] of one icon in [`ACCENT`].
pub fn accent_icon_tip<'a, Message: 'a>(glyph: Icon) -> container::Container<'a, Message> {
    container::Container::new(icon(glyph, TIP_ICON, ACCENT))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// Side of the icons of an [`icon_tip`].
const TIP_ICON: f32 = 16.0;
