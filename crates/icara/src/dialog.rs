//! Step and tool dialogs, which float beside the panels or lie as a sheet along a window edge.

use crate::button::button;
use crate::floating::{bottom_sheet_style, drawer_style};
use crate::icon::{inline_icon, Icon};
use crate::panel::{footed_panel, footer_bar, footer_button, hairline, heading, FOOTER_CORNER};
use crate::theme::{
    panel_translucent_style, DANGER, DIMMED_INK, OUTLINE, PANEL_OUTLINE, TEXT_BODY, TEXT_SMALL,
    WARNING_INK,
};
use iced::widget::{column, container, mouse_area, row, scrollable, space, text};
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

/// How a dialog names itself where it shows as a chip.
pub struct DialogChip<'a, Message> {
    pub icon: Icon,
    /// What the dialog works on, like `on XY`, after its title.
    pub detail: Option<String>,
    /// The status block holds an error or a warning.
    pub warning: bool,
    /// A line under the closed chip, like the prompt of a pick.
    pub note: Option<Element<'a, Message>>,
    /// Label of the button closing the popover, which discards the dialog.
    pub discard: &'a str,
    pub on_discard: Message,
}

/// A number that changes whenever `key` changes, for telling one dialog from another.
pub fn key_of(key: &impl std::hash::Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    std::hash::Hasher::finish(&hasher)
}

/// A dialog's title, inputs and footer, laid out by whoever places it.
pub struct Dialog<'a, Message> {
    pub title: text::Fragment<'a>,
    /// The status block and the inputs.
    pub body: Element<'a, Message>,
    /// Cancel and Accept, which stay in view in a sheet.
    footer: Option<Footer<'a, Message>>,
    /// A line above the footer, such as why Accept is off, which stays in view in a sheet.
    pub hint: Option<Element<'a, Message>>,
    /// The dialog can show as a chip, with its body, hint and discard button in a popover.
    pub chip: Option<DialogChip<'a, Message>>,
    /// Floating, the hint and footer keep the lowest place they had while this stays the same.
    pub hold: Option<u64>,
    /// Stays in view under the title, also of a collapsed sheet.
    pinned: Option<Element<'a, Message>>,
    /// The body is a list that scrolls where the window has no room for all of it.
    list: bool,
}

