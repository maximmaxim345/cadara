//! The picture of the plate in the Print dialog, whose faces take clicks.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "pixels, colors and the counts of faces fit every number here"
)]

use iced::advanced::image::Handle;
use iced::time::{Duration, Instant};
use iced::widget::canvas::{self, Frame, Geometry, Image};
use iced::{mouse, touch, window, Point, Rectangle, Renderer, Theme, Vector};
use model_io::print::{Printable, Printer};
use nalgebra::Vector3;
use occara::step::Location;
use std::cell::{RefCell, RefMut};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Pixels of the picture per logical one, which smooths its edges on a plain screen.
const DENSITY: f32 = 2.0;
/// Fill of a part, the blue grey of the view.
const PART: [f32; 3] = [168.0, 176.0, 214.0];
/// Fill of a part the printer has no room for.
const TOO_LARGE: [f32; 3] = [226.0, 140.0, 132.0];
/// What a face under the pointer and a highlighted part mix in.
const ACCENT: [f32; 3] = [77.0, 140.0, 230.0];
const PLATE: [f32; 3] = [222.0, 222.0, 216.0];
const GRID: [f32; 3] = [196.0, 196.0, 190.0];
const RIM: [f32; 3] = [110.0, 110.0, 106.0];
const EDGE: [f32; 3] = [60.0, 62.0, 78.0];
/// Travel of a press that still counts as a click, for the mouse and for a finger.
const SLOP: (f32, f32) = (4.0, 10.0);
/// How far a turn takes the eye, in radians per pixel.
const TURN: f32 = 0.01;
const MAX_ZOOM: f32 = 20.0;
/// How long after the last step of the wheel the picture stays coarse.
const WHEEL_RESTS: Duration = Duration::from_millis(150);

/// A body where it stands on the plate.
#[derive(Debug, Clone)]
pub struct Standing {
    pub body: Arc<Printable>,
    pub location: Location,
    /// The printer has no room for it.
    pub beyond: bool,
    pub highlighted: bool,
}

/// The plate and what stands on it.
#[derive(Debug, Clone)]
pub struct Picture {
    /// Changes with the shape of a body.
    pub revision: usize,
    pub printer: Printer,
    pub bodies: Vec<Standing>,
}

impl Picture {
    /// The picture `height` high, sending `on_click` of the body and its face a click hits.
    pub fn view<'a, M: 'a>(
        self,
        height: f32,
        on_click: Option<impl Fn(usize, usize) -> M + 'a>,
    ) -> iced::Element<'a, M> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut highlights = std::collections::hash_map::DefaultHasher::new();
        let Printer {
            width,
            depth,
            height: _,
        } = self.printer;
        self.revision.hash(&mut hasher);
        for value in [width, depth] {
            value.to_bits().hash(&mut hasher);
        }
        for body in &self.bodies {
            Arc::as_ptr(&body.body).hash(&mut hasher);
            for value in body.location.iter().flatten() {
                value.to_bits().hash(&mut hasher);
            }
            body.beyond.hash(&mut hasher);
            body.highlighted.hash(&mut highlights);
        }
        canvas::Canvas::new(Program {
            key: hasher.finish(),
            highlights: highlights.finish(),
            picture: self,
            on_click,
        })
        .width(iced::Length::Fill)
        .height(height)
        .into()
    }

    /// The middle of what stands on the plate and how far it reaches from there.
    fn extent(&self) -> Extent {
        let plate = Vector3::new(self.printer.width, self.printer.depth, 0.0);
        let mut min = Vector3::repeat(f64::INFINITY);
        let mut max = Vector3::repeat(f64::NEG_INFINITY);
        for body in &self.bodies {
            // The box of the turned body, from where its corners come to lie.
            for vertex in &body.body.vertices {
                let at = placed(&body.location, vertex);
                min = min.inf(&at);
                max = max.sup(&at);
            }
        }
        if self.bodies.is_empty() {
            return (plate / 2.0, plate.norm() / 2.0);
        }
        ((min + max) / 2.0, (max - min).norm() / 2.0)
    }
}

