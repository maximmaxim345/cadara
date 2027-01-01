//! The document tab: the viewport with the shell's header and title box and
//! the workspace's panels and dialogs floating above it.

use crate::layout::{Gallery, Page, SheetMessage, SizeClass, STRIP_GAP};
use crate::lessons::around::{AroundMessage, Hints, Room};
use crate::{App, Message};
use icara::floating::FLOATING_HEIGHT;
use icara::focus::Part;
use icara::shield;
use iced::widget::{column, container, row, space};
use iced::Length::Fill;
use workspace_kit::kinds::WorkspaceMessage;
use workspace_kit::view_frame::FLOAT_MARGIN;
use workspace_kit::view_frame::PANEL_TOP;
use workspace_kit::view_frame::SUGGESTION_BAR_GAP;

/// Inset of the panel button inside the title box, which the floating one keeps.
const TITLE_INSET: f32 = 4.0;
/// Share of the left column the first side panel keeps when the panels don't fit.
const SIDE_MAIN_SHARE: f32 = 0.4;
/// How many rows every open side panel shows at least when the panels don't fit.
const SIDE_ROWS_KEPT: u8 = 3;

/// Most width of the panel button and the document switcher at the bottom left.
pub const FLOATING_LEFT: f32 = 264.0;
/// Gap between a dialog's chip and its popover or note.
pub const CHIP_GAP: f32 = 6.0;

/// Gap between the suggestion bar and the row of floating buttons under it.
const FLOATING_GAP: f32 = 8.0;
/// The width that shows a notice of a sentence on one or two lines.
const NOTICE_ROOM: f32 = 440.0;

impl App {
    /// The document tab: the viewport under the shell's and the workspace's layers.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn document_page(&self) -> iced::Element<'_, Message> {
        use iced::widget::stack;

