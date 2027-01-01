//! Bodies laid flat side by side on the plate of a 3D printer.

use crate::reach::{furthest, Lies, Tree};
use crate::slices::at_once;
use crate::together::{bounds, Bounds};
use nalgebra::{Matrix3, Vector2, Vector3};
use occara::shape::{MeshError, Shape, SurfaceType};
use occara::step::Location;
use std::sync::OnceLock;

/// How far a point may lie off a plane and still touch it, in millimetres, well below a layer.
const TOUCHES: f64 = 0.01;
/// Sides whose areas differ by less than this share count as equally large.
const EQUAL_AREA: f64 = 1e-3;
/// How straight down a triangle looks that hangs over without support, just past 45 degrees so that
/// a chamfer of 45 degrees prints without any.
const HANGS: f64 = 0.72;
/// Least share of the body's surface that lying on a smaller side has to save from hanging over.
/// The lip of a hook is about 4 %, the rounded edges of a flat box about 2 %.
const SAVES: f64 = 0.03;
/// Least area of a side a body starts on, as a share of the largest it can stand on.
const SMALL: f64 = 0.1;
/// How many times as tall as its footprint is wide a body may stand on a side that is not its
/// largest.
const TALL: f64 = 2.0;
/// Least share of the box around a footprint that turning it has to save.
const STRAIGHTENS: f64 = 0.01;
/// How far inside the area a side spans the center of mass lies at least, as a share of its size.
const STEADY: f64 = 0.01;
/// From how many looks at all of a body's points sorting them first takes less time.
const MANY: usize = 32;
/// More than rounding turns a normal.
const NOISE: f64 = 1e-9;
/// Room between two bodies on the plate, in millimetres.
pub const GAP: f64 = 5.0;
/// How much more than the printer takes still fits, in millimetres.
const SLACK: f64 = 1e-3;

/// What a printer has room for, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Printer {
    pub width: f64,
    pub depth: f64,
    pub height: f64,
}

/// A flat face of a [`Printable`].
#[derive(Debug, Clone, Copy)]
struct Flat {
    /// Pointing out of the body.
    normal: Vector3<f64>,
    /// How far along the normal the face lies.
    offset: f64,
    area: f64,
}

/// A body's triangles by face, and which of its sides it can lie on.
#[derive(Debug, Clone)]
pub struct Printable {
    pub vertices: Vec<Vector3<f64>>,
    pub triangles: Vec<[usize; 3]>,
    /// The face of each triangle.
    pub faces: Vec<usize>,
    flats: Vec<Option<Flat>>,
    bends: Vec<Bend>,
    center: Vector3<f64>,
    reach: OnceLock<Reach>,
}

/// The points of a body, sorted to find the ones furthest along a direction.
#[derive(Debug, Clone)]
struct Reach {
    vertices: Tree<3>,
    /// A corner of each flat face.
    corners: Tree<3>,
    /// The face of each of `corners`.
    faces: Vec<usize>,
}

/// Where a face lies and how it bends.
#[derive(Debug, Clone, Copy)]
struct Bend {
    bounds: Option<Bounds>,
    /// What a round face runs around.
    axis: Option<Vector3<f64>>,
    /// Neither flat nor round, like the flank of a thread.
    free: bool,
}

/// What a face tells of how its body can move along others.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Side {
    pub bounds: Option<Bounds>,
    pub axis: Option<Vector3<f64>>,
    pub free: bool,
    /// Where a flat face looks, and its area.
    pub flat: Option<(Vector3<f64>, f64)>,
}

/// Why a body can't be laid on a plate.
#[derive(Debug, thiserror::Error)]
pub enum PrintableError {
    #[error(transparent)]
    Mesh(#[from] MeshError),
    #[error("The body has no triangles.")]
    Empty,
}

/// How a body lies on a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footing {
    /// Nothing of the body lies past the face.
    pub touches: bool,
    /// Its center of mass lies over the area that touches the plate.
    pub stands: bool,
}

/// A body turned to lie on the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laid {
    /// From the body's own frame.
    rotation: Matrix3<f64>,
    min: Vector3<f64>,
    /// The box around it, in millimetres.
    pub size: [f64; 3],
}

/// Where a laid body goes on the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Turned by a further 90 degrees.
    pub quarter: bool,
    /// The front left corner of the box around it.
    pub at: [f64; 2],
}

