//! Where the scene fits between the floating panels and where the view cube
//! sits, the camera saved for the user, and the drag value label, for every workspace.

use modeling_module::expression::{AngleUnit, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_user_data::SavedView;
use modeling_workspace::viewport::manipulator::Handle;
use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};
use viewport::gesture::Pointer;
use workspace::{Card, DialogPlace};

/// Gap between the floating panels and the window edge.
pub const MARGIN: f32 = 10.0;

/// Top edge of the floating panels below the header.
pub const PANEL_TOP: f32 = 140.0;
/// Gap between the left column and the window edge.
pub const COLUMN_MARGIN: f32 = 16.0;

/// Gap between floating buttons and the window edges.
pub const FLOAT_MARGIN: f32 = 12.0;

/// Gap between the suggestion bar and the bottom of the viewport.
pub const SUGGESTION_BAR_GAP: f32 = 16.0;

/// Height of the view buttons under the view cube, with their gap.
const VIEW_CONTROLS: f32 = 40.0;

/// [`VIEW_CONTROLS`] with the `View` button as tall as touch density draws it.
fn view_controls() -> f32 {
    VIEW_CONTROLS - crate::analysis::VIEW_BUTTON_HEIGHT
        + icara::density::height(crate::analysis::VIEW_BUTTON_HEIGHT)
}

/// Bottom of the view buttons under the view cube.
#[must_use]
pub fn below_cube(layout: &workspace::Layout) -> f32 {
    layout.top + layout.cube + view_controls()
}

/// The card the view is framed beside.
fn framed_card(layout: &workspace::Layout) -> Option<iced::Rectangle> {
    layout
        .card
        .filter(|card| card.framed)
        .map(|Card { at, .. }| at)
}

/// Viewport margins under the floating header, the side panels, the floating buttons and the view cube.
#[must_use]
pub fn column_insets(viewport: &viewport::Viewport, layout: &workspace::Layout) -> iced::Padding {
    around_safe_area(layout, safe_column_insets(viewport, layout))
}

/// `insets` from the edges of the safe area as margins from the edges of the view.
fn around_safe_area(layout: &workspace::Layout, insets: iced::Padding) -> iced::Padding {
    let safe = layout.safe_area;
    iced::Padding {
        top: insets.top + safe.top,
        right: insets.right + safe.right,
        bottom: insets.bottom + safe.bottom,
        left: insets.left + safe.left,
    }
}

/// The view's part inside the safe area, at the origin.
fn safe_size(viewport: &viewport::Viewport, layout: &workspace::Layout) -> iced::Size {
    let (bounds, safe) = (viewport.bounds(), layout.safe_area);
    iced::Size::new(
        (bounds.width - safe.left - safe.right).max(0.0),
        (bounds.height - safe.top - safe.bottom).max(0.0),
    )
}

/// Whether `layout` lays the panels out for the size the view has. A resized window draws the
/// view at its new size before the shell hears of it.
fn laid_out(viewport: &viewport::Viewport, layout: &workspace::Layout) -> bool {
    let size = safe_size(viewport, layout);
    (size.width - layout.window.width).abs() <= 1.0
        && (size.height - layout.window.height).abs() <= 1.0
}

/// Margins beside the view cube, or below it and its buttons when that leaves more of the view,
/// as in a window held upright. The same goes for a card opened on a phone.
fn safe_column_insets(viewport: &viewport::Viewport, layout: &workspace::Layout) -> iced::Padding {
    let bounds = safe_size(viewport, layout);
    let larger = |a, b| {
        if area(bounds, b) > area(bounds, a) {
            b
        } else {
            a
        }
    };
    let [beside, below] = around_cube(layout).map(|insets| {
        let [beside, below] = around_opened_card(layout, insets);
        larger(beside, below)
    });
    larger(beside, below)
}

/// `insets` right of the card a phone's user may open, and below it.
fn around_opened_card(layout: &workspace::Layout, insets: iced::Padding) -> [iced::Padding; 2] {
    let Some(card) = layout.opened_card else {
        return [insets; 2];
    };
    [
        iced::Padding {
            left: insets.left.max(FLOAT_MARGIN + card.width + MARGIN),
            ..insets
        },
        iced::Padding {
            top: insets.top.max(layout.top + card.height + MARGIN),
            ..insets
        },
    ]
}

