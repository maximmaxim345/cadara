//! The floating bar naming the selection and the actions it suggests.

use crate::button::button;
use crate::icon::{icon, inline_icon, Icon};
use crate::theme::{
    button_style, panel_style, ACCENT, ACTIVE_FILL, DIMMED_INK, DISABLED_INK, DISABLED_OUTLINE,
    INK, OUTLINE, RADIUS_MD, TEXT_CAPTION, TEXT_SMALL, TOOL_ICON,
};
use iced::widget::canvas::{self, Frame, Geometry, LineDash, Path, Stroke};
use iced::widget::{column, container, row, text};
use iced::{mouse, Alignment, Element, Length, Point, Rectangle, Renderer, Size, Theme};

/// Height of one suggestion tile, room for a label on two lines.
const TILE_HEIGHT: f32 = 60.0;
/// Width of the selection's name before the tiles.
const LABEL_WIDTH: f32 = 96.0;
/// Space between the name and the tiles and between two tiles.
const SPACING: f32 = 6.0;
/// Space around the name and the tiles inside the bar.
const PADDING: f32 = 5.0;
/// Height of the label line above the tiles of a bar with its label on top.
const LABEL_LINE: f32 = 18.0;

/// The bar's slots and tile size, fixed per size class so it keeps its place and size whatever it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Tiles before `More`.
    pub slots: usize,
    pub tile: f32,
    /// The label is a line above the tiles instead of left of them.
    pub label_above: bool,
}

impl Shape {
    pub const WIDE: Self = Self {
        slots: 5,
        tile: 88.0,
        label_above: false,
    };
    /// Five slots narrow enough to fit beside the left column of a Medium window.
    pub const MEDIUM: Self = Self {
        slots: 5,
        tile: 70.0,
        label_above: false,
    };
    pub const COMPACT: Self = Self {
        slots: 3,
        tile: 88.0,
        label_above: false,
    };
    pub const PHONE: Self = Self {
        slots: 3,
        tile: 72.0,
        label_above: true,
    };

    /// Width of the tiles with `More`.
    #[allow(clippy::cast_precision_loss)]
    fn tiles_width(self) -> f32 {
        let tiles = (self.slots + 1) as f32;
        tiles.mul_add(self.tile + SPACING, -SPACING)
    }

    #[must_use]
    pub fn width(self) -> f32 {
        let label = if self.label_above {
            0.0
        } else {
            LABEL_WIDTH + SPACING
        };
        2.0f32.mul_add(PADDING, label + self.tiles_width())
    }

    #[must_use]
    pub fn height(self) -> f32 {
        let label = if self.label_above {
            LABEL_LINE + 4.0
        } else {
            0.0
        };
        2.0f32.mul_add(PADDING, TILE_HEIGHT + label)
    }
}

/// One action of a suggestion bar.
#[derive(Debug, Clone)]
pub struct Tile<Message> {
    pub icon: Icon,
    pub label: String,
    /// `None` greys the tile.
    pub message: Option<Message>,
    /// Why a greyed tile is greyed, shown as its tip.
    pub reason: Option<String>,
}

/// One pick of the armed tool, as a numbered chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickChip {
    /// What the pick is, or what it takes.
    pub label: String,
    pub state: PickState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickState {
    Picked,
    /// The pick the next click makes.
    Next,
    /// A pick after the next one.
    Later,
}

/// What the bar shows.
pub struct SuggestionBar<Message> {
    /// The name of the selection, or of the armed tool.
    pub label: String,
    /// Under the label: the armed tool's prompt or the state of what is shown.
    pub detail: Option<String>,
    /// The tiles, as many as there is room for.
    pub tiles: Vec<Tile<Message>>,
    /// Ends the armed tool, the first tile.
    pub done: Option<Message>,
    /// The armed tool's picks in pick order, in place of the tiles after `Done`.
    pub picks: Vec<PickChip>,
    /// Opens every tool, `None` where the tool strip does, which leaves its tile to the actions.
    pub more: Option<Message>,
    /// A drag runs: everything greyed and taking no presses.
    pub busy: bool,
}

/// One tile of the bar, greyed without `message` or while `busy`, with `reason` as the tip of a greyed tile.
fn tile<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: String,
    message: Option<Message>,
    reason: Option<String>,
    width: f32,
    busy: bool,
) -> Element<'a, Message> {
    let greyed = busy || message.is_none();
    let glyph = if greyed {
        icon(glyph, TOOL_ICON, DISABLED_INK)
    } else {
        inline_icon(glyph, TOOL_ICON)
    };
    let name = label.clone();
    let content = column![
        glyph,
        text(label)
            .size(TEXT_CAPTION)
            .color_maybe(greyed.then_some(DISABLED_INK))
            .align_x(iced::alignment::Horizontal::Center)
    ]
    .align_x(Alignment::Center)
    .spacing(2);
    let tile = button(container(content).center(Length::Fill))
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([4, 2])
        .width(width)
        .height(TILE_HEIGHT)
        .name(name)
        .explains()
        .on_press_maybe(message.filter(|_| !busy));
    match reason.filter(|_| greyed && !busy) {
        Some(reason) => crate::tooltip(tile, reason),
        None => tile.into(),
    }
}