/// Laid bodies side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    pub places: Vec<Place>,
    /// Each body has room, but not all of them at once.
    pub crowded: bool,
}

impl Printable {
    /// The triangles `shape` shows with, sorted out by face.
    ///
    /// # Errors
    /// Returns [`PrintableError`] when the kernel makes no triangles of the shape.
    pub fn of(shape: &Shape) -> Result<Self, PrintableError> {
        let mesh = shape.mesh_mapped(modeling_module::VIEW_DEFLECTION)?;
        let vertices: Vec<_> = mesh.vertices().iter().map(|p| Vector3::from(*p)).collect();
        let mut triangles = Vec::with_capacity(mesh.indices().len() / 3);
        let mut faces = Vec::with_capacity(triangles.capacity());
        let mut flats = Vec::new();
        let mut bends = Vec::new();
        let mut shown = shape.faces();
        for (face, span) in mesh.face_spans().iter().enumerate() {
            let own = mesh.indices()[span.start..span.start + span.count]
                .as_chunks::<3>()
                .0;
            let shown = shown.next();
            let surface = shown.as_ref().and_then(occara::shape::Face::surface_type);
            let round = match surface {
                Some(
                    SurfaceType::Cylinder { axis, .. }
                    | SurfaceType::Cone { axis, .. }
                    | SurfaceType::Torus { axis, .. },
                ) => Vector3::from(axis).try_normalize(1e-9),
                _ => None,
            };
            let corners = own.iter().flatten().map(|corner| vertices[*corner].into());
            bends.push(Bend {
                bounds: bounds(corners),
                axis: round,
                free: matches!(surface, None | Some(SurfaceType::Other)),
            });
            let plane = shown.and_then(|face| face.surface().as_plane());
            let axis = plane.map(|plane| {
                let (x, y, z) = plane.axis().get_components();
                Vector3::new(x, y, z)
            });
            flats.push(flat(&vertices, own, axis));
            triangles.extend_from_slice(own);
            faces.extend(std::iter::repeat_n(face, own.len()));
        }
        if triangles.is_empty() {
            return Err(PrintableError::Empty);
        }
        let center = center_of_mass(&vertices, &triangles);
        Ok(Self {
            vertices,
            triangles,
            faces,
            flats,
            bends,
            center,
            reach: OnceLock::new(),
        })
    }

    /// Bodies modeled in one place as a single one, whose faces count through them in order.
    #[must_use]
    pub fn joined(bodies: &[&Self]) -> Self {
        let mut joined = Self {
            vertices: Vec::new(),
            triangles: Vec::new(),
            faces: Vec::new(),
            flats: Vec::new(),
            bends: Vec::new(),
            center: Vector3::zeros(),
            reach: OnceLock::new(),
        };
        for body in bodies {
            let (corner, face) = (joined.vertices.len(), joined.flats.len());
            let triangles = body.triangles.iter();
            (joined.triangles).extend(triangles.map(|triangle| triangle.map(|at| corner + at)));
            joined.faces.extend(body.faces.iter().map(|at| face + at));
            joined.vertices.extend_from_slice(&body.vertices);
            joined.flats.extend_from_slice(&body.flats);
            joined.bends.extend_from_slice(&body.bends);
        }
        joined.center = center_of_mass(&joined.vertices, &joined.triangles);
        joined
    }

    /// How many faces the body has.
    #[must_use]
    pub const fn face_count(&self) -> usize {
        self.flats.len()
    }

    pub(crate) fn bounds(&self) -> Option<Bounds> {
        bounds(self.vertices.iter().map(|vertex| (*vertex).into()))
    }

