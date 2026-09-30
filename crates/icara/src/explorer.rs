//! File explorer building blocks: tree rows, thumbnails, empty states.

use crate::icon::{icon, Icon};
use crate::theme::{
    ACTIVE_FILL, DISABLED_INK, DISABLED_OUTLINE, HOVER_FILL, INK, INVERSE_INK, OUTLINE, RADIUS_LG,
    RADIUS_SM, TEXT_LARGE, TEXT_ROW, TEXT_SMALL,
};
use iced::widget::{button, column, container, image, mouse_area, row, space, text};
use iced::{Background, Border, Element, Length, Shadow};

/// Indent per tree level of a [`file_row`].
const INDENT: f32 = 22.0;

/// A fixed-size document preview, or an outline cube while there is none.
#[must_use]
pub fn thumbnail<'a, Message: 'a>(
    handle: Option<&image::Handle>,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = handle.map_or_else(
        || icon(Icon::Cube, height * 0.8, DISABLED_OUTLINE),
        |handle| {
            image(handle.clone())
                .width(width)
                .height(height)
                .content_fit(iced::ContentFit::Contain)
                .into()
        },
    );
    container(content)
        .width(width)
        .height(height)
        .center_x(width)
        .center_y(height)
        .into()
}

/// What a [`file_row`] shows before its name.
pub enum RowLead<'a, Message> {
    /// A folder with its disclosure chevron.
    Folder { expanded: bool, on_toggle: Message },
    /// A document preview.
    Document(Element<'a, Message>),
}

/// One row of an explorer tree.
pub struct FileRow<'a, Message> {
    pub depth: usize,
    pub lead: RowLead<'a, Message>,
    /// The name, or an inline editor while renaming.
    pub name: Element<'a, Message>,
    /// Trailing detail, like an item count or edit time.
    pub meta: String,
    pub selected: bool,
    /// Highlights the row as the target of a drop or menu.
    pub highlighted: bool,
    pub on_press: Message,
    pub on_double_click: Message,
    pub on_right_press: Message,
}

/// An explorer tree row with a hairline below, 36 px for folders and 44 px for documents.
pub fn file_row<Message: Clone + 'static>(row_data: FileRow<'_, Message>) -> Element<'_, Message> {
    let FileRow {
        depth,
        lead,
        name,
        meta,
        selected,
        highlighted,
        on_press,
        on_double_click,
        on_right_press,
    } = row_data;
    let (lead, height): (Element<'_, Message>, f32) = match lead {
        RowLead::Folder {
            expanded,
            on_toggle,
        } => (
            row![
                button(
                    text(if expanded { "\u{2304}" } else { "\u{203a}" })
                        .size(TEXT_LARGE)
                        .color(INK)
                )
                .style(|_theme, _status| button::Style::default())
                .padding([0, 4])
                .width(22)
                .on_press(on_toggle),
                icon(Icon::Folder, 22.0, INK),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into(),
            36.0,
        ),
        RowLead::Document(preview) => (
            row![space().width(22), preview]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into(),
            44.0,
        ),
    };
    #[allow(clippy::cast_precision_loss, reason = "tree depths are small")]
    let indent = INDENT * depth as f32;
    let content = row![
        space().width(indent),
        lead,
        name,
        space().width(Length::Fill),
        text(meta).size(TEXT_SMALL).color(DISABLED_INK),
    ]
    .spacing(12)
    .padding([0, 8])
    .height(height)
    .align_y(iced::Alignment::Center);
    let fill = if selected {
        Some(ACTIVE_FILL)
    } else if highlighted {
        Some(HOVER_FILL)
    } else {
        None
    };
    let body = container(content)
        .width(Length::Fill)
        .style(move |_theme| container::Style {
            background: fill.map(Background::Color),
            border: Border {
                radius: RADIUS_SM.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    mouse_area(column![body, crate::panel::hairline(HOVER_FILL)])
        .on_press(on_press)
        .on_double_click(on_double_click)
        .on_right_press(on_right_press)
        .into()
}

/// Centered empty-page message with one primary action.
pub fn empty_state<'a, Message: Clone + 'a>(
    message: impl text::IntoFragment<'a>,
    action: impl text::IntoFragment<'a>,
    on_press: Message,
) -> Element<'a, Message> {
    let primary = button(text(action).size(TEXT_ROW))
        .style(|_theme, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered | button::Status::Pressed => INK,
                _ => OUTLINE,
            })),
            text_color: INVERSE_INK,
            border: Border {
                radius: RADIUS_LG.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding([6, 16])
        .on_press(on_press);
    container(
        column![text(message).size(TEXT_LARGE).color(DISABLED_INK), primary]
            .spacing(14)
            .align_x(iced::Alignment::Center),
    )
    .width(Length::Fill)
    .padding([60, 0])
    .center_x(Length::Fill)
    .into()
}

/// Centered message over a row of pill actions, for an empty view.
pub fn empty_prompt<'a, Message: Clone + 'a>(
    message: impl text::IntoFragment<'a>,
    actions: impl IntoIterator<Item = (&'a str, Message)>,
) -> Element<'a, Message> {
    let pills = actions
        .into_iter()
        .map(|(label, on_press)| crate::button::pill_button(label, Some(on_press)).into());
    column![
        text(message).size(TEXT_LARGE).color(DISABLED_INK),
        row(pills).spacing(8)
    ]
    .spacing(14)
    .align_x(iced::Alignment::Center)
    .into()
}
