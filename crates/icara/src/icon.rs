//! Line icons of the Drafting 2 set, baked from the SVG files in `icons/` into filled outlines,
//! and the pictures baked like them from `drawings/` and `marks/`.

use crate::theme::RADIUS_SM;
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, Widget};
use iced::widget::canvas::{self, fill, Fill, Path};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Vector};
use std::cell::Cell;

#[allow(clippy::approx_constant, reason = "the outlines hold coordinates")]
mod outlines {
    use super::Outline;
    include!(concat!(env!("OUT_DIR"), "/icons.rs"));
}

/// Side of the square the icon files are drawn on.
const GRID: f32 = 24.0;
/// Below this side an icon draws its small outline, if it has one.
const SMALL_BELOW: f32 = 16.0;
/// Above this side an icon draws its large outline, if it has one.
const LARGE_ABOVE: f32 = 32.0;

type Contours = &'static [&'static [[f32; 2]]];

/// The contours of an icon on the 24 unit grid, and heavier and lighter ones
/// that keep its lines 1 to 2 px wide where it draws small or large.
struct Outline {
    regular: Contours,
    small: Option<Contours>,
    large: Option<Contours>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Undo,
    Redo,
    Export,
    /// A 3D printer, its nozzle over a part on the plate.
    Print,
    Import,
    /// A cube, for parts and bodies.
    Part,
    /// Two cubes, for assemblies.
    Assembly,
    /// A sheet of paper with a title block, for drawings and their sheets.
    Drawing,
    /// The outline of a part seen from one side, for the views of a drawing.
    BaseView,
    /// A wide and a narrow outline in line, for a view beside another.
    SideView,
    /// A wide box in cells, for the title block of a drawing.
    TitleBlock,
    /// Rows with a number before each, for the list of the parts on a drawing.
    PartsList,
    /// A letter, for a text on a drawing.
    Note,
    /// A pencil, for a draft kept for later.
    Draft,
    /// A cross, for closing and clearing.
    Close,
    /// A bin, for deleting.
    Delete,
    Sketch,
    Extrude,
    Revolve,
    Sweep,
    Loft,
    Fillet,
    Chamfer,
    Shell,
    /// A plate with a lip above an open box.
    Lid,
    /// Two overlapping squares, for joining, cutting and intersecting bodies.
    Combine,
    /// A spring seen from the side, its section at the start.
    Coil,
    /// A box in two halves beside a dashed line, for splitting a body.
    Split,
    /// A small square growing into a large one, for scaling a body.
    Scale,
    Gear,
    /// A bracket seen from the side, a wall across its corner.
    Rib,
    /// A block with one side leaning away from the upright it had.
    DraftFaces,
    /// A bent sheet seen from its end, the curve it follows on its outside.
    ContourFlange,
    /// A sheet seen from its end with a wall bent up at its edge.
    Flange,
    /// A box cut across, one corner bent and the other ripped open.
    ConvertToSheet,
    Hole,
    Thread,
    Pattern,
    Mirror,
    Move,
    Datum,
    Image,
    Insert,
    NewPart,
    /// Two parts held at a joint.
    Joint,
    Rigid,
    Revolute,
    Slider,
    /// A cylinder beside a double arrow, for turning about an axis and sliding along it.
    Cylindrical,
    /// A plate seen from the side with arrows on it, for a part sliding on a plane.
    Planar,
    /// A ball in its socket with a rod on it, for a part turning every way about a point.
    Ball,
    /// Two meshing gears, for joints that move together.
    MotionLink,
    /// A pushpin, for grounding and grounded parts.
    Ground,
    /// A padlock, for parts that can't move.
    Lock,
    Section,
    Measure,
    Interference,
    /// A sheet with four flanges laid flat, its bends dashed.
    FlatPattern,
    /// A drop of paint, for materials and their colors.
    Material,
    /// A speech bubble, for comments.
    Comment,
    /// Two plates with an arrow between them, for showing parts apart.
    Explode,
    Play,
    Stop,
    /// A house, for returning to the home view.
    Home,
    /// Four corner brackets, for framing the view.
    Fit,
    /// A square seen face on with a sight at its center, for looking straight onto a plane.
    LookAt,
    /// A box with parallel edges, for the orthographic projection.
    Orthographic,
    Line,
    Rectangle,
    CenterRectangle,
    ThreePointRectangle,
    Circle,
    TwoPointCircle,
    ThreePointCircle,
    Ellipse,
    EllipticalArc,
    Arc,
    CenterArc,
    TangentArc,
    Spline,
    Text,
    Slot,
    Polygon,
    CircumscribedPolygon,
    Point,
    Trim,
    Extend,
    Offset,
    Construction,
    Project,
    LinearPattern,
    CircularPattern,
    Dimension,
    Coincident,
    Concentric,
    Horizontal,
    Vertical,
    Parallel,
    /// Two bars on one line.
    Collinear,
    Perpendicular,
    Tangent,
    Equal,
    Midpoint,
    Symmetric,
    PointOnCurve,
    Eye,
    /// An eye struck through, for hidden items.
    EyeHidden,
    /// Two chain links, for items that reference another document.
    Linked,
    Parameter,
    DragHandle,
    /// A check mark, for a fully defined sketch and checked menu entries.
    Check,
    Error,
    Warning,
    /// An "i" in a circle, for a line that needs nothing done.
    Info,
    Back,
    Forward,
    Search,
    Recent,
    /// Two sliders, for the settings of the app.
    Settings,
    Folder,
    Person,
    /// A head with an antenna, for an AI assistant.
    Assistant,
    /// A stack of cards, for a collection of projects.
    Collection,
    Book,
    /// A tag on a ring, for the first guided lesson.
    KeyTag,
    /// An L with a brace, for the lesson on rules and parameters.
    ShelfBracket,
    /// A plate with a row of holes, for the lesson on patterns.
    WallPlate,
    /// A turned part from the side, for the lesson on Revolve.
    Knob,
    /// Two leaves on one axis, for the lesson on joints.
    Hinge,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    /// A frame with a left column, for showing and hiding the side panels.
    Panels,
    /// A grid of squares, for the gallery of every tool.
    Tools,
    /// A pointer arrow, for selecting with no tool armed.
    Select,
    /// A pointer arrow on the corner of a dashed box, for selecting with a box.
    BoxSelect,
    /// A block with its pocket dashed under a cross, for deleting faces.
    DeleteFace,
    /// A block with an arrow to its dashed moved side, for offsetting faces.
    OffsetFace,
    /// An arc with a second one inside it, closed at both ends, for thickening faces.
    Thicken,
    /// A block with an arrow to its dashed side, moved and leaning, for moving faces.
    MoveFace,
}

