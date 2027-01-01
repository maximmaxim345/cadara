//! Triangle mesh export of solids as binary STL, 3MF and OBJ, in millimetres.

use occara::shape::{MappedMesh, MeshError, OperationError, PlannedTriangles, Shape};
use std::collections::{HashMap, HashSet};
use std::io::Write;

/// How closely the exported triangles follow curved surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Refinement {
    Low,
    #[default]
    Medium,
    High,
}

impl Refinement {
    /// Maximum distance in millimetres between a triangle and the surface.
    #[must_use]
    pub const fn deflection(self) -> f64 {
        match self {
            Self::Low => 0.1,
            Self::Medium => 0.01,
            Self::High => 0.002,
        }
    }
}

/// Why a shape could not be turned into [`Triangles`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrianglesError {
    #[error(transparent)]
    Copy(OperationError),
    #[error(transparent)]
    Mesh(#[from] MeshError),
    #[error("A flat face has too many points around it to be made of triangles.")]
    TooLarge,
}

/// A copy of `shape` with the triangles of a file. It has none yet, so finer ones from the viewport
/// cannot win.
fn meshed(shape: &Shape, refinement: Refinement) -> Result<Shape, TrianglesError> {
    let copy = shape.deep_copy().map_err(TrianglesError::Copy)?;
    copy.triangulate_exact(refinement.deflection(), f64::INFINITY)?
        .ok_or(TrianglesError::TooLarge)?;
    Ok(copy)
}

/// An indexed triangle mesh, triangles wound counterclockwise seen from outside.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Triangles {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl Triangles {
    /// Meshes `shape`, sharing the vertices that faces have in common.
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape or
    /// [`Self::planned`] gives no number.
    pub fn of(shape: &Shape, refinement: Refinement) -> Result<Self, TrianglesError> {
        Ok(Self::of_with_volume(shape, refinement)?.0)
    }

    /// The file mesh and the signed volume of its tessellation before rounding, in cubic millimeters.
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape.
    pub fn of_with_volume(
        shape: &Shape,
        refinement: Refinement,
    ) -> Result<(Self, f64), TrianglesError> {
        let mesh = Self::mesh(shape, refinement)?;
        Ok((Self::welded(&mesh, |_| ()), source_volume(&mesh)))
    }

    /// Like [`Self::of_with_volume`], with the bounds of the mesh before rounding its vertices to `f32`.
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape.
    pub fn of_with_bounds(
        shape: &Shape,
        refinement: Refinement,
    ) -> Result<(Self, f64, Option<crate::together::Bounds>), TrianglesError> {
        let mesh = Self::mesh(shape, refinement)?;
        let bounds = crate::together::bounds(mesh.vertices().iter().copied());
        Ok((Self::welded(&mesh, |_| ()), source_volume(&mesh), bounds))
    }

    fn mesh(shape: &Shape, refinement: Refinement) -> Result<MappedMesh, TrianglesError> {
        Ok(meshed(shape, refinement)?.mesh_mapped(refinement.deflection())?)
    }

    /// About how many triangles [`Self::of`] makes of `shape`, without making them. `None` when
    /// they take so much memory that their number does not tell.
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or measure the shape.
    pub fn planned(
        shape: &Shape,
        refinement: Refinement,
    ) -> Result<Option<PlannedTriangles>, TrianglesError> {
        let copy = shape.deep_copy().map_err(TrianglesError::Copy)?;
        Ok(copy.triangulate_exact(refinement.deflection(), 0.0)?)
    }

    /// The triangles of `mesh` with one vertex per place, calling `keep` with the vertices in
    /// `mesh` of each one that has a size.
    fn welded(mesh: &MappedMesh, mut keep: impl FnMut([usize; 3])) -> Self {
        let mut places: HashMap<[u32; 3], u32> = HashMap::new();
        let mut result = Self::default();
        let remap: Vec<u32> = mesh
            .vertices()
            .iter()
            .map(|p| {
                let at = [p[0] as f32, p[1] as f32, p[2] as f32];
                // Adding zero turns -0.0 into 0.0 so both weld.
                *places
                    .entry(at.map(|v| (v + 0.0).to_bits()))
                    .or_insert_with(|| {
                        result.vertices.push(at);
                        (result.vertices.len() - 1) as u32
                    })
            })
            .collect();
        for &corners in mesh.indices().as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| remap[i]);
            if a != b && b != c && a != c {
                result.triangles.push([a, b, c]);
                keep(corners);
            }
        }
        result
    }

    /// These triangles moved by `location`.
    #[must_use]
    pub fn placed(mut self, location: &occara::step::Location) -> Self {
        for vertex in &mut self.vertices {
            let [x, y, z] = vertex.map(f64::from);
            *vertex =
                location.map(|[a, b, c, d]| a.mul_add(x, b.mul_add(y, c.mul_add(z, d))) as f32);
        }
        self
    }
}