impl<'a, Message: 'a> Dialog<'a, Message> {
    pub fn new(title: impl text::IntoFragment<'a>, body: impl Into<Element<'a, Message>>) -> Self {
        Self {
            title: title.into_fragment(),
            body: body.into(),
            footer: None,
            hint: None,
            chip: None,
            hold: None,
            pinned: None,
            list: false,
        }
    }

    /// Keeps `pinned` in view under the title, also of a collapsed sheet.
    #[must_use]
    pub fn pinned(mut self, pinned: impl Into<Element<'a, Message>>) -> Self {
        self.pinned = Some(pinned.into());
        self
    }

    /// The body is a list of items in place of inputs, which scrolls where the window has no room
    /// for all of it.
    #[must_use]
    pub const fn list(mut self) -> Self {
        self.list = true;
        self
    }

    pub const fn is_list(&self) -> bool {
        self.list
    }

    /// Keeps the footer where it was lowest while `key` stays the same, so a line leaving the hint moves no button.
    #[must_use]
    pub fn hold(mut self, key: &impl std::hash::Hash) -> Self {
        self.hold = Some(key_of(key));
        self
    }

    #[must_use]
    pub fn chip(mut self, chip: DialogChip<'a, Message>) -> Self {
        self.chip = Some(chip);
        self
    }

    #[must_use]
    pub fn footer(mut self, footer: impl Into<Element<'a, Message>>) -> Self {
        self.footer = Some(Footer::Custom(footer.into()));
        self
    }

    /// A [`crate::dialog_footer`] of `secondary` and `primary` as the footer, shaped to the corners of where the dialog shows.
    #[must_use]
    pub fn actions(
        mut self,
        secondary: (&'a str, Option<Message>),
        primary: (&'a str, Option<Message>),
    ) -> Self {
        self.footer = Some(Footer::Actions(secondary, primary));
        self
    }

    #[must_use]
    pub fn hint(mut self, hint: Option<impl Into<Element<'a, Message>>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }

    /// The same dialog sending `f` of its messages.
    pub fn map<B: 'a>(self, f: impl Fn(Message) -> B + Clone + 'a) -> Dialog<'a, B> {
        Dialog {
            title: self.title,
            body: self.body.map(f.clone()),
            footer: self.footer.map(|footer| match footer {
                Footer::Actions((secondary, on_secondary), (primary, on_primary)) => {
                    Footer::Actions(
                        (secondary, on_secondary.map(f.clone())),
                        (primary, on_primary.map(f.clone())),
                    )
                }
                Footer::Custom(footer) => Footer::Custom(footer.map(f.clone())),
            }),
            hint: self.hint.map(|hint| hint.map(f.clone())),
            chip: self.chip.map(|chip| DialogChip {
                icon: chip.icon,
                detail: chip.detail,
                warning: chip.warning,
                note: chip.note.map(|note| note.map(f.clone())),
                discard: chip.discard,
                on_discard: f(chip.on_discard),
            }),
            hold: self.hold,
            pinned: self.pinned.map(|pinned| pinned.map(f.clone())),
            list: self.list,
        }
    }

    /// The dialog as `chip`, and under it its popover `width` wide and at most `max_height` tall while `open`, else its note.
    pub fn chipped(
        self,
        chip: DialogChip<'a, Message>,
        open: bool,
        on_toggle: impl Fn(bool) -> Message,
        width: f32,
        max_height: f32,
    ) -> (Element<'a, Message>, Option<Element<'a, Message>>)
    where
        Message: Clone,
    {
        let name = text(self.title).size(TEXT_BODY).font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..iced::Font::DEFAULT
        });
        let label = row![inline_icon(chip.icon, 18.0), name]
            .push(
                chip.detail
                    .map(|detail| text(detail).size(TEXT_BODY).color(DIMMED_INK)),
            )
            .push(
                chip.warning
                    .then(|| crate::icon(Icon::Warning, 16.0, WARNING_INK)),
            )
            .push(inline_icon(
                if open {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                },
                12.0,
            ))
            .spacing(6)
            .align_y(iced::Alignment::Center);
        let button = crate::floating::floating_button(label, open, Some(on_toggle(!open))).into();
        if !open {
            return (button, chip.note);
        }
        let body = container(
            scrollable(container(self.body).padding([10, 12]).width(Length::Fill))
                .width(Length::Fill),
        )
        .padding(iced::Padding::new(POPOVER_INSET).bottom(0))
        .into();
        let hint = self.hint.map(|hint| {
            container(sheet_hint(hint))
                .padding([0.0, POPOVER_INSET])
                .into()
        });
        let footer = discard_footer(chip.discard, chip.on_discard);
        // The body gives up height first, so the hint and the discard button stay whole.
        let popover = container(crate::share_column(
            std::iter::once(body)
                .chain(hint)
                .chain(std::iter::once(footer))
                .collect(),
            0,
            0.0,
            discard_height(),
            0.0,
        ))
        .style(crate::floating::popover_style)
        .padding(PANEL_OUTLINE)
        .width(width)
        .max_height(max_height);
        (button, Some(popover.into()))
    }

    /// The dialog as a floating panel `width` wide.
    pub fn floating(self, width: f32) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let hint = self
            .hint
            .map(|hint| container(hint).padding(iced::Padding::ZERO.top(8)));
        let hint: Option<Element<'a, Message>> = match self.hold {
            Some(key) => Some(crate::held_height::held_height(column![].push(hint), key)),
            None => hint.map(Into::into),
        };
        let pinned = self.pinned.map(|pinned| {
            container(pinned)
                .padding(iced::Padding::ZERO.bottom(8))
                .into()
        });
        let column: Element<'a, Message> = if self.list {
            let above = usize::from(pinned.is_some());
            let list = scrollable(self.body).width(Length::Fill).spacing(4);
            // The list gives up height first, so what lies around it stays whole.
            crate::share_column(
                pinned
                    .into_iter()
                    .chain([list.into()])
                    .chain(hint)
                    .collect(),
                above,
                0.0,
                f32::INFINITY,
                0.0,
            )
            .into()
        } else {
            column![].push(pinned).push(self.body).push(hint).into()
        };
        let footer = self
            .footer
            .map(|footer| footer.render(FOOTER_CORNER, FOOTER_CORNER));
        footed_panel(self.title, column, column![].push(footer))
            .style(panel_translucent_style)
            .width(width)
            .into()
    }

    /// The dialog across the bottom of the window, sending `on_measure` of its inputs' whole
    /// height and of their height down to the first number field, else the first input. A list
    /// has no short height: its toggle collapses it and opens it whole.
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
        let (label, chevron) = if (height.full || self.list) && !height.collapsed {
            ("Fewer", Icon::ChevronDown)
        } else if self.list {
            ("All items", Icon::ChevronUp)
        } else if height.collapsed {
            ("Inputs", Icon::ChevronUp)
        } else {
            ("All inputs", Icon::ChevronUp)
        };
        let toggle = sheet_button(label, chevron, height.on_toggle.clone());
        let toggles = height.more || height.collapsed || self.list;
        let title: Element<'a, Message> = if toggles {
            mouse_area(heading(self.title))
                .on_press(height.on_toggle)
                .into()
        } else {
            heading(self.title).into()
        };
        let head = row![title, space().width(Length::Fill)]
            .push(toggles.then(|| crate::hit_area(toggle)))
            .align_y(iced::Alignment::Center)
            .padding([0, 12]);
        let pinned = self.pinned.map(sheet_pinned);
        if height.collapsed && height.inputs <= 0.0 {
            return container(
                column![crate::drag_bar::drag_bar(on_drag, on_release), head]
                    .push(pinned)
                    .push(self.hint.map(sheet_hint))
                    .push(self.footer.map(|f| f.in_sheet(0.0)))
                    .spacing(4),
            )
            .style(bottom_sheet_style)
            .width(Length::Fill)
            .into();
        }
        let list = self.list;
        let body = crate::first_input::measure(
            container(self.body).padding([8, 12]).width(Length::Fill),
            4.0,
            move |full, short| on_measure(full, if list { full } else { short }),
        );
        let inputs = container(scrollable(body).width(Length::Fill)).max_height(height.inputs);
        container(
            column![crate::drag_bar::drag_bar(on_drag, on_release), head]
                .push(pinned.map(|pinned| container(pinned).padding(iced::Padding::ZERO.top(4))))
                .push(hairline(OUTLINE))
                .push(inputs)
                .push(self.hint.map(sheet_hint))
                .push(self.footer.map(|f| f.in_sheet(0.0))),
        )
        .style(bottom_sheet_style)
        .width(Length::Fill)
        .into()
    }

    /// The dialog across the bottom of the window, its inputs taking `height` and scrolling past it.
    pub fn full_sheet(self, height: f32) -> Element<'a, Message>
    where
        Message: Clone,
    {
        container(
            column![
                container(heading(self.title)).padding([10, 12]),
                hairline(OUTLINE),
            ]
            .push(
                self.pinned.map(|pinned| {
                    container(pinned).padding(iced::Padding::from([8, 12]).bottom(0))
                }),
            )
            .push(
                container(
                    scrollable(container(self.body).padding([8, 12]).width(Length::Fill))
                        .width(Length::Fill),
                )
                .height(height),
            )
            .push(self.hint.map(sheet_hint))
            .push(self.footer.map(|f| f.in_sheet(0.0))),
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
            let label = if self.list { "All items" } else { "Inputs" };
            (label, Icon::ChevronDown)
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
        let pinned = self.pinned.map(sheet_pinned);
        if collapsed {
            return container(
                column![head]
                    .push(pinned)
                    .push(self.hint.map(sheet_hint))
                    .push(self.footer.map(|f| f.in_sheet(FOOTER_CORNER))),
            )
            .style(drawer_style)
            .width(width)
            .into();
        }
        container(
            column![head]
                .push(pinned)
                .push(hairline(OUTLINE))
                .push(
                    scrollable(container(self.body).padding([8, 12]).width(Length::Fill))
                        .height(Length::Fill),
                )
                .push(self.hint.map(sheet_hint))
                .push(self.footer.map(|f| f.in_sheet(FOOTER_CORNER))),
        )
        .style(drawer_style)
        .width(width)
        .height(Length::Fill)
        .into()
    }
}