/// Margins under the header, right of the side panels and above the floating buttons, beside
/// the view cube and the card under it, and below them.
fn around_cube(layout: &workspace::Layout) -> [iced::Padding; 2] {
    let open = iced::Padding {
        top: layout.top,
        left: layout
            .column
            .map_or(MARGIN, |column| column.left + column.width + MARGIN),
        right: MARGIN,
        bottom: layout.bottom,
    };
    [
        iced::Padding {
            right: VIEW_CUBE_MARGIN
                + framed_card(layout).map_or(layout.cube, |card| card.width.max(layout.cube))
                + MARGIN,
            ..open
        },
        iced::Padding {
            top: below_cube(layout)
                + MARGIN
                + framed_card(layout).map_or(0.0, |card| card.height + MARGIN),
            ..open
        },
    ]
}

/// The area `bounds` leaves inside `insets`.
fn area(bounds: iced::Size, insets: iced::Padding) -> f32 {
    (bounds.width - insets.left - insets.right).max(0.0)
        * (bounds.height - insets.top - insets.bottom).max(0.0)
}

/// Width to height of a scene without a box to measure.
const SCENE_ASPECT: f32 = 4.0 / 3.0;

/// Width to height of the scene's box seen along the view direction, whatever the zoom and pan.
fn scene_aspect(viewport: &viewport::Viewport) -> f32 {
    viewport
        .state
        .plugin_state::<ModelingViewportState>()
        .and_then(|state| {
            let (min, max) = state.view.scene_bounds?;
            let corners = (0..8).map(|i| {
                glam::Vec3::select(
                    glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
                    max,
                    min,
                )
            });
            let extent = |axis: glam::Vec3| {
                let (low, high) = corners
                    .clone()
                    .map(|corner| axis.dot(corner))
                    .fold((f32::MAX, f32::MIN), |(low, high), d| {
                        (low.min(d), high.max(d))
                    });
                high - low
            };
            let aspect = extent(state.view.camera.right()) / extent(state.view.camera.up());
            (aspect.is_finite() && aspect > 0.0).then_some(aspect)
        })
        .unwrap_or(SCENE_ASPECT)
}

/// The width a scene of `aspect` fills in what `bounds` leaves inside `insets`.
fn scene_fill(bounds: iced::Size, insets: iced::Padding, aspect: f32) -> f32 {
    let width = (bounds.width - insets.left - insets.right).max(0.0);
    let height = (bounds.height - insets.top - insets.bottom).max(0.0);
    width.min(height * aspect)
}

/// Tells the viewport which part of it lies inside `insets`, if known, and where the view cube goes.
pub fn sync_free_frame(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    insets: Option<iced::Padding>,
) {
    let bounds = viewport.bounds();
    let frame = insets.and_then(|insets| {
        let (free_width, free_height) = (
            bounds.width - insets.left - insets.right,
            bounds.height - insets.top - insets.bottom,
        );
        (free_width > 0.0 && free_height > 0.0).then_some(iced::Rectangle {
            x: insets.left / bounds.width,
            y: insets.top / bounds.height,
            width: free_width / bounds.width,
            height: free_height / bounds.height,
        })
    });
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.inbox.free_frame = frame;
            s.inbox.view_size = bounds.size();
            s.inbox.top_inset = layout.top + layout.safe_area.top;
            s.inbox.right_inset = layout.safe_area.right;
            s.inbox.small_view_cube = layout.cube < VIEW_CUBE_SIZE;
        });
}

/// Hands `read` how the 3D view of `viewport` reads the pointer, once it drew.
pub fn pointer(viewport: &viewport::Viewport, read: &mut dyn FnMut(Pointer<'_>)) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            read(Pointer {
                free_at: s.view.pointer_free.then_some(s.view.cursor_position),
                recognizer: &mut s.view.recognizer,
            });
            s.view.modifiers = s.view.recognizer.modifiers();
        });
}

/// Whether the view needs a frame after every drawn one while its tab shows.
///
/// It does while the camera turns to a view, waits for a typed sketch change, a press waits for its
/// long press, the dot of an ended orbit waits to fade or a dragged point's snap settles.
#[must_use]
pub fn animating(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.view.view_animation.is_some()
                || s.view.sketch_follow.is_some()
                || s.returns_from_keyboard()
                || s.view.recognizer.waiting()
                || s.tools.point_drag.as_ref().is_some_and(|d| d.settling)
                || (s.view.pivot_dot.is_some() && !s.view.pivot.is_some_and(|p| p.held))
        })
        .unwrap_or_default()
}

/// Where the dialog covers the view: a collapsed side sheet only at the top left under the
/// header, like a floating dialog.
fn shown_place(layout: &workspace::Layout) -> DialogPlace {
    match layout.dialog {
        DialogPlace::Side {
            width,
            collapsed: true,
        } => DialogPlace::Float {
            at: iced::Point::new(0.0, (layout.top - FLOAT_MARGIN).max(0.0)),
            width,
        },
        place => place,
    }
}