        let (Some(tab), Some((workspace, show))) = (self.tab(), self.shown_workspace()) else {
            return iced::widget::space().into();
        };
        let viewport_shader = self.row_drop_view(tab);
        let absent = self.view_absent();
        let panels = if absent {
            workspace::Panels::default()
        } else {
            workspace.panels(show)
        };
        // A new branch's name is asked in place of what the workspace shows, whose tools show in
        // place of a review.
        let asked = self.branch_name_dialog();
        let shown = panels.dialog.map(|dialog| dialog.map(Message::Workspace));
        let panel_dialog = asked.or(shown).or_else(|| self.review_dialog());
        let modal = panel_dialog.as_ref().is_some_and(|dialog| dialog.modal);
        let picks = panel_dialog.as_ref().is_some_and(|dialog| dialog.picks);
        let live = match (modal, picks) {
            (false, _) => Live::All,
            (true, false) => Live::History,
            (true, true) => Live::HistoryAndPanels,
        };
        let page = if modal {
            self.modal_page()
        } else {
            self.page()
        };
        let history = workspace.history(show);
        let title_entries = panels
            .title_menu
            .into_iter()
            .map(|item| item.map(&|m| Message::MenuPick(Box::new(Message::Workspace(m)))))
            .collect();
        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let empty = panels
            .empty_state
            .map(|empty| container(around(map(empty), AroundMessage::Start)).center(Fill));
        let start = empty.is_some();
        // A branch without this document has no annotations. Keep their slot so crossing
        // that row during a drag doesn't replace the timeline's canvas and lose the press.
        let annotations = stack(panels.annotations.into_iter().map(map))
            .width(Fill)
            .height(Fill);
        let below = [
            annotations.into(),
            self.absent_layer().unwrap_or_else(|| space().into()),
            self.in_safe_area(empty),
        ];
        // The covers of a dialog framing the scene beside it take the measured sizes.
        let measured = |element, resized: fn(iced::Size) -> Message| {
            iced::widget::sensor(element)
                .key(tab.data)
                .on_show(resized)
                .on_resize(resized)
        };
        let place = panel_dialog
            .as_ref()
            .map(|dialog| dialog_place(page, dialog));
        let sheet = match place {
            Some(workspace::DialogPlace::Side { width, .. }) => width,
            _ => 0.0,
        };
        // The prompt lies under the chip while its popover is closed.
        let chip = panel_dialog
            .as_ref()
            .and_then(|dialog| dialog.content.chip.as_ref());
        let prompt = !self.sheet.chip_open && chip.is_some_and(|chip| chip.note.is_some());
        let strip: Vec<icara::Tool<Message>> = panels
            .strip
            .into_iter()
            .filter(|_| page.class == SizeClass::Phone && panels.bar.is_some())
            .map(|tool| tool.map(Message::Workspace))
            .collect();
        let layout = if strip.is_empty() {
            page.layout()
        } else {
            page.layout().with_strip()
        };
        let layout = panels
            .controls
            .as_ref()
            .map_or(layout, |controls| layout.with_controls(controls.height));
        let notice_bottom = if panels.bar.is_some() || panels.controls.is_some() || page.timeline()
        {
            workspace_kit::view_frame::bar_above_buttons(&layout, sheet > 0.0)
        } else {
            SUGGESTION_BAR_GAP
        } + layout.bottom;
        let candidates = self.gallery_candidates(panels.bar.as_ref());
        let menu = self.menu_layer(title_entries);
        let (suggestions, bar) = self.suggestion_bar(
            page,
            sheet,
            panels.bar,
            panels.controls,
            strip,
            panel_dialog.is_some(),
        );
        let floating_lifted = modal && page.class == SizeClass::Phone;
        let side = panels
            .side
            .into_iter()
            .enumerate()
            .map(|(index, side)| side.each(|panel| self.page_part(Part::Panel(index), map(panel))))
            .collect();
        let (column_layer, drawer, lifted_drawer_buttons) =
            self.side_layers(page, tab.data, side, &history, floating_lifted, live);
        let sheet_shown = place.is_some_and(workspace::DialogPlace::is_sheet);
        // The open drawer would cover a notice, often the one its own rows asked for, so the
        // notice draws above it, unshielded so taps reach the rows under it.
        let above_drawer = drawer.is_some() && !sheet_shown;
        // Beside a dialog that takes picks the notice takes presses too.
        let notice = self
            .notice(panels.notice, !above_drawer, !modal || picks)
            .map(|notice| {
                if modal && sheet_shown {
                    icara::inert(notice)
                } else {
                    notice
                }
            });
        let file_error = self.shows_file_error();
        // A sheet of all tools fills the bottom of a small window, and a question its middle.
        let at_the_top = file_error && page.small() && (self.gallery.is_some() || panels.asks);
        let gallery = if file_error {
            self.gallery_reach(page)
        } else {
            0.0
        };
        // The notices center beside a side sheet, or like the suggestion bar. A floating dialog that
        // leaves them too little room in a narrow window counts as if it was not there.
        let notice_left = if page.small() {
            sheet
        } else {
            [panel_dialog.is_some(), false]
                .map(|dialog| workspace_kit::view_frame::free_area_left(&layout, dialog))
                .into_iter()
                .find(|left| page.window.width - left - gallery >= NOTICE_ROOM)
                .unwrap_or(0.0)
        };
        let taken = if at_the_top {
            0.0
        } else {
            notice_left + gallery
        };
        let notice = self
            .notice_and_file_error(notice, taken)
            .map(|notice| around(notice, AroundMessage::Notice));
        let room = Room::new(
            page,
            place,
            self.sheet_height(page, place),
            notice_bottom,
            Hints {
                prompt,
                notice: (notice.is_some() && !at_the_top).then_some(notice_left),
                start,
            },
            &self.around,
        );
        let guide = self
            .goal_layer(page, &room)
            .or_else(|| self.lesson_layer(page, &room));
        let (notice, sheet_notice) = if sheet_shown && !at_the_top {
            (None, notice)
        } else {
            (notice, None)
        };
        let place_notice = |notice| {
            if at_the_top {
                at_top(notice)
            } else {
                let free = container(at_bottom(notice, notice_bottom));
                free.padding(iced::Padding::ZERO.left(notice_left).right(gallery))
                    .into()
            }
        };
        // A failure shows over everything that would cover it or take the press on its button.
        let (notice, failure) = if file_error {
            (None, notice.map(place_notice))
        } else {
            (notice.map(place_notice), None)
        };
        let (notice, drawer_notice) = if above_drawer {
            (None, notice)
        } else {
            (notice, None)
        };
        let header =
            |history_only| measured(shield(self.header(history_only)), Message::HeaderResized);
        let shell: [Option<iced::Element<'_, Message>>; 4] = [
            (page.header() && !modal).then(|| header(false).into()),
            column_layer,
            suggestions,
            notice.map(|notice| self.page_part(Part::View, notice)),
        ];
        let mut middle = Some(bar_among_buttons(
            page,
            sheet,
            history.finish.is_some(),
            bar,
        ));
        let floating_shown = page.small() && !page.panels && !sheet_shown;
        // In History the floating buttons ride on the timeline's top edge.
        let timeline = if !page.timeline() || (page.small() && sheet_shown) {
            None
        } else {
            let buttons = (page.small() && !page.panels)
                .then(|| self.floating_column(page, &history, None, Live::All));
            self.timeline(page, buttons)
        };
        let collapsed_timeline = (page.timeline() && sheet_shown)
            .then(|| self.collapsed_timeline(page, sheet))
            .flatten()
            .map(|timeline| self.page_part(Part::View, timeline));
        let floating = (floating_shown && !floating_lifted && !page.timeline())
            .then(|| self.floating_buttons(page, &history, middle.take(), live));
        let lifted_floating = (floating_shown && floating_lifted)
            .then(|| self.floating_buttons(page, &history, middle.take(), live));
        let dialog = Some(panel_dialog.map_or_else(
            || {
                iced::widget::sensor(space())
                    .on_show(|_| Message::NoDialog)
                    .into()
            },
            |dialog| {
                self.dialog_layer(
                    page,
                    layout,
                    dialog,
                    &history,
                    live,
                    middle.take(),
                    sheet_notice,
                    collapsed_timeline,
                )
            },
        ));
        // The drawer of a dialog that picks from its rows opens over it.
        let (dialog, modal_dialog) = if modal && !picks {
            (None, dialog)
        } else {
            (dialog, None)
        };
        let timeline = timeline.map(|timeline| icara::waiting_panel(timeline, picks));
        let blocker = (modal && !picks).then(|| {
            icara::two_finger_tap(
                shield(container(space()).width(Fill).height(Fill)),
                Some(Message::TapUndo),
            )
        });
        // A file asks how to import it, and a copy where it goes, above everything of the page but menus.
        let importing = self.step_dialog().or_else(|| self.copy_dialog());
        let import_blocker = importing
            .is_some()
            .then(|| shield(container(space()).width(Fill).height(Fill)));
        let above: [Option<iced::Element<'_, Message>>; 3] = [
            self.gallery_layer(page, notice_bottom, candidates),
            self.tool_search_layer(page),
            menu,
        ];
        // Undo and Redo reach above a modal dialog.
        let history_above: [Option<iced::Element<'_, Message>>; 3] = [
            (page.header() && modal).then(|| header(true).into()),
            lifted_floating,
            lifted_drawer_buttons,
        ];
        // The keyboard stays in the open drawer and what lies above it.
        let drawn_over = drawer.is_some();
        let under = |layer| {
            if drawn_over {
                icara::focus::unreachable(layer)
            } else {
                layer
            }
        };
        // A hidden layer keeps its slot, so showing or hiding it never resets the layers above.
        // The workspace's annotations and overlays place themselves in window coordinates.
        below
            .into_iter()
            .chain(shell.into_iter().map(|layer| self.in_safe_area(layer)))
            .map(under)
            .chain(
                [
                    guide,
                    timeline.map(|timeline| self.page_part(Part::View, timeline)),
                    self.history_tag(page, place),
                    self.others_drafts_layer(page, place),
                    panels
                        .view_controls
                        .map(|controls| self.page_part(Part::View, map(controls))),
                    dialog,
                    floating,
                ]
                .map(|layer| under(self.in_safe_area(layer))),
            )
            .chain([drawer, drawer_notice].map(|layer| self.in_safe_area(layer)))
            .chain(panels.overlays.into_iter().map(map))
            .chain([container(blocker).into(), self.in_safe_area(modal_dialog)])
            .chain(history_above.map(|layer| self.in_safe_area(layer)))
            .chain([
                container(import_blocker).into(),
                self.in_safe_area(importing),
            ])
            .chain(above.into_iter().map(|layer| self.in_safe_area(layer)))
            .chain([
                container(self.tab_menu()).into(),
                self.in_safe_area(failure),
                self.row_drag_layer(),
                self.in_safe_area(self.branch_confirm()),
            ])
            .fold(stack![viewport_shader], iced::widget::Stack::push)
            .into()
    }
}