/// Relative volume change from the original tessellation to the placed file mesh.
///
/// Returns `None` for invalid file indices or a missing, nonpositive or non-finite volume.
#[must_use]
pub fn volume_error(mesh: &MappedMesh, placed: &Triangles) -> Option<f64> {
    placed.volume_error(source_volume(mesh))
}

// Keep only the volume while 3MF groups the bodies, not another copy of every vertex.
fn source_volume(mesh: &MappedMesh) -> f64 {
    use glam::DVec3;

    let vertices = mesh.vertices();
    let Some(&first) = vertices.first() else {
        return 0.;
    };
    let origin = DVec3::from(first);
    mesh.indices()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| DVec3::from(vertices[i]) - origin);
            a.dot(b.cross(c))
        })
        .sum::<f64>()
        / 6.
}

impl Triangles {
    /// The signed volume inside, in cubic millimeters. `None` without vertices, for invalid indices
    /// and where it is not finite.
    #[must_use]
    pub fn volume(&self) -> Option<f64> {
        use glam::DVec3;

        // Measured about a nearby vertex, also after a large translation.
        let origin = DVec3::from(self.vertices.first()?.map(f64::from));
        let point = |index: u32| {
            let vertex = self.vertices.get(index as usize)?;
            Some(DVec3::from(vertex.map(f64::from)) - origin)
        };
        let mut volume = 0.;
        for triangle in &self.triangles {
            let [a, b, c] = triangle.map(point);
            volume += a?.dot(b?.cross(c?));
        }
        volume /= 6.;
        volume.is_finite().then_some(volume)
    }

    /// Relative change from the volume returned by [`Self::of_with_volume`], after placement.
    /// Returns `None` for invalid indices or a missing, nonpositive or non-finite volume.
    #[must_use]
    pub fn volume_error(&self, source: f64) -> Option<f64> {
        let file = self.volume()?;
        (source > 0. && source.is_finite() && file > 0.).then(|| (file - source).abs() / source)
    }
}

/// [`Triangles`] with the surface's normal at every corner, so curved faces shade smooth while
/// the edges between faces stay sharp.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShadedTriangles {
    pub mesh: Triangles,
    /// Outward unit normals.
    pub normals: Vec<[f32; 3]>,
    /// The normal in `normals` of each corner of each triangle.
    pub corners: Vec<[u32; 3]>,
}

impl ShadedTriangles {
    /// Meshes `shape` into the triangles of [`Triangles::of`].
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape or
    /// [`Triangles::planned`] gives no number.
    pub fn of(shape: &Shape, refinement: Refinement) -> Result<Self, TrianglesError> {
        Ok(Self::of_with_volume(shape, refinement)?.0)
    }

    /// The file mesh and the signed volume of its tessellation before rounding, in cubic millimeters.
    ///
    /// # Errors
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape.
    pub fn of_with_volume(
        shape: &Shape,
        refinement: Refinement,
    ) -> Result<(Self, f64), TrianglesError> {
        let mapped =
            meshed(shape, refinement)?.mesh_mapped_with_normals(refinement.deflection())?;
        let mut kept = Vec::new();
        let mesh = Triangles::welded(&mapped, |corners| kept.push(corners));
        let mut normals = Vec::new();
        let mut places: HashMap<[i32; 3], u32> = HashMap::new();
        let corners = mesh
            .triangles
            .iter()
            .zip(kept)
            .map(|(triangle, kept)| {
                kept.map(|corner| {
                    let mut at = mapped.normals()[corner];
                    // The surface has no normal here, like at the tip of a cone.
                    if at.iter().all(|v| *v == 0.0) {
                        let [a, b, c] = triangle.map(|i| mesh.vertices[i as usize]);
                        at = normal(a, b, c);
                    }
                    *places.entry(at.map(normal_steps)).or_insert_with(|| {
                        normals.push(at);
                        (normals.len() - 1) as u32
                    })
                })
            })
            .collect();
        Ok((
            Self {
                mesh,
                normals,
                corners,
            },
            source_volume(&mapped),
        ))
    }

    /// These triangles and their normals moved by `location`.
    #[must_use]
    pub fn placed(mut self, location: &occara::step::Location) -> Self {
        for normal in &mut self.normals {
            let [x, y, z] = normal.map(f64::from);
            *normal = location.map(|[a, b, c, _]| a.mul_add(x, b.mul_add(y, c * z)) as f32);
        }
        self.mesh = self.mesh.placed(location);
        self
    }
}

/// A component of a unit normal in the steps OBJ files write it in, 0.006 degrees apart.
fn normal_steps(value: f32) -> i32 {
    (value * 1e4).round() as i32
}