/// Viewport margins while a dialog of `dialog_height` is open.
///
/// They lie beside or below a floating one, above a bottom sheet or right of a side sheet, and
/// beside or below the view cube, whichever shows a scene largest. `None`
/// while the dialog waits for its height.
#[must_use]
pub fn dialog_insets(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
) -> Option<iced::Padding> {
    if dialog_height <= 0.0 {
        return None;
    }
    let bounds = safe_size(viewport, layout);
    let none = iced::Padding::ZERO;
    let dialog = match shown_place(layout) {
        DialogPlace::Float { at, width } => [
            iced::Padding {
                left: at.x + width + MARGIN,
                ..none
            },
            iced::Padding {
                top: at.y + dialog_height + MARGIN,
                ..none
            },
        ],
        DialogPlace::Bottom { .. } => {
            [iced::Padding {
                bottom: dialog_height + layout.bottom,
                ..none
            }; 2]
        }
        DialogPlace::Side { width, .. } => {
            [iced::Padding {
                left: width + MARGIN,
                ..none
            }; 2]
        }
        DialogPlace::Chip { at } => {
            [iced::Padding {
                top: at.y + dialog_height + MARGIN,
                ..none
            }; 2]
        }
    };
    let aspect = scene_aspect(viewport);
    let insets = around_cube(layout)
        .into_iter()
        .flat_map(|cube| {
            dialog.map(|dialog| iced::Padding {
                top: cube.top.max(dialog.top),
                right: cube.right.max(dialog.right),
                bottom: cube.bottom.max(dialog.bottom),
                left: cube.left.max(dialog.left),
            })
        })
        .reduce(|best, insets| {
            if scene_fill(bounds, insets, aspect) > scene_fill(bounds, best, aspect) {
                insets
            } else {
                best
            }
        })?;
    Some(around_safe_area(layout, insets))
}

/// The floating panels over the view while a dialog of `dialog_height` is
/// open, in fractions of the view's size: the header, the side panels, the
/// dialog, and the view cube with the buttons under it.
#[must_use]
pub fn covers(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
) -> Vec<iced::Rectangle> {
    let mut covers = panel_covers(viewport, layout);
    covers.push(dialog_cover(viewport, layout, dialog_height));
    covers
}

/// The open dialog of `dialog_height`, in fractions of the view's size.
#[must_use]
pub fn dialog_cover(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
) -> iced::Rectangle {
    let (view, safe) = (viewport.bounds(), layout.safe_area);
    let bounds = safe_size(viewport, layout);
    let fraction = |x: f32, y: f32, width: f32, height: f32| iced::Rectangle {
        x: (safe.left + x) / view.width,
        y: (safe.top + y) / view.height,
        width: width / view.width,
        height: height / view.height,
    };
    match shown_place(layout) {
        DialogPlace::Float { at, width } => fraction(at.x, at.y, width, dialog_height),
        DialogPlace::Bottom { .. } => fraction(
            0.0,
            bounds.height - dialog_height - layout.bottom,
            bounds.width,
            dialog_height + layout.bottom,
        ),
        DialogPlace::Side { width, .. } => fraction(0.0, 0.0, width, bounds.height),
        DialogPlace::Chip { at } => fraction(0.0, 0.0, bounds.width, at.y + dialog_height),
    }
}

/// How far down the header covers the view while a dialog of `dialog_height` is open, with the
/// chip a phone shows a dialog as, in fractions of the view's height.
#[must_use]
pub fn header_cover(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
) -> f32 {
    let header = panel_covers(viewport, layout)
        .first()
        .map_or(0.0, |header| header.y + header.height);
    match layout.dialog {
        DialogPlace::Chip { at } => header
            .max((layout.safe_area.top + at.y + dialog_height) / viewport.bounds().height.max(1.0)),
        _ => header,
    }
}

/// The floating panels over the view while no dialog is open, in fractions of the view's size.
///
/// They are the header, the side panels, the view cube with the
/// buttons under it, the card of a phone as it opens, and the suggestion bar while `bar` shows.
#[must_use]
pub fn idle_covers(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    bar: bool,
) -> Vec<iced::Rectangle> {
    let mut covers = panel_covers(viewport, layout);
    covers.extend(layout.opened_card.map(|card| {
        let (view, safe) = (viewport.bounds(), layout.safe_area);
        iced::Rectangle {
            x: (safe.left + FLOAT_MARGIN) / view.width,
            y: (safe.top + layout.top) / view.height,
            width: card.width / view.width,
            height: card.height / view.height,
        }
    }));
    if bar {
        covers.push(suggestion_bar_cover(viewport, layout, None));
    }
    covers
}

