//! The box a drag selects with, and the hold that starts one, drawn over the view.

use icara::theme::{ACCENT, INK, SUCCESS};
use icara::Tool;
use iced::widget::canvas::{self, path::Arc, Frame, Geometry, LineDash, Path, Stroke};
use iced::{mouse, Color, Point, Radians, Rectangle, Renderer, Size, Theme, Vector};
use modeling_workspace::viewport::state::ModelingViewportState;

use crate::tool_help::{BOX_SELECT, SELECT};

/// Half the side of the dashed square a hold shows.
const HOLD_SQUARE_PX: f32 = 8.0;
/// Radius of the ring that fills during a hold.
const HOLD_RING_PX: f32 = 16.0;
/// Radius of the dots on the box's corners.
const CORNER_PX: f32 = 4.0;
/// How strongly the box tints what lies behind it.
const FILL_ALPHA: f32 = 0.12;

/// What the overlay shows, in window coordinates.
#[derive(Debug, Clone, Copy)]
enum BoxLayer {
    /// A held press and how far its ring filled.
    Hold { at: Point, filled: f32 },
    /// A box from its first corner to the one the pointer drags, crossing when dragged left.
    Box {
        from: Point,
        to: Point,
        crossing: bool,
    },
}

/// The box or the hold on the view of `viewport`, `None` while neither shows.
#[must_use]
pub fn overlay<'a, M: 'a>(viewport: &viewport::Viewport) -> Option<iced::Element<'a, M>> {
    let now = iced::time::Instant::now();
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let layer = match (&state.tools.box_drag, state.tools.box_hold) {
        (Some(drag), _) => BoxLayer::Box {
            from: drag.from,
            to: drag.to,
            crossing: drag.crossing(),
        },
        (None, Some(hold)) if hold.shows(now) => BoxLayer::Hold {
            at: hold.from,
            filled: hold.filled(now),
        },
        _ => return None,
    };
    Some(
        canvas::Canvas::new(layer)
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into(),
    )
}

/// Drops the box being dragged. `false` when none is.
pub fn cancel_box(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(ModelingViewportState::cancel_box)
        .unwrap_or_default()
}

/// Ends Box select chosen for the next drag. `false` when it wasn't.
#[allow(
    clippy::must_use_candidate,
    reason = "most callers only end it, Esc alone asks whether it waited"
)]
pub fn end_box_next(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            std::mem::take(&mut s.inbox.box_next)
        })
        .unwrap_or_default()
}

/// Whether Box select waits for the next drag.
#[must_use]
pub fn waiting(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .plugin_state::<ModelingViewportState>()
        .is_some_and(|s| s.inbox.box_next)
}

/// The box state of `state` for the debug driver's `dump`.
#[cfg(debug_driver)]
#[must_use]
pub fn dump(state: &ModelingViewportState) -> String {
    let now = iced::time::Instant::now();
    let drag = state.tools.box_drag.as_ref().map(|drag| {
        let picks = &drag.picks;
        format!(
            "{:?} crossing={} picks={} parts={} sketch={} regions={} curves={} points={}",
            drag.rect(),
            drag.crossing(),
            picks.picks.len(),
            picks.parts.len(),
            picks.sketch.len(),
            picks.regions.len(),
            picks.curves.len(),
            picks.points.len(),
        )
    });
    format!(
        "debug dump box: next={} hold={:?} drag={drag:?}",
        state.inbox.box_next,
        state
            .tools
            .box_hold
            .map(|hold| (hold.from, hold.empty, hold.armed(now))),
    )
}

impl<M> canvas::Program<M> for BoxLayer {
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
        let origin = Vector::new(bounds.x, bounds.y);
        match *self {
            Self::Hold { at, filled } => {
                let at = at - origin;
                let side = 2.0 * HOLD_SQUARE_PX;
                let square = Path::rectangle(
                    at - Vector::new(HOLD_SQUARE_PX, HOLD_SQUARE_PX),
                    Size::new(side, side),
                );
                frame.stroke(&square, dashed(INK, 1.5, &[3.0, 3.0]));
                frame.fill(&Path::circle(at, 2.5), INK);
                frame.stroke(
                    &Path::circle(at, HOLD_RING_PX),
                    Stroke::default()
                        .with_color(faded(ACCENT, 0.25))
                        .with_width(3.0),
                );
                let start = -std::f32::consts::FRAC_PI_2;
                let ring = Path::new(|b| {
                    b.arc(Arc {
                        center: at,
                        radius: HOLD_RING_PX,
                        start_angle: Radians(start),
                        end_angle: Radians(filled.mul_add(std::f32::consts::TAU, start)),
                    });
                });
                frame.stroke(&ring, Stroke::default().with_color(ACCENT).with_width(3.0));
            }
            Self::Box { from, to, crossing } => {
                let (from, to) = (from - origin, to - origin);
                let color = if crossing { SUCCESS } else { ACCENT };
                let corner = Point::new(from.x.min(to.x), from.y.min(to.y));
                let size = Size::new((to.x - from.x).abs(), (to.y - from.y).abs());
                let rect = Path::rectangle(corner, size);
                frame.fill(&rect, faded(color, FILL_ALPHA));
                let outline = if crossing {
                    dashed(color, 1.5, &[6.0, 4.0])
                } else {
                    Stroke::default().with_color(color).with_width(1.5)
                };
                frame.stroke(&rect, outline);
                frame.fill(&Path::circle(from, CORNER_PX), INK);
                frame.fill(&Path::circle(to, CORNER_PX), color);
            }
        }
        vec![frame.into_geometry()]
    }
}

fn dashed(color: Color, width: f32, segments: &'static [f32]) -> Stroke<'static> {
    Stroke {
        line_dash: LineDash {
            segments,
            offset: 0,
        },
        ..Stroke::default().with_color(color).with_width(width)
    }
}

const fn faded(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

/// The `Select` button leading a workspace's first group, pressed while no tool is armed, its
/// menu holding `Box select`, checked while the next drag draws a box.
pub fn select_tool<M: Clone>(
    idle: bool,
    on_press: Option<M>,
    box_select: Option<M>,
    boxing: bool,
) -> Tool<M> {
    Tool::new(icara::Icon::Select, "Select", false, on_press.clone())
        .pressed(idle)
        .key("Esc")
        .help(Some(SELECT))
        .variants(vec![
            icara::menu_item("Select", on_press)
                .icon(icara::Icon::Select)
                .help(Some(SELECT))
                .checked(!boxing),
            icara::menu_item("Box select", box_select)
                .icon(icara::Icon::BoxSelect)
                .help(Some(BOX_SELECT))
                .checked(boxing),
        ])
}