/// The middle of something and how far it reaches from there.
type Extent = (Vector3<f64>, f64);

/// `vertex` of a body placed at `location`.
fn placed(location: &Location, vertex: &Vector3<f64>) -> Vector3<f64> {
    Vector3::from(
        location
            .map(|[a, b, c, d]| a.mul_add(vertex.x, b.mul_add(vertex.y, c.mul_add(vertex.z, d)))),
    )
}

/// Where the plate is seen from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Eye {
    /// Around the vertical and over the plate, in radians.
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// How far the middle lies off the picture's, in logical pixels.
    pan: Vector,
}

impl Default for Eye {
    fn default() -> Self {
        Self {
            yaw: -1.15,
            pitch: 0.7,
            zoom: 1.0,
            pan: Vector::ZERO,
        }
    }
}

/// How the plate's millimetres become pixels.
#[derive(Debug, Clone, Copy)]
struct Projection {
    right: Vector3<f64>,
    up: Vector3<f64>,
    toward: Vector3<f64>,
    middle: Vector3<f64>,
    /// Pixels per millimetre.
    scale: f64,
    /// The pixel `middle` shows at.
    center: [f64; 2],
}

impl Projection {
    fn new(eye: Eye, (middle, reach): Extent, size: iced::Size) -> Self {
        let (yaw, pitch) = (f64::from(eye.yaw), f64::from(eye.pitch));
        let toward = Vector3::new(
            pitch.cos() * yaw.cos(),
            pitch.cos() * yaw.sin(),
            pitch.sin(),
        );
        let right = Vector3::new(-yaw.sin(), yaw.cos(), 0.0);
        Self {
            right,
            up: toward.cross(&right),
            toward,
            middle,
            scale: fitting(reach, size) * f64::from(eye.zoom),
            center: [
                f64::from(size.width / 2.0 + eye.pan.x),
                f64::from(size.height / 2.0 + eye.pan.y),
            ],
        }
    }

    /// The pixel `point` shows at, and how near to the eye it is.
    fn project(&self, point: &Vector3<f64>) -> [f64; 3] {
        let from = point - self.middle;
        [
            self.right.dot(&from).mul_add(self.scale, self.center[0]),
            (-self.up.dot(&from)).mul_add(self.scale, self.center[1]),
            self.toward.dot(&from),
        ]
    }

    /// The point of the plate the pixel shows.
    fn on_plate(&self, x: f64, y: f64) -> Vector3<f64> {
        let across = (x - self.center[0]) / self.scale;
        let up = (self.center[1] - y) / self.scale;
        let at = self.middle + self.right * across + self.up * up;
        at - self.toward * (at.z / self.toward.z)
    }
}

/// The scale at which what reaches `reach` millimetres from the middle fills a picture of `size`.
fn fitting(reach: f64, size: iced::Size) -> f64 {
    // Seen from above, what lies on a plate is wider than high.
    let room = f64::from(size.width).min(f64::from(size.height) / 0.8);
    0.47 * room / reach.max(1.0)
}

/// The face each pixel shows.
#[derive(Debug, Default)]
struct Raster {
    width: usize,
    /// The body and its face, none where only the plate or nothing shows.
    faces: Vec<Option<(u32, u32)>>,
    shades: Vec<f32>,
}

