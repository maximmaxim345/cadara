//! The tool gallery: every toolbar group with every tool, as tiles.

use crate::button::{button, Button, Look};
use crate::icon::{icon, inline_icon, Icon};
use crate::theme::{
    armed_style, button_style, ACCENT, DIMMED_INK, DISABLED_INK, RADIUS_MD, TEXT_CAPTION,
    TEXT_TINY, TOOL_ICON,
};
use crate::toolbar::{Fit, Tool, ToolGroup, ToolHelp};
use iced::widget::{column, container, stack, text};
use iced::{Alignment, Element, Length};

/// Narrowest width of a tile.
pub const TILE_WIDTH: f32 = 104.0;
/// Height of every tile, room for the glyph, one line of label and two lines of note.
const TILE_HEIGHT: f32 = 78.0;
/// Height of the label and note lines, which a label without a note wraps into.
const LINES_HEIGHT: f32 = 43.0;
/// Size of the dot on a tool the selection fills.
const DOT: f32 = 7.0;

/// One line of `line`, centered when it fits and else cut off at the tile's right edge.
fn clipped<'a, Message: 'a>(line: text::Text<'a>) -> Element<'a, Message> {
    container(line.wrapping(text::Wrapping::None))
        .center_x(Length::Fill)
        .clip(true)
        .into()
}

/// `note` centered on up to two lines, the second one ending in an ellipsis where it doesn't fit.
fn two_lines<'a, Message: 'a>(note: String) -> Element<'a, Message> {
    let line = |line: Element<'a, Message>| container(line).center_x(Length::Fill);
    iced::widget::responsive(move |room| {
        let (first, rest) = split_line(&note, TEXT_TINY, room.width);
        let small = |line: &str| text(line.to_owned()).size(TEXT_TINY).into();
        column![line(small(first))]
            .push((!rest.is_empty()).then(|| {
                line(if crate::text_width(rest, TEXT_TINY) > room.width {
                    crate::ellipsized(rest, TEXT_TINY, room.width)
                } else {
                    small(rest)
                })
            }))
            .into()
    })
    .height(Length::Shrink)
    .into()
}

/// `content` broken after a word for lines of `width` at `size`: whole where it fits, as evenly
/// as it goes where two lines hold it, else with the first line full.
fn split_line(content: &str, size: f32, width: f32) -> (&str, &str) {
    let wide = |line: &str| crate::text_width(line, size);
    if wide(content) <= width {
        return (content, "");
    }
    let breaks: Vec<_> = content
        .match_indices(' ')
        .map(|(at, _)| (&content[..at], &content[at + 1..]))
        .filter(|(first, _)| wide(first) <= width)
        .collect();
    let widest = |(first, rest): &(&str, &str)| wide(first).max(wide(rest));
    breaks
        .iter()
        .filter(|lines| widest(lines) <= width)
        .min_by(|a, b| widest(a).total_cmp(&widest(b)))
        .or_else(|| breaks.last())
        .copied()
        .unwrap_or((content, ""))
}

/// A tile with `glyph` above `label` and two lines kept for `note` under them, drawn as `look`. A label without a note wraps onto the note's lines.
fn tile<'a, Message: Clone + 'a>(
    glyph: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    note: Option<String>,
    look: Look,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let name = label.clone();
    let lines: Element<'a, Message> = match note {
        Some(note) => container(
            column![
                clipped(text(label).size(TEXT_CAPTION)),
                container(two_lines(note)).style(|_theme| container::Style {
                    text_color: Some(DIMMED_INK),
                    ..container::Style::default()
                }),
            ]
            .spacing(2),
        )
        .height(LINES_HEIGHT)
        .into(),
        None => container(
            text(label)
                .size(TEXT_CAPTION)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .height(LINES_HEIGHT)
        .clip(true)
        .into(),
    };
    let content = column![glyph, lines].align_x(Alignment::Center).spacing(2);
    button(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .clip(true),
    )
    .style(move |_theme, status| match look {
        Look::Armed => armed_style(RADIUS_MD),
        Look::Pressed | Look::Normal => button_style(status, look == Look::Pressed, 1.2, RADIUS_MD),
    })
    .padding([6, 6])
    .width(TILE_WIDTH)
    .height(TILE_HEIGHT)
    .name(name)
    .explains()
    .on_press_maybe(on_press)
}

