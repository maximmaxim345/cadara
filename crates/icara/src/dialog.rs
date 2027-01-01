//! Step and tool dialogs, which float beside the panels or lie as a sheet along a window edge.

use crate::button::button;
use crate::floating::{bottom_sheet_style, drawer_style};
use crate::icon::{inline_icon, Icon};
use crate::panel::{
    accept_bar, action_bar, footed_panel_edge_to_edge, footer_button, hairline, heading,
    CONTENT_BOTTOM, CONTENT_INSET, CONTENT_TOP, FOOTER_CORNER,
};
use crate::theme::{
    panel_translucent_style, DANGER, DIMMED_INK, OUTLINE, PANEL_OUTLINE, SEPARATOR, TEXT_BODY,
    TEXT_SMALL, WARNING_INK,
};
use crate::words;
use iced::widget::{column, container, mouse_area, row, text};
use iced::{Element, Length};

/// The scrolling inputs of an open dialog or sheet.
pub const DIALOG_INPUTS: iced::widget::Id = iced::widget::Id::new("dialog-inputs");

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
    limit_title: bool,
    /// Inputs over the body, which stay in view in a sheet.
    pinned: Option<Element<'a, Message>>,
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
    /// The body is a list that scrolls where the window has no room for all of it.
    list: bool,
    /// A bottom sheet shows the list down to its first [`crate::short_end`] until it is opened.
    opens_short: bool,
}