/// The header, the side panels and the view cube with the buttons under it, in fractions of the view's size.
fn panel_covers(viewport: &viewport::Viewport, layout: &workspace::Layout) -> Vec<iced::Rectangle> {
    let (view, safe) = (viewport.bounds(), layout.safe_area);
    let bounds = safe_size(viewport, layout);
    let fraction = |x: f32, y: f32, width: f32, height: f32| iced::Rectangle {
        x: (safe.left + x) / view.width,
        y: (safe.top + y) / view.height,
        width: width / view.width,
        height: height / view.height,
    };
    // Panels not measured yet count as large as they can get.
    let (header, column) = viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            (s.inbox.header_height, s.inbox.column_height)
        })
        .unwrap_or_default();
    let header = if header > 0.0 {
        header.min(layout.top)
    } else {
        layout.top
    };
    let column_height = if column > 0.0 {
        column
    } else {
        bounds.height - layout.top
    };
    std::iter::once(fraction(0.0, 0.0, bounds.width, header))
        .chain(
            layout
                .column
                .map(|c| fraction(c.left, layout.top, c.width, column_height)),
        )
        .chain([fraction(
            bounds.width - VIEW_CUBE_MARGIN - layout.cube,
            layout.top,
            layout.cube,
            layout.cube + view_controls(),
        )])
        .chain(framed_card(layout).map(|card| fraction(card.x, card.y, card.width, card.height)))
        .chain(safe_strips(view, safe))
        .collect()
}

/// The strips along the view's edges outside the safe area, in fractions of the view's size.
fn safe_strips(view: iced::Rectangle, safe: iced::Padding) -> Vec<iced::Rectangle> {
    let fraction = |x: f32, y: f32, width: f32, height: f32| iced::Rectangle {
        x: x / view.width,
        y: y / view.height,
        width: width / view.width,
        height: height / view.height,
    };
    [
        fraction(0.0, 0.0, view.width, safe.top),
        fraction(0.0, view.height - safe.bottom, view.width, safe.bottom),
        fraction(0.0, 0.0, safe.left, view.height),
        fraction(view.width - safe.right, 0.0, safe.right, view.height),
    ]
    .into_iter()
    .filter(|strip| strip.width > 0.0 && strip.height > 0.0)
    .collect()
}

/// The viewport margin the suggestion bar keeps free at the bottom, beside the dialog while `dialog` shows.
#[must_use]
pub const fn suggestion_bar_space(layout: &workspace::Layout, dialog: bool) -> f32 {
    2.0f32.mul_add(SUGGESTION_BAR_GAP, layout.bar_size(dialog).height)
}

/// The viewport margin at the bottom with room for the suggestion bar over a margin of `bottom`.
#[must_use]
pub fn bottom_with_suggestion_bar(layout: &workspace::Layout, bottom: f32, dialog: bool) -> f32 {
    if layout.bottom > 0.0 {
        bottom + bar_above_buttons(layout, dialog)
    } else {
        bottom.max(suggestion_bar_space(layout, dialog))
    }
}

/// Height the suggestion bar adds above the floating buttons, less where it sits between them.
#[must_use]
pub fn bar_above_buttons(layout: &workspace::Layout, dialog: bool) -> f32 {
    let space = suggestion_bar_space(layout, dialog);
    if layout.bar_between(dialog) {
        (space - layout.bottom).max(0.0)
    } else {
        space
    }
}

/// Left edge of the free area right of the left column and, while `dialog` shows, a floating
/// dialog, where the suggestion bar and bottom notices center on Wide and Medium.
#[must_use]
pub fn free_area_left(layout: &workspace::Layout, dialog: bool) -> f32 {
    let mut left = 0.0_f32;
    if let Some(column) = layout.column {
        left = left.max(column.left + column.width);
    }
    if let (DialogPlace::Float { at, width }, true) = (layout.dialog, dialog) {
        left = left.max(at.x + width);
    }
    left
}

/// The suggestion bar on Wide and Medium in the safe area of `size`: at the
/// bottom, centred in the width right of the left column and, while `dialog`
/// shows, the floating dialog, whatever their heights.
#[must_use]
pub fn suggestion_bar_place(
    size: iced::Size,
    layout: &workspace::Layout,
    dialog: bool,
) -> iced::Rectangle {
    let gap = SUGGESTION_BAR_GAP;
    let iced::Size { width, height } = layout.bar;
    let top = size.height - gap - height;
    let left = free_area_left(layout, dialog) + gap;
    let right = size.width - gap;
    let x = ((left + right - width) / 2.0).min(right - width).max(gap);
    iced::Rectangle::new(iced::Point::new(x, top), layout.bar)
}

