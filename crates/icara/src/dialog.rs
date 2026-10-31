//! Step and tool dialogs, which float beside the panels or lie as a sheet along a window edge.

use crate::floating::{bottom_sheet_style, drawer_style};
use crate::icon::{inline_icon, Icon};
use crate::panel::{hairline, heading, panel};
use crate::theme::{panel_translucent_style, OUTLINE, TEXT_SMALL};
use iced::widget::{button, column, container, mouse_area, row, scrollable, space, text};
use iced::{Element, Length};

/// How a bottom sheet shows its inputs.
pub struct SheetHeight<Message> {
    /// Most height of the inputs between the title and the footer.
    pub inputs: f32,
    /// The sheet shows every input, its button offers fewer.
    pub full: bool,
    /// Some inputs lie below the short height.
    pub more: bool,
    /// The sheet shows only its title row and footer, unless its grab bar drags `inputs` open.
    pub collapsed: bool,
    /// Switches between the short and the full height, or opens a collapsed sheet short.
    pub on_toggle: Message,
}

/// A dialog's title, inputs and footer, laid out by whoever places it.
pub struct Dialog<'a, Message> {
    pub title: text::Fragment<'a>,
    /// The status block and the inputs.
    pub body: Element<'a, Message>,
    /// Cancel and Accept, which stay in view in a sheet.
    pub footer: Option<Element<'a, Message>>,
}

impl<'a, Message: 'a> Dialog<'a, Message> {
    pub fn new(title: impl text::IntoFragment<'a>, body: impl Into<Element<'a, Message>>) -> Self {
        Self {
            title: title.into_fragment(),
            body: body.into(),
            footer: None,
        }
    }

    #[must_use]
    pub fn footer(mut self, footer: impl Into<Element<'a, Message>>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    /// The same dialog sending `f` of its messages.
    pub fn map<B: 'a>(self, f: impl Fn(Message) -> B + Clone + 'a) -> Dialog<'a, B> {
        Dialog {
            title: self.title,
            body: self.body.map(f.clone()),
            footer: self.footer.map(|footer| footer.map(f)),
        }
    }

    /// The dialog as a floating panel `width` wide.
    pub fn floating(self, width: f32) -> Element<'a, Message> {
        panel(self.title, column![self.body].push(self.footer).spacing(8))
            .style(panel_translucent_style)
            .width(width)
            .into()
    }

    /// The dialog across the bottom of the window, sending `on_measure` of its inputs' whole
    /// height and of their height down to the first number field, else the first input.
    pub fn bottom_sheet(
        self,
        height: SheetHeight<Message>,
        on_measure: impl Fn(f32, f32) -> Message + 'a,
        on_drag: impl Fn(f32) -> Message + 'a,
        on_release: impl Fn(f32) -> Message + 'a,
    ) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let (label, chevron) = if height.collapsed {
            ("Inputs", Icon::ChevronUp)
        } else if height.full {
            ("Fewer", Icon::ChevronDown)
        } else {
            ("All inputs", Icon::ChevronUp)
        };
        let toggle = sheet_button(label, chevron, height.on_toggle.clone());
        let title: Element<'a, Message> = if height.more || height.collapsed {
            mouse_area(heading(self.title))
                .on_press(height.on_toggle)
                .into()
        } else {
            heading(self.title).into()
        };
        let head = row![title, space().width(Length::Fill)]
            .push((height.more || height.collapsed).then(|| crate::hit_area(toggle)))
            .align_y(iced::Alignment::Center)
            .padding([0, 12]);
        if height.collapsed && height.inputs <= 0.0 {
            return container(
                column![crate::drag_bar::drag_bar(on_drag, on_release), head]
                    .push(self.footer)
                    .spacing(4),
            )
            .style(bottom_sheet_style)
            .width(Length::Fill)
            .into();
        }
        let body = crate::first_input::measure(
            container(self.body).padding([8, 12]).width(Length::Fill),
            4.0,
            on_measure,
        );
        let inputs = container(scrollable(body).width(Length::Fill)).max_height(height.inputs);
        container(
            column![
                crate::drag_bar::drag_bar(on_drag, on_release),
                head,
                hairline(OUTLINE),
                inputs,
            ]
            .push(self.footer),
        )
        .style(bottom_sheet_style)
        .width(Length::Fill)
        .into()
    }

    /// The dialog across the bottom of the window at one height, its inputs scrolling past `max_height`.
    pub fn full_sheet(self, max_height: f32) -> Element<'a, Message> {
        container(
            column![
                container(heading(self.title)).padding([10, 12]),
                hairline(OUTLINE),
                container(
                    scrollable(container(self.body).padding([8, 12]).width(Length::Fill))
                        .width(Length::Fill),
                )
                .max_height(max_height),
            ]
            .push(self.footer),
        )
        .style(bottom_sheet_style)
        .width(Length::Fill)
        .into()
    }

    /// The dialog down the left side of the window, `width` wide, its inputs scrolling, or only
    /// its title row and footer at the top while `collapsed`, `on_toggle` switching between them.
    pub fn side_sheet(self, width: f32, collapsed: bool, on_toggle: Message) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let (label, chevron) = if collapsed {
            ("Inputs", Icon::ChevronDown)
        } else {
            ("Hide", Icon::ChevronUp)
        };
        let head = row![
            heading(self.title),
            space().width(Length::Fill),
            crate::hit_area(sheet_button(label, chevron, on_toggle)),
        ]
        .align_y(iced::Alignment::Center)
        .padding([8, 12]);
        if collapsed {
            return container(column![head].push(self.footer))
                .style(drawer_style)
                .width(width)
                .into();
        }
        container(
            column![
                head,
                hairline(OUTLINE),
                scrollable(container(self.body).padding([8, 12]).width(Length::Fill))
                    .height(Length::Fill),
            ]
            .push(self.footer),
        )
        .style(drawer_style)
        .width(width)
        .height(Length::Fill)
        .into()
    }
}

/// A small button of a sheet's title row, `label` beside `chevron`.
fn sheet_button<'a, Message: Clone + 'a>(
    label: &'a str,
    chevron: Icon,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![text(label).size(TEXT_SMALL), inline_icon(chevron, 10.0)]
            .spacing(4)
            .align_y(iced::Alignment::Center),
    )
    .style(|_theme, status| crate::theme::button_style(status, false, 1.2, crate::theme::RADIUS_MD))
    .padding([
        crate::density::padding(4.0, crate::density::line(TEXT_SMALL)),
        10.0,
    ])
    .on_press(on_press)
    .into()
}