impl<'a, Message: 'a> Dialog<'a, Message> {
    pub fn new(title: impl text::IntoFragment<'a>, body: impl Into<Element<'a, Message>>) -> Self {
        Self {
            title: title.into_fragment(),
            limit_title: false,
            pinned: None,
            body: body.into(),
            footer: None,
            hint: None,
            chip: None,
            hold: None,
            list: false,
            opens_short: false,
        }
    }

    /// Limits a heading that repeats names in the body to two lines.
    #[must_use]
    pub const fn limit_title(mut self) -> Self {
        self.limit_title = true;
        self
    }

    /// The body is a list of items in place of inputs, which scrolls where the window has no room
    /// for all of it under what is pinned, and a collapsed sheet keeps what is pinned in view.
    #[must_use]
    pub const fn list(mut self) -> Self {
        self.list = true;
        self
    }

    /// A bottom sheet opens the list down to the end of what its body marks with
    /// [`crate::short_end`], so what the list is about stays in view behind it.
    #[must_use]
    pub const fn opens_short(mut self) -> Self {
        self.opens_short = true;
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

    /// Shows `pinned` over the body, where a sheet keeps it in view while the body scrolls.
    #[must_use]
    pub fn pinned(mut self, pinned: impl Into<Element<'a, Message>>) -> Self {
        self.pinned = Some(pinned.into());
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

    /// The dialog's Cancel and Accept, shaped to the corners of where it shows. Enter accepts it.
    #[must_use]
    pub fn actions(
        mut self,
        cancel: (&'a str, Option<Message>),
        accept: (&'a str, Option<Message>),
    ) -> Self {
        self.footer = Some(Footer::Actions(cancel, accept));
        self
    }

    /// The dialog's only action, such as Close, across the whole of the bar [`Dialog::actions`]
    /// has. Enter does not press it.
    #[must_use]
    pub fn action(mut self, action: (&'a str, Option<Message>)) -> Self {
        self.footer = Some(Footer::Action(action));
        self
    }

    #[must_use]
    pub fn hint(mut self, hint: Option<impl Into<Element<'a, Message>>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }

    /// Whether Enter accepts the dialog.
    const fn accepts(&self) -> bool {
        matches!(self.footer, Some(Footer::Actions(..)))
    }

    /// The same dialog sending `f` of its messages.
    pub fn map<B: 'a>(self, f: impl Fn(Message) -> B + Clone + 'a) -> Dialog<'a, B> {
        Dialog {
            title: self.title,
            limit_title: self.limit_title,
            pinned: self.pinned.map(|pinned| pinned.map(f.clone())),
            body: self.body.map(f.clone()),
            footer: self.footer.map(|footer| match footer {
                Footer::Actions((secondary, on_secondary), (primary, on_primary)) => {
                    Footer::Actions(
                        (secondary, on_secondary.map(f.clone())),
                        (primary, on_primary.map(f.clone())),
                    )
                }
                Footer::Action((label, on_press)) => {
                    Footer::Action((label, on_press.map(f.clone())))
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
            list: self.list,
            opens_short: self.opens_short,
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
        let accepts = self.accepts();
        let name = text(self.title)
            .size(TEXT_BODY)
            .font(crate::fonts::SANS_SEMIBOLD);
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
            crate::scrollable(
                container(under_pinned(self.pinned, self.body))
                    .padding([10, 12])
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .spacing(0.0),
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
        (button, Some(dialog_area(popover, accepts)))
    }

    /// What a list keeps in view over it, taken out of what shows with the inputs.
    const fn take_above(&mut self) -> Option<Element<'a, Message>> {
        if self.list {
            self.pinned.take()
        } else {
            None
        }
    }

    /// The dialog as a floating panel `width` wide, its inputs scrolling in a short window.
    pub fn floating(mut self, width: f32) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let accepts = self.accepts();
        let above = self.take_above();
        let hint = self
            .hint
            .map(|hint| container(hint).padding(iced::Padding::ZERO.top(8)));
        let hint = match self.hold {
            Some(key) => crate::held_height::held_height(column![].push(hint), key),
            None => column![].push(hint).into(),
        };
        let inset = iced::Padding::ZERO.horizontal(CONTENT_INSET);
        let above = above.map(|above| {
            column![
                container(above).padding(inset.top(CONTENT_TOP).bottom(8)),
                hairline(SEPARATOR),
            ]
            .into()
        });
        let inputs = usize::from(above.is_some());
        // The inputs give up height first, so the hint and the footer stay in a short window.
        let content = crate::share_column(
            above
                .into_iter()
                .chain([
                    crate::scrollable(
                        container(under_pinned(self.pinned, self.body))
                            .padding(inset.top(CONTENT_TOP))
                            .width(Length::Fill),
                    )
                    .id(DIALOG_INPUTS)
                    .spacing(0.0)
                    .into(),
                    container(hint).padding(inset.bottom(CONTENT_BOTTOM)).into(),
                ])
                .collect(),
            inputs,
            0.0,
            f32::INFINITY,
            0.0,
        );
        let footer = self
            .footer
            .map(|footer| footer.render(FOOTER_CORNER, FOOTER_CORNER));
        dialog_area(
            footed_panel_edge_to_edge(
                dialog_heading(self.title, self.limit_title),
                content,
                column![].push(footer),
            )
            .style(panel_translucent_style)
            .width(width),
            accepts,
        )
    }

    /// The dialog across the bottom of the window, sending `on_measure` of its inputs' whole
    /// height and of their height down to the first number field, else the first input. A list
    /// has no short height unless it [`Dialog::opens_short`]: its toggle collapses it and opens
    /// it whole.
    pub fn bottom_sheet(
        mut self,
        key: u64,
        height: SheetHeight<Message>,
        on_measure: impl Fn(f32, f32) -> Message + 'a,
        on_drag: impl Fn(f32) -> Message + 'a,
        on_release: impl Fn(f32) -> Message + 'a,
    ) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let accepts = self.accepts();
        // A list that opens whole can scroll its explanation with the rows in a
        // short window. A short review keeps its state buttons over the measured part.
        let above = if height.collapsed || self.opens_short {
            self.take_above().map(sheet_pinned)
        } else {
            None
        };
        let short = self.opens_short && height.more && !height.full;
        let whole = height.full || self.list && !short;
        let (label, chevron) = if whole && !height.collapsed {
            (words::controls_sheet_fewer(), Icon::ChevronDown)
        } else if self.list {
            (words::controls_sheet_all_items(), Icon::ChevronUp)
        } else if height.collapsed {
            (words::controls_sheet_inputs(), Icon::ChevronUp)
        } else {
            (words::controls_sheet_all_inputs(), Icon::ChevronUp)
        };
        let toggle = sheet_button(label, chevron, height.on_toggle.clone());
        let toggles = height.more || height.collapsed || self.list;
        let title: Element<'a, Message> = if toggles {
            mouse_area(titled(self.title, self.limit_title))
                .on_press(height.on_toggle)
                .into()
        } else {
            titled(self.title, self.limit_title).into()
        };
        // Measure the toggle first so a long title wraps in the space it leaves.
        let head = row![container(title).width(Length::Fill)]
            .push(toggles.then(|| crate::hit_area(toggle)))
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .padding([0, 12]);
        if height.collapsed && height.inputs <= 0.0 {
            return dialog_area(
                container(
                    column![crate::drag_bar::drag_bar(on_drag, on_release), head]
                        .push(above)
                        .push(self.hint.map(sheet_hint))
                        .push(self.footer.map(|f| f.in_sheet(0.0)))
                        .spacing(4),
                )
                .style(bottom_sheet_style)
                .width(Length::Fill),
                accepts,
            );
        }
        let body = container(self.body).padding([8, 12]).width(Length::Fill);
        // A list or what scrolls under pinned inputs is long, so the sheet opens as tall as it gets.
        let body = crate::first_input::body(
            if (self.list && !self.opens_short) || self.pinned.is_some() {
                crate::first_input::short_end(body)
            } else {
                body.into()
            },
        );
        let inputs = sheet_inputs(self.pinned, body);
        let inputs = container(crate::first_input::measure(inputs, key, 4.0, on_measure))
            .max_height(height.inputs);
        dialog_area(
            container(
                column![crate::drag_bar::drag_bar(on_drag, on_release), head]
                    .push(above.map(|above| container(above).padding(iced::Padding::ZERO.top(4))))
                    .push(hairline(OUTLINE))
                    .push(inputs)
                    .push(self.hint.map(sheet_hint))
                    .push(self.footer.map(|f| f.in_sheet(0.0))),
            )
            .style(bottom_sheet_style)
            .width(Length::Fill),
            accepts,
        )
    }

    /// The dialog across the bottom of the window, its inputs taking `height` and scrolling past
    /// it.
    pub fn full_sheet(self, height: f32) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let accepts = self.accepts();
        dialog_area(
            container(
                column![
                    titled(self.title, self.limit_title).padding([10, 12]),
                    hairline(OUTLINE),
                ]
                .push(self.pinned.map(pinned_row))
                .push(
                    container(sheet_scroll(
                        container(self.body).padding([8, 12]).width(Length::Fill),
                    ))
                    .height(height),
                )
                .push(self.hint.map(sheet_hint))
                .push(self.footer.map(|f| f.in_sheet(0.0))),
            )
            .style(bottom_sheet_style)
            .width(Length::Fill),
            accepts,
        )
    }

    /// The dialog down the left side of the window, `width` wide, its inputs scrolling, or only
    /// its title row and footer at the top while `collapsed`, `on_toggle` switching between them.
    pub fn side_sheet(
        mut self,
        width: f32,
        collapsed: bool,
        on_toggle: Message,
    ) -> Element<'a, Message>
    where
        Message: Clone,
    {
        let accepts = self.accepts();
        let above = self.take_above().map(sheet_pinned);
        let (label, chevron) = if collapsed {
            let label = if self.list {
                words::controls_sheet_all_items()
            } else {
                words::controls_sheet_inputs()
            };
            (label, Icon::ChevronDown)
        } else {
            (words::controls_sheet_hide(), Icon::ChevronUp)
        };
        let head = row![
            titled(self.title, self.limit_title).width(Length::Fill),
            crate::hit_area(sheet_button(label, chevron, on_toggle)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .padding([8, 12]);
        if collapsed {
            return dialog_area(
                container(
                    column![head]
                        .push(above)
                        .push(self.hint.map(sheet_hint))
                        .push(self.footer.map(|f| f.in_sheet(FOOTER_CORNER))),
                )
                .style(drawer_style)
                .width(width),
                accepts,
            );
        }
        dialog_area(
            container(
                column![head]
                    .push(above)
                    .push(hairline(OUTLINE))
                    .push(
                        sheet_inputs(
                            self.pinned,
                            container(self.body).padding([8, 12]).width(Length::Fill),
                        )
                        .height(Length::Fill),
                    )
                    .push(self.hint.map(sheet_hint))
                    .push(self.footer.map(|f| f.in_sheet(FOOTER_CORNER))),
            )
            .style(drawer_style)
            .width(width)
            .height(Length::Fill),
            accepts,
        )
    }
}

/// The part of a sheet's inputs that scrolls, one per window.
pub const SHEET_INPUTS: &str = "icara-sheet-inputs";

fn sheet_scroll<'a, Message: 'a>(
    body: impl Into<Element<'a, Message>>,
) -> crate::Scrollable<'a, Message> {
    // The scrollbar lies beside the inputs, which keep their margin to it.
    crate::scrollable(body)
        .id(SHEET_INPUTS)
        .width(Length::Fill)
        .spacing(0.0)
}

/// A sheet keeps its pinned rows in view as long as a field fits below them.
fn sheet_inputs<'a, Message: 'a>(
    pinned: Option<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
) -> crate::Scrollable<'a, Message> {
    let list = sheet_scroll(body);
    match pinned {
        Some(rows) => crate::scrollable::with_pinned(pinned_row(rows).into(), list),
        None => list,
    }
}

/// The inputs a sheet keeps in view, over those it scrolls.
fn pinned_row<Message>(pinned: Element<'_, Message>) -> container::Container<'_, Message> {
    container(pinned)
        .padding(iced::Padding::from([8, 12]).bottom(0))
        .width(Length::Fill)
}

/// `body` under the inputs over it, where they scroll or show together.
fn under_pinned<'a, Message: 'a>(
    pinned: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    match pinned {
        Some(pinned) => column![pinned, body].spacing(8).into(),
        None => body,
    }
}

/// `dialog` over the whole page, as an area Tab never leaves.
#[must_use]
pub fn modal<'a, Message: 'a>(dialog: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    crate::focus::area(dialog, crate::focus::Area::Modal, 0)
}

/// What a dialog shows across its bottom.
enum Footer<'a, Message> {
    Actions((&'a str, Option<Message>), (&'a str, Option<Message>)),
    Action((&'a str, Option<Message>)),
    Custom(Element<'a, Message>),
}

impl<'a, Message: Clone + 'a> Footer<'a, Message> {
    /// The footer with its bottom corners rounded by `left` and `right`.
    fn render(self, left: f32, right: f32) -> Element<'a, Message> {
        match self {
            Self::Actions(cancel, accept) => accept_bar(cancel, accept, left, right),
            Self::Action(action) => action_bar(action, left, right),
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

/// `dialog` as an area Tab stays in, where Enter accepts it if its footer has an Accept.
fn dialog_area<'a, Message: 'a>(
    dialog: impl Into<Element<'a, Message>>,
    accepts: bool,
) -> Element<'a, Message> {
    if accepts {
        crate::focus::accepting(dialog, 0)
    } else {
        crate::focus::area(dialog, crate::focus::Area::Dialog, 0)
    }
}

/// The title of a sheet, which no ring lies around: a control on the page may be called the same.
fn titled<'a, Message: 'a>(
    title: text::Fragment<'a>,
    limited: bool,
) -> container::Container<'a, Message> {
    container(dialog_heading(title, limited)).id(crate::NO_CONTROL)
}

fn dialog_heading<'a, Message: 'a>(
    title: text::Fragment<'a>,
    limited: bool,
) -> Element<'a, Message> {
    if limited {
        crate::ellipsized::heading(title.into_owned())
    } else {
        heading(title).into()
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
    // The label tells what the next press does.
    .name(words::controls_sheet_show_inputs())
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
        .name(label)
        .takes_enter(true)
        .padding([0.0, 12.0 + POPOVER_INSET])
        .height(discard_height() - 1.0),
    ]
    .into()
}