impl Icon {
    /// The outline of the icon, and whether it draws upside down.
    #[allow(clippy::too_many_lines, reason = "one arm per icon")]
    const fn outline(self) -> (Outline, bool) {
        let outline = match self {
            Self::Undo => outlines::UNDO,
            Self::Redo => outlines::REDO,
            Self::Export => outlines::EXPORT,
            Self::Print => outlines::PRINT,
            Self::Import => outlines::IMPORT,
            Self::Part => outlines::PART,
            Self::Assembly => outlines::ASSEMBLY,
            Self::Drawing => outlines::DRAWING,
            Self::BaseView => outlines::BASE_VIEW,
            Self::SideView => outlines::SIDE_VIEW,
            Self::TitleBlock => outlines::TITLE_BLOCK,
            Self::PartsList => outlines::PARTS_LIST,
            Self::Note => outlines::NOTE,
            Self::Draft => outlines::DRAFT,
            Self::Close => outlines::CLOSE,
            Self::Delete => outlines::DELETE,
            Self::Sketch => outlines::SKETCH,
            Self::Extrude => outlines::EXTRUDE,
            Self::Revolve => outlines::REVOLVE,
            Self::Sweep => outlines::SWEEP,
            Self::Loft => outlines::LOFT,
            Self::Fillet => outlines::FILLET,
            Self::Chamfer => outlines::CHAMFER,
            Self::Shell => outlines::SHELL,
            Self::Lid => outlines::LID,
            Self::Combine => outlines::COMBINE,
            Self::Coil => outlines::COIL,
            Self::Split => outlines::SPLIT,
            Self::Scale => outlines::SCALE,
            Self::Gear => outlines::GEAR,
            Self::Rib => outlines::RIB,
            Self::DraftFaces => outlines::DRAFT_FACES,
            Self::ContourFlange => outlines::CONTOUR_FLANGE,
            Self::Flange => outlines::FLANGE,
            Self::ConvertToSheet => outlines::CONVERT_TO_SHEET,
            Self::Hole => outlines::HOLE,
            Self::Thread => outlines::THREAD,
            Self::Pattern => outlines::PATTERN,
            Self::Mirror => outlines::MIRROR,
            Self::Move => outlines::MOVE,
            Self::Datum => outlines::DATUM,
            Self::Image => outlines::IMAGE,
            Self::Insert => outlines::INSERT,
            Self::NewPart => outlines::NEW_PART,
            Self::Joint => outlines::JOINT,
            Self::Rigid => outlines::RIGID,
            Self::Revolute => outlines::REVOLUTE,
            Self::Slider => outlines::SLIDER,
            Self::Cylindrical => outlines::CYLINDRICAL,
            Self::Planar => outlines::PLANAR,
            Self::Ball => outlines::BALL,
            Self::MotionLink => outlines::MOTION_LINK,
            Self::Ground => outlines::GROUND,
            Self::Lock => outlines::LOCK,
            Self::Section => outlines::SECTION,
            Self::Measure => outlines::MEASURE,
            Self::Interference => outlines::INTERFERENCE,
            Self::FlatPattern => outlines::FLAT_PATTERN,
            Self::Material => outlines::MATERIAL,
            Self::Comment => outlines::COMMENT,
            Self::Explode => outlines::EXPLODE,
            Self::Play => outlines::PLAY,
            Self::Stop => outlines::STOP,
            Self::Home => outlines::HOME,
            Self::Fit => outlines::FIT,
            Self::LookAt => outlines::LOOK_AT,
            Self::Orthographic => outlines::ORTHOGRAPHIC,
            Self::Line => outlines::LINE,
            Self::Rectangle => outlines::RECTANGLE,
            Self::CenterRectangle => outlines::CENTER_RECTANGLE,
            Self::ThreePointRectangle => outlines::THREE_POINT_RECTANGLE,
            Self::Circle => outlines::CIRCLE,
            Self::TwoPointCircle => outlines::TWO_POINT_CIRCLE,
            Self::ThreePointCircle => outlines::THREE_POINT_CIRCLE,
            Self::Ellipse => outlines::ELLIPSE,
            Self::EllipticalArc => outlines::ELLIPTICAL_ARC,
            Self::Arc => outlines::ARC,
            Self::CenterArc => outlines::CENTER_ARC,
            Self::TangentArc => outlines::TANGENT_ARC,
            Self::Spline => outlines::SPLINE,
            Self::Text => outlines::TEXT,
            Self::Slot => outlines::SLOT,
            Self::Polygon => outlines::POLYGON,
            Self::CircumscribedPolygon => outlines::CIRCUMSCRIBED_POLYGON,
            Self::Point => outlines::POINT,
            Self::Trim => outlines::TRIM,
            Self::Extend => outlines::EXTEND,
            Self::Offset => outlines::OFFSET,
            Self::Construction => outlines::CONSTRUCTION,
            Self::Project => outlines::PROJECT,
            Self::LinearPattern => outlines::LINEAR_PATTERN,
            Self::CircularPattern => outlines::CIRCULAR_PATTERN,
            Self::Dimension => outlines::DIMENSION,
            Self::Coincident => outlines::COINCIDENT,
            Self::Concentric => outlines::CONCENTRIC,
            Self::Horizontal => outlines::HORIZONTAL,
            Self::Vertical => outlines::VERTICAL,
            Self::Parallel => outlines::PARALLEL,
            Self::Collinear => outlines::COLLINEAR,
            Self::Perpendicular => outlines::PERPENDICULAR,
            Self::Tangent => outlines::TANGENT,
            Self::Equal => outlines::EQUAL,
            Self::Midpoint => outlines::MIDPOINT,
            Self::Symmetric => outlines::SYMMETRIC,
            Self::PointOnCurve => outlines::POINT_ON_CURVE,
            Self::Eye => outlines::EYE,
            Self::EyeHidden => outlines::EYE_HIDDEN,
            Self::Linked => outlines::LINKED,
            Self::Parameter => outlines::PARAMETER,
            Self::DragHandle => outlines::DRAG_HANDLE,
            Self::Check => outlines::FULLY_DEFINED,
            Self::Error => outlines::ERROR,
            Self::Warning => outlines::WARNING,
            Self::Info => outlines::INFO,
            Self::Back => outlines::BACK,
            Self::Forward => outlines::FORWARD,
            Self::Search => outlines::SEARCH,
            Self::Recent => outlines::RECENT,
            Self::Settings => outlines::SETTINGS,
            Self::Folder => outlines::FOLDER,
            Self::Person => outlines::PERSON,
            Self::Assistant => outlines::ASSISTANT,
            Self::Collection => outlines::COLLECTION,
            Self::Book => outlines::BOOK,
            Self::KeyTag => outlines::KEY_TAG,
            Self::ShelfBracket => outlines::SHELF_BRACKET,
            Self::WallPlate => outlines::WALL_PLATE,
            Self::Knob => outlines::KNOB,
            Self::Hinge => outlines::HINGE,
            Self::ChevronDown | Self::ChevronUp => outlines::CHEVRON_DOWN,
            Self::ChevronRight => outlines::CHEVRON_RIGHT,
            Self::Panels => outlines::PANELS,
            Self::Tools => outlines::TOOLS,
            Self::Select => outlines::SELECT,
            Self::BoxSelect => outlines::BOX_SELECT,
            Self::DeleteFace => outlines::DELETE_FACE,
            Self::OffsetFace => outlines::OFFSET_FACE,
            Self::Thicken => outlines::THICKEN,
            Self::MoveFace => outlines::MOVE_FACE,
        };
        (outline, matches!(self, Self::ChevronUp))
    }