/// `notice` centered at the top of the page.
fn at_top(notice: iced::Element<'_, Message>) -> iced::Element<'_, Message> {
    container(notice).center_x(Fill).padding(16.0).into()
}

/// `notice` centered `bottom` above the bottom of the page.
pub fn at_bottom<'a>(
    notice: impl Into<iced::Element<'a, Message>>,
    bottom: f32,
) -> iced::Element<'a, Message> {
    container(notice)
        .center_x(Fill)
        .align_bottom(Fill)
        .padding(iced::Padding {
            bottom,
            ..iced::Padding::new(16.0)
        })
        .into()
}

impl App {
    /// `content` as the `part` of the document on screen the keyboard's ring stays in.
    pub(crate) fn page_part<'a>(
        &self,
        part: Part,
        content: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        let page = icara::dialog::key_of(&self.tab().map(|tab| tab.data));
        icara::focus::part(content, part, page)
    }

    /// The card of a lesson as a part of the page, which Esc closes with `on_esc`.
    pub(crate) fn page_card<'a>(
        &self,
        card: impl Into<iced::Element<'a, Message>>,
        on_esc: Option<Message>,
    ) -> iced::Element<'a, Message> {
        let Some(on_esc) = on_esc else {
            return self.page_part(Part::Card, card);
        };
        let page = icara::dialog::key_of(&self.tab().map(|tab| tab.data));
        icara::focus::part_with_esc(card, Part::Card, page, on_esc)
    }

    /// The suggestion bar under the workspace's `controls`, as its own layer at the bottom of
    /// the free area, else for the floating buttons on Compact and Phone. A viewer has no bar,
    /// only the controls.
    fn suggestion_bar<'a>(
        &'a self,
        page: Page,
        sheet: f32,
        bar: Option<workspace::SuggestionBar<WorkspaceMessage>>,
        controls: Option<workspace::Controls<'a, WorkspaceMessage>>,
        strip: Vec<icara::Tool<Message>>,
        dialog: bool,
    ) -> (Layer<'a>, Layer<'a>) {
        if bar.is_none() && controls.is_none() {
            return (None, None);
        }
        let open = self.gallery == Some(Gallery::Suggestions);
        let more = Message::Gallery((!open).then_some(Gallery::Suggestions));
        let shape = page.bar_place(sheet, false).0;
        let tools = |tools| shield(container(tools).id(icara::TOOLS));
        let bar = bar.map(|bar| {
            let bar = tools(icara::suggestion_bar(
                icara::SuggestionBar {
                    label: bar.label,
                    detail: bar.detail,
                    done: bar.done.map(Message::Workspace),
                    picks: bar.picks,
                    tiles: bar
                        .suggestions
                        .into_iter()
                        .map(|suggestion| icara::Tile {
                            icon: suggestion.icon,
                            label: suggestion.label,
                            message: suggestion.message.map(Message::Workspace),
                            reason: suggestion.reason,
                        })
                        .collect(),
                    more: strip.is_empty().then(|| more.clone()),
                    busy: bar.busy,
                },
                shape,
            ));
            self.page_part(Part::Suggestions, bar)
        });
        let controls = controls.map(|controls| {
            let content = container(map(controls.content))
                .style(icara::theme::panel_style)
                .width(shape.width())
                .height(controls.height);
            self.page_part(Part::Controls, shield(content))
        });
        if page.small() {
            let strip = (!strip.is_empty()).then(|| {
                let running = self.tool_beside(&strip);
                let room = 2.0f32.mul_add(-FLOAT_MARGIN, page.window.width);
                let strip =
                    icara::tool_strip(strip, running.as_ref(), more, open, shape.width().min(room));
                self.page_part(Part::Toolbar, tools(strip))
            });
            let bar = column![].push(strip).push(bar).spacing(STRIP_GAP);
            let bar = column![].push(controls).push(bar);
            return (None, Some(bar.spacing(workspace::CONTROLS_GAP).into()));
        }
        let place =
            workspace_kit::view_frame::suggestion_bar_place(page.window, &page.layout(), dialog);
        let bar = column![].push(controls).push(bar);
        let layer = container(bar.spacing(workspace::CONTROLS_GAP))
            .align_bottom(Fill)
            .padding(iced::Padding {
                bottom: SUGGESTION_BAR_GAP,
                left: place.x,
                ..iced::Padding::ZERO
            });
        (Some(layer.into()), None)
    }

    /// The side panels under the title box as the left column, or the
    /// floating panel button while they hide, else as a drawer on Compact and Phone,
    /// its floating buttons as a layer of their own while `lift_buttons`, and all in
    /// it but the panels taking presses as `live` says.
    #[allow(clippy::too_many_arguments)]
    fn side_layers<'a>(
        &'a self,
        page: Page,
        data: project::DataId,
        side: Vec<workspace::SidePanel<'a, Message>>,
        history: &workspace::History<WorkspaceMessage>,
        lift_buttons: bool,
        live: Live,
    ) -> (Layer<'a>, Layer<'a>, Layer<'a>) {
        let title = icara::waiting_panel(self.doc_title(), live != Live::All);
        let (panels, folded): (Vec<_>, Vec<_>) = side
            .into_iter()
            .map(|side| (side.panel, side.folded))
            .unzip();
        let mut side = icara::share_column(
            std::iter::once(self.page_part(Part::Title, title))
                .chain(panels)
                .collect(),
            1,
            SIDE_MAIN_SHARE,
            icara::panel::height_of_rows(SIDE_ROWS_KEPT),
            10.0,
        );
        for (index, folded) in folded.into_iter().enumerate() {
            if let Some(folded) = folded {
                side = side.folding(index + 1, folded);
            }
        }
        if page.small() {
            let top = if page.header() {
                page.top() - FLOAT_MARGIN
            } else {
                0.0
            };
            let side = side.max_height(2.0f32.mul_add(-FLOAT_MARGIN, page.window.height - top));
            let buttons = || self.floating_buttons(page, history, None, live);
            let drawer = page.panels.then(|| {
                let kept = if lift_buttons {
                    space().into()
                } else {
                    buttons()
                };
                drawer(page, top, side.into(), kept, self.lesson_in_drawer(page))
            });
            let lifted =
                (page.panels && lift_buttons).then(|| drawer_buttons(page, top, buttons()));
            return (None, drawer, lifted);
        }
        let layer = if page.panels {
            let side = side.max_height(
                page.window.height - PANEL_TOP - workspace_kit::view_frame::COLUMN_MARGIN,
            );
            container(
                iced::widget::sensor(shield(
                    icara::scrollable(
                        container(side)
                            .id(icara::USER_NAMES)
                            .width(crate::SIDE_PANEL_WIDTH),
                    )
                    .spacing(0.0),
                ))
                .key(data)
                .on_show(Message::ColumnResized)
                .on_resize(Message::ColumnResized),
            )
            .padding(iced::Padding {
                top: PANEL_TOP,
                left: workspace_kit::view_frame::COLUMN_MARGIN,
                right: 0.0,
                bottom: workspace_kit::view_frame::COLUMN_MARGIN,
            })
        } else {
            let button =
                icara::panel_button(false, icara::PanelButton::Floating, Message::TogglePanels);
            container(self.page_part(
                Part::Title,
                shield(container(button).id(crate::goals::PANELS_BUTTON)),
            ))
            .padding(iced::Padding {
                top: PANEL_TOP + TITLE_INSET,
                left: workspace_kit::view_frame::COLUMN_MARGIN + TITLE_INSET,
                right: 0.0,
                bottom: 0.0,
            })
        };
        (Some(layer.into()), None, None)
    }
}