    pub(crate) fn sides(&self) -> impl Iterator<Item = Side> + '_ {
        let faces = self.bends.iter().zip(&self.flats);
        faces.map(|(bend, flat)| Side {
            bounds: bend.bounds,
            axis: bend.axis,
            free: bend.free,
            flat: flat.map(|flat| (flat.normal, flat.area)),
        })
    }

    #[must_use]
    pub fn is_flat(&self, face: usize) -> bool {
        self.flats.get(face).is_some_and(Option::is_some)
    }

    /// How the body lies with `face` down, `None` for a curved face.
    #[must_use]
    pub fn footing(&self, face: usize) -> Option<Footing> {
        let flat = self.flats.get(face).copied().flatten()?;
        let touches = self.lies_on(&flat);
        Some(Footing {
            touches,
            stands: self.stands_on(&flat.normal),
        })
    }

    /// The flat side to print the body on, as one of its faces: the largest it can stand on, or a
    /// smaller one that leaves clearly less hanging over without the body standing tall on it. Of
    /// equal ones the side that turns the body `placed` this way the least, then the back one.
    #[must_use]
    pub fn best_side(&self, placed: &Matrix3<f64>) -> Option<usize> {
        at_once(self.best_side_in_slices(placed, async || {}))
    }

    /// Like [`Self::best_side`], awaiting what `pause` returns every few milliseconds at most.
    #[allow(
        clippy::future_not_send,
        reason = "the thread that looks runs it to its end, and a page has only one"
    )]
    pub async fn best_side_in_slices(
        &self,
        placed: &Matrix3<f64>,
        mut pause: impl AsyncFnMut(),
    ) -> Option<usize> {
        let mut order: Vec<(usize, Flat)> = self
            .flats
            .iter()
            .enumerate()
            .filter_map(|(face, flat)| flat.map(|flat| (face, flat)))
            .collect();
        order.sort_by(|a, b| b.1.area.total_cmp(&a.1.area));
        let mut left: f64 = order.iter().map(|(_, flat)| flat.area).sum();
        let mut seen = vec![false; self.flats.len()];
        let mut largest = 0.0_f64;
        let mut sides: Vec<(usize, f64)> = Vec::new();
        for (face, flat) in order {
            // A side seen later has only faces not seen yet.
            if left < largest * SMALL {
                break;
            }
            if seen[face] {
                continue;
            }
            pause().await;
            if !self.lies_on(&flat) {
                seen[face] = true;
                left -= flat.area;
                continue;
            }
            let mut area = 0.0;
            for other in self.side_of(&flat) {
                if !std::mem::replace(&mut seen[other], true) {
                    area += self.flats[other].map_or(0.0, |flat| flat.area);
                }
            }
            left -= area;
            if self.stands_on(&flat.normal) {
                largest = largest.max(area);
                sides.push((face, area));
            }
        }
        let mut kept = Vec::new();
        for (face, area) in sides {
            pause().await;
            if area >= largest * (1.0 - EQUAL_AREA)
                || area >= largest * SMALL
                    && self.flats[face].is_some_and(|flat| self.is_low(&flat))
            {
                kept.push((face, area));
            }
        }
        let sides = self.least_overhang(kept, pause).await;
        let largest = sides.iter().map(|(_, area)| *area).fold(0.0, f64::max);
        // Coarse, so noise in the last digits decides nothing. The faces are numbered differently
        // in each document, so they decide last.
        let order = |face: usize| {
            let along = self.flats[face].map_or_else(Vector3::zeros, |flat| placed * flat.normal);
            let [x, y, z] = [along.x, along.y, along.z].map(|v| (v * 1e4).round() as i64);
            (-z, y.abs(), y, x, std::cmp::Reverse(face))
        };
        sides
            .into_iter()
            .filter(|(_, area)| *area >= largest * (1.0 - EQUAL_AREA))
            .map(|(face, _)| face)
            .max_by_key(|face| order(*face))
    }

    /// The `sides`, each a face with an area, on which about the least of the body hangs over.
    /// Free faces like the flanks of a thread are left out: a printable thread is made to be
    /// printed upright, where half of them look down.
    #[allow(clippy::future_not_send, reason = "as in `best_side_in_slices`")]
    async fn least_overhang(
        &self,
        mut sides: Vec<(usize, f64)>,
        mut pause: impl AsyncFnMut(),
    ) -> Vec<(usize, f64)> {
        if sides.len() < 2 {
            return sides;
        }
        // The middle of each triangle and its normal, as long as its area.
        let triangles: Vec<_> = (self.triangles.iter().zip(&self.faces))
            .map(|(triangle, face)| {
                let [a, b, c] = triangle.map(|corner| self.vertices[corner]);
                let along = (b - a).cross(&(c - a)) / 2.0;
                (
                    (a + b + c) / 3.0,
                    along,
                    along.norm(),
                    self.bends[*face].free,
                )
            })
            .collect();
        let can_hang: Vec<_> = (triangles.iter())
            .filter(|(_, _, area, free)| !free && *area > 0.0)
            .collect();
        // By where they look and where they are, so whole groups hang over or not.
        let looks = can_hang.iter().map(|(middle, along, area, _)| {
            let (look, at) = (along / *area, middle);
            [look.x, look.y, look.z, at.x, at.y, at.z]
        });
        let size = self.bounds().map_or(1.0, |[min, max]| {
            let sides = (0..3).map(|axis| max[axis] - min[axis]);
            sides.fold(f64::MIN_POSITIVE, f64::max)
        });
        let scale = [1.0, 1.0, 1.0, size, size, size];
        let weights = can_hang.iter().map(|(_, _, area, _)| *area).collect();
        let looks = Tree::new(looks, scale, leaf(sides.len()), weights);
        let overhang = |flat: Flat| -> f64 {
            let (down, lowest) = (flat.normal.into(), flat.offset - TOUCHES);
            let up = (-flat.normal).into();
            looks.weigh(
                |[x, y, z, min @ ..], [to_x, to_y, to_z, max @ ..]| {
                    let look = [[*x, *y, *z], [*to_x, *to_y, *to_z]];
                    let least = -furthest(&up, &look[0], &look[1]);
                    let most = furthest(&down, &look[0], &look[1]);
                    if most < HANGS - NOISE || -furthest(&up, min, max) >= lowest {
                        Lies::Outside
                    } else if least > HANGS + NOISE && furthest(&down, min, max) < lowest {
                        Lies::Inside
                    } else {
                        Lies::Across
                    }
                },
                |at| {
                    let (middle, along, area, _) = can_hang[at];
                    flat.normal.dot(along) > HANGS * area && flat.normal.dot(middle) < lowest
                },
            )
        };
        let mut hanging = Vec::with_capacity(sides.len());
        for (face, _) in &sides {
            pause().await;
            hanging.push(self.flats[*face].map_or(f64::INFINITY, overhang));
        }
        let surface: f64 = triangles.iter().map(|(_, _, area, _)| area).sum();
        let least = hanging.iter().copied().fold(f64::INFINITY, f64::min);
        let most = SAVES.mul_add(surface, least);
        let mut hanging = hanging.into_iter();
        sides.retain(|_| hanging.next().is_some_and(|hangs| hangs <= most));
        sides
    }

    /// The body `placed` this way, turned to have `face` down and its footprint along the plate.
    /// Without a flat `face` it keeps its way up.
    #[must_use]
    pub fn laid(&self, placed: &Matrix3<f64>, face: Option<usize>) -> Laid {
        let flat = face.and_then(|face| self.flats.get(face).copied().flatten());
        let mut rotation = flat.map_or(*placed, |flat| down(&(placed * flat.normal)) * placed);
        let hull = hull(
            self.vertices
                .iter()
                .map(|v| (rotation * v).xy())
                .collect::<Vec<_>>(),
        );
        if let Some(turn) = straightened(&hull) {
            rotation = turn * rotation;
        }
        let mut min = Vector3::repeat(f64::INFINITY);
        let mut max = Vector3::repeat(f64::NEG_INFINITY);
        for vertex in &self.vertices {
            let at = rotation * vertex;
            min = min.inf(&at);
            max = max.sup(&at);
        }
        if self.vertices.is_empty() {
            (min, max) = (Vector3::zeros(), Vector3::zeros());
        }
        Laid {
            rotation,
            min,
            size: (max - min).into(),
        }
    }

    /// Whether nothing of the body lies past the plane of `flat`.
    fn lies_on(&self, flat: &Flat) -> bool {
        self.reach().vertices.furthest(&flat.normal.into()) < flat.offset + TOUCHES
    }

    fn reach(&self) -> &Reach {
        self.reach.get_or_init(|| {
            let flat = (0..self.flats.len()).filter(|face| self.flats[*face].is_some());
            let faces: Vec<usize> = flat.collect();
            let corner = |face: &usize| self.vertices[self.triangles_of(*face)[0][0]].into();
            let sort =
                |points: Vec<[f64; 3]>| Tree::new(points, [1.0; 3], leaf(faces.len()), Vec::new());
            Reach {
                vertices: sort(self.vertices.iter().map(|v| (*v).into()).collect()),
                corners: sort(faces.iter().map(corner).collect()),
                faces,
            }
        })
    }

    /// The triangles of `face`, which follow each other.
    fn triangles_of(&self, face: usize) -> &[[usize; 3]] {
        let start = self.faces.partition_point(|of| *of < face);
        let end = self.faces.partition_point(|of| *of <= face);
        &self.triangles[start..end]
    }

    /// The flat faces in the plane of `flat` that look the same way.
    fn side_of(&self, flat: &Flat) -> Vec<usize> {
        let reach = self.reach();
        let slack = 2.0 * TOUCHES;
        let near = reach
            .corners
            .beyond(&flat.normal.into(), flat.offset - slack);
        let mut side: Vec<usize> = (near.into_iter())
            .map(|at| reach.faces[at])
            .filter(|face| {
                self.flats[*face].is_some_and(|other| other.normal.dot(&flat.normal) > 0.99)
                    && self.triangles_of(*face).iter().flatten().all(|corner| {
                        (flat.normal.dot(&self.vertices[*corner]) - flat.offset).abs() < TOUCHES
                    })
            })
            .collect();
        side.sort_unstable();
        side
    }

    /// The outline of what touches the plate with `normal` down, seen in the frame [`down`] gives.
    fn footprint(&self, normal: &Vector3<f64>) -> Vec<Vector2<f64>> {
        let turn = down(normal);
        let vertices = &self.reach().vertices;
        let along = (*normal).into();
        let touching = vertices.beyond(&along, vertices.furthest(&along) - TOUCHES);
        let touching = touching.into_iter().map(|at| self.vertices[at]);
        hull(touching.map(|v| (turn * v).xy()).collect())
    }

    /// Whether the center of mass lies over what touches the plate with `normal` down.
    fn stands_on(&self, normal: &Vector3<f64>) -> bool {
        let touching = self.footprint(normal);
        let center = (down(normal) * self.center).xy();
        let area: f64 = edges(&touching).map(|(a, b)| a.perp(&b)).sum::<f64>() / 2.0;
        let margin = STEADY * area.max(0.0).sqrt();
        touching.len() > 2
            && edges(&touching).all(|(a, b)| {
                let along = b - a;
                along.perp(&(center - a)) > margin * along.norm()
            })
    }

    /// Whether the body on `flat` is at most [`TALL`] times as tall as its footprint is wide where
    /// that is narrowest.
    fn is_low(&self, flat: &Flat) -> bool {
        let top = -(self.reach().vertices).furthest(&(-flat.normal).into());
        // Worked out once, since a page has no quick `mul_add`.
        let least = (flat.offset - top - TOUCHES) / TALL;
        let wide = |across: f64| across >= least;
        if wide(0.0) {
            return true;
        }
        let footprint = self.footprint(&flat.normal);
        let corners = footprint.len();
        // The corner across from an edge is near the one across from the edge before.
        let mut across = 0;
        let mut edges = edges(&footprint);
        edges.all(|(a, b)| {
            let Some(along) = (b - a).try_normalize(1e-9) else {
                return true;
            };
            let next = (across..across + corners).map(|at| at % corners);
            let found = { next }.find(|at| wide(along.perp(&(footprint[*at] - a))));
            across = found.unwrap_or(across);
            found.is_some()
        })
    }
}