    /// The area inside the outer line of the icon in a square of side `side`.
    fn silhouette(self, side: f32) -> Path {
        let extent = |contour: &&&[[f32; 2]]| {
            let span = |axis: usize| {
                let values = contour.iter().map(|p| p[axis]);
                values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
            };
            span(0) * span(1)
        };
        let contours = self.outline().0.regular.iter();
        let outer = contours.max_by(|a, b| extent(a).total_cmp(&extent(b)));
        let scale = side / GRID;
        Path::new(|b| {
            let mut points = outer.into_iter().copied().flatten();
            if let Some([x, y]) = points.next() {
                b.move_to(Point::new(x * scale, y * scale));
                points.for_each(|[x, y]| b.line_to(Point::new(x * scale, y * scale)));
                b.close();
            }
        })
    }

    /// The icon filling a square of side `side`.
    fn path(self, side: f32) -> Path {
        let (outline, flipped) = self.outline();
        let variant = if side < SMALL_BELOW {
            outline.small
        } else if side > LARGE_ABOVE {
            outline.large
        } else {
            None
        };
        path_of(variant.unwrap_or(outline.regular), side, flipped)
    }
}

/// `contours` scaled to a square of side `side`, upside down when `flipped`.
fn path_of(contours: Contours, side: f32, flipped: bool) -> Path {
    let scale = side / GRID;
    let point =
        |[x, y]: [f32; 2]| Point::new(x * scale, if flipped { GRID - y } else { y } * scale);
    Path::new(|b| {
        for contour in contours {
            let mut points = contour.iter().copied().map(point);
            if let Some(first) = points.next() {
                b.move_to(first);
                points.for_each(|p| b.line_to(p));
                b.close();
            }
        }
    })
}