/// The suggestion bar in fractions of the view's size: at the bottom, or
/// among the floating buttons over a dialog of `dialog_height`.
#[must_use]
pub fn suggestion_bar_cover(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: Option<f32>,
) -> iced::Rectangle {
    let (view, safe) = (viewport.bounds(), layout.safe_area);
    let bounds = safe_size(viewport, layout);
    let fraction = |x: f32, y: f32, width: f32, height: f32| iced::Rectangle {
        x: (safe.left + x) / view.width,
        y: (safe.top + y) / view.height,
        width: width / view.width,
        height: height / view.height,
    };
    if layout.bottom > 0.0 {
        let height = layout.bottom + bar_above_buttons(layout, dialog_height.is_some());
        return bottom_band(viewport, layout, dialog_height, height);
    }
    let bar = suggestion_bar_place(bounds, layout, dialog_height.is_some());
    fraction(bar.x, bar.y, bar.width, bar.height)
}

/// A band `height` tall along the bottom of the view beside a dialog of `dialog_height`, in fractions of the view's size.
fn bottom_band(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: Option<f32>,
    height: f32,
) -> iced::Rectangle {
    let (view, safe) = (viewport.bounds(), layout.safe_area);
    let bounds = safe_size(viewport, layout);
    let (left, sheet) = match layout.dialog {
        DialogPlace::Bottom { .. } => (0.0, dialog_height.unwrap_or_default()),
        DialogPlace::Side { width, .. } => (width, 0.0),
        DialogPlace::Float { .. } | DialogPlace::Chip { .. } => (0.0, 0.0),
    };
    iced::Rectangle {
        x: (safe.left + left) / view.width,
        y: (safe.top + bounds.height - sheet - height) / view.height,
        width: (bounds.width - left) / view.width,
        height: height / view.height,
    }
}

/// Asks the viewport to pan the scene out from under the panels and the suggestion bar while no
/// dialog shows.
///
/// It zooms out only when it is too large to fit at a zoom framing chose. A dialog that just
/// `closed` frames a view framed beside it again.
pub fn request_idle_fit(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    bar: bool,
    closed: bool,
) {
    let fit = FitIfCovered {
        covers: idle_covers(viewport, layout, bar),
        pan_first: true,
        closed,
        ..FitIfCovered::default()
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_if_covered = Some(fit));
}

/// Shows the saved `view`, and in a smaller window than it was saved in fits the scene clear
/// of the panels and the suggestion bar while `bar` shows, unless the scene is larger than the view.
pub fn restore_view(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    view: &SavedView,
    bar: bool,
) {
    let covers = idle_covers(viewport, layout, bar);
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.restore_view(view, covers));
}

/// Asks the viewport to frame the scene once `draft` builds, if it reaches under the panels.
pub fn request_fit(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    draft: Option<uuid::Uuid>,
    dialog_height: f32,
) {
    let fit = FitIfCovered {
        draft,
        covers: covers(viewport, layout, dialog_height),
        ..FitIfCovered::default()
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_if_covered = Some(fit));
}

/// Asks the viewport to bring the moved part back beside the dialog once `draft` builds, if it
/// reaches under the panels or out of the view: panning when the scene fits, else framing.
pub fn request_moved_fit(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    draft: Option<uuid::Uuid>,
    dialog_height: f32,
    moved: Vec<glam::Vec3>,
) {
    let fit = FitIfCovered {
        draft,
        covers: covers(viewport, layout, dialog_height),
        pan_first: true,
        focus: moved,
        ..FitIfCovered::default()
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_if_covered = Some(fit));
}

/// Asks the viewport to bring `points` beside a dialog of `dialog_height`, if one reaches under the
/// panels or out of the view: panning when they fit, else framing the scene.
pub fn request_points_fit(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
    points: Vec<glam::Vec3>,
) {
    let fit = FitIfCovered {
        covers: covers(viewport, layout, dialog_height),
        zoom_out: true,
        pan_first: true,
        focus: points,
        ..FitIfCovered::default()
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_if_covered = Some(fit));
}

/// What the view does beside a dialog that opens or closes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Framing {
    /// Nothing, also while no dialog shows.
    #[default]
    None,
    /// Frames the scene.
    Scene,
    /// Frames the scene unless the user zoomed in on a part of it, which the dialog is for.
    KeepCloseUp,
}

