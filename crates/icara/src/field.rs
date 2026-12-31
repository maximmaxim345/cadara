//! Labelled input rows of dialogs.

use crate::focus::{stop, Role};
use crate::inline_text::{cut_to, MAX_INPUT};
use crate::names_button::{GAP as UNIT_GAP, TEXT_FRAME};
use crate::note_line::BoxWidth;
use crate::theme::{
    DANGER, DIMMED_INK, DISABLED_INK, DISABLED_OUTLINE, INK, OUTLINE, PANEL, RADIUS_SM, RADIUS_XS,
    TEXT_CAPTION, TEXT_SMALL,
};
use iced::widget::text::IntoFragment as _;
use iced::widget::{column, container, row, text, text_input};
use iced::{Background, Border, Element, Length};
use std::borrow::Cow;

/// The widest note a field's line keeps room for beside its box.
const NOTE_ROOM: &str = "= -0000.00 mm";

/// Width of a field's box, which fits a number and its unit.
const BOX_WIDTH: f32 = 110.0;
/// The widest a box gets for a text that doesn't fit, so it stays a field in a wide sheet.
const GROWN_WIDTH: f32 = 2.0 * BOX_WIDTH;
/// Padding of the box left of the number and right of its unit.
const BOX_INSET: f32 = 6.0;

/// Whether a field keeps the line under its box for a note while none shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteLine {
    None,
    Kept,
    Loose,
}

/// A labelled numeric field with its unit inside the box, built with [`value_field`].
pub struct ValueField<'a, Message> {
    label: &'a str,
    value: Cow<'a, str>,
    unit: &'a str,
    on_input: Option<Box<dyn Fn(String) -> Message + 'a>>,
    on_press: Option<Message>,
    on_submit: Option<Message>,
    on_focus: Option<Message>,
    on_blur: Option<Message>,
    on_escape: Option<Message>,
    error: Option<Cow<'a, str>>,
    invalid: bool,
    note: Option<Cow<'a, str>>,
    note_line: NoteLine,
    caption: Option<Cow<'a, str>>,
    id: Option<iced::widget::Id>,
    ready: bool,
    wide: bool,
    names: Option<(bool, crate::names_button::OnNames<'a, Message>)>,
}

/// A field for `value` in `unit` with its label on the left, disabled without `on_input`.
#[must_use]
pub fn value_field<'a, Message>(
    label: &'a str,
    value: impl Into<Cow<'a, str>>,
    unit: &'a str,
) -> ValueField<'a, Message> {
    ValueField {
        label,
        value: value.into(),
        unit,
        on_input: None,
        on_press: None,
        on_submit: None,
        on_focus: None,
        on_blur: None,
        on_escape: None,
        error: None,
        invalid: false,
        note: None,
        note_line: NoteLine::None,
        caption: None,
        id: None,
        ready: false,
        wide: false,
        names: None,
    }
}