/// Page width of a small phone or a large interface, where rows drop what they can do without.
pub const NARROW: f32 = 360.0;

/// The floating button on Phone opening the gallery of the tools History allows, in the place of
/// Undo and Redo, taking no press under a modal dialog while `history_only`.
fn tools_button<'a>(history_only: bool) -> iced::Element<'a, Message> {
    let tools = icara::floating_button(
        iced::widget::text("Tools").size(icara::theme::TEXT_BODY),
        false,
        Some(Message::History(crate::history_mode::HistoryMessage::Tools)),
    );
    let tools = shield(tools.name("Tools"));
    if history_only {
        icara::inert(tools)
    } else {
        tools
    }
}

/// A layer of the document page, kept in its slot while `None`.
type Layer<'a> = Option<iced::Element<'a, Message>>;

/// Which of the buttons floating over the view take presses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Live {
    All,
    /// Undo and Redo, while a modal dialog shows.
    History,
    /// Undo, Redo and the button of the panels, while a dialog picks from their rows.
    HistoryAndPanels,
}

/// What sits among the floating buttons.
enum Middle<'a> {
    /// Between or right of the left buttons.
    Between(iced::Element<'a, Message>),
    /// Above the row, centered across the width.
    Above(iced::Element<'a, Message>),
}

/// The suggestion bar where it fits among the floating buttons.
fn bar_among_buttons(
    page: Page,
    sheet: f32,
    finish: bool,
    bar: Option<iced::Element<'_, Message>>,
) -> Middle<'_> {
    match bar {
        Some(bar) if page.bar_place(sheet, finish).1 => Middle::Above(bar),
        Some(bar) => Middle::Between(bar),
        None => Middle::Between(space().into()),
    }
}

