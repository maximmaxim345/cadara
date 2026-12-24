//! The view cube in the top-right corner of the view: which of its faces,
//! edges and corners lies under the cursor, and the view each one stands for.

use glam::{Mat4, Vec3};

use crate::viewport::camera::{Camera, Projection, FOV};
use crate::viewport::picking::screen_ray;

/// Side length of the square the cube draws in, in logical pixels.
pub const VIEW_CUBE_SIZE: f32 = 150.0;
/// Side length of the cube's square on phones.
pub const PHONE_VIEW_CUBE_SIZE: f32 = 100.0;
/// Gap between the cube's square and the right edge of the view.
pub const VIEW_CUBE_MARGIN: f32 = 10.0;
/// Width of the edge and corner bands along each face border, for a cube of half size 1.
pub const EDGE_BAND: f32 = 0.3;
/// World height the cube's own camera spans at the cube center, room for the cube and its axes.
const VIEW_HEIGHT: f32 = 4.6;

/// A face, edge or corner of the view cube, as the direction toward it.
///
/// A face has one nonzero component, an edge two and a corner three. The
/// cube is aligned with the world, so the front face is `[0, -1, 0]` and the
/// top face `[0, 0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CubeRegion(pub [i8; 3]);

impl CubeRegion {
    /// The region a point on the cube surface lies in.
    #[must_use]
    pub fn at(point: Vec3) -> Self {
        let inner = 1.0 - EDGE_BAND;
        Self(point.to_array().map(|c| {
            if c > inner {
                1
            } else if c < -inner {
                -1
            } else {
                0
            }
        }))
    }

    #[must_use]
    pub fn is_face(self) -> bool {
        self.0.iter().filter(|c| **c != 0).count() == 1
    }

    #[must_use]
    pub fn direction(self) -> Vec3 {
        Vec3::from(self.0.map(f32::from)).normalize()
    }

    /// Camera yaw and pitch looking at the cube center from this region.
    /// Straight top and bottom views keep the front face toward the bottom
    /// of the screen, like [`StandardView::Top`].
    ///
    /// [`StandardView::Top`]: crate::viewport::camera::StandardView::Top
    #[must_use]
    pub fn yaw_pitch(self) -> (f32, f32) {
        let front = -self.direction();
        let yaw = if front.x == 0.0 && front.y == 0.0 {
            std::f32::consts::FRAC_PI_2
        } else {
            front.y.atan2(front.x)
        };
        (yaw, front.z.asin())
    }
}

/// Logical screen square `size` wide the cube draws in, below `top` at the right edge of `bounds`.
#[must_use]
pub fn cube_rect(bounds: iced::Rectangle, top: f32, size: f32) -> iced::Rectangle {
    iced::Rectangle {
        x: bounds.x + bounds.width - VIEW_CUBE_MARGIN - size,
        y: bounds.y + top,
        width: size,
        height: size,
    }
}

/// Camera of the cube's square, turned and projecting like `camera` and looking at the cube center.
#[must_use]
pub fn cube_camera(camera: &Camera) -> Camera {
    let (projection, distance) = match camera.projection {
        Projection::Perspective { .. } => (
            Projection::Perspective { fov: FOV },
            VIEW_HEIGHT / 2.0 / (FOV / 2.0).tan(),
        ),
        Projection::Orthographic { .. } => (
            Projection::Orthographic {
                height: VIEW_HEIGHT,
            },
            5.0,
        ),
    };
    Camera {
        pos: -camera.front() * distance,
        target: Vec3::ZERO,
        projection,
        aspect: 1.0,
        near: 0.1,
        far: distance + 5.0,
        lens_shift: glam::Vec2::ZERO,
        ..camera.clone()
    }
}

/// Where the ray under `cursor` enters the cube, and the axis of the face it enters through.
fn entry(camera: &Camera, rect: iced::Rectangle, cursor: iced::Point) -> Option<(Vec3, usize)> {
    let ray = screen_ray(&cube_camera(camera), cursor, rect);
    let inverse = ray.dir.recip();
    let (t0, t1) = (
        (Vec3::NEG_ONE - ray.origin) * inverse,
        (Vec3::ONE - ray.origin) * inverse,
    );
    let near = t0.min(t1);
    let (enter, exit) = (near.max_element(), t0.max(t1).min_element());
    (enter <= exit).then(|| (ray.origin + ray.dir * enter, near.max_position()))
}

/// Clip matrix that draws what `cube` sees in its square `rect` at that place of the view
/// `bounds`, without cutting off what reaches past the square.
#[must_use]
pub fn cube_in_view(cube: &Camera, rect: iced::Rectangle, bounds: iced::Rectangle) -> Mat4 {
    let center = rect.center() - bounds.position();
    let place = Vec3::new(
        2.0f32.mul_add(center.x / bounds.width, -1.0),
        2.0f32.mul_add(-center.y / bounds.height, 1.0),
        0.0,
    );
    let size = Vec3::new(rect.width / bounds.width, rect.height / bounds.height, 1.0);
    Mat4::from_translation(place) * Mat4::from_scale(size) * cube.view_projection_matrix()
}

/// The cube region under `cursor`, `None` off the cube.
#[must_use]
pub fn region_at(
    camera: &Camera,
    rect: iced::Rectangle,
    cursor: iced::Point,
) -> Option<CubeRegion> {
    if !rect.contains(cursor) {
        return None;
    }
    entry(camera, rect, cursor).map(|(point, _)| CubeRegion::at(point))
}

/// The cube region a finger's tap at `at` means: the one under it, else, in the cube's square,
/// the face drawn nearest on the way to the cube's center. The faces are small for a finger.
#[must_use]
pub fn region_tapped(
    camera: &Camera,
    rect: iced::Rectangle,
    at: iced::Point,
) -> Option<CubeRegion> {
    /// Halvings that find the cube's outline well within a pixel.
    const STEPS: u8 = 10;
    if !rect.contains(at) {
        return None;
    }
    region_at(camera, rect, at).or_else(|| {
        let center = rect.center();
        let (mut off, mut on) = (at, center);
        for _ in 0..STEPS {
            let middle = iced::Point::new(f32::midpoint(off.x, on.x), f32::midpoint(off.y, on.y));
            if entry(camera, rect, middle).is_some() {
                on = middle;
            } else {
                off = middle;
            }
        }
        let (point, axis) = entry(camera, rect, on)?;
        let mut face = [0; 3];
        face[axis] = if point[axis] > 0.0 { 1 } else { -1 };
        Some(CubeRegion(face))
    })
}

/// Screen point inside `region` on a face the camera sees, `None` when the region faces away.
#[must_use]
pub fn region_point(
    camera: &Camera,
    rect: iced::Rectangle,
    region: CubeRegion,
) -> Option<iced::Point> {
    let cube = cube_camera(camera);
    let front = cube.front();
    let inset = 1.0 - EDGE_BAND / 2.0;
    (0..3).filter(|&axis| region.0[axis] != 0).find_map(|face| {
        let mut normal = Vec3::ZERO;
        normal[face] = f32::from(region.0[face]);
        if normal.dot(front) > -0.05 {
            return None;
        }
        let point = Vec3::from(region.0.map(|c| f32::from(c) * inset)) + normal * EDGE_BAND / 2.0;
        let screen = cube.world_to_screen(point.to_array().map(f64::from), rect)?;
        (region_at(camera, rect, screen) == Some(region)).then_some(screen)
    })
}