impl Raster {
    fn of(picture: &Picture, projection: &Projection, width: usize, height: usize) -> Self {
        let light = Vector3::new(0.35, -0.75, 1.1).normalize();
        let mut raster = Self {
            width,
            faces: vec![None; width * height],
            shades: vec![0.0; width * height],
        };
        let mut depths = vec![f64::NEG_INFINITY; width * height];
        for (index, body) in picture.bodies.iter().enumerate() {
            let corners: Vec<Vector3<f64>> = (body.body.vertices.iter())
                .map(|vertex| placed(&body.location, vertex))
                .collect();
            let pixels: Vec<[f64; 3]> = corners.iter().map(|c| projection.project(c)).collect();
            for (triangle, face) in body.body.triangles.iter().zip(&body.body.faces) {
                let [a, b, c] = triangle.map(|corner| pixels[corner]);
                // Counterclockwise from outside, so a triangle seen from inside turns the other
                // way, and Y points down here.
                let turn = (b[0] - a[0]).mul_add(c[1] - a[1], -(c[0] - a[0]) * (b[1] - a[1]));
                if turn > -1e-9 {
                    continue;
                }
                let least = |axis: usize| a[axis].min(b[axis]).min(c[axis]).floor().max(0.0);
                let most = |axis: usize, end: usize| {
                    let most = a[axis].max(b[axis]).max(c[axis]).ceil().max(0.0) as usize;
                    most.min(end)
                };
                let [first, second, third] = triangle.map(|corner| corners[corner]);
                let normal = (second - first).cross(&(third - first)).normalize();
                let shade = normal.dot(&light).max(0.0).mul_add(0.42, 0.62) as f32;
                for y in least(1) as usize..most(1, height) {
                    for x in least(0) as usize..most(0, width) {
                        let at = [x as f64 + 0.5, y as f64 + 0.5];
                        let weight = |u: [f64; 3], v: [f64; 3]| {
                            (v[0] - u[0]).mul_add(at[1] - u[1], -(v[1] - u[1]) * (at[0] - u[0]))
                                / turn
                        };
                        let [ka, kb, kc] = [weight(b, c), weight(c, a), weight(a, b)];
                        if ka < 0.0 || kb < 0.0 || kc < 0.0 {
                            continue;
                        }
                        let depth = ka.mul_add(a[2], kb.mul_add(b[2], kc * c[2]));
                        let pixel = y * width + x;
                        if depth > depths[pixel] {
                            depths[pixel] = depth;
                            raster.faces[pixel] = Some((index as u32, *face as u32));
                            raster.shades[pixel] = shade;
                        }
                    }
                }
            }
        }
        raster
    }

    /// The colors of the picture, the face `hovered` lit up and the lines drawn with `ink` of
    /// their color.
    fn colored(
        &self,
        picture: &Picture,
        projection: &Projection,
        ink: f32,
        hovered: Option<(u32, u32)>,
    ) -> Vec<u8> {
        let plate = PlateLines::new(picture.printer, projection, ink);
        let mut pixels = Vec::with_capacity(self.faces.len() * 4);
        for (pixel, shown) in self.faces.iter().enumerate() {
            let (x, y) = (pixel % self.width, pixel / self.width);
            let color = match shown {
                Some((body, face)) => {
                    let ends = |other: Option<&Option<(u32, u32)>>| {
                        other.is_some_and(|other| other != shown)
                    };
                    let right = (x + 1 < self.width).then(|| self.faces.get(pixel + 1));
                    let edge = ends(right.flatten()) || ends(self.faces.get(pixel + self.width));
                    let standing = &picture.bodies[*body as usize];
                    let fill = if standing.beyond { TOO_LARGE } else { PART };
                    let lit = if hovered == Some((*body, *face)) {
                        0.65
                    } else if standing.highlighted {
                        0.35
                    } else {
                        0.0
                    };
                    let shade = self.shades[pixel];
                    let shown = mixed(fill, ACCENT, lit).map(|channel| channel * shade);
                    Some(mixed(shown, EDGE, if edge { ink } else { 0.0 }))
                }
                None => plate.color(projection.on_plate(x as f64 + 0.5, y as f64 + 0.5)),
            };
            match color {
                Some(color) => {
                    pixels.extend(color.map(|channel| channel.round().clamp(0.0, 255.0) as u8));
                    pixels.push(255);
                }
                None => pixels.extend([0; 4]),
            }
        }
        pixels
    }
}

/// `from` with `part` of the way to `to`.
fn mixed(from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
    std::array::from_fn(|i| (to[i] - from[i]).mul_add(part, from[i]))
}

/// The plate with its lines, a pixel wide at any scale.
struct PlateLines {
    rim: [f32; 3],
    grid: [f32; 3],
    printer: Printer,
    /// Millimetres along the width and the depth a pixel spans at most.
    pixel: [f64; 2],
    /// Millimetres between two lines.
    step: f64,
}

