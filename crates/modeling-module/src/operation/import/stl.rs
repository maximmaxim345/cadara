//! STL files read as solids: triangles of one plane become one face, all others a face of their own.

mod faces;
mod mesh;

use crate::step_error::ImportError;
use faces::Regions;
use mesh::Mesh;
use nalgebra::Point3;
use occara::shape::{PlanarFace, Shape};
use occara::step::ReadWatch;
use std::collections::HashMap;

/// The most triangles a file may have. A model of more faces is too slow to work with.
pub const TRIANGLES: usize = 20_000;

type Corner = Point3<f64>;

/// The solids of an STL file whose lengths are `unit` mm long, one per closed surface that is no
/// cavity, and how many surfaces were too thin for one. What it returns once `watch` stopped it
/// means nothing.
///
/// # Errors
/// Returns [`ImportError`] when the file is damaged or cut off, has more than [`TRIANGLES`]
/// triangles, its triangles don't close or all they enclose is too thin.
pub(super) fn solids(
    bytes: &[u8],
    unit: f64,
    watch: &ReadWatch,
) -> Result<(Vec<Shape>, usize), ImportError> {
    let File { points, rounding } = File::read(bytes)?;
    let mut mesh = Mesh::closed(&points, rounding)?;
    let shells = mesh.shells(watch);
    if shells.solids.is_empty() {
        return Err(ImportError::ThinMesh);
    }
    let regions = Regions::of(&mesh);
    // Only the result is scaled, so the same faces are found in every unit.
    let scaled = |at: Corner| (at * unit).into();
    // Where faces are fitted to many triangles their planes miss the corners a little.
    let mut corners: Vec<([f64; 3], f64)> =
        mesh.corners.iter().map(|at| (scaled(*at), 1e-7)).collect();
    let mut faces = vec![Vec::new(); shells.of.iter().max().map_or(0, |last| last + 1)];
    let outlines = regions.outlines(&mesh)?.into_iter();
    for ((loops, plane), first) in outlines.zip(&regions.planes).zip(&regions.first) {
        for corner in loops.iter().flatten() {
            let off = plane.distance(mesh.corners[*corner as usize]) * unit;
            let tolerance = &mut corners[*corner as usize].1;
            *tolerance = tolerance.max(off * 1.01);
        }
        faces[shells.of[*first]].push(PlanarFace {
            point: scaled(plane.point),
            normal: plane.normal.into(),
            loops,
        });
    }
    let solid = |solid: &Vec<usize>| -> Result<Shape, ImportError> {
        let mut faces: Vec<_> = solid
            .iter()
            .map(|s| std::mem::take(&mut faces[*s]))
            .collect();
        let mut used = HashMap::new();
        let mut own = Vec::new();
        let loops = faces.iter_mut().flatten().flat_map(|face| &mut face.loops);
        for corner in loops.flatten() {
            *corner = *used
                .entry(*corner)
                .or_insert_with(|| mesh::added(&mut own, corners[*corner as usize]));
        }
        Shape::planar_solid(&own, &faces).map_err(|_| ImportError::Kernel)
    };
    let solids = shells.solids.iter().map(solid);
    Ok((solids.collect::<Result<_, _>>()?, shells.left_out))
}

/// Whether `bytes` are laid out like an STL file.
pub(super) fn is_stl(bytes: &[u8]) -> bool {
    is_text(bytes) || binary(bytes).is_some()
}

fn is_text(bytes: &[u8]) -> bool {
    let word = bytes.trim_ascii_start().get(..5);
    word.is_some_and(|word| word.eq_ignore_ascii_case(b"solid"))
}

/// How many triangles a binary file has and their records.
fn binary(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let count = bytes
        .get(80..84)?
        .try_into()
        .expect("four bytes are cut out");
    let count = usize::try_from(u32::from_le_bytes(count)).ok()?;
    let records = bytes.get(84..)?;
    let length = count.checked_mul(50)?;
    // Binary files may start with "solid" too, so the size tells first.
    let fits = records.len() == length || (!is_text(bytes) && records.len() > length && count > 0);
    fits.then(|| (count, &records[..length]))
}