/// A picture of what a tool does, drawn larger than an icon, from the SVG files in `drawings/`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawing(Contours);

/// The drawings, named after their files.
#[allow(
    clippy::approx_constant,
    clippy::unreadable_literal,
    reason = "the outlines hold coordinates"
)]
pub mod drawings {
    use super::Drawing;
    include!(concat!(env!("OUT_DIR"), "/drawings.rs"));
}

/// A picture in its own colors from the SVG files in `marks/`, its shapes from back to front.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark(&'static [(Color, Contours)]);

/// The marks, named after their files.
#[allow(
    clippy::approx_constant,
    clippy::unreadable_literal,
    reason = "the outlines hold coordinates"
)]
pub mod marks {
    use super::Mark;
    include!(concat!(env!("OUT_DIR"), "/marks.rs"));
}

/// What an [`IconView`] draws.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Icon(Icon),
    Drawing(Drawing),
    Mark(Mark),
}

impl Shape {
    /// Fills a square of side `side`, in `color` unless it has colors of its own.
    fn fill(self, frame: &mut canvas::Frame, side: f32, color: Color) {
        let mut fill = |path: &Path, color: Color| {
            let style = fill::Style::Solid(color);
            let rule = fill::Rule::EvenOdd;
            frame.fill(path, Fill { style, rule });
        };
        match self {
            Self::Icon(icon) => fill(&icon.path(side), color),
            Self::Drawing(Drawing(contours)) => fill(&path_of(contours, side, false), color),
            Self::Mark(Mark(layers)) => {
                for (color, contours) in layers {
                    fill(&path_of(contours, side, false), *color);
                }
            }
        }
    }
}