impl PlateLines {
    fn new(printer: Printer, projection: &Projection, ink: f32) -> Self {
        let at = projection.on_plate(0.0, 0.0);
        let across = projection.on_plate(1.0, 0.0) - at;
        let down = projection.on_plate(0.0, 1.0) - at;
        let pixel = [across.x.hypot(down.x), across.y.hypot(down.y)];
        let coarse = pixel[0].max(pixel[1]) > 1.5;
        Self {
            rim: mixed(PLATE, RIM, ink),
            grid: mixed(PLATE, GRID, ink),
            printer,
            pixel,
            step: if coarse { 50.0 } else { 10.0 },
        }
    }

    fn color(&self, at: Vector3<f64>) -> Option<[f32; 3]> {
        let Printer { width, depth, .. } = self.printer;
        let [px, py] = self.pixel;
        let outside = |along: f64, end: f64, pixel: f64| along < -pixel || along > end + pixel;
        if outside(at.x, width, px) || outside(at.y, depth, py) {
            return None;
        }
        let rim = |along: f64, end: f64, pixel: f64| along < pixel || along > end - pixel;
        if rim(at.x, width, px) || rim(at.y, depth, py) {
            return Some(self.rim);
        }
        let line = |along: f64, pixel: f64| {
            (along / self.step).round().mul_add(-self.step, along).abs() < 0.6 * pixel
        };
        Some(if line(at.x, px) || line(at.y, py) {
            self.grid
        } else {
            PLATE
        })
    }
}

/// What a picture was last drawn from and how it looks.
#[derive(Debug)]
struct Drawn {
    key: u64,
    eye: Eye,
    size: iced::Size,
    /// Pixels per logical one.
    density: f32,
    raster: Raster,
    projection: Projection,
    /// The picture with what it was lit up for, none before it is shown.
    image: Option<(Lit, Handle)>,
}

/// The face under the pointer and which parts are highlighted, which color the raster anew.
type Lit = (Option<(u32, u32)>, u64);

/// A finger that went down in the picture.
#[derive(Debug)]
struct Finger {
    id: touch::Finger,
    /// Where it is in the picture.
    at: Point,
    /// Where it is in the window, which a scrolled dialog shows elsewhere than it lays it out, so
    /// only how far it moves counts.
    window: Point,
}

/// Where the picture is seen from and what presses it.
#[derive(Debug, Default)]
struct State {
    eye: Eye,
    /// The button or first finger went down here, and turned the plate when `true`.
    pressed: Option<(Point, bool)>,
    /// Where the pointer that turns the plate was last.
    last: Point,
    fingers: Vec<Finger>,
    /// When the wheel last zoomed, until it rests.
    rolled: Option<Instant>,
    extent: RefCell<Option<(u64, Extent)>>,
    drawn: RefCell<Option<Drawn>>,
}

struct Program<F> {
    /// What the raster is made of.
    key: u64,
    highlights: u64,
    picture: Picture,
    on_click: Option<F>,
}

impl<F> Program<F> {
    /// The middle and reach of what stands on the plate, read once per picture.
    fn extent(&self, state: &State) -> Extent {
        let mut extent = state.extent.borrow_mut();
        match *extent {
            Some((key, known)) if key == self.key => known,
            _ => extent.insert((self.key, self.picture.extent())).1,
        }
    }

    /// Zooms by `factor` around the point `at` of the picture, out to the whole plate at most.
    fn zoom(&self, state: &mut State, factor: f32, at: Point, size: iced::Size) {
        let (_, reach) = self.extent(state);
        let whole = self.picture.printer.width.hypot(self.picture.printer.depth);
        let least = (reach / whole.max(1.0)).min(1.0) as f32;
        let before = state.eye.zoom;
        state.eye.zoom = (before * factor).clamp(least, MAX_ZOOM);
        let factor = state.eye.zoom / before;
        let from = at - Point::new(size.width / 2.0, size.height / 2.0);
        state.eye.pan = from - (from - state.eye.pan) * factor;
    }