impl Laid {
    /// Where the body goes from its own frame to stand at `place`.
    #[must_use]
    pub fn location(&self, place: &Place) -> Location {
        let mut rotation = self.rotation;
        let corner = if place.quarter {
            rotation = Matrix3::new(0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0) * rotation;
            Vector3::new(-self.min.y - self.size[1], self.min.x, self.min.z)
        } else {
            self.min
        };
        let move_by = Vector3::new(place.at[0], place.at[1], 0.0) - corner;
        std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                if column == 3 {
                    move_by[row]
                } else {
                    rotation[(row, column)]
                }
            })
        })
    }
}

impl Printer {
    /// The first direction in which `size` is too large, `None` when it fits as it lies or turned
    /// by 90 degrees.
    #[must_use]
    pub fn too_large(&self, size: [f64; 3]) -> Option<Direction> {
        let [width, depth, height] = size;
        let lies =
            |width: f64, depth: f64| width <= self.width + SLACK && depth <= self.depth + SLACK;
        if !lies(width, depth) && !lies(depth, width) {
            return Some(if width > self.width + SLACK {
                Direction::Width
            } else {
                Direction::Depth
            });
        }
        (height > self.height + SLACK).then_some(Direction::Height)
    }

    #[must_use]
    pub const fn along(&self, direction: Direction) -> f64 {
        match direction {
            Direction::Width => self.width,
            Direction::Depth => self.depth,
            Direction::Height => self.height,
        }
    }
}