/// The dialog on screen, framing the scene beside it once its height is known, when it closes and when the window's size changes.
#[derive(Debug, Default)]
pub struct DialogFrame<K> {
    shown: K,
    place: Option<(std::mem::Discriminant<workspace::DialogPlace>, bool, bool)>,
    pending: bool,
    framing: Framing,
    /// Whether the fit to ask for leaves a close-up as it is.
    keep_close_up: bool,
    /// The fit to ask for with no dialog on screen: `true` after one closed, `false` after the window moved their place.
    idle: Option<bool>,
    /// The dialog height the last framing beside it asked with.
    asked_height: f32,
    /// The view's size the last request saw.
    size: iced::Size,
    /// The largest height of the view since its width last changed, before the on-screen keyboard.
    full_height: f32,
    keyboard: Keyboard,
    /// Another dialog showed or closed since the keyboard came up.
    replaced: bool,
}

/// The on-screen keyboard, which takes part of the window's height.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Keyboard {
    #[default]
    Away,
    Open,
    /// It closed, and the view waits for the height of the dialog to come back.
    Closed,
}

/// What made the view another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resize {
    Window,
    Keyboard,
}

/// Least height an on-screen keyboard takes, more than the bars of a browser that come and go.
const KEYBOARD_HEIGHT: f32 = 100.0;

impl<K: PartialEq> DialogFrame<K> {
    /// Notes the dialog `key` on screen and where `layout` places it, measuring a newly shown,
    /// moved, collapsed, expanded, grown or shrunk one again and framing beside it as `framing` says, which is
    /// [`Framing::None`] while no dialog shows. While none shows, a window whose size class moves dialogs to another
    /// place pans the scene out from under the panels like a dialog closing.
    pub fn show(
        &mut self,
        key: K,
        layout: &workspace::Layout,
        framing: Framing,
        dialog_height: &mut f32,
    ) {
        let collapsed = matches!(
            layout.dialog,
            DialogPlace::Bottom {
                collapsed: true,
                ..
            } | DialogPlace::Side {
                collapsed: true,
                ..
            }
        );
        let full = matches!(layout.dialog, DialogPlace::Bottom { full: true, .. });
        let place = Some((std::mem::discriminant(&layout.dialog), collapsed, full));
        self.replaced |= key != self.shown;
        if key != self.shown || place != self.place {
            let frames = framing != Framing::None;
            let was_beside = self.framing != Framing::None;
            let replaced = !frames
                && !was_beside
                && self
                    .place
                    .is_some_and(|(was, ..)| Some(was) != place.map(|(now, ..)| now));
            let closed = was_beside && !frames;
            self.keep_close_up =
                Framing::KeepCloseUp == if closed { self.framing } else { framing };
            self.idle = (closed || replaced).then_some(closed);
            self.shown = key;
            self.place = place;
            self.pending = frames;
            self.framing = framing;
            *dialog_height = 0.0;
        }
    }

    /// Notes that a dialog shows which frames only later, so nothing pans as if it closed.
    pub const fn shows_unframed(&mut self) {
        self.idle = None;
    }