    /// The picture as it shows in `bounds` now, drawn again only after a change.
    fn drawn<'s>(&self, state: &'s State, bounds: Rectangle) -> RefMut<'s, Drawn> {
        // Coarser while it moves, so it follows the pointer also with many triangles.
        let turns = state.pressed.is_some_and(|(_, turned)| turned) || state.rolled.is_some();
        let density = if turns { 1.0 } else { DENSITY };
        let size = iced::Size::new(
            (bounds.width * density).round().max(1.0),
            (bounds.height * density).round().max(1.0),
        );
        let mut drawn = state.drawn.borrow_mut();
        let current =
            |drawn: &Drawn| drawn.key == self.key && drawn.eye == state.eye && drawn.size == size;
        if !drawn.as_ref().is_some_and(current) {
            let eye = Eye {
                pan: state.eye.pan * density,
                ..state.eye
            };
            let projection = Projection::new(eye, self.extent(state), size);
            let raster = Raster::of(
                &self.picture,
                &projection,
                size.width as usize,
                size.height as usize,
            );
            *drawn = Some(Drawn {
                key: self.key,
                eye: state.eye,
                size,
                density,
                raster,
                projection,
                image: None,
            });
        }
        RefMut::map(drawn, |drawn| drawn.as_mut().expect("it was just drawn"))
    }

    /// The body and its face under the point `at` of the picture.
    fn hit(&self, state: &State, bounds: Rectangle, at: Point) -> Option<(u32, u32)> {
        let drawn = self.drawn(state, bounds);
        let raster = &drawn.raster;
        let [x, y] = [at.x, at.y].map(|v| (v * drawn.density).max(0.0) as usize);
        if x >= raster.width {
            return None;
        }
        *raster.faces.get(y * raster.width + x)?
    }

    /// The flat face under the pointer, which a click puts down.
    fn hovered(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<(u32, u32)> {
        if self.on_click.is_none() || state.pressed.is_some() {
            return None;
        }
        let (body, face) = self.hit(state, bounds, cursor.position_in(bounds)?)?;
        let standing = self.picture.bodies.get(body as usize)?;
        let flat = standing.body.is_flat(face as usize);
        flat.then_some((body, face))
    }

    fn turn(state: &mut State, to: Point) {
        let by = to - state.last;
        state.last = to;
        state.eye.yaw = by.x.mul_add(-TURN, state.eye.yaw);
        state.eye.pitch = by.y.mul_add(TURN, state.eye.pitch).clamp(0.12, 1.55);
    }
}

fn spread(fingers: &[Finger]) -> Option<(Point, f32)> {
    let [Finger { at: a, .. }, Finger { at: b, .. }, ..] = fingers else {
        return None;
    };
    let middle = Point::new(f32::midpoint(a.x, b.x), f32::midpoint(a.y, b.y));
    Some((middle, a.distance(*b)))
}

fn redraw_captured<M>() -> canvas::Action<M> {
    canvas::Action::request_redraw().and_capture()
}

impl<F> Program<F> {
    /// The click at the point `at` of the picture.
    fn click<M>(&self, state: &State, bounds: Rectangle, at: Point) -> Option<canvas::Action<M>>
    where
        F: Fn(usize, usize) -> M,
    {
        let (body, face) = self.hit(state, bounds, at)?;
        let message = self.on_click.as_ref()?(body as usize, face as usize);
        Some(canvas::Action::publish(message).and_capture())
    }

