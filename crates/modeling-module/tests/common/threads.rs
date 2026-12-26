//! Rods and plates with a hole, and the thread cut into them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use super::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread_step::{ThreadKind, ThreadLength, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoRef;
use occara::geom::Point;
use occara::shape::{PointState, Shape, SurfaceType, Vertex};
use uuid::Uuid;

pub const THREAD: u128 = 900;

/// Concentric circles of `radii` on `plane`.
pub fn circles(plane: SketchPlane, radii: &[f64]) -> Sketch {
    Sketch {
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: (2..)
            .zip(radii)
            .map(|(id, radius)| {
                (
                    Uuid::from_u128(id),
                    SketchEntity::Circle {
                        center: Uuid::from_u128(1),
                        radius: *radius,
                    },
                )
            })
            .collect(),
        ..rect_sketch(plane, 1, (0.0, 0.0), (1.0, 1.0))
    }
}

pub fn extrude(pd: &mut PersistentData, id: u128, sketch: Sketch, depth: f64, mode: ExtrudeMode) {
    add(pd, id - 100, ModelingOperation::Sketch(sketch));
    add(
        pd,
        id,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(id - 100),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// An upright rod standing on the ground.
pub fn rod(radius: f64, length: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = circles(SketchPlane::World(Plane::XY), &[radius]);
    extrude(&mut pd, 200, sketch, length, ExtrudeMode::Add);
    pd
}

/// A round plate around a hole.
pub fn hole_plate(radius: f64, thickness: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let ground = || SketchPlane::World(Plane::XY);
    extrude(
        &mut pd,
        200,
        circles(ground(), &[radius * 1.6 + 2.0]),
        thickness,
        ExtrudeMode::Add,
    );
    extrude(
        &mut pd,
        220,
        circles(ground(), &[radius]),
        thickness,
        ExtrudeMode::Subtract,
    );
    pd
}

/// The round faces of the model, of rods when `boss` and of holes otherwise, the narrowest first.
pub fn walls(built: &BuiltModel, boss: bool) -> Vec<TopoRef> {
    let mut walls: Vec<(f64, TopoRef)> = built
        .shape
        .faces()
        .filter(|face| {
            matches!(face.surface_type(), Some(SurfaceType::Cylinder { .. }))
                && face.cylinder_span().is_some_and(|span| span.boss == boss)
        })
        .filter_map(|face| {
            Some((
                face.cylinder_radius()?,
                built
                    .names
                    .reference(&Shape::from_face(&face), &built.shape)?,
            ))
        })
        .collect();
    walls.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    walls.into_iter().map(|(_, wall)| wall).collect()
}

/// The model after `thread`, which takes the narrowest wall when it names none: the hole's, else the rod's.
pub fn threaded(pd: &mut PersistentData, mut thread: ThreadStep) -> BuiltModel {
    if thread.faces.is_empty() {
        let before = pd.build();
        let mut found = walls(&before, false);
        found.extend(walls(&before, true));
        thread.faces = found.into_iter().take(1).collect();
    }
    add(pd, THREAD, ModelingOperation::Thread(thread));
    pd.build()
}

/// A screw standing on a wide head, so its thread ends against a face.
pub fn headed_rod(radius: f64, length: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let ground = || SketchPlane::World(Plane::XY);
    let head = radius * 0.8 + 1.0;
    extrude(
        &mut pd,
        200,
        circles(ground(), &[radius * 1.8 + 1.0]),
        head,
        ExtrudeMode::Add,
    );
    let sketch = circles(ground(), &[radius]);
    extrude(&mut pd, 220, sketch, head + length, ExtrudeMode::Add);
    pd
}

/// How a nut stands on its screw, both upright about Z with the start of their threads at `screw_top` and `nut_top`.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub pitch: f64,
    pub play: f64,
    pub left_handed: bool,
    pub screw_top: f64,
    pub nut_top: f64,
    /// How far the nut is turned down onto the screw, from both tops at one height.
    pub down: f64,
}

/// How far the measured play may lie from the play asked for, in mm.
pub const PLAY_ERROR: f64 = 0.004;

impl Fit {
    /// Where the turned down nut holds its point `p`.
    fn place(&self, p: [f64; 3]) -> [f64; 3] {
        // Both threads start alike, so a nut half a pitch down sits with its ridges in the screw's grooves.
        let turns = (self.down / self.pitch - 0.5).fract();
        let hand = if self.left_handed { 1.0 } else { -1.0 };
        let (sin, cos) = (hand * turns * std::f64::consts::TAU).sin_cos();
        [
            p[0] * cos - p[1] * sin,
            p[0] * sin + p[1] * cos,
            p[2] - self.nut_top + self.screw_top - self.down,
        ]
    }

    /// Measures the gap from the nut's surface to the screw with `points` points, `Err` telling where it is wrong.
    /// Every point must stay the play away from the screw, and `flanks` of them must meet it right behind the play.
    pub fn measure(&self, screw: &Shape, nut: &Shape, points: usize) -> Result<Measured, String> {
        let mesh = nut
            .mesh_mapped_with_normals(0.02 * self.pitch)
            .map_err(|e| e.to_string())?;
        let all: Vec<([f64; 3], [f64; 3])> = mesh
            .vertices()
            .iter()
            .zip(mesh.normals())
            .map(|(p, n)| (*p, n.map(f64::from)))
            .collect();
        let (low, high) = screw.bounding_box().ok_or("no screw")?;
        let reach = high[0].max(high[1]);
        // The outside of the nut says nothing about the thread.
        let inner: Vec<_> = all
            .into_iter()
            .filter(|(p, _)| p[0].hypot(p[1]) < reach + self.pitch)
            .collect();
        let step = (inner.len() / points).max(1);
        let chosen: Vec<_> = inner.into_iter().step_by(step).collect();
        let shifted = |by: f64| -> Vec<[f64; 3]> {
            chosen
                .iter()
                .map(|(p, n)| self.place(std::array::from_fn(|i| p[i] + n[i] * by)))
                .collect()
        };
        let states = |by: f64| {
            screw
                .classify_points(&shifted(by), 1e-7)
                .ok_or("the kernel can't tell where the points lie")
        };
        let clear = states(self.play - PLAY_ERROR)?;
        // The kernel sometimes takes a point beside a face for one behind it, so the distance decides.
        for (at, _) in chosen
            .iter()
            .zip(clear)
            .filter(|(_, state)| *state != PointState::Outside)
        {
            let [x, y, z] = self.place(at.0);
            let point = Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)));
            let gap = screw.distance(&point).ok_or("no distance")?.value;
            let inside = screw.classify_points(&[[x, y, z]], 1e-7);
            // Without play the halves touch, and rounding decides the side of a point on both.
            let overlaps = gap > PLAY_ERROR && inside != Some(vec![PointState::Outside]);
            if gap < self.play - PLAY_ERROR || overlaps {
                return Err(format!("{gap} mm of play at {at:?} of the nut, {inside:?}"));
            }
        }
        let met = states(self.play + PLAY_ERROR)?;
        let touching: Vec<f64> = met
            .iter()
            .zip(&chosen)
            .filter(|(state, _)| **state == PointState::Inside)
            .map(|(_, (p, _))| self.place(*p)[2])
            .collect();
        Ok(Measured {
            points: chosen.len(),
            touching: touching.len(),
            low: touching.iter().copied().fold(f64::INFINITY, f64::min) - low[2],
            high: touching.iter().copied().fold(f64::NEG_INFINITY, f64::max) - low[2],
        })
    }
}

