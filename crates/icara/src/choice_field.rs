//! Dialog input filled from a list of standard entries.

use crate::button::{button, Style};
use crate::theme::{
    button_style, ghost_button_style, panel_style, ACCENT, DIMMED_INK, HOVER_FILL, INK, OUTLINE,
    PANEL, RADIUS_MD, TEXT_BODY, TEXT_CAPTION, TEXT_SMALL,
};
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::{operate, Operation};
use iced::widget::{column, container, row, scrollable, space, text};
use iced::{Background, Border, Element, Length, Rectangle, Vector};

/// Rows of the open list that show at once, the last one cut to tell that it scrolls.
const SHOWN_ROWS: f32 = 7.5;

/// One entry of a [`choice_field`].
#[derive(Debug, Clone)]
pub struct Choice<Message> {
    pub label: String,
    /// Shown greyed at the end of the row, like the value the entry stands for.
    pub detail: String,
    pub on_pick: Message,
}

/// A group of a [`choice_field`]'s list, shown as a tab over it.
#[derive(Debug, Clone)]
pub struct ChoiceTab<Message> {
    pub label: &'static str,
    pub active: bool,
    pub on_pick: Message,
}

/// A labelled chip showing the chosen entry of a list that opens under it.
pub struct ChoiceField<'a, Message> {
    label: &'a str,
    choices: Vec<Choice<Message>>,
    tabs: Vec<ChoiceTab<Message>>,
    chosen: Option<usize>,
    shown: Option<String>,
    marked: Option<usize>,
    open: bool,
    on_toggle: Message,
    hint: Option<String>,
    list: iced::widget::Id,
}

/// A field showing the entry `chosen` of `choices`, none for one they don't hold, listing them in the scrollable `list` while
/// `open`. The chip and a press outside the open list send `on_toggle`.
#[must_use]
pub const fn choice_field<Message>(
    label: &str,
    choices: Vec<Choice<Message>>,
    chosen: Option<usize>,
    open: bool,
    on_toggle: Message,
    list: iced::widget::Id,
) -> ChoiceField<'_, Message> {
    ChoiceField {
        label,
        choices,
        tabs: Vec::new(),
        chosen,
        shown: None,
        marked: None,
        open,
        on_toggle,
        hint: None,
        list,
    }
}

/// Scrolls the open `list` of a [`choice_field`] to show its entry `index` near the middle of what
/// the window leaves of the list.
pub fn show_choice<Message: Send + 'static>(
    list: iced::widget::Id,
    index: usize,
) -> iced::Task<Message> {
    operate(ShowChoice { list, index }).discard()
}

struct ShowChoice {
    list: iced::widget::Id,
    index: usize,
}

impl Operation for ShowChoice {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    #[allow(clippy::cast_precision_loss)]
    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&self.list) {
            return;
        }
        let row = crate::density::height(crate::menu::ROW_HEIGHT);
        let middle = (self.index as f32 + 0.5) * row;
        let hidden = (content.height - bounds.height).max(0.0);
        let y = (middle - bounds.height / 2.0).clamp(0.0, hidden);
        state.scroll_to(AbsoluteOffset {
            x: None,
            y: Some(y),
        });
    }
}