fn map(element: iced::Element<'_, WorkspaceMessage>) -> iced::Element<'_, Message> {
    element.map(Message::Workspace)
}

/// The side panels as a drawer over the dimmed view `top` px down, with a `card` under their
/// lists, on a phone held sideways beside them.
pub fn drawer<'a>(
    page: Page,
    top: f32,
    side: iced::Element<'a, Message>,
    buttons: iced::Element<'a, Message>,
    card: Option<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let below_header = iced::Padding {
        top,
        ..iced::Padding::ZERO
    };
    let scrim = shield(
        iced::widget::mouse_area(
            container(space())
                .width(Fill)
                .height(Fill)
                .style(icara::floating::scrim_style),
        )
        .on_press(Message::CloseDrawer),
    );
    let (under, beside) = if page.landscape {
        (None, card)
    } else {
        (card, None)
    };
    let lists = icara::scrollable(container(side).id(icara::USER_NAMES).padding(FLOAT_MARGIN));
    let panels = shield(icara::swipe_left(
        container(
            column![container(lists).height(Fill)]
                .push(under.map(|card| container(card).padding(FLOAT_MARGIN))),
        )
        .style(icara::floating::drawer_style)
        .width(page.drawer_width())
        .height(Fill),
        Message::CloseDrawer,
    ));
    iced::widget::stack![
        container(scrim).padding(below_header),
        container(panels).padding(below_header),
        drawer_buttons(page, top, buttons),
        beside.map(|card| {
            container(card).padding(iced::Padding {
                top: top + FLOAT_MARGIN,
                left: page.drawer_width() + FLOAT_MARGIN,
                ..iced::Padding::ZERO
            })
        }),
    ]
    .into()
}

