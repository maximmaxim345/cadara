//! Triangle mesh export of solids as binary STL and 3MF, in millimetres.

use occara::shape::{MeshError, OperationError, Shape};
use std::collections::HashMap;
use std::io::Write;

/// How closely the exported triangles follow curved surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
    /// Returns [`TrianglesError`] when the kernel can't copy or triangulate the shape.
    pub fn of(shape: &Shape, refinement: Refinement) -> Result<Self, TrianglesError> {
        // A copy has no triangulation yet, so a finer one from the viewport cannot win.
        let mesh = shape
            .deep_copy()
            .map_err(TrianglesError::Copy)?
            .mesh_mapped(refinement.deflection())?;
        let mut welded: HashMap<[u32; 3], u32> = HashMap::new();
        let mut result = Self::default();
        let remap: Vec<u32> = mesh
            .vertices()
            .iter()
            .map(|p| {
                let at = [p[0] as f32, p[1] as f32, p[2] as f32];
                // Adding zero turns -0.0 into 0.0 so both weld.
                *welded
                    .entry(at.map(|v| (v + 0.0).to_bits()))
                    .or_insert_with(|| {
                        result.vertices.push(at);
                        (result.vertices.len() - 1) as u32
                    })
            })
            .collect();
        result.triangles = mesh
            .indices()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| remap[i]))
            .filter(|[a, b, c]| a != b && b != c && a != c)
            .collect();
        Ok(result)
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

/// Binary STL of all `parts` in one file.
#[must_use]
pub fn stl(parts: &[Triangles]) -> Vec<u8> {
    let count: usize = parts.iter().map(|p| p.triangles.len()).sum();
    let mut out = Vec::with_capacity(84 + 50 * count);
    let mut header = [0u8; 80];
    let name = b"CADara binary STL, millimetres";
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

/// The material of 3MF objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub name: String,
    /// sRGB codes of its color.
    pub color: [u8; 3],
}

/// One object of a 3MF package.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub name: String,
    pub base: Option<Base>,
    pub triangles: Triangles,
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

/// 3MF package of `objects`, with a group of the materials they use.
#[must_use]
pub fn three_mf(objects: &[Object]) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut bases: Vec<&Base> = Vec::new();
    for base in objects.iter().filter_map(|object| object.base.as_ref()) {
        if !bases.contains(&base) {
            bases.push(base);
        }
    }
    let group = objects.len() + 1;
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
    for (id, object) in (1..).zip(objects) {
        let name = escaped(&object.name);
        let _ = write!(model, r#"<object id="{id}" name="{name}" type="model""#);
        let base = object.base.as_ref();
        if let Some(index) = base.and_then(|base| bases.iter().position(|b| *b == base)) {
            let _ = write!(model, r#" pid="{group}" pindex="{index}""#);
        }
        model.push_str("><mesh><vertices>\n");
        for [x, y, z] in &object.triangles.vertices {
            let _ = writeln!(model, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        model.push_str("</vertices><triangles>\n");
        for [a, b, c] in &object.triangles.triangles {
            let _ = writeln!(model, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
        }
        model.push_str("</triangles></mesh></object>\n");
    }
    model.push_str("</resources>\n<build>\n");
    for id in 1..=objects.len() {
        let _ = writeln!(model, r#"<item objectid="{id}"/>"#);
    }
    model.push_str("</build>\n</model>\n");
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