impl<Message> ChoiceField<'_, Message> {
    /// Marks the entry `marked` of the open list instead of the chosen one, for picking with keys.
    #[must_use]
    pub const fn marked(mut self, marked: Option<usize>) -> Self {
        self.marked = marked;
        self
    }

    /// Shows `shown` in the chip instead of the chosen entry.
    #[must_use]
    pub fn shown(mut self, shown: Option<String>) -> Self {
        self.shown = shown;
        self
    }

    /// Shows `tabs` over the open list, whose entries are those of the active one.
    #[must_use]
    pub fn tabs(mut self, tabs: Vec<ChoiceTab<Message>>) -> Self {
        self.tabs = tabs;
        self
    }

    /// Shows `hint` in muted ink under the chip.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl<'a, Message: Clone + 'a> From<ChoiceField<'a, Message>> for Element<'a, Message> {
    fn from(field: ChoiceField<'a, Message>) -> Self {
        let ChoiceField {
            label,
            choices,
            tabs,
            chosen,
            shown,
            marked,
            open,
            on_toggle,
            hint,
            list,
        } = field;
        let shown = shown
            .or_else(|| Some(choices.get(chosen?)?.label.clone()))
            .unwrap_or_default();
        let chip = button(
            row![
                text(shown).size(TEXT_BODY).color(INK).width(Length::Fill),
                crate::icon(crate::Icon::ChevronDown, 12.0, INK),
            ]
            .align_y(iced::Alignment::Center),
        )
        .style(ghost_button_style)
        .padding([
            crate::density::padding(2.0, crate::density::line(TEXT_BODY) + 2.0),
            6.0,
        ])
        .width(Length::Fill)
        .on_press(on_toggle.clone());
        // The page moves the mark of the open list, so the ring leaves the keys to it.
        let chip = if open {
            chip.spoken(label)
        } else {
            chip.name(label)
        };
        let chip = container(chip)
            .style(move |_theme| container::Style {
                background: Some(Background::Color(PANEL)),
                border: Border {
                    color: if open { ACCENT } else { OUTLINE },
                    width: if open { 2.0 } else { 1.2 },
                    radius: RADIUS_MD.into(),
                },
                ..container::Style::default()
            })
            .padding(1)
            .width(crate::selection_field::CHIP_WIDTH);
        let chip = crate::drop_below(
            chip,
            open.then(|| rows(choices, tabs, marked.or(chosen), list)),
        );
        let line = row![text(label).size(TEXT_SMALL).width(Length::Fill), chip]
            .spacing(4)
            .align_y(iced::Alignment::Center);
        let hint = hint.map(|hint| text(hint).size(TEXT_CAPTION).color(DIMMED_INK));
        let field = crate::first_input::input(column![line].push(hint).spacing(2));
        if open {
            crate::press_outside(field, move |_| on_toggle.clone())
        } else {
            field
        }
    }
}

fn rows<'a, Message: Clone + 'a>(
    choices: Vec<Choice<Message>>,
    tabs: Vec<ChoiceTab<Message>>,
    marked: Option<usize>,
    list: iced::widget::Id,
) -> Element<'a, Message> {
    let height = crate::density::height(crate::menu::ROW_HEIGHT);
    let entries = choices.into_iter().enumerate().map(|(i, choice)| {
        let name = choice.label.clone();
        button(
            row![
                text(choice.label).size(TEXT_BODY).color(INK),
                space().width(Length::Fill),
                text(choice.detail).size(TEXT_SMALL).color(DIMMED_INK),
            ]
            .height(Length::Fill)
            .align_y(iced::Alignment::Center),
        )
        .style(move |theme, status| {
            let style = ghost_button_style(theme, status);
            Style {
                background: style
                    .background
                    .or_else(|| (Some(i) == marked).then_some(Background::Color(HOVER_FILL))),
                ..style
            }
        })
        .padding([0, 10])
        .width(Length::Fill)
        .height(height)
        .spoken(name)
        .on_press(choice.on_pick)
        .into()
    });
    let entries = crate::scrollable(crate::finger_tap(column(entries)))
        .id(list)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ));
    let entries = container(entries).max_height(SHOWN_ROWS * height);
    let tabs = (!tabs.is_empty()).then(|| {
        let tabs = tabs.into_iter().map(|tab| {
            button(
                text(tab.label)
                    .size(TEXT_SMALL)
                    .center()
                    .width(Length::Fill),
            )
            .style(move |_theme, status| button_style(status, tab.active, 1.2, 0.0))
            .padding([
                crate::density::padding(4.0, crate::density::line(TEXT_SMALL)),
                0.0,
            ])
            .width(Length::Fill)
            .on_press(tab.on_pick)
            .into()
        });
        container(row(tabs)).padding(4)
    });
    container(column![].push(tabs).push(entries).spacing(2))
        .style(panel_style)
        .padding(2)
        .into()
}
