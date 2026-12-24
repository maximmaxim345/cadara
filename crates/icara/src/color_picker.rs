//! A color picker: a field of saturation and value over a strip of hues.

use crate::theme::{INK, OUTLINE, PANEL, RADIUS_SM};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{tree, Tree};
use iced::advanced::{mouse, Clipboard, Shell, Widget};
use iced::gradient::Linear;
use iced::{touch, Background, Border, Color, Element, Event, Length, Point, Radians};
use iced::{Rectangle, Size, Vector};
use std::f32::consts::{FRAC_PI_2, PI};

const FIELD_HEIGHT: f32 = 112.0;
const STRIP_HEIGHT: f32 = 18.0;
const GAP: f32 = 8.0;
const MARK: f32 = 14.0;

/// A color by its hue in degrees and its saturation and value from 0 to 1, which keeps the hue of
/// a gray and of black.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    /// The color of 8 bit sRGB codes, taking the hue of `last` where the codes have none.
    #[must_use]
    pub fn from_rgb8(codes: [u8; 3], last: Self) -> Self {
        let [r, g, b] = codes.map(|c| f32::from(c) / 255.0);
        let high = r.max(g).max(b);
        let span = high - r.min(g).min(b);
        let hue = if span <= 0.0 {
            last.hue
        } else if r >= g && r >= b {
            60.0 * ((g - b) / span).rem_euclid(6.0)
        } else if g >= b {
            60.0 * ((b - r) / span + 2.0)
        } else {
            60.0 * ((r - g) / span + 4.0)
        };
        Self {
            hue,
            saturation: if high > 0.0 {
                span / high
            } else {
                last.saturation
            },
            value: high,
        }
    }

    /// The sRGB codes of the color, rounded to 8 bits.
    #[must_use]
    pub fn rgb8(self) -> [u8; 3] {
        // In 0 to 255 after the clamp, so the cast keeps the value.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        self.rgb()
            .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    fn rgb(self) -> [f32; 3] {
        [5.0, 3.0, 1.0].map(|n: f32| {
            let k = (n + self.hue / 60.0).rem_euclid(6.0);
            let part = k.min(4.0 - k).clamp(0.0, 1.0);
            self.value * self.saturation.mul_add(-part, 1.0)
        })
    }

    fn color(self) -> Color {
        let [r, g, b] = self.rgb();
        Color::from_rgb(r, g, b)
    }
}

/// A picker showing `color`, sending `on_change` of each color a press or a drag passes.
pub fn color_picker<'a, Message: 'a>(
    color: Hsv,
    on_change: impl Fn(Hsv) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(ColorPicker {
        color,
        on_change: Box::new(on_change),
    })
}

struct ColorPicker<'a, Message> {
    color: Hsv,
    on_change: Box<dyn Fn(Hsv) -> Message + 'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Area {
    Field,
    Strip,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    area: Area,
    finger: Option<touch::Finger>,
}

#[derive(Debug, Default)]
struct State {
    drag: Option<Drag>,
    /// How far the picker's coordinates lie from the window's.
    offset: Vector,
}

impl Area {
    fn bounds(self, picker: Rectangle) -> Rectangle {
        let (y, height) = match self {
            Self::Field => (0.0, FIELD_HEIGHT),
            Self::Strip => (FIELD_HEIGHT + GAP, STRIP_HEIGHT),
        };
        Rectangle {
            y: picker.y + y,
            height,
            ..picker
        }
    }

    fn color(self, at: Point, picker: Rectangle, color: Hsv) -> Hsv {
        let bounds = self.bounds(picker);
        let x = ((at.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
        let y = ((at.y - bounds.y) / bounds.height).clamp(0.0, 1.0);
        match self {
            Self::Field => Hsv {
                saturation: x,
                value: 1.0 - y,
                ..color
            },
            // The last hue would wrap to the first and jump the mark there.
            Self::Strip => Hsv {
                hue: (x * 360.0).min(359.9),
                ..color
            },
        }
    }
}

/// Where `event` happened in the window.
const fn window_position(event: &Event) -> Option<Point> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved { position })
        | Event::Touch(
            touch::Event::FingerPressed { position, .. }
            | touch::Event::FingerMoved { position, .. },
        ) => Some(*position),
        _ => None,
    }
}

