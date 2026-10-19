//! Line icons drawn as vector strokes.

use crate::theme::RADIUS_SM;
use iced::widget::canvas::{self, path::Arc, Frame, Geometry, Path, Stroke};
use iced::{mouse, Color, Element, Length, Point, Radians, Rectangle, Renderer, Theme};

/// Which line icon to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Person,
    Bulb,
    Graduate,
    Folder,
    Part,
    /// Two cubes, for assemblies.
    Assembly,
    Search,
    Recent,
    Book,
    Eye,
    /// An eye struck through, for hidden items.
    EyeHidden,
    /// Two chain links, for items that reference another document.
    Linked,
    /// A pushpin head on its needle, for grounded parts.
    Ground,
    /// A house, for returning to the home view.
    Home,
    /// Four corner brackets, for framing the view.
    Fit,
    /// A square seen face on with a sight at its center, for looking straight onto a plane.
    LookAt,
    /// A box with parallel edges, for the orthographic projection.
    Orthographic,
    /// A box narrowing into the distance, for the perspective projection.
    Perspective,
}

struct LineIcon {
    icon: Icon,
    color: Color,
}

/// A square line icon of `size` logical pixels.
#[must_use]
pub fn icon<'a, Message: 'a>(icon: Icon, size: f32, color: Color) -> Element<'a, Message> {
    canvas::Canvas::new(LineIcon { icon, color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

impl<Message> canvas::Program<Message> for LineIcon {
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
        let s = bounds.width.min(bounds.height);
        frame.stroke(
            &outline(self.icon, s),
            Stroke::default()
                .with_color(self.color)
                .with_width((s / 16.0).clamp(1.2, 2.0)),
        );
        vec![frame.into_geometry()]
    }
}

/// Strokes of `icon` scaled to a square of side `s`.
#[expect(clippy::too_many_lines, reason = "one match draws every icon")]
fn outline(icon: Icon, s: f32) -> Path {
    let p = |x: f32, y: f32| Point::new(x * s, y * s);
    let arc = |b: &mut canvas::path::Builder, x: f32, y: f32, r: f32, from: f32, to: f32| {
        b.arc(Arc {
            center: p(x, y),
            radius: r * s,
            start_angle: Radians(from),
            end_angle: Radians(to),
        });
    };
    let pi = std::f32::consts::PI;
    Path::new(|b| match icon {
        Icon::Person => {
            b.circle(p(0.5, 0.32), 0.2 * s);
            b.move_to(p(0.12, 0.95));
            arc(b, 0.5, 0.95, 0.38, pi, 2.0 * pi);
        }
        Icon::Bulb => {
            b.move_to(p(0.38, 0.7));
            arc(b, 0.5, 0.38, 0.28, 0.75 * pi, 2.25 * pi);
            b.line_to(p(0.62, 0.7));
            b.close();
            for y in [0.8, 0.88, 0.96] {
                b.move_to(p(0.39, y));
                b.line_to(p(0.61, y));
            }
        }
        Icon::Graduate => {
            b.move_to(p(0.1, 0.18));
            b.line_to(p(0.5, 0.05));
            b.line_to(p(0.9, 0.18));
            b.line_to(p(0.5, 0.3));
            b.close();
            b.move_to(p(0.14, 0.2));
            b.line_to(p(0.14, 0.38));
            b.circle(p(0.5, 0.42), 0.16 * s);
            b.move_to(p(0.14, 0.95));
            arc(b, 0.5, 0.95, 0.36, pi, 2.0 * pi);
            b.move_to(p(0.36, 0.64));
            b.line_to(p(0.5, 0.74));
            b.line_to(p(0.64, 0.64));
        }
        Icon::Folder => {
            b.move_to(p(0.08, 0.82));
            b.line_to(p(0.08, 0.2));
            b.line_to(p(0.38, 0.2));
            b.line_to(p(0.46, 0.3));
            b.line_to(p(0.92, 0.3));
            b.line_to(p(0.92, 0.82));
            b.close();
        }
        Icon::Part => {
            b.move_to(p(0.5, 0.1));
            b.line_to(p(0.88, 0.3));
            b.line_to(p(0.88, 0.72));
            b.line_to(p(0.5, 0.92));
            b.line_to(p(0.12, 0.72));
            b.line_to(p(0.12, 0.3));
            b.close();
            b.move_to(p(0.12, 0.3));
            b.line_to(p(0.5, 0.5));
            b.line_to(p(0.88, 0.3));
            b.move_to(p(0.5, 0.5));
            b.line_to(p(0.5, 0.92));
        }
        Icon::Assembly => {
            small_cube(b, s, (0.03, 0.38));
            small_cube(b, s, (0.51, 0.12));
        }
        Icon::Search => {
            b.circle(p(0.42, 0.42), 0.28 * s);
            b.move_to(p(0.62, 0.62));
            b.line_to(p(0.9, 0.9));
        }
        Icon::Recent => {
            b.move_to(p(0.14, 0.3));
            arc(b, 0.5, 0.5, 0.38, 1.15 * pi, 3.0 * pi);
            b.move_to(p(0.08, 0.2));
            b.line_to(p(0.14, 0.34));
            b.line_to(p(0.28, 0.3));
            b.move_to(p(0.5, 0.28));
            b.line_to(p(0.5, 0.52));
            b.line_to(p(0.66, 0.62));
        }
        Icon::Eye | Icon::EyeHidden => eye(b, s, icon == Icon::EyeHidden),
        Icon::Linked => {
            for x in [0.06, 0.42] {
                b.rounded_rectangle(
                    p(x, 0.3),
                    iced::Size::new(0.52 * s, 0.4 * s),
                    (0.2 * s).into(),
                );
            }
        }
        Icon::Ground => {
            b.circle(p(0.5, 0.3), 0.2 * s);
            b.move_to(p(0.5, 0.5));
            b.line_to(p(0.5, 0.95));
        }
        Icon::Home => {
            b.move_to(p(0.1, 0.5));
            b.line_to(p(0.5, 0.14));
            b.line_to(p(0.9, 0.5));
            b.move_to(p(0.22, 0.4));
            b.line_to(p(0.22, 0.88));
            b.line_to(p(0.78, 0.88));
            b.line_to(p(0.78, 0.4));
            b.move_to(p(0.42, 0.88));
            b.line_to(p(0.42, 0.64));
            b.line_to(p(0.58, 0.64));
            b.line_to(p(0.58, 0.88));
        }
        Icon::Fit => {
            for (x, y, dx, dy) in [
                (0.1, 0.1, 0.25, 0.25),
                (0.9, 0.1, -0.25, 0.25),
                (0.9, 0.9, -0.25, -0.25),
                (0.1, 0.9, 0.25, -0.25),
            ] {
                b.move_to(p(x + dx, y));
                b.line_to(p(x, y));
                b.line_to(p(x, y + dy));
            }
            b.rectangle(p(0.36, 0.36), iced::Size::new(0.28 * s, 0.28 * s));
        }
        Icon::LookAt => {
            b.rectangle(p(0.14, 0.14), iced::Size::new(0.72 * s, 0.72 * s));
            b.circle(p(0.5, 0.5), 0.14 * s);
            for (x0, y0, x1, y1) in [
                (0.5, 0.26, 0.5, 0.36),
                (0.5, 0.64, 0.5, 0.74),
                (0.26, 0.5, 0.36, 0.5),
                (0.64, 0.5, 0.74, 0.5),
            ] {
                b.move_to(p(x0, y0));
                b.line_to(p(x1, y1));
            }
        }
        Icon::Orthographic => {
            b.rectangle(p(0.1, 0.34), iced::Size::new(0.52 * s, 0.52 * s));
            b.move_to(p(0.1, 0.34));
            b.line_to(p(0.38, 0.12));
            b.line_to(p(0.9, 0.12));
            b.line_to(p(0.9, 0.64));
            b.line_to(p(0.62, 0.86));
            b.move_to(p(0.62, 0.34));
            b.line_to(p(0.9, 0.12));
        }
        Icon::Perspective => {
            b.rectangle(p(0.08, 0.3), iced::Size::new(0.6 * s, 0.6 * s));
            b.move_to(p(0.08, 0.3));
            b.line_to(p(0.56, 0.12));
            b.line_to(p(0.86, 0.12));
            b.line_to(p(0.86, 0.42));
            b.line_to(p(0.68, 0.9));
            b.move_to(p(0.68, 0.3));
            b.line_to(p(0.86, 0.12));
        }
        Icon::Book => {
            b.move_to(p(0.5, 0.25));
            b.line_to(p(0.5, 0.88));
            b.move_to(p(0.5, 0.25));
            b.line_to(p(0.1, 0.18));
            b.line_to(p(0.1, 0.8));
            b.line_to(p(0.5, 0.88));
            b.line_to(p(0.9, 0.8));
            b.line_to(p(0.9, 0.18));
            b.close();
        }
    })
}

/// A cube 0.46 wide and 0.5 high with its top left corner at `corner`, in units of `s`.
fn small_cube(b: &mut canvas::path::Builder, s: f32, corner: (f32, f32)) {
    let p = |dx: f32, dy: f32| {
        Point::new(
            dx.mul_add(0.46, corner.0) * s,
            dy.mul_add(0.5, corner.1) * s,
        )
    };
    b.move_to(p(0.5, 0.0));
    b.line_to(p(1.0, 0.25));
    b.line_to(p(1.0, 0.75));
    b.line_to(p(0.5, 1.0));
    b.line_to(p(0.0, 0.75));
    b.line_to(p(0.0, 0.25));
    b.close();
    b.move_to(p(0.0, 0.25));
    b.line_to(p(0.5, 0.5));
    b.line_to(p(1.0, 0.25));
    b.move_to(p(0.5, 0.5));
    b.line_to(p(0.5, 1.0));
}

fn eye(b: &mut canvas::path::Builder, s: f32, struck: bool) {
    let p = |x: f32, y: f32| Point::new(x * s, y * s);
    b.move_to(p(0.06, 0.5));
    b.quadratic_curve_to(p(0.5, 0.12), p(0.94, 0.5));
    b.quadratic_curve_to(p(0.5, 0.88), p(0.06, 0.5));
    b.circle(p(0.5, 0.5), 0.15 * s);
    if struck {
        b.move_to(p(0.14, 0.88));
        b.line_to(p(0.86, 0.12));
    }
}

/// Visibility toggle without chrome: an open eye, or a struck one while
/// `hidden`. Inert in [`DISABLED_INK`] without `on_press`.
///
/// [`DISABLED_INK`]: crate::theme::DISABLED_INK
pub fn eye_toggle<'a, Message: Clone + 'a>(
    hidden: bool,
    on_press: Option<Message>,
) -> iced::widget::Button<'a, Message> {
    let color = if on_press.is_some() {
        crate::theme::INK
    } else {
        crate::theme::DISABLED_INK
    };
    let glyph = if hidden { Icon::EyeHidden } else { Icon::Eye };
    iced::widget::button(icon(glyph, 20.0, color))
        .style(|_theme, _status| iced::widget::button::Style::default())
        .padding(0)
        .on_press_maybe(on_press)
}

/// Borderless button showing a line icon, pressed in while `active`.
pub fn icon_toggle<'a, Message: Clone + 'a>(
    glyph: Icon,
    active: bool,
    on_press: Option<Message>,
) -> iced::widget::Button<'a, Message> {
    iced::widget::button(icon(glyph, 20.0, crate::theme::INK))
        .style(move |_theme, status| crate::theme::button_style(status, active, 0.0, RADIUS_SM))
        .padding([4, 6])
        .on_press_maybe(on_press)
}