/// Every group of `groups` captioned above a wrapping row of tiles of one size.
///
/// Tools that can't run are greyed with the start of their reason under
/// them and the whole reason on a press, the armed tool's tile draws armed
/// and a pressed one pressed, like their toolbar buttons, and a dot marks
/// the tools the selection fills.
///
/// A tool with variants shows a tile per variant instead, the armed or
/// pressed one being its checked variant.
#[must_use]
pub fn tool_gallery<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
) -> Element<'a, Message> {
    let list = |caption: String, tools: Vec<&Tool<Message>>| {
        let tiles = tools.into_iter().flat_map(|tool| {
            tiles_of(tool).into_iter().map(move |shown| {
                let look = Look::from_flags(shown.armed, shown.pressed);
                if shown.variant {
                    let glyph = inline_icon(shown.icon, TOOL_ICON);
                    let tile = tile(glyph, shown.label.to_owned(), None, look, shown.on_press);
                    return crate::finger_tap(match shown.help {
                        Some(help) => crate::help_tip::help_tip(
                            tile,
                            &crate::help_tip::HelpTip {
                                hint: None,
                                reason: None,
                                name: shown.label.to_owned(),
                                help,
                            },
                        ),
                        None => tile.into(),
                    });
                }
                let glyph = if shown.on_press.is_some() {
                    inline_icon(shown.icon, TOOL_ICON)
                } else {
                    icon(shown.icon, TOOL_ICON, DISABLED_INK)
                };
                let note = tool.tip.clone().filter(|_| shown.on_press.is_none());
                let runs = shown.on_press.is_some();
                let tile: Element<'a, Message> = tile(
                    glyph,
                    shown.label.to_owned(),
                    note.clone(),
                    look,
                    shown.on_press,
                )
                .into();
                let tile = match shown.help {
                    Some(help) => crate::help_tip::help_tip(
                        tile,
                        &crate::help_tip::HelpTip {
                            hint: note.clone(),
                            reason: tool.tip.clone(),
                            name: tool.named().to_owned(),
                            help,
                        },
                    ),
                    None => match &note {
                        Some(note) => crate::tooltip(tile, note.clone()),
                        None => tile,
                    },
                };
                let tile = crate::finger_tap(match note {
                    Some(note) => crate::press_tip::press_tip(tile, note),
                    None => tile,
                });
                if tool.fit == Fit::Complete && runs {
                    let dot = container(iced::widget::space())
                        .width(DOT)
                        .height(DOT)
                        .style(|_theme| container::Style {
                            background: Some(ACCENT.into()),
                            border: iced::Border::default().rounded(DOT / 2.0),
                            ..container::Style::default()
                        });
                    stack![tile, container(dot).align_right(Length::Fill).padding(6)].into()
                } else {
                    tile
                }
            })
        });
        column![
            text(caption).size(TEXT_CAPTION),
            crate::tile_grid::tile_grid(tiles.collect(), TILE_WIDTH, 6.0),
        ]
        .spacing(4)
    };
    let lists = groups.iter().flat_map(|group| {
        let all: Vec<_> = (0..group.tools.len()).collect();
        let sections = group.by_section(&all).into_iter();
        sections.map(|(heading, tools)| {
            let caption = heading.map_or_else(|| group.caption.clone(), String::from);
            list(
                caption,
                tools.iter().map(|&tool| &group.tools[tool]).collect(),
            )
            .into()
        })
    });
    column(lists).spacing(12).width(Length::Fill).into()
}

/// The button at the end of the toolbar opening the tool gallery.
pub fn all_tools_button<'a, Message: Clone + 'a>(
    open: bool,
    on_press: Message,
) -> Element<'a, Message> {
    crate::toolbar::toolbar_group(crate::hit_area(
        crate::button::tool_button(
            inline_icon(Icon::Tools, TOOL_ICON),
            crate::button::tool_label(crate::words::controls_all_tools()).into(),
            crate::button::Look::from_flags(false, open),
            Some(on_press),
        )
        .name(crate::words::controls_all_tools()),
    ))
    .into()
}

/// The toolbar button opening the tool search, with `tip` as its tooltip.
pub fn search_tools_button<'a, Message: Clone + 'a>(
    tip: impl iced::widget::text::IntoFragment<'a>,
    on_press: Message,
) -> Element<'a, Message> {
    crate::toolbar::toolbar_group(crate::hit_area(crate::tooltip(
        crate::button::tool_button(
            inline_icon(Icon::Search, TOOL_ICON),
            crate::button::tool_label(crate::words::controls_search()).into(),
            crate::button::Look::from_flags(false, false),
            Some(on_press),
        )
        .name(crate::words::controls_search()),
        tip,
    )))
    .into()
}

/// One tile [`tool_gallery`] shows for a tool.
pub struct Tile<'t, Message> {
    icon: Icon,
    pub label: &'t str,
    armed: bool,
    pressed: bool,
    on_press: Option<Message>,
    /// The key that runs the tile.
    key: Option<&'static str>,
    /// Stands for a variant of the tool, not the tool itself.
    variant: bool,
    pub help: Option<ToolHelp>,
}