/// What [`Fit::measure`] found.
#[derive(Debug, Clone, Copy)]
pub struct Measured {
    pub points: usize,
    /// The points with exactly the play between them and the screw.
    pub touching: usize,
    /// The lowest and highest of those above the bottom of the screw.
    pub low: f64,
    pub high: f64,
}

/// A screw thread to cut into a screw and its nut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub diameter: f64,
    pub pitch: f64,
    pub play: f64,
    pub left_handed: bool,
}

impl Case {
    pub fn step(self) -> ThreadStep {
        ThreadStep {
            diameter: self.diameter,
            pitch: self.pitch,
            play: self.play,
            left_handed: self.left_handed,
            ..ThreadStep::default()
        }
    }
}

/// Cuts `case` into a screw on a head and into a nut and turns the nut from the first ridge onto the screw to
/// its head, `Err` where they come closer than the play or stay further apart. `points` are looked at each time.
pub fn turned_together(case: Case, points: usize) -> Result<(), String> {
    let Case {
        diameter, pitch, ..
    } = case;
    let (length, nut_height) = (10.0 * pitch, 5.0 * pitch);
    let screw = threaded(&mut headed_rod(diameter / 2.0, length), case.step());
    let nut = threaded(
        &mut hole_plate(diameter / 2.0 - pitch / 2.0, nut_height),
        case.step(),
    );
    for built in [&screw, &nut] {
        if let Some(error) = built.errors.first() {
            return Err(error.error.to_string());
        }
    }
    let (_, high) = screw.shape.bounding_box().ok_or("no screw")?;
    // The run out at the head takes less than two pitches.
    let last = length - nut_height - 1.9 * pitch;
    for down in [0.8 * pitch, 2.55 * pitch, last] {
        let fit = Fit {
            pitch,
            play: case.play,
            left_handed: case.left_handed,
            screw_top: high[2],
            nut_top: nut_height,
            down,
        };
        let measured = fit
            .measure(&screw.shape, &nut.shape, points)
            .map_err(|e| format!("{:.2} pitches down: {e}", down / pitch))?;
        // Both flanks meet all along the turns the two share.
        let shared = down.min(nut_height);
        if measured.high - measured.low < shared - 1.5 * pitch || measured.touching < 10 {
            return Err(format!(
                "{:.2} pitches down only {measured:?} meet",
                down / pitch
            ));
        }
    }
    Ok(())
}