/// `bar` laid out as `shape`.
pub fn suggestion_bar<'a, Message: Clone + 'a>(
    bar: SuggestionBar<Message>,
    shape: Shape,
) -> Element<'a, Message> {
    let busy = bar.busy;
    let width = shape.tile;
    let tile =
        move |glyph, label, message, reason| tile(glyph, label, message, reason, width, busy);
    let done = bar.done.map(|message| {
        tile(
            Icon::Check,
            crate::words::controls_done().to_owned(),
            Some(message),
            None,
        )
    });
    let more = bar.more.map(|message| {
        tile(
            Icon::Tools,
            crate::words::controls_more().to_owned(),
            Some(message),
            None,
        )
    });
    let used = usize::from(done.is_some()) + usize::from(more.is_some());
    let rest = (shape.slots + 1).saturating_sub(used);
    let middle: Vec<Element<'a, Message>> = if bar.picks.is_empty() {
        let empty = std::iter::repeat_with(|| empty_slot(width));
        bar.tiles
            .into_iter()
            .map(|t| tile(t.icon, t.label, t.message, t.reason))
            .chain(empty)
            .take(rest)
            .collect()
    } else {
        #[allow(clippy::cast_precision_loss)]
        let room = (rest as f32).mul_add(width + SPACING, -SPACING).max(0.0);
        let chips = row(bar
            .picks
            .into_iter()
            .enumerate()
            .map(|(i, pick)| chip(i + 1, pick, busy)))
        .spacing(4)
        .wrap()
        .vertical_spacing(4);
        vec![container(chips)
            .width(room)
            .height(TILE_HEIGHT)
            .align_y(Alignment::Center)
            .into()]
    };
    let tiles = row(done.into_iter().chain(middle).chain(more)).spacing(SPACING);
    let ink = if busy { DISABLED_INK } else { INK };
    let dim = if busy { DISABLED_INK } else { DIMMED_INK };
    let content: Element<'a, Message> = if shape.label_above {
        let line = match bar.detail {
            Some(detail) => format!("{}: {detail}", bar.label),
            None => bar.label,
        };
        column![
            container(text(line).size(TEXT_SMALL).color(dim))
                .id(crate::NO_CONTROL)
                .padding([0, 4])
                .height(LABEL_LINE)
                .clip(true),
            tiles
        ]
        .spacing(4)
        .into()
    } else {
        let label = column![text(bar.label)
            .size(TEXT_SMALL)
            .color(ink)
            .wrapping(text::Wrapping::WordOrGlyph)]
        .push(bar.detail.map(|detail| {
            text(detail)
                .size(TEXT_CAPTION)
                .color(dim)
                .wrapping(text::Wrapping::WordOrGlyph)
        }))
        .spacing(2);
        let label = container(label)
            .id(crate::NO_CONTROL)
            .padding([0, 6])
            .width(LABEL_WIDTH);
        row![label, tiles]
            .spacing(SPACING)
            .align_y(Alignment::Center)
            .into()
    };
    container(content)
        .id(crate::REPEATS)
        .style(panel_style)
        .padding(PADDING)
        .width(shape.width())
        .height(shape.height())
        .into()
}

/// The `number`th pick: ticked once picked, outlined in `ACCENT` when it is next.
fn chip<'a, Message: 'a>(number: usize, pick: PickChip, busy: bool) -> Element<'a, Message> {
    let state = pick.state;
    let ink = match state {
        PickState::Later if !busy => DIMMED_INK,
        PickState::Picked | PickState::Next if !busy => INK,
        _ => DISABLED_INK,
    };
    let badge: Element<'a, Message> = if state == PickState::Picked {
        icon(Icon::Check, TEXT_SMALL, ink)
    } else {
        text(number.to_string())
            .size(TEXT_CAPTION)
            .color(ink)
            .into()
    };
    container(
        row![badge, text(pick.label).size(TEXT_CAPTION).color(ink)]
            .spacing(4)
            .align_y(Alignment::Center),
    )
    .padding([3, 8])
    .style(move |_theme| container::Style {
        background: (state == PickState::Picked).then(|| ACTIVE_FILL.into()),
        border: iced::Border {
            color: match state {
                PickState::Next if !busy => ACCENT,
                PickState::Picked => OUTLINE,
                PickState::Next | PickState::Later => DISABLED_OUTLINE,
            },
            width: if state == PickState::Next { 2.0 } else { 1.0 },
            radius: 12.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// Where a tile can land, drawn as a dashed outline.
struct EmptySlot;

impl<Message> canvas::Program<Message> for EmptySlot {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let path = Path::rounded_rectangle(
            Point::new(0.5, 0.5),
            Size::new(bounds.width - 1.0, bounds.height - 1.0),
            RADIUS_MD.into(),
        );
        frame.stroke(
            &path,
            Stroke {
                line_dash: LineDash {
                    segments: &[4.0, 3.0],
                    offset: 0,
                },
                ..Stroke::default()
                    .with_color(DISABLED_OUTLINE)
                    .with_width(1.0)
            },
        );
        vec![frame.into_geometry()]
    }
}

fn empty_slot<'a, Message: 'a>(width: f32) -> Element<'a, Message> {
    canvas::Canvas::new(EmptySlot)
        .width(width)
        .height(TILE_HEIGHT)
        .into()
}