/// `mark` filling a square of `size` logical pixels in its own colors.
#[must_use]
pub fn mark<'a, Message: 'a>(mark: Mark, size: f32) -> Element<'a, Message> {
    Element::new(IconView {
        shape: Shape::Mark(mark),
        size,
        color: Some(Color::BLACK),
        fill: None,
    })
}

/// `drawing` filling a square of `size` logical pixels in `color`.
#[must_use]
pub fn drawing<'a, Message: 'a>(drawing: Drawing, size: f32, color: Color) -> Element<'a, Message> {
    Element::new(IconView {
        shape: Shape::Drawing(drawing),
        size,
        color: Some(color),
        fill: None,
    })
}

/// A shape of `size` logical pixels, in `color` or in the text color of its parent.
struct IconView {
    shape: Shape,
    size: f32,
    color: Option<Color>,
    fill: Option<Color>,
}

/// The tessellated shape and the shape and colors it shows.
#[derive(Default)]
struct IconState {
    cache: canvas::Cache,
    drawn: Cell<Option<(Shape, Color, Option<Color>)>>,
}

/// A square icon of `size` logical pixels in `color`.
#[must_use]
pub fn icon<'a, Message: 'a>(icon: Icon, size: f32, color: Color) -> Element<'a, Message> {
    Element::new(IconView {
        shape: Shape::Icon(icon),
        size,
        color: Some(color),
        fill: None,
    })
}

/// An [`icon`] whose outline is filled with `fill`.
#[must_use]
pub fn filled_icon<'a, Message: 'a>(
    icon: Icon,
    size: f32,
    color: Color,
    fill: Color,
) -> Element<'a, Message> {
    Element::new(IconView {
        shape: Shape::Icon(icon),
        size,
        color: Some(color),
        fill: Some(fill),
    })
}

/// A square icon of `size` logical pixels in the text color of its parent,
/// so it greys out with a disabled button like a label does.
#[must_use]
pub fn inline_icon<'a, Message: 'a>(icon: Icon, size: f32) -> Element<'a, Message> {
    Element::new(IconView {
        shape: Shape::Icon(icon),
        size,
        color: None,
        fill: None,
    })
}