fn quad(renderer: &mut iced::Renderer, bounds: Rectangle, background: impl Into<Background>) {
    renderer.fill_quad(
        Quad {
            bounds,
            border: Border {
                color: OUTLINE,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Quad::default()
        },
        background,
    );
}

fn mark(renderer: &mut iced::Renderer, center: Point, color: Color) {
    for (side, line, width, fill) in [
        (MARK, PANEL, 2.0, Some(color)),
        (MARK + 2.0, INK, 1.0, None),
    ] {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle {
                    x: center.x - side / 2.0,
                    y: center.y - side / 2.0,
                    width: side,
                    height: side,
                },
                border: Border {
                    color: line,
                    width,
                    radius: (side / 2.0).into(),
                },
                ..Quad::default()
            },
            fill.unwrap_or(Color::TRANSPARENT),
        );
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ColorPicker<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = FIELD_HEIGHT + GAP + STRIP_HEIGHT;
        layout::Node::new(limits.resolve(Length::Fill, height, Size::new(0.0, height)))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let full = |hue| {
            let color = Hsv {
                hue,
                saturation: 1.0,
                value: 1.0,
            };
            color.color()
        };
        let field = Area::Field.bounds(bounds);
        let gradient = |angle, stops: &[Color]| {
            #[allow(clippy::cast_precision_loss, reason = "at most eight stops")]
            let at = |n: usize| n as f32 / (stops.len() - 1) as f32;
            let colors = stops.iter().enumerate();
            colors.fold(Linear::new(Radians(angle)), |gradient, (n, color)| {
                gradient.add_stop(at(n), *color)
            })
        };
        let shade = gradient(PI, &[Color::TRANSPARENT, Color::BLACK]);
        quad(
            renderer,
            field,
            gradient(FRAC_PI_2, &[Color::WHITE, full(self.color.hue)]),
        );
        quad(renderer, field, shade);
        let strip = Area::Strip.bounds(bounds);
        let hues = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0].map(full);
        quad(renderer, strip, gradient(FRAC_PI_2, &hues));
        let along = |bounds: Rectangle, x: f32| x.mul_add(bounds.width, bounds.x);
        mark(
            renderer,
            Point::new(
                along(field, self.color.saturation),
                (1.0 - self.color.value).mul_add(field.height, field.y),
            ),
            self.color.color(),
        );
        mark(
            renderer,
            Point::new(along(strip, self.color.hue / 360.0), strip.center_y()),
            full(self.color.hue),
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let window = window_position(event);
        // The cursor is gone once a drag leaves the scrolled content, the window's position is not.
        if let (Some(at), Some(window)) = (cursor.position(), window) {
            state.offset = at - window;
        }
        let finger = match event {
            Event::Touch(
                touch::Event::FingerPressed { id, .. }
                | touch::Event::FingerMoved { id, .. }
                | touch::Event::FingerLifted { id, .. }
                | touch::Event::FingerLost { id, .. },
            ) => Some(*id),
            _ => None,
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if state.drag.is_none() =>
            {
                let pressed = cursor.position().and_then(|at| {
                    let mut areas = [Area::Field, Area::Strip].into_iter();
                    Some((at, areas.find(|a| a.bounds(bounds).contains(at))?))
                });
                if let Some((at, area)) = pressed {
                    state.drag = Some(Drag { area, finger });
                    shell.publish((self.on_change)(area.color(at, bounds, self.color)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                let drag = state.drag.filter(|drag| drag.finger == finger);
                if let Some((drag, window)) = drag.zip(window) {
                    let at = window + state.offset;
                    shell.publish((self.on_change)(drag.area.color(at, bounds, self.color)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.drag.is_some_and(|drag| drag.finger == finger) =>
            {
                state.drag = None;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let dragging = tree.state.downcast_ref::<State>().drag.is_some();
        if dragging || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}