/// The floating `buttons` beside a drawer `top` px down, in History above the timeline.
fn drawer_buttons(
    page: Page,
    top: f32,
    buttons: iced::Element<'_, Message>,
) -> iced::Element<'_, Message> {
    container(buttons)
        .padding(iced::Padding {
            top,
            left: page.drawer_width() - FLOAT_MARGIN / 2.0,
            bottom: if page.timeline() {
                crate::history_mode::height(page)
            } else {
                0.0
            },
            ..iced::Padding::ZERO
        })
        .into()
}

impl App {
    /// The floating buttons along the bottom of the window, those `live` names taking
    /// presses.
    fn floating_buttons<'a>(
        &'a self,
        page: Page,
        history: &workspace::History<WorkspaceMessage>,
        middle: Option<Middle<'a>>,
        live: Live,
    ) -> iced::Element<'a, Message> {
        container(self.floating_column(page, history, middle, live))
            .align_bottom(Fill)
            .padding(FLOAT_MARGIN)
            .into()
    }

    /// The floating buttons with `middle` among them, those `live` names taking presses.
    fn floating_column<'a>(
        &'a self,
        page: Page,
        history: &workspace::History<WorkspaceMessage>,
        middle: Option<Middle<'a>>,
        live: Live,
    ) -> iced::Element<'a, Message> {
        let middle = middle.map(|middle| match middle {
            Middle::Between(element) => {
                Middle::Between(icara::waiting_panel(element, live != Live::All))
            }
            Middle::Above(element) => {
                Middle::Above(icara::waiting_panel(element, live != Live::All))
            }
        });
        let (middle, above) = match middle {
            Some(Middle::Above(bar)) => (None, Some(container(bar).center_x(Fill))),
            Some(Middle::Between(element)) => (Some(element), None),
            None => (None, None),
        };
        let column = column![]
            .push(above)
            .push(self.floating_row(page, history, middle, live))
            .spacing(FLOATING_GAP);
        self.page_part(Part::View, column)
    }

    /// The row of [`App::floating_buttons`] spanning the width it gets, with
    /// `middle` right of the left buttons, on Phone centered between them.
    fn floating_row<'a>(
        &'a self,
        page: Page,
        history: &workspace::History<WorkspaceMessage>,
        middle: Option<iced::Element<'a, Message>>,
        live: Live,
    ) -> iced::widget::Row<'a, Message> {
        let upright = page.class == SizeClass::Phone && !page.landscape;
        let upright_drawer = upright && page.panels;
        let finishing = history.finish.is_some();
        let back = self.in_place_names().map(|(_, assembly)| {
            let button = icara::floating_button(
                icara::ellipsized(
                    format!("‹ {assembly}"),
                    icara::theme::TEXT_BODY,
                    page.back_label(finishing),
                ),
                false,
                Some(Message::BackToHost),
            );
            shield(button.name("Back to the assembly"))
        });
        // Back, `Finish`, Undo and Redo fill the width of a phone held upright.
        let narrow = self.window.width < NARROW;
        let crowded = upright && (page.panels || (finishing && (narrow || back.is_some())));
        let waiting = |button| icara::waiting_button(button, live != Live::All);
        let panels = icara::panel_button(
            page.panels,
            icara::PanelButton::Round,
            Message::TogglePanels,
        );
        let panels = shield(container(panels).id(crate::goals::PANELS_BUTTON));
        let left = row![icara::waiting_button(panels, live == Live::History)]
            .push((!crowded).then(|| waiting(shield(self.switcher_button(finishing)))))
            .push(back.filter(|_| !upright_drawer).map(waiting))
            .spacing(8);
        let left = self.with_switcher_list(left);
        let share = (!upright_drawer && page.share_fits(finishing))
            .then(|| self.round_share_button())
            .flatten()
            .map(waiting);
        let (share, compact_share) = if page.class == SizeClass::Phone {
            (share, None)
        } else {
            (None, share)
        };
        let right = (page.class == SizeClass::Phone && !upright_drawer).then(|| {
            if page.history && self.view_absent() {
                return space().into();
            }
            if page.history {
                return tools_button(live != Live::All);
            }
            let button = |name, glyph, enabled: bool, message| {
                shield(
                    icara::floating_button(
                        icara::inline_icon(glyph, 20.0),
                        false,
                        enabled.then_some(message),
                    )
                    .name(name),
                )
            };
            let finish = history.finish.clone().map(|finish| {
                let label = row![
                    icara::inline_icon(icara::Icon::Check, 16.0),
                    iced::widget::text("Finish").size(icara::theme::TEXT_BODY),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center);
                let finish = icara::floating_ink_button(
                    label,
                    history.can_finish.then_some(Message::Workspace(finish)),
                )
                .name("Finish");
                waiting(shield(finish))
            });
            row![]
                .push(finish)
                .push(share)
                .push(
                    // The goals look for the icon by this name.
                    container(button(
                        "Undo",
                        icara::Icon::Undo,
                        history.can_undo,
                        Message::Undo,
                    ))
                    .id("Undo"),
                )
                .push(button(
                    "Redo",
                    icara::Icon::Redo,
                    history.can_redo,
                    Message::Redo,
                ))
                .spacing(8)
                .into()
        });
        let row = row![left].spacing(8).align_y(iced::Alignment::End);
        match middle {
            Some(middle) if page.class == SizeClass::Phone => {
                row.push(container(middle).center_x(Fill)).push(right)
            }
            Some(middle) => row
                .push(container(middle).width(Fill))
                .push(right.or(compact_share)),
            None => row.push(container(right.or(compact_share)).align_right(Fill)),
        }
    }

    /// The open dialog where the layout puts it, measured for the workspace
    /// that asked for its size. A sheet carries the floating buttons on its edge while no drawer
    /// shows them, and the collapsed timeline of History.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn dialog_layer<'a>(
        &'a self,
        page: Page,
        layout: workspace::Layout,
        dialog: workspace::Dialog<'a, Message>,
        history: &workspace::History<WorkspaceMessage>,
        live: Live,
        middle: Option<Middle<'a>>,
        notice: Option<iced::Element<'a, Message>>,
        timeline: Option<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        let place = dialog_place(page, &dialog);
        let (key, modal) = (dialog.key, dialog.modal);
        let (sheet, sheet_message): (_, fn(SheetMessage) -> Message) = if modal {
            (&self.modal_sheet, Message::ModalSheet)
        } else {
            (&self.sheet, Message::Sheet)
        };
        let mut content = dialog.content;
        let toggle = match content.is_list() {
            true if sheet.collapsed => SheetMessage::Set(true),
            true if !sheet.more(page) => SheetMessage::Collapse,
            _ => SheetMessage::Toggle,
        };
        let placed = match place {
            workspace::DialogPlace::Float { width, .. } => content.floating(width),
            workspace::DialogPlace::Bottom { collapsed, .. } => content.bottom_sheet(
                key,
                icara::SheetHeight {
                    inputs: sheet.inputs(page),
                    full: sheet.full,
                    more: sheet.more(page),
                    collapsed,
                    on_toggle: sheet_message(toggle),
                },
                move |full, short| sheet_message(SheetMessage::Measured { key, full, short }),
                move |dy| sheet_message(SheetMessage::Drag(dy)),
                move |dy| sheet_message(SheetMessage::Release(dy)),
            ),
            workspace::DialogPlace::Side { width, collapsed } => content.side_sheet(
                width,
                collapsed,
                sheet_message(if collapsed {
                    SheetMessage::Toggle
                } else {
                    SheetMessage::Collapse
                }),
            ),
            workspace::DialogPlace::Chip { at } => {
                let chip = content
                    .chip
                    .take()
                    .expect("dialog_place shows only dialogs with a chip as one");
                let above = page.bar_place(0.0, history.finish.is_some()).1;
                let floating_row = if above {
                    FLOATING_HEIGHT + FLOATING_GAP
                } else {
                    0.0
                };
                let bar_top = page.window.height - FLOAT_MARGIN - floating_row - layout.bar.height;
                return self.chip_layer(page, bar_top, at, content, chip, key, dialog.resized);
            }
        };
        let bottom = matches!(place, workspace::DialogPlace::Bottom { .. });
        let sized = !bottom || sheet.sized_for(key);
        let shown = Message::DialogShown {
            key,
            modal,
            sheet: bottom,
        };
        let placed = dialog_area(placed, key, modal);
        let placed = measured_dialog(shield(placed), key, sized, shown, dialog.resized);
        let floating = column![]
            .push(notice.map(|notice| container(notice).center_x(Fill)))
            .push((!page.dims()).then(|| self.floating_column(page, history, middle, live)))
            .spacing(8);
        match place {
            workspace::DialogPlace::Float { at, .. } | workspace::DialogPlace::Chip { at } => {
                container(placed)
                    .padding(iced::Padding {
                        top: at.y,
                        left: at.x,
                        right: 0.0,
                        bottom: workspace_kit::view_frame::COLUMN_MARGIN,
                    })
                    .into()
            }
            workspace::DialogPlace::Bottom { .. } => column![
                space().height(Fill),
                container(floating).padding(FLOAT_MARGIN),
            ]
            .push(timeline)
            .push(placed)
            .into(),
            workspace::DialogPlace::Side { .. } => container(row![
                placed,
                column![
                    space().height(Fill),
                    container(floating).padding(FLOAT_MARGIN),
                ]
                .push(timeline),
            ])
            .padding(iced::Padding {
                top: if page.header() {
                    page.top() - FLOAT_MARGIN
                } else {
                    0.0
                },
                ..iced::Padding::ZERO
            })
            .into(),
        }
    }

    /// A dialog shown as a chip at `at`, its popover under it closing on a press outside it and
    /// above `bar_top`, the top of the suggestion bar.
    #[allow(clippy::too_many_arguments)]
    fn chip_layer<'a>(
        &self,
        page: Page,
        bar_top: f32,
        at: iced::Point,
        content: icara::Dialog<'a, Message>,
        chip: icara::DialogChip<'a, Message>,
        key: u64,
        resized: Option<Box<dyn Fn(iced::Size) -> Message + 'a>>,
    ) -> iced::Element<'a, Message> {
        let (chip, below) = content.chipped(
            chip,
            self.sheet.chip_open,
            |open| Message::Sheet(SheetMessage::Chip(open)),
            2.0f32
                .mul_add(-FLOAT_MARGIN, page.window.width)
                .min(crate::DIALOG_WIDTH),
            2.0f32.mul_add(-CHIP_GAP, bar_top - at.y - FLOATING_HEIGHT),
        );
        let under_chip = |size: iced::Size| Message::Sheet(SheetMessage::UnderChip(size.height));
        let below = below.map(|below| {
            let below = shield(dialog_area(below, key, false));
            if self.sheet.chip_open {
                below
            } else {
                around(below, AroundMessage::Prompt)
            }
        });
        // The note wraps beside the view cube, which the popover covers.
        let width = if self.sheet.chip_open {
            f32::INFINITY
        } else {
            page.window.width - page.layout().cube - at.x
        };
        let below = iced::widget::sensor(container(below).max_width(width))
            .key(key)
            .on_show(under_chip)
            .on_resize(under_chip);
        let shown = Message::DialogShown {
            key,
            modal: false,
            sheet: false,
        };
        let chip = column![
            measured_dialog(shield(chip), key, true, shown, resized),
            below
        ]
        .spacing(CHIP_GAP);
        let chip = container(chip).padding(iced::Padding {
            top: at.y,
            left: at.x,
            ..iced::Padding::ZERO
        });
        // The chip keeps its place in the tree, so opening the popover never shows the dialog anew.
        let outside = container(space()).width(Fill).height(Fill);
        let outside: iced::Element<'a, Message> = if self.sheet.chip_open {
            iced::widget::mouse_area(outside)
                .on_press(Message::Sheet(SheetMessage::Chip(false)))
                .into()
        } else {
            outside.into()
        };
        iced::widget::stack![outside, chip].into()
    }
}