impl<Message, Theme> Widget<Message, Theme, Renderer> for IconView {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<IconState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(IconState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(self.size, self.size, Size::new(self.size, self.size)))
    }

    /// Hands a custom operation the icon and the color it drew last, an `(Icon, Color)`.
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<IconState>();
        if let Some((Shape::Icon(icon), color, _)) = state.drawn.get() {
            operation.custom(None, layout.bounds(), &mut (icon, color));
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        let color = self.color.unwrap_or(style.text_color);
        let state = tree.state.downcast_ref::<IconState>();
        let shown = Some((self.shape, color, self.fill));
        if state.drawn.get() != shown {
            state.cache.clear();
            state.drawn.set(shown);
        }
        let geometry = state.cache.draw(renderer, bounds.size(), |frame| {
            if let (Shape::Icon(icon), Some(fill)) = (self.shape, self.fill) {
                let side = bounds.width.min(bounds.height);
                frame.fill(&icon.silhouette(side), fill);
            }
            self.shape
                .fill(frame, bounds.width.min(bounds.height), color);
        });
        // Whole pixels keep thin lines sharp. A mark has none and stays where the layout puts it.
        let at = match self.shape {
            Shape::Icon(_) | Shape::Drawing(_) => Vector::new(bounds.x.round(), bounds.y.round()),
            Shape::Mark(_) => Vector::new(bounds.x, bounds.y),
        };
        renderer.with_translation(at, |renderer| renderer.draw_geometry(geometry));
    }
}

/// Visibility toggle without chrome: an open eye, or a struck one while
/// `hidden`. Greyed and inert without `on_press`.
pub fn eye_toggle<'a, Message: Clone + 'a>(
    hidden: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let color = if on_press.is_some() {
        crate::theme::INK
    } else {
        crate::theme::DISABLED_INK
    };
    let glyph = if hidden { Icon::EyeHidden } else { Icon::Eye };
    let eye = crate::hit_area(
        crate::button(icon(glyph, 20.0, color))
            .style(|_theme, _status| crate::button::Style::default())
            .padding(0)
            .on_press_maybe(on_press),
    );
    if hidden {
        crate::focus::said(crate::words::controls_hidden(), eye)
    } else {
        eye
    }
}

/// Borderless button in a row showing `count` beside a small line icon.
pub fn count_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    count: usize,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let ink = crate::theme::INK;
    let count = iced::widget::text(count.to_string())
        .size(crate::theme::TEXT_SMALL)
        .color(ink);
    crate::hit_area(
        crate::button(
            iced::widget::row![icon(glyph, 14.0, ink), count]
                .spacing(2)
                .align_y(iced::Alignment::Center),
        )
        .style(|_theme, _status| crate::button::Style::default())
        .padding(0)
        .on_press_maybe(on_press),
    )
}

/// Borderless button showing a line icon, pressed in while `active`.
pub fn icon_toggle<'a, Message: Clone + 'a>(
    glyph: Icon,
    active: bool,
    on_press: Option<Message>,
) -> crate::Button<'a, Message> {
    crate::button(icon(glyph, 20.0, crate::theme::INK))
        .style(move |_theme, status| crate::theme::button_style(status, active, 0.0, RADIUS_SM))
        .padding([
            crate::density::padding(4.0, 20.0),
            crate::density::padding(6.0, 20.0),
        ])
        .on_press_maybe(on_press)
}

/// A round paper mark `side` wide holding `glyph`, set over the view on what it marks.
#[must_use]
pub fn icon_mark<'a, Message: 'a>(glyph: Icon, side: f32) -> Element<'a, Message> {
    iced::widget::container(icon(glyph, side * 0.55, crate::theme::INK))
        .center(side)
        .style(move |_theme| iced::widget::container::Style {
            background: Some(crate::theme::PANEL.into()),
            border: iced::Border {
                color: crate::theme::OUTLINE,
                width: 1.5,
                radius: (side / 2.0).into(),
            },
            ..iced::widget::container::Style::default()
        })
        .into()
}