    fn touched<M>(
        &self,
        state: &mut State,
        event: touch::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>>
    where
        F: Fn(usize, usize) -> M,
    {
        match event {
            touch::Event::FingerPressed { id, position } => {
                if !cursor.is_over(bounds) {
                    return None;
                }
                state.fingers.retain(|finger| finger.id != id);
                // Two fingers of one frame share the cursor, so the second counts from the first.
                let at = match state.fingers.first() {
                    Some(first) => first.at + (position - first.window),
                    None => cursor.position_in(bounds)?,
                };
                state.fingers.push(Finger {
                    id,
                    at,
                    window: position,
                });
                // A second finger zooms, so the first is no tap any more.
                state.pressed = Some((at, state.fingers.len() > 1));
                state.last = at;
                Some(canvas::Action::capture())
            }
            touch::Event::FingerMoved { id, position } => {
                let before = spread(&state.fingers);
                let finger = state.fingers.iter_mut().find(|finger| finger.id == id)?;
                finger.at += position - finger.window;
                finger.window = position;
                let at = finger.at;
                if let (Some((from, was)), Some((to, is))) = (before, spread(&state.fingers)) {
                    if was > 1.0 {
                        self.zoom(state, is / was, to, bounds.size());
                    }
                    state.eye.pan += to - from;
                    return Some(redraw_captured());
                }
                let (start, turned) = state.pressed?;
                if !turned && at.distance(start) < SLOP.1 {
                    return Some(canvas::Action::capture());
                }
                state.pressed = Some((start, true));
                Self::turn(state, at);
                Some(redraw_captured())
            }
            touch::Event::FingerLifted { id, .. } => {
                let before = state.fingers.len();
                state.fingers.retain(|finger| finger.id != id);
                if state.fingers.len() == before {
                    return None;
                }
                if let Some(finger) = state.fingers.first() {
                    state.last = finger.at;
                    return Some(canvas::Action::capture());
                }
                match state.pressed.take() {
                    Some((start, false)) => self.click(state, bounds, start),
                    _ => Some(redraw_captured()),
                }
            }
            touch::Event::FingerLost { id, .. } => {
                state.fingers.retain(|finger| finger.id != id);
                if state.fingers.is_empty() && state.pressed.take().is_some() {
                    return Some(canvas::Action::request_redraw());
                }
                None
            }
        }
    }
}

impl<M, F: Fn(usize, usize) -> M> canvas::Program<M> for Program<F> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        match *event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                state.pressed = Some((at, false));
                state.last = at;
                Some(canvas::Action::capture())
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some((start, turned)) = state.pressed else {
                    let hovered = self.hovered(state, bounds, cursor);
                    let drawn = self.drawn(state, bounds);
                    let shown = drawn.image.as_ref().and_then(|((hovered, _), _)| *hovered);
                    return (hovered != shown).then(canvas::Action::request_redraw);
                };
                let at = cursor.position_from(bounds.position())?;
                if !turned && at.distance(start) < SLOP.0 {
                    return None;
                }
                state.pressed = Some((start, true));
                Self::turn(state, at);
                Some(redraw_captured())
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (start, turned) = state.pressed.take()?;
                if turned {
                    return Some(redraw_captured());
                }
                self.click(state, bounds, start)
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let by = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * 40.0,
                    mouse::ScrollDelta::Pixels { y, .. } => y,
                };
                self.zoom(state, (by / 200.0).exp(), at, bounds.size());
                state.rolled = Some(Instant::now());
                Some(redraw_captured())
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                let rests = state.rolled? + WHEEL_RESTS;
                if now < rests {
                    return Some(canvas::Action::request_redraw_at(rests));
                }
                state.rolled = None;
                None
            }
            iced::Event::Touch(event) => self.touched(state, event, bounds, cursor),
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return vec![frame.into_geometry()];
        }
        let hovered = self.hovered(state, bounds, cursor);
        let mut drawn = self.drawn(state, bounds);
        let lit = (hovered, self.highlights);
        let kept = drawn.image.take().filter(|(shown, _)| *shown == lit);
        let image = kept.map_or_else(
            || {
                let Drawn {
                    raster,
                    projection,
                    size,
                    density,
                    ..
                } = &*drawn;
                // A line is as wide as a pixel, so one of a coarse picture is drawn lighter.
                let ink = density / DENSITY;
                let pixels = raster.colored(&self.picture, projection, ink, hovered);
                Handle::from_rgba(size.width as u32, size.height as u32, pixels)
            },
            |(_, image)| image,
        );
        frame.draw_image(
            Rectangle::with_size(bounds.size()),
            Image::new(image.clone()),
        );
        drawn.image = Some((lit, image));
        drop(drawn);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.pressed.is_some_and(|(_, turned)| turned) {
            return mouse::Interaction::Grabbing;
        }
        if self.hovered(state, bounds, cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