    /// Asks the viewport to frame the scene beside a newly shown dialog once it has its height,
    /// or out from under the panels and the suggestion bar, while `bar` shows, once it closed.
    pub fn request(
        &mut self,
        viewport: &viewport::Viewport,
        layout: &workspace::Layout,
        draft: Option<uuid::Uuid>,
        dialog_height: f32,
        bar: bool,
    ) {
        if let Some(closed) = self.idle.take() {
            request_idle_fit(viewport, layout, bar, closed);
            self.keeps_close_up(viewport);
        }
        if dialog_height > 0.0 && std::mem::take(&mut self.pending) {
            request_fit(viewport, layout, draft, dialog_height);
            self.keeps_close_up(viewport);
            self.asked_height = dialog_height;
        } else if self.framing != Framing::None
            && dialog_height > 0.0
            && dialog_height.total_cmp(&self.asked_height).is_ne()
        {
            // A sheet grows to its short height a frame after it first shows.
            self.asked_height = dialog_height;
            let covers = covers(viewport, layout, dialog_height);
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    if let Some(waiting) = &mut s.inbox.fit_if_covered {
                        waiting.covers = covers;
                    }
                });
        }
        let resize = laid_out(viewport, layout)
            .then(|| self.resized(viewport.bounds().size()))
            .flatten();
        match resize {
            Some(Resize::Keyboard) if self.keyboard == Keyboard::Open => {
                self.replaced = false;
                viewport
                    .state
                    .with_plugin_state_mut(ModelingViewportState::keyboard_opened);
            }
            Some(Resize::Window) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.before_keyboard = None;
                    });
            }
            _ => {}
        }
        let closed = self.keyboard == Keyboard::Closed;
        if self.pending || !(closed || resize == Some(Resize::Window)) {
            return;
        }
        let covers = if self.framing == Framing::None {
            idle_covers(viewport, layout, bar)
        } else {
            let bar = bar.then(|| suggestion_bar_cover(viewport, layout, Some(dialog_height)));
            let mut covers = covers(viewport, layout, dialog_height);
            covers.extend(bar);
            covers
        };
        if closed {
            self.keyboard = Keyboard::Away;
            request_view_before_keyboard(viewport, covers, self.replaced);
        } else {
            request_resized_fit(viewport, covers);
        }
    }

    /// Lets the fit just asked for leave a close-up as it is when the dialog wants that.
    fn keeps_close_up(&self, viewport: &viewport::Viewport) {
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if let Some(fit) = &mut s.inbox.fit_if_covered {
                    fit.keep_close_up = self.keep_close_up;
                }
            });
    }

    /// How the view's size changed since the last call. A change of the height alone after a touch
    /// is the on-screen keyboard of a browser, which comes and goes.
    fn resized(&mut self, size: iced::Size) -> Option<Resize> {
        let was = std::mem::replace(&mut self.size, size);
        if was == size {
            return None;
        }
        let touched = was.width.total_cmp(&size.width).is_eq()
            && icara::pointer::last_kind() == icara::pointer::Kind::Touch;
        if !touched {
            self.full_height = size.height;
            self.keyboard = Keyboard::Away;
            return (was != iced::Size::ZERO).then_some(Resize::Window);
        }
        self.full_height = self.full_height.max(size.height);
        let open = size.height < self.full_height - KEYBOARD_HEIGHT;
        if open == (self.keyboard == Keyboard::Open) {
            return None;
        }
        self.keyboard = if open {
            Keyboard::Open
        } else {
            Keyboard::Closed
        };
        Some(Resize::Keyboard)
    }
}

/// Asks the viewport for the view from before the on-screen keyboard, out from under `covers`. Once
/// the dialog was `replaced` meanwhile that view is outdated, and the scene is framed as after a
/// dialog that closed.
fn request_view_before_keyboard(
    viewport: &viewport::Viewport,
    covers: Vec<iced::Rectangle>,
    replaced: bool,
) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            if !replaced {
                s.inbox.keyboard_closed = Some(covers);
                return;
            }
            s.view.before_keyboard = None;
            let fit = s.inbox.fit_if_covered.get_or_insert_with(|| FitIfCovered {
                zoom_out: true,
                pan_first: true,
                ..FitIfCovered::default()
            });
            fit.covers = covers;
            fit.closed = true;
        });
}

/// Asks the viewport to bring the scene out from under `covers` in a resized window, unless the
/// user placed the view. A request still waiting only learns the new `covers`.
fn request_resized_fit(viewport: &viewport::Viewport, covers: Vec<iced::Rectangle>) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            if let Some(waiting) = &mut s.inbox.fit_if_covered {
                waiting.covers = covers;
                return;
            }
            s.inbox.fit_if_covered = Some(FitIfCovered {
                covers,
                zoom_out: true,
                pan_first: true,
                resized: true,
                ..FitIfCovered::default()
            });
        });
}

/// Saves the camera of the data on screen for this user when it moved
/// since it opened, `stored` reading the saved view and `change` setting it.
pub fn save_view<M: module::Module, S>(
    cx: &mut workspace::Context<'_, S>,
    stored: impl FnOnce(&M::PersistentUserData) -> Option<SavedView>,
    change: impl FnOnce(SavedView) -> <M::PersistentUserData as module::DataSection>::Args,
) {
    let Some((view, default)) = cx
        .viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| (s.saved_view(), s.default_view()))
    else {
        return;
    };
    let Some(data) = cx.view.open_data_by_id::<M>(cx.data) else {
        return;
    };
    if stored(data.persistent_user)
        .unwrap_or(default)
        .same_as(&view)
    {
        return;
    }
    let mut cb = project::ChangeBuilder::from(&data);
    data.apply_persistent_user(change(view), &mut cb);
    cx.commit_user_state(cb);
}