/// What a dialog shows across its bottom.
enum Footer<'a, Message> {
    Actions((&'a str, Option<Message>), (&'a str, Option<Message>)),
    Custom(Element<'a, Message>),
}

impl<'a, Message: Clone + 'a> Footer<'a, Message> {
    /// The footer with its bottom corners rounded by `left` and `right`.
    fn render(self, left: f32, right: f32) -> Element<'a, Message> {
        match self {
            Self::Actions(secondary, primary) => footer_bar(secondary, primary, left, right),
            Self::Custom(footer) => footer,
        }
    }

    /// The footer inside a sheet's outline, square on the window edge and rounded by `right`.
    fn in_sheet(self, right: f32) -> Element<'a, Message> {
        container(self.render(0.0, right))
            .padding(iced::Padding::new(PANEL_OUTLINE).top(0))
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

/// Space between a chip popover's outline and its inputs.
const POPOVER_INSET: f32 = 4.0 - PANEL_OUTLINE;

/// Height of a chip's discard button and the hairline over it.
fn discard_height() -> f32 {
    crate::density::height(crate::density::line(TEXT_BODY) + 16.0) + 1.0
}

/// `pinned` under a sheet's title row, inset like its inputs.
fn sheet_pinned<'a, Message: 'a>(pinned: Element<'a, Message>) -> Element<'a, Message> {
    container(pinned)
        .padding(iced::Padding::from([0, 12]).bottom(8))
        .into()
}

/// `hint` inset like a sheet's inputs.
fn sheet_hint<'a, Message: 'a>(hint: Element<'a, Message>) -> Element<'a, Message> {
    container(hint).padding([4, 12]).into()
}

/// A button lettered in [`DANGER`] across a chip popover's bottom that discards its dialog.
fn discard_footer<'a, Message: Clone + 'a>(
    label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    column![
        hairline(OUTLINE),
        footer_button(
            container(
                row![
                    crate::icon(Icon::Close, 14.0, DANGER),
                    text(label).size(TEXT_BODY).color(DANGER),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            )
            .center_y(Length::Fill),
            Some(on_press),
            iced::border::Radius::new(0).bottom(FOOTER_CORNER),
        )
        .padding([0.0, 12.0 + POPOVER_INSET])
        .height(discard_height() - 1.0),
    ]
    .into()
}