impl<'a, Message> ValueField<'a, Message> {
    #[must_use]
    pub fn on_input(mut self, on_input: impl Fn(String) -> Message + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    /// Sends `message` when its box is pressed while the field is disabled.
    #[must_use]
    pub fn on_disabled_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    #[must_use]
    pub fn on_submit(mut self, message: Message) -> Self {
        self.on_submit = Some(message);
        self
    }

    #[must_use]
    pub fn on_focus(mut self, message: Message) -> Self {
        self.on_focus = Some(message);
        self
    }

    #[must_use]
    pub fn on_blur(mut self, message: Message) -> Self {
        self.on_blur = Some(message);
        self
    }

    /// Sends `message` on Esc while the field is focused, before it lets go of the focus.
    #[must_use]
    pub fn on_escape(mut self, message: Message) -> Self {
        self.on_escape = Some(message);
        self
    }

    /// Outlines the field in [`ACCENT`](crate::theme::ACCENT) to show that typing goes into it.
    #[must_use]
    pub const fn ready(mut self, ready: bool) -> Self {
        self.ready = ready;
        self
    }

    /// Widens the box to the chip of a [`selection_field`](crate::selection_field()), for a name.
    #[must_use]
    pub const fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// Shows an `fx` at the end of the box while it is typed into, whose click lists the names the
    /// field takes. It sends `on_names` of the text before the caret, and of `None` once the
    /// list is `open`. The field stays focused, and [`type_in_place`](crate::type_in_place) puts
    /// a picked name at its caret.
    ///
    /// Touch density shows none, as a button for a finger leaves the number no room in the box.
    #[must_use]
    pub fn names(mut self, open: bool, on_names: impl Fn(Option<String>) -> Message + 'a) -> Self {
        self.names = Some((open, Box::new(on_names)));
        self
    }

    /// Names the text input, so focus and selection operations can target it.
    #[must_use]
    pub fn id(mut self, id: iced::widget::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Outlines the field in [`DANGER`] with `hint` below it.
    #[must_use]
    pub fn error(mut self, hint: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.error = hint.map(Into::into);
        self
    }

    /// Outlines the field in [`DANGER`] while `invalid`, for a dialog that names the problem elsewhere.
    #[must_use]
    pub const fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Shows `note` in muted ink left of the box where it fits, else under it on a line kept while empty, unless an error shows.
    #[must_use]
    pub fn note(mut self, note: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.note = note.map(Into::into);
        if self.note_line == NoteLine::None {
            self.note_line = NoteLine::Kept;
        }
        self
    }

    /// Shows `caption` in muted ink on a line of its own under the field, inside the field's
    /// mark as a number, so a short bottom sheet shows it with the field.
    #[must_use]
    pub fn caption(mut self, caption: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.caption = caption.map(Into::into);
        self
    }

    /// Keeps the line under the box for a note while none shows, on by default.
    #[must_use]
    pub const fn keep_note_line(mut self, keep: bool) -> Self {
        self.note_line = if keep {
            NoteLine::Kept
        } else {
            NoteLine::Loose
        };
        self
    }
}

/// The border and fill around a number field's box.
fn box_style(enabled: bool, invalid: bool, ready: bool) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border {
            color: if invalid {
                DANGER
            } else if ready {
                crate::theme::ACCENT
            } else if enabled {
                OUTLINE
            } else {
                DISABLED_OUTLINE
            },
            width: if invalid || ready { 1.5 } else { 1.0 },
            radius: RADIUS_SM.into(),
        },
        ..container::Style::default()
    }
}

/// Whether a box [`BOX_WIDTH`] wide shows all of `value` beside `unit`.
fn fits_box(value: &str, unit: &str) -> bool {
    let unit = crate::text_width(unit, TEXT_SMALL) + UNIT_GAP;
    let value = crate::text_width(&crate::one_line(value), TEXT_SMALL) + TEXT_FRAME;
    value + unit <= 2.0f32.mul_add(-BOX_INSET, BOX_WIDTH)
}