/// `hint` telling the size it takes, which the card of a lesson or goal keeps clear of.
fn around(
    hint: iced::Element<'_, Message>,
    message: fn(iced::Size) -> AroundMessage,
) -> iced::Element<'_, Message> {
    let measured = move |size| Message::Around(message(size));
    iced::widget::sensor(hint)
        .on_show(measured)
        .on_resize(measured)
        .into()
}

/// Where `dialog` shows: as its chip where the window shows chips, else where the page puts dialogs.
pub fn dialog_place<M>(page: Page, dialog: &workspace::Dialog<'_, M>) -> workspace::DialogPlace {
    if dialog.content.chip.is_some() {
        page.layout().chipped().dialog
    } else {
        page.layout().dialog
    }
}

/// `placed` as an area the keyboard's ring stays in, told from another dialog by its `key`.
pub fn dialog_area<'a, M: 'a>(
    placed: iced::Element<'a, M>,
    key: u64,
    modal: bool,
) -> iced::Element<'a, M> {
    use icara::focus::Area;
    icara::focus::area(placed, if modal { Area::Modal } else { Area::Dialog }, key)
}

/// `placed` sending the workspace's `resized` of its size, once `sized`, and `shown` once it shows.
fn measured_dialog<'a>(
    placed: iced::Element<'a, Message>,
    key: u64,
    sized: bool,
    shown: Message,
    resized: Option<Box<dyn Fn(iced::Size) -> Message + 'a>>,
) -> iced::Element<'a, Message> {
    let placed: iced::Element<'_, Message> = match resized {
        Some(resized) => {
            let resized = std::rc::Rc::new(resized);
            let first = std::rc::Rc::clone(&resized);
            let placed = iced::widget::sensor(placed).key((key, sized));
            if sized {
                placed
                    .on_show(move |size| first(size))
                    .on_resize(move |size| resized(size))
                    .into()
            } else {
                placed.into()
            }
        }
        None => placed,
    };
    iced::widget::sensor(placed)
        .key(key)
        .on_show(move |_| shown.clone())
        .into()
}
