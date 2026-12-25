//! Reads the objects of a 3MF file as a slicer does, from its build items down.

use std::collections::HashMap;

/// The least and the greatest corner of a body.
pub type Extent = [[f64; 3]; 2];

/// What a slicer moves on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub name: String,
    /// Each body by its name, a body alone by the name of the object.
    pub bodies: Vec<(String, Extent)>,
}

/// The value of `key` in the first tag of `text`.
fn value(text: &str, key: &str) -> Option<String> {
    let tag = text.split('>').next()?;
    let rest = tag.split_once(&format!(" {key}=\""))?.1;
    Some(rest.split('"').next()?.to_owned())
}

/// The objects the build of the 3MF `file` lists.
///
/// # Panics
/// Panics when an object has no mesh and no components, both, a component not defined before it
/// or one moved, or when the build leaves an object out or lists one twice.
pub fn read(file: &[u8]) -> Vec<Object> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(file)).expect("a zip archive");
    let mut model = String::new();
    let mut entry = archive.by_name("3D/3dmodel.model").expect("the model");
    std::io::Read::read_to_string(&mut entry, &mut model).expect("UTF-8");
    assert!(model.contains(r#"unit="millimeter""#));
    let (resources, build) = model.split_once("<build>").expect("a build");
    let mut defined: HashMap<String, Object> = HashMap::new();
    for object in resources.split("<object").skip(1) {
        let name = value(object, "name").expect("a named object");
        let vertices = object.split("<vertex ").skip(1).map(|v| format!(" {v}"));
        let extent = vertices.fold(None, |around: Option<Extent>, vertex| {
            let at = ["x", "y", "z"].map(|key| {
                let at = value(&vertex, key).expect("a coordinate");
                at.parse::<f64>().expect("a number")
            });
            let [min, max] = around.unwrap_or([at; 2]);
            Some([
                std::array::from_fn(|axis| min[axis].min(at[axis])),
                std::array::from_fn(|axis| max[axis].max(at[axis])),
            ])
        });
        let components: Vec<(String, Extent)> = object
            .split("<component ")
            .skip(1)
            .flat_map(|component| {
                let component = format!(" {component}");
                assert_eq!(value(&component, "transform"), None);
                let id = value(&component, "objectid").expect("an object");
                let body = defined.remove(&id).expect("one defined before, used once");
                body.bodies
            })
            .collect();
        assert!(
            extent.is_some() == components.is_empty(),
            "{name} has a mesh or components"
        );
        let bodies = extent.map_or(components, |extent| vec![(name.clone(), extent)]);
        let id = value(object, "id").expect("an id");
        let before = defined.insert(id, Object { name, bodies });
        assert_eq!(before, None, "each id is used once");
    }
    let objects = build
        .split("<item")
        .skip(1)
        .map(|item| {
            let id = value(item, "objectid").expect("an object");
            defined.remove(&id).expect("one defined and not listed yet")
        })
        .collect();
    assert!(defined.is_empty(), "the build leaves out {defined:?}");
    objects
}