/// A direction of the plate or up from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Width,
    Depth,
    Height,
}

/// Lays boxes of these `sizes` in rows in the middle of the plate, the deepest first. What has no
/// room there lies past the plate's edge.
#[must_use]
pub fn arrange(sizes: &[[f64; 3]], printer: &Printer) -> Plate {
    let fits =
        |width: f64, depth: f64| width <= printer.width + SLACK && depth <= printer.depth + SLACK;
    let ways: [&dyn Fn(f64, f64) -> bool; 3] = [
        &|_, _| false,
        &|width, depth| depth > width,
        &|width, depth| width > depth,
    ];
    let tried = ways.map(|turns| {
        let quarters: Vec<bool> = sizes
            .iter()
            .map(
                |&[width, depth, _]| match (fits(width, depth), fits(depth, width)) {
                    (true | false, false) => false,
                    (false, true) => true,
                    (true, true) => turns(width, depth),
                },
            )
            .collect();
        rows(sizes, &quarters, printer)
    });
    let each_fits = sizes
        .iter()
        .all(|&[width, depth, _]| fits(width, depth) || fits(depth, width));
    let roomy = tried
        .iter()
        .position(|(_, [width, depth])| fits(*width, *depth));
    let [first, second, third] = tried;
    let (mut places, used) = match roomy {
        Some(1) => second,
        Some(2) => third,
        _ => first,
    };
    let crowded = roomy.is_none() && each_fits;
    let middle = |room: f64, used: f64| {
        let at = (room - used) / 2.0;
        if crowded {
            at.max(0.0)
        } else {
            at
        }
    };
    let from = [
        middle(printer.width, used[0]),
        middle(printer.depth, used[1]),
    ];
    for place in &mut places {
        place.at[0] += from[0];
        place.at[1] += from[1];
    }
    Plate { places, crowded }
}