/// How far the numbers of a binary file round, two steps of an `f32` as a part of the number.
const BINARY_ROUNDING: f64 = 2.4e-7;

/// The numbers of a file.
struct File {
    /// Three corners per triangle.
    points: Vec<Corner>,
    /// How far they round, as a part of the largest one.
    rounding: f64,
}

impl File {
    fn read(bytes: &[u8]) -> Result<Self, ImportError> {
        let file = match binary(bytes) {
            None => Self::from_text(bytes)?,
            Some((count, _)) if count > TRIANGLES => return Err(ImportError::ManyTriangles(count)),
            Some((_, records)) => Self {
                points: records
                    .as_chunks::<50>()
                    .0
                    .iter()
                    .flat_map(binary_corners)
                    .collect(),
                rounding: BINARY_ROUNDING,
            },
        };
        // Text may hold numbers whose products are infinite.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "too large ones become infinite"
        )]
        let fits = |x: &f64| (*x as f32).is_finite();
        if file.points.iter().all(|at| at.iter().all(fits)) {
            Ok(file)
        } else {
            Err(ImportError::Unreadable)
        }
    }

    fn from_text(bytes: &[u8]) -> Result<Self, ImportError> {
        // The name of the part may be in any encoding.
        let text = String::from_utf8_lossy(bytes);
        let mut points = Vec::new();
        let mut corners = 0;
        let mut digits = 6;
        let mut from_binary = true;
        let mut ended = false;
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            let word = words.next().unwrap_or_default().to_ascii_lowercase();
            match word.as_str() {
                "vertex" => {
                    let numbers =
                        words.map_while(|word| Some((word.parse().ok()?, digits_of(word))));
                    let numbers: Vec<(f64, i32)> = numbers.collect();
                    for (number, count) in &numbers {
                        digits = digits.max(*count);
                        from_binary &= is_binary(*number, *count);
                    }
                    let numbers: Vec<f64> = numbers.iter().map(|(number, _)| *number).collect();
                    let at = <[f64; 3]>::try_from(numbers).map_err(|_| ImportError::Unreadable)?;
                    points.push(at.into());
                    corners += 1;
                }
                "endloop" if corners == 3 => corners = 0,
                "endloop" => return Err(ImportError::Unreadable),
                "endsolid" => ended = true,
                _ => {}
            }
        }
        if !ended || corners > 0 || points.is_empty() {
            return Err(ImportError::Unreadable);
        }
        if points.len() / 3 > TRIANGLES {
            return Err(ImportError::ManyTriangles(points.len() / 3));
        }
        // Many programs write the numbers of a binary file with more digits than those have.
        let rounding = 2.0 * step(digits.min(12));
        let rounding = if from_binary {
            rounding.max(BINARY_ROUNDING)
        } else {
            rounding
        };
        Ok(Self { points, rounding })
    }
}

/// The corners of a triangle in a binary file.
fn binary_corners(record: &[u8; 50]) -> [Corner; 3] {
    let number = |at: usize| {
        let bytes = record[at..at + 4]
            .try_into()
            .expect("four bytes are cut out");
        f64::from(f32::from_le_bytes(bytes))
    };
    // The normal comes first, which the corners give more exactly.
    [12, 24, 36].map(|at| Corner::new(number(at), number(at + 4), number(at + 8)))
}

/// How many digits `number` is written with, not counting zeros before the first other one.
fn digits_of(number: &str) -> i32 {
    let number = number.split(['e', 'E']).next().unwrap_or_default();
    let digits = number.bytes().filter(u8::is_ascii_digit);
    let count = digits.skip_while(|digit| *digit == b'0').count();
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// The largest step between numbers of `digits` digits, as a part of the number.
fn step(digits: i32) -> f64 {
    // `powi` may round differently on each platform.
    (1..digits).fold(1.0, |step, _| step / 10.0)
}

/// Whether `number`, written with `digits` digits, may be one of a binary file.
fn is_binary(number: f64, digits: i32) -> bool {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the rounding is what is measured"
    )]
    let nearest = f64::from(number as f32);
    (number - nearest).abs() <= number.abs() * step(digits.min(16))
}