/// Binary STL of all `parts` in one file.
#[must_use]
pub fn stl(parts: &[Triangles]) -> Vec<u8> {
    let count: usize = parts.iter().map(|p| p.triangles.len()).sum();
    let mut out = Vec::with_capacity(84 + 50 * count);
    let mut header = [0u8; 80];
    let name = b"Hinagata binary STL, millimetres";
    header[..name.len()].copy_from_slice(name);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for part in parts {
        for &triangle in &part.triangles {
            let [a, b, c] = triangle.map(|i| part.vertices[i as usize]);
            let normal = normal(a, b, c);
            for value in normal
                .iter()
                .chain(a.iter())
                .chain(b.iter())
                .chain(c.iter())
            {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.extend_from_slice(&[0, 0]);
        }
    }
    out
}

fn normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let origin = glam::Vec3::from(a);
    (glam::Vec3::from(b) - origin)
        .cross(glam::Vec3::from(c) - origin)
        .normalize_or_zero()
        .into()
}

/// OBJ file with one object per part, named by its name, with `_` for characters some
/// readers end a name at and a number after a second one of the same name.
#[must_use]
pub fn obj(parts: &[(String, ShadedTriangles)]) -> Vec<u8> {
    let (names, _) = object_names(parts.iter().map(|(name, _)| name.as_str()));
    write_obj(parts, &names)
}

/// Like [`obj`], but return `None` before encoding if making the object names
/// unique needs more than `extra_name_bytes` in suffixes.
#[must_use]
pub fn obj_with_suffix_limit(
    parts: &[(String, ShadedTriangles)],
    extra_name_bytes: usize,
) -> Option<Vec<u8>> {
    let (names, suffixes) = object_names(parts.iter().map(|(name, _)| name.as_str()));
    (suffixes <= extra_name_bytes).then(|| write_obj(parts, &names))
}

fn write_obj(parts: &[(String, ShadedTriangles)], names: &[String]) -> Vec<u8> {
    // Enough for most models, since growing a large file copies it.
    let size: usize = parts
        .iter()
        .map(|(_, part)| {
            40 * part.mesh.vertices.len() + 30 * part.normals.len() + 45 * part.corners.len()
        })
        .sum();
    let mut out = Vec::with_capacity(size);
    let _ = writeln!(out, "# Hinagata OBJ, millimetres, Z up");
    // OBJ counts the vertices and normals of the whole file from 1.
    let (mut vertices, mut normals) = (1, 1);
    for (name, (_, part)) in names.iter().zip(parts) {
        let _ = writeln!(out, "o {name}");
        for [x, y, z] in &part.mesh.vertices {
            let _ = writeln!(out, "v {x} {y} {z}");
        }
        for normal in &part.normals {
            let [x, y, z] = normal.map(|v| f64::from(normal_steps(v)) / 1e4);
            let _ = writeln!(out, "vn {x} {y} {z}");
        }
        for (triangle, corners) in part.mesh.triangles.iter().zip(&part.corners) {
            let [a, b, c] = triangle.map(|i| i + vertices);
            let [na, nb, nc] = corners.map(|i| i + normals);
            let _ = writeln!(out, "f {a}//{na} {b}//{nb} {c}//{nc}");
        }
        vertices += part.mesh.vertices.len() as u32;
        normals += part.normals.len() as u32;
    }
    out
}

/// `names` as object names every OBJ reader tells apart: `_` in place of white space, where some
/// end a name, of `#`, which starts a comment, and of `\`, which continues a line, and a number
/// after a second one of the same name.
fn object_names<'a>(names: impl Iterator<Item = &'a str>) -> (Vec<String>, usize) {
    let taken = |c: char| c.is_whitespace() || c.is_control() || c == '#' || c == '\\';
    let names: Vec<String> = names.map(|name| name.replace(taken, "_")).collect();
    let mut all: HashSet<String> = names.iter().cloned().collect();
    let mut used = HashSet::new();
    let mut suffixes = 0;
    let names = names
        .into_iter()
        .map(|name| {
            if used.insert(name.clone()) {
                return name;
            }
            let mut n = 2;
            loop {
                let numbered = format!("{name}_{n}");
                if all.insert(numbered.clone()) {
                    suffixes += numbered.len() - name.len();
                    return numbered;
                }
                n += 1;
            }
        })
        .collect();
    (names, suffixes)
}

/// The material of 3MF objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub name: String,
    /// sRGB codes of its color.
    pub color: [u8; 3],
}

/// A body of a 3MF [`Object`].
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    /// Only written for one of several.
    pub name: String,
    pub base: Option<Base>,
    pub triangles: Triangles,
}