impl<'a, Message: Clone + 'a> From<ValueField<'a, Message>> for Element<'a, Message> {
    fn from(field: ValueField<'a, Message>) -> Self {
        let enabled = field.on_input.is_some();
        let grown = enabled && !field.wide && !fits_box(&field.value, field.unit);
        let mut input = crate::one_line::line_input("", &field.value)
            .size(TEXT_SMALL)
            .padding([
                crate::density::padding(2.0, crate::density::line(TEXT_SMALL) + 2.0),
                4.0,
            ])
            .width(Length::Fill)
            .style(move |_theme, _status| number_style(enabled));
        if let Some(on_input) = field.on_input {
            input = input.on_input(cut_to(MAX_INPUT, &field.value, on_input));
        }
        if let Some(id) = field.id {
            input = input.id(id);
        }
        if let Some(message) = field.on_submit {
            input = input.on_submit(message);
        }
        let invalid = field.error.is_some() || field.invalid;
        let ready = field.ready && !invalid;
        let input = crate::system_keyboard(
            crate::select_on_focus(input, field.on_focus, field.on_blur, field.on_escape),
            &field.value,
        );
        let names = field.names.filter(|_| !crate::density::touch());
        let secondary = if enabled { DIMMED_INK } else { DISABLED_INK };
        let line = match names {
            Some((open, on_names)) => {
                crate::names_button::names_line(input, &field.value, field.unit, open, on_names)
            }
            None => row![input, text(field.unit).size(TEXT_SMALL).color(secondary)]
                .spacing(UNIT_GAP)
                .align_y(iced::Alignment::Center)
                .into(),
        };
        let boxed = container(line)
            .padding([1.0, BOX_INSET])
            .width(if field.wide || grown {
                Length::Fill
            } else {
                BOX_WIDTH.into()
            })
            .max_width(if grown { GROWN_WIDTH } else { f32::INFINITY })
            .style(move |_theme| box_style(enabled, invalid, ready));
        let boxed = pressable(boxed.into(), field.on_press.filter(|_| !enabled));
        let label_width = crate::text_width(field.label, TEXT_SMALL);
        let reserve = if field.note_line == NoteLine::Kept && field.error.is_none() {
            text::LineHeight::default()
                .to_absolute(TEXT_CAPTION.into())
                .0
        } else {
            0.0
        };
        let note_room = if field.note_line == NoteLine::None {
            0.0
        } else {
            crate::text_width(NOTE_ROOM, TEXT_CAPTION)
        };
        let note = field.note.filter(|_| field.error.is_none());
        let box_width = if field.wide {
            BoxWidth::AsChip
        } else if grown {
            BoxWidth::Grown {
                from: BOX_WIDTH,
                note: crate::text_width(note.as_deref().unwrap_or_default(), TEXT_CAPTION),
            }
        } else {
            BoxWidth::Natural
        };
        let line = crate::note_line::note_line(
            text(field.label)
                .size(TEXT_SMALL)
                .color(if enabled { INK } else { DISABLED_INK })
                .width(Length::Fill)
                .into(),
            text(note.unwrap_or_default())
                .size(TEXT_CAPTION)
                .color(DIMMED_INK)
                .into(),
            stop(boxed, field.label, Role::Number)
                .enabled(enabled)
                .into(),
            label_width,
            note_room,
            reserve,
            box_width,
        );
        // One shape with or without the hint, so the input keeps its focus.
        let below = field
            .error
            .map(|hint| text(hint).size(TEXT_CAPTION).color(DANGER));
        let caption = field
            .caption
            .map(|caption| text(caption).size(TEXT_SMALL).color(DIMMED_INK));
        crate::first_input::number(column![line].push(below).push(caption).spacing(2))
    }
}

/// The look of the number in its box, which draws the outline.
fn number_style(enabled: bool) -> text_input::Style {
    text_input::Style {
        background: Background::Color(iced::Color::TRANSPARENT),
        border: Border::default(),
        icon: INK,
        placeholder: DIMMED_INK,
        value: crate::theme::ink(enabled),
        selection: crate::theme::ACCENT,
    }
}

/// The box of a disabled field, sending `message` when pressed.
fn pressable<'a, Message: Clone + 'a>(
    boxed: Element<'a, Message>,
    message: Option<Message>,
) -> Element<'a, Message> {
    let Some(message) = message else {
        return boxed;
    };
    let over = iced::widget::Space::new()
        .width(Length::Fill)
        .height(Length::Fill);
    // Over the input, which takes every press on it.
    crate::hit_area(iced::widget::stack![
        boxed,
        crate::tap_area(over).on_press(message)
    ])
}

/// A field for one line of text as wide as its dialog, with its label above it. Esc sends `on_escape` before it lets go of the focus.
pub fn wide_text_field<'a, Message: Clone + 'a>(
    label: &'a str,
    id: impl Into<iced::widget::Id>,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
    on_escape: Message,
) -> Element<'a, Message> {
    let input = crate::inline_text(id, value, on_input, on_submit)
        .width(Length::Fill)
        .padding([
            crate::density::padding(4.0, crate::density::line(crate::theme::TEXT_ROW)),
            6.0,
        ]);
    let input = crate::system_keyboard(
        crate::select_on_focus(input, None, None, Some(on_escape)),
        value,
    );
    crate::first_input::input(crate::caption(label, input))
}