/// The tiles of `tool`: one per variant, the armed or pressed one being its checked variant, else one for the tool.
pub fn tiles_of<Message: Clone>(tool: &Tool<Message>) -> Vec<Tile<'_, Message>> {
    if tool.variants.is_empty() {
        return vec![Tile {
            icon: tool.icon,
            label: &tool.label,
            armed: tool.active,
            pressed: tool.pressed,
            on_press: tool.on_press.clone(),
            key: tool.key,
            variant: false,
            help: tool.help,
        }];
    }
    tool.variants
        .iter()
        .map(|variant| {
            let checked = variant.checked == Some(true);
            let armed = tool.active && checked;
            Tile {
                icon: variant.icon.unwrap_or(tool.icon),
                label: &variant.label,
                armed,
                pressed: tool.pressed && checked,
                on_press: if armed {
                    tool.on_press.clone()
                } else {
                    variant.on_press.clone()
                },
                key: tool.key.filter(|_| checked),
                variant: true,
                help: variant.help,
            }
        })
        .collect()
}

/// A tile of the gallery as [`find_tools`] finds it.
#[derive(Debug, Clone)]
pub struct FoundTool<Message> {
    pub icon: Icon,
    pub label: String,
    /// Caption of the tool's group.
    pub group: String,
    /// Why the tool can't run, `None` while it can.
    pub reason: Option<String>,
    /// The key that runs the tool, `None` while it can't run.
    pub key: Option<&'static str>,
    /// Disabled when `None`.
    pub on_press: Option<Message>,
    /// Whether the text names the tool: a word of its name starts with it, or a search name does
    /// and the text reaches its last word. `text` names nothing whose search name is `text size`.
    pub named: bool,
}

/// The tiles [`tool_gallery`] shows for `groups` and the tools' search entries whose name holds `query`, ignoring case.
///
/// Names starting with `query` come first, then names with a later word
/// starting with it, then the search names it names ([`FoundTool::named`]),
/// then the others doing the same, then names and last search names holding
/// it inside a word, each in gallery order. An empty `query` finds nothing.
#[must_use]
pub fn find_tools<Message: Clone>(
    groups: &[ToolGroup<Message>],
    query: &str,
) -> Vec<FoundTool<Message>> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = groups
        .iter()
        .flat_map(|group| {
            group.tools.iter().flat_map(move |tool| {
                let tiles = tiles_of(tool).into_iter().map(move |shown| {
                    let found = FoundTool {
                        icon: shown.icon,
                        label: shown.label.to_owned(),
                        group: group.caption.clone(),
                        reason: tool.tip.clone().filter(|_| shown.on_press.is_none()),
                        key: shown.key.filter(|_| shown.on_press.is_some()),
                        on_press: shown.on_press,
                        named: false,
                    };
                    (found, [&[][..], tool.search_names])
                });
                let entries = tool.search_entries.iter().map(move |entry| {
                    let (on_press, tip) = if tool.on_press.is_some() {
                        (entry.on_press.clone(), &entry.tip)
                    } else {
                        (None, &tool.tip)
                    };
                    let found = FoundTool {
                        icon: entry.icon.unwrap_or(tool.icon),
                        label: entry.label.clone(),
                        group: group.caption.clone(),
                        reason: tip.clone().filter(|_| on_press.is_none()),
                        key: None,
                        on_press,
                        named: false,
                    };
                    (found, [entry.own_names, entry.names])
                });
                tiles.chain(entries)
            })
        })
        .filter_map(|(mut tool, others)| {
            let by_name = match_rank(&tool.label, &query).map(|rank| (rank == 2, false, 0, rank));
            let by_others = others.iter().copied().flatten().filter_map(|name| {
                let rank = match_rank(name, &query)?;
                Some((rank == 2, true, u8::from(!reaches_end(name, &query)), rank))
            });
            let rank = by_name.into_iter().chain(by_others).min()?;
            tool.named = !rank.0 && rank.2 == 0;
            Some((rank, tool))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, tool)| tool).collect()
}

/// Whether `name` starts with the lowercase `query`, which leaves out no whole word of it.
fn reaches_end(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    name.strip_prefix(query)
        .is_some_and(|rest| !rest.contains(char::is_whitespace))
}

/// 0 when `label` starts with the lowercase `query`, 1 when a later word does, 2 when only the inside of a word holds it.
fn match_rank(label: &str, query: &str) -> Option<u8> {
    let label = label.to_lowercase();
    label
        .char_indices()
        .filter(|(at, _)| label[*at..].starts_with(query))
        .map(|(at, _)| match label[..at].chars().next_back() {
            None => 0,
            Some(before) if !before.is_alphanumeric() => 1,
            Some(_) => 2,
        })
        .min()
}