/// A jar lid thread to raise on a neck and in its lid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lid {
    /// The outer diameter of the neck.
    pub neck: f64,
    pub pitch: f64,
    pub play: f64,
    pub left_handed: bool,
}

impl Lid {
    /// The thread, `turns` long.
    pub fn step(self, turns: f64) -> ThreadStep {
        ThreadStep {
            kind: ThreadKind::JarLid,
            pitch: self.pitch,
            length: ThreadLength::Distance {
                length: turns * self.pitch,
            },
            play: self.play,
            left_handed: self.left_handed,
            ..ThreadStep::default()
        }
    }
}

/// Raises `lid` on a neck and in the lid the dialog names for it and turns the lid down, `Err` where they come
/// closer than the play or stay further apart. `points` are looked at each time.
pub fn closed_together(lid: Lid, points: usize) -> Result<(), String> {
    let pitch = lid.pitch;
    let (length, height) = (5.0 * pitch, 3.0 * pitch);
    let neck = threaded(&mut headed_rod(lid.neck / 2.0, length), lid.step(2.5));
    let cap = threaded(
        &mut hole_plate(0.6_f64.mul_add(pitch, lid.neck) / 2.0, height),
        lid.step(2.5),
    );
    for built in [&neck, &cap] {
        if let Some(error) = built.errors.first() {
            return Err(error.error.to_string());
        }
    }
    let (_, high) = neck.shape.bounding_box().ok_or("no neck")?;
    for down in [0.5 * pitch, 0.85 * pitch, 1.6 * pitch] {
        let fit = Fit {
            pitch,
            play: lid.play,
            left_handed: lid.left_handed,
            screw_top: high[2],
            nut_top: height,
            down,
        };
        let measured = fit
            .measure(&neck.shape, &cap.shape, points)
            .map_err(|e| format!("{:.2} pitches down: {e}", down / pitch))?;
        // The tips of both ridges meet the other wall right behind the play.
        if measured.touching < 10 {
            return Err(format!(
                "{:.2} pitches down only {measured:?} meet",
                down / pitch
            ));
        }
    }
    Ok(())
}

/// Over how many turns the thread of a closed lid pulls against the one of its neck, 2 turns long. The lid
/// is `depth` deep with the thread `inner`, and turned until it is tight. `None` when it can't close.
pub fn turns_held(lid: Lid, inner: &ThreadStep, depth: f64) -> Option<f64> {
    const ANGLES: usize = 24;
    /// The steps along the axis per pitch.
    const FINE: usize = 20;
    let pitch = lid.pitch;
    let top = depth + pitch;
    let neck = threaded(&mut rod(lid.neck / 2.0, top), lid.step(2.0));
    let hole = 0.6_f64.mul_add(pitch, lid.neck) / 2.0;
    let cap = threaded(&mut hole_plate(hole, depth), inner.clone());
    // Halfway between the neck and the hole both ridges have half their height.
    let radius = 0.15_f64.mul_add(pitch, lid.neck / 2.0);
    let rows = (depth / pitch * FINE as f64).round() as usize;
    // Whether material is there, for every angle from the bottom of the closed lid down.
    let below = |shape: &Shape, at: &dyn Fn(f64, f64) -> [f64; 3]| -> Vec<Vec<bool>> {
        let turn = |angle: usize| angle as f64 / ANGLES as f64 * std::f64::consts::TAU;
        let down = |row: usize| (row as f64 + 0.5) * pitch / FINE as f64;
        let points: Vec<[f64; 3]> = (0..ANGLES)
            .flat_map(|angle| (0..rows).map(move |row| (angle, row)))
            .map(|(angle, row)| at(turn(angle), down(row)))
            .collect();
        let states = shape.classify_points(&points, 1e-7).expect("points");
        let inside: Vec<bool> = states.iter().map(|s| *s != PointState::Outside).collect();
        inside.chunks(rows).map(<[bool]>::to_vec).collect()
    };
    let around = |angle: f64, z: f64| [radius * angle.cos(), radius * angle.sin(), z];
    let outside = below(&neck.shape, &|angle, down| around(angle, top - down));
    // The lid is modeled with its opening up and turned over to close it.
    let inside = below(&cap.shape, &|angle, down| around(-angle, down));
    let closed = (0..ANGLES).filter_map(|turned| {
        let mut held = 0;
        for (angle, neck) in outside.iter().enumerate() {
            let cap = &inside[(angle + turned) % ANGLES];
            if neck.iter().zip(cap).any(|(a, b)| *a && *b) {
                return None;
            }
            // The lid's ridge lies right under the neck's.
            let touches = |row: usize| neck[row] && cap[row + 1..].iter().take(2).any(|c| *c);
            held += usize::from((0..rows).any(touches));
        }
        Some(held as f64 / ANGLES as f64)
    });
    closed.reduce(f64::max)
}