/// One-line instruction under a dialog title, in [`ACCENT_INK`](crate::theme::ACCENT_INK) while blinking.
pub fn prompt_line<'a>(prompt: impl text::IntoFragment<'a>, blink: bool) -> text::Text<'a> {
    text(prompt)
        .size(TEXT_SMALL)
        .color(if blink { crate::theme::ACCENT_INK } else { INK })
}

/// Side of a [`checkbox`] box.
const CHECKBOX_SIZE: f32 = 14.0;
/// Space between a [`checkbox`] and the ring around it.
const CHECKBOX_OUTSET: f32 = 4.0;

/// A paper-theme checkbox with its label on the right.
pub fn checkbox<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    checked: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    checkbox_maybe(label, checked, Some(on_toggle))
}

/// A [`checkbox`] that is greyed and takes no clicks without `on_toggle`.
pub fn checkbox_maybe<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    checked: bool,
    on_toggle: Option<impl Fn(bool) -> Message + 'a>,
) -> Element<'a, Message> {
    named_checkbox(label.into_fragment(), None, checked, on_toggle, None)
}

/// An unchecked [`checkbox`] of a number that stands beside it once checked. A digit pressed with
/// the ring on it goes to the page as one for the number field `id`.
pub fn number_checkbox<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    id: impl Into<iced::widget::Id>,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let id = Some(id.into());
    named_checkbox(label.into_fragment(), None, false, Some(on_toggle), id)
}

/// A [`checkbox`] without a label, beside the field of `name`.
pub fn bare_checkbox<'a, Message: 'a>(
    name: impl Into<Cow<'a, str>>,
    checked: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    named_checkbox(
        "".into_fragment(),
        Some(name.into()),
        checked,
        Some(on_toggle),
        None,
    )
}

fn named_checkbox<'a, Message: 'a>(
    label: text::Fragment<'a>,
    name: Option<Cow<'a, str>>,
    checked: bool,
    on_toggle: Option<impl Fn(bool) -> Message + 'a>,
    opens: Option<iced::widget::Id>,
) -> Element<'a, Message> {
    let name = name.unwrap_or_else(|| label.clone());
    let on_toggle = on_toggle.map(std::rc::Rc::new);
    let press = on_toggle
        .clone()
        .map(|on_toggle| move || on_toggle(!checked));
    let checkbox = iced::widget::checkbox(checked);
    // An empty label would still take the space before it, which the ring goes around.
    let checkbox = if label.is_empty() {
        checkbox
    } else {
        checkbox.label(label)
    }
    .on_toggle_maybe(on_toggle.map(|on_toggle| move |checked| on_toggle(checked)))
    .size(CHECKBOX_SIZE)
    .text_size(TEXT_SMALL)
    .style(|_theme, status| {
        use iced::widget::checkbox::Status;
        match status {
            Status::Active { is_checked } => checkbox_style(is_checked, false, false),
            Status::Hovered { is_checked } => checkbox_style(is_checked, true, false),
            Status::Disabled { is_checked } => checkbox_style(is_checked, false, true),
        }
    });
    crate::hit_area::touch_tall(crate::first_input::input(
        stop(crate::finger_tap(checkbox), name, Role::Check)
            .active(checked)
            .on_press_maybe(press)
            .opens_maybe(opens)
            .outset(CHECKBOX_OUTSET),
    ))
}

fn checkbox_style(checked: bool, hovered: bool, disabled: bool) -> iced::widget::checkbox::Style {
    let ink = if disabled { DISABLED_INK } else { INK };
    iced::widget::checkbox::Style {
        background: Background::Color(if checked && !disabled {
            crate::theme::ACTIVE_FILL
        } else if hovered {
            crate::theme::HOVER_FILL
        } else {
            PANEL
        }),
        icon_color: ink,
        border: Border {
            color: if disabled { DISABLED_OUTLINE } else { OUTLINE },
            width: 1.2,
            radius: RADIUS_XS.into(),
        },
        text_color: Some(ink),
    }
}