/// An object of a 3MF file: one body, or several a slicer keeps in place around each other.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub name: String,
    pub bodies: Vec<Body>,
}

impl From<Body> for Object {
    fn from(body: Body) -> Self {
        Self {
            name: body.name.clone(),
            bodies: vec![body],
        }
    }
}

/// `text` as an XML attribute holds it, without the characters XML can't hold.
fn escaped(text: &str) -> String {
    text.replace(
        |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'),
        "",
    )
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
    .replace('"', "&quot;")
}

/// 3MF package of `objects`, with a group of the materials they use. An object of several bodies
/// has each body as a component.
#[must_use]
pub fn three_mf(objects: &[Object]) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut bases: Vec<&Base> = Vec::new();
    for body in objects.iter().flat_map(|object| &object.bodies) {
        if let Some(base) = body.base.as_ref().filter(|base| !bases.contains(base)) {
            bases.push(base);
        }
    }
    // An object of several bodies takes an id more than its bodies.
    let ids = |object: &Object| object.bodies.len() + usize::from(object.bodies.len() != 1);
    let group = objects.iter().map(ids).sum::<usize>() + 1;
    let mut model = String::from(concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        "\n",
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">"#,
        "\n<resources>\n",
    ));
    if !bases.is_empty() {
        let _ = writeln!(model, r#"<basematerials id="{group}">"#);
        for Base { name, color } in &bases {
            let name = escaped(name);
            let [r, g, b] = color;
            let _ = writeln!(
                model,
                r##"<base name="{name}" displaycolor="#{r:02X}{g:02X}{b:02X}"/>"##
            );
        }
        model.push_str("</basematerials>\n");
    }
    let look = |body: &Body| {
        let base = body.base.as_ref()?;
        Some((group, bases.iter().position(|b| *b == base)?))
    };
    let mut items = String::new();
    let mut id = 0;
    for object in objects {
        if let [body] = object.bodies.as_slice() {
            id += 1;
            add_mesh(&mut model, id, &object.name, body, look(body));
        } else {
            let first = id + 1;
            for body in &object.bodies {
                id += 1;
                add_mesh(&mut model, id, &body.name, body, look(body));
            }
            let bodies = first..=id;
            id += 1;
            let name = escaped(&object.name);
            let _ = write!(
                model,
                r#"<object id="{id}" name="{name}" type="model"><components>"#
            );
            for body in bodies {
                let _ = write!(model, r#"<component objectid="{body}"/>"#);
            }
            model.push_str("</components></object>\n");
        }
        let _ = writeln!(items, r#"<item objectid="{id}"/>"#);
    }
    let _ = write!(model, "</resources>\n<build>\n{items}</build>\n</model>\n");
    zip(&[
        (
            "[Content_Types].xml",
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
                r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                r#"<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>"#,
                "</Types>",
            )
            .as_bytes(),
        ),
        (
            "_rels/.rels",
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                r#"<Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>"#,
                "</Relationships>",
            )
            .as_bytes(),
        ),
        ("3D/3dmodel.model", model.as_bytes()),
    ])
}

/// Adds the object `id` of one `body` to the resources of `model`, with the group and the index
/// of its material.
fn add_mesh(
    model: &mut String,
    id: usize,
    name: &str,
    body: &Body,
    material: Option<(usize, usize)>,
) {
    use std::fmt::Write as _;
    let name = escaped(name);
    let _ = write!(model, r#"<object id="{id}" name="{name}" type="model""#);
    if let Some((group, index)) = material {
        let _ = write!(model, r#" pid="{group}" pindex="{index}""#);
    }
    model.push_str("><mesh><vertices>\n");
    for [x, y, z] in &body.triangles.vertices {
        let _ = writeln!(model, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
    }
    model.push_str("</vertices><triangles>\n");
    for [a, b, c] in &body.triangles.triangles {
        let _ = writeln!(model, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
    }
    model.push_str("</triangles></mesh></object>\n");
}

/// A zip archive of deflated `files`.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in files {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder
            .write_all(data)
            .expect("writing into a Vec cannot fail");
        let packed = encoder.finish().expect("writing into a Vec cannot fail");
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let offset = out.len() as u32;
        // Version 2.0, no flags, deflate, 1980-01-01 00:00, then crc and sizes.
        let mut common = Vec::new();
        common.extend_from_slice(&20u16.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&8u16.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&0x21u16.to_le_bytes());
        common.extend_from_slice(&crc.sum().to_le_bytes());
        common.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        common.extend_from_slice(&(data.len() as u32).to_le_bytes());
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);

        directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        directory.extend_from_slice(&20u16.to_le_bytes());
        directory.extend_from_slice(&common);
        // Comment length, disk, internal and external attributes, then the entry's offset.
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let directory_offset = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