/// The places of boxes in rows from the front left corner, and the width and depth they take.
fn rows(sizes: &[[f64; 3]], quarters: &[bool], printer: &Printer) -> (Vec<Place>, [f64; 2]) {
    struct Row {
        front: f64,
        used: f64,
    }
    let boxes: Vec<[f64; 2]> = sizes
        .iter()
        .zip(quarters)
        .map(|(&[width, depth, _], quarter)| {
            if *quarter {
                [depth, width]
            } else {
                [width, depth]
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    // Rounded, so noise in the last digits doesn't change the order.
    order.sort_by_key(|&at| {
        let steps = |v: f64| std::cmp::Reverse((v * 1e3).round() as i64);
        (steps(boxes[at][1]), steps(boxes[at][0]))
    });
    let mut places = vec![
        Place {
            quarter: false,
            at: [0.0; 2]
        };
        boxes.len()
    ];
    let mut rows: Vec<Row> = Vec::new();
    let mut taken = [0.0_f64; 2];
    for at in order {
        let [width, depth] = boxes[at];
        let row = rows
            .iter()
            .position(|row| row.used + GAP + width <= printer.width + SLACK)
            .unwrap_or_else(|| {
                let front = if rows.is_empty() { 0.0 } else { taken[1] + GAP };
                rows.push(Row { front, used: -GAP });
                rows.len() - 1
            });
        let row = &mut rows[row];
        let left = row.used + GAP;
        row.used = left + width;
        places[at] = Place {
            quarter: quarters[at],
            at: [left, row.front],
        };
        taken = [taken[0].max(row.used), taken[1].max(row.front + depth)];
    }
    (places, taken)
}

/// The plane of a face's `triangles`, `None` when they bend. `axis` is square to the face where
/// the kernel has it on a plane, whose corners may lie off it by the tolerance of an imported file.
fn flat(
    vertices: &[Vector3<f64>],
    triangles: &[[usize; 3]],
    axis: Option<Vector3<f64>>,
) -> Option<Flat> {
    let first = vertices[triangles.first()?[0]];
    let mut along = Vector3::zeros();
    for triangle in triangles {
        let [a, b, c] = triangle.map(|corner| vertices[corner] - first);
        along += (b - a).cross(&(c - a)) / 2.0;
    }
    let area = along.norm();
    if area < 1e-9 {
        return None;
    }
    let normal = axis.map_or_else(|| along / area, |axis| axis * axis.dot(&along).signum());
    // Noise in the last digits would turn a straight part by them.
    let normal = normal.map(|v| if v.abs() < 1e-9 { 0.0 } else { v });
    let normal = normal.normalize();
    let offset = normal.dot(&first);
    let bend = 1e-6 * offset.abs().max(1.0);
    let straight = || {
        (triangles.iter().flatten())
            .all(|corner| (normal.dot(&vertices[*corner]) - offset).abs() < bend)
    };
    (axis.is_some() || straight()).then_some(Flat {
        normal,
        offset,
        area,
    })
}

/// The most points of a box in a [`Tree`] that is asked `times` times.
const fn leaf(times: usize) -> usize {
    if times < MANY {
        usize::MAX
    } else {
        8
    }
}

fn center_of_mass(vertices: &[Vector3<f64>], triangles: &[[usize; 3]]) -> Vector3<f64> {
    let Some(first) = vertices.first() else {
        return Vector3::zeros();
    };
    let mut volume = 0.0;
    let mut moment = Vector3::zeros();
    for triangle in triangles {
        let [a, b, c] = triangle.map(|corner| vertices[corner] - first);
        let six = a.dot(&b.cross(&c));
        volume += six;
        moment += six * (a + b + c) / 4.0;
    }
    if volume.abs() < 1e-12 {
        return *first;
    }
    first + moment / volume
}

/// A rotation that turns the unit vector `normal` straight down.
fn down(normal: &Vector3<f64>) -> Matrix3<f64> {
    let over = Matrix3::from_diagonal(&Vector3::new(1.0, -1.0, -1.0));
    if normal.z > 0.5 {
        return down(&(over * normal)) * over;
    }
    let to = Vector3::new(0.0, 0.0, -1.0);
    let across = normal.cross(&to).cross_matrix();
    Matrix3::identity() + across + across * across / (1.0 + normal.dot(&to))
}

/// The corners of the convex outline around `points`, counterclockwise.
fn hull(mut points: Vec<Vector2<f64>>) -> Vec<Vector2<f64>> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let half = |points: &mut dyn Iterator<Item = Vector2<f64>>| {
        let mut half: Vec<Vector2<f64>> = Vec::new();
        for point in points {
            while let [.., a, b] = half.as_slice() {
                if (b - a).perp(&(point - a)) > 0.0 {
                    break;
                }
                half.pop();
            }
            half.push(point);
        }
        half.pop();
        half
    };
    let mut lower = half(&mut points.iter().copied());
    lower.extend(half(&mut points.iter().rev().copied()));
    lower
}

/// The corners of `outline` each with the next one.
fn edges(outline: &[Vector2<f64>]) -> impl Iterator<Item = (Vector2<f64>, Vector2<f64>)> + '_ {
    let next = outline.iter().cycle().skip(1);
    outline.iter().copied().zip(next.copied())
}

/// The smallest turn around the vertical that lays `hull` along the plate, `None` when that saves
/// next to nothing.
fn straightened(hull: &[Vector2<f64>]) -> Option<Matrix3<f64>> {
    let corners = hull.iter().map(|corner| (*corner).into());
    let corners = Tree::new(corners, [1.0; 2], leaf(hull.len()), Vec::new());
    let around = |x: Vector2<f64>| {
        let y = Vector2::new(-x.y, x.x);
        let span =
            |axis: Vector2<f64>| corners.furthest(&axis.into()) + corners.furthest(&(-axis).into());
        span(x) * span(y)
    };
    let now = around(Vector2::x());
    let mut best = (now * (1.0 - STRAIGHTENS), None);
    for (a, b) in edges(hull) {
        let Some(edge) = (b - a).try_normalize(1e-9) else {
            continue;
        };
        let area = around(edge);
        if area < 1e-9_f64.mul_add(-now, best.0) {
            best = (area, Some(edge));
        }
    }
    let edge = best.1?;
    let quarters = [
        edge,
        Vector2::new(-edge.y, edge.x),
        -edge,
        Vector2::new(edge.y, -edge.x),
    ];
    let x = quarters
        .into_iter()
        .reduce(|best, x| if x.x > best.x + 1e-9 { x } else { best })?;
    Some(Matrix3::new(x.x, x.y, 0.0, -x.y, x.x, 0.0, 0.0, 0.0, 1.0))
}