/// How far the manipulator moved during its drag, next to the cursor, in `units`.
#[must_use]
pub fn drag_label<'a, M: 'a>(
    viewport: &viewport::Viewport,
    units: Units,
) -> Option<iced::Element<'a, M>> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let drag = state.tools.manipulator_drag.as_ref()?;
    let unit = match drag.handle {
        Handle::Ring(_) => Unit::Degree,
        Handle::Arrow(_) | Handle::Center => Unit::Millimeter,
    };
    let value = drag.value;
    let sign = if value > 0.0 { "+" } else { "" };
    let value = crate::ui::numbers::value_text(units, unit, value);
    let (gap, unit) = match (unit, units.angle) {
        (Unit::Degree, AngleUnit::Degree) => ("", "\u{b0}"),
        (Unit::Degree, AngleUnit::Radian) => (" ", "rad"),
        _ => (" ", units.length.suffix()),
    };
    let label = format!("{sign}{value}{gap}{unit}");
    let bounds = viewport.bounds();
    let at = state.view.cursor_position;
    Some(
        iced::widget::container(icara::tip(label))
            .padding(iced::Padding {
                top: bounds.y + at.y + 18.0,
                left: bounds.x + at.x + 14.0,
                right: 0.0,
                bottom: 0.0,
            })
            .into(),
    )
}

/// Gap between a value box and a panel it moves out from under.
const COVER_GAP_PX: f32 = 8.0;

/// The panels and floating buttons over the view a value box keeps clear of, in the window's pixels.
#[must_use]
pub fn box_covers(
    viewport: &viewport::Viewport,
    layout: &workspace::Layout,
    dialog_height: f32,
) -> Vec<(glam::Vec2, glam::Vec2)> {
    let bounds = viewport.bounds();
    let mut covers = covers(viewport, layout, dialog_height);
    if layout.bottom > 0.0 {
        covers.push(bottom_band(
            viewport,
            layout,
            Some(dialog_height),
            layout.bottom,
        ));
    }
    let card = layout.card.map(|Card { at: card, .. }| {
        let origin = glam::Vec2::new(
            bounds.x + layout.safe_area.left,
            bounds.y + layout.safe_area.top,
        );
        let min = origin + glam::Vec2::new(card.x, card.y);
        (min, min + glam::Vec2::new(card.width, card.height))
    });
    covers
        .into_iter()
        .map(|f| {
            let min = glam::Vec2::new(
                f.x.mul_add(bounds.width, bounds.x),
                f.y.mul_add(bounds.height, bounds.y),
            );
            (
                min,
                min + glam::Vec2::new(f.width * bounds.width, f.height * bounds.height),
            )
        })
        .chain(card)
        .collect()
}

/// Whether a box of `half` its size centered `at` overlaps none of the `covers`.
#[must_use]
pub fn is_clear(at: glam::Vec2, half: glam::Vec2, covers: &[(glam::Vec2, glam::Vec2)]) -> bool {
    covers.iter().all(|&(min, max)| {
        at.x + half.x <= min.x
            || at.x - half.x >= max.x
            || at.y + half.y <= min.y
            || at.y - half.y >= max.y
    })
}

/// The first of `spots` clear of the `covers`, else the clear spot nearest the first past them, between `low` and `high`.
#[must_use]
pub fn clear_spot(
    spots: [glam::Vec2; 2],
    half: glam::Vec2,
    covers: &[(glam::Vec2, glam::Vec2)],
    low: glam::Vec2,
    high: glam::Vec2,
) -> glam::Vec2 {
    let first = spots[0];
    let clear = |at: glam::Vec2| is_clear(at, half, covers);
    if let Some(at) = spots.into_iter().find(|&at| clear(at)) {
        return at;
    }
    let out_of = |at: glam::Vec2| {
        covers.iter().flat_map(move |&(min, max)| {
            [
                glam::Vec2::new(min.x - half.x - COVER_GAP_PX, at.y),
                glam::Vec2::new(max.x + half.x + COVER_GAP_PX, at.y),
                glam::Vec2::new(at.x, min.y - half.y - COVER_GAP_PX),
                glam::Vec2::new(at.x, max.y + half.y + COVER_GAP_PX),
            ]
        })
    };
    let moved: Vec<glam::Vec2> = spots.into_iter().flat_map(out_of).collect();
    let nearest = |spots: Vec<glam::Vec2>| {
        spots
            .iter()
            .copied()
            .chain(spots.iter().copied().flat_map(out_of))
            .filter(|&at| at.cmpge(low).all() && at.cmple(high).all() && clear(at))
            .min_by(|a, b| {
                a.distance_squared(first)
                    .total_cmp(&b.distance_squared(first))
            })
    };
    // Between two covers the gap to one of them may have no room.
    let tight = || nearest(moved.iter().map(|at| at.clamp(low, high)).collect());
    nearest(moved.clone()).or_else(tight).unwrap_or(first)
}
