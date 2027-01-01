//! Turn exact geometry selections on direct placements into the same local
//! references the Assembly dialog stores. The wire never carries a topology name.
use super::super::inspection::{Inspection, Source};
use super::{
    input, problem, Arc, BuiltAssembly, DocumentId, Edit, Error, ModelCache, Picked, ProjectView,
    Uuid,
};
use assembly_module::joint::Snap;
use design_commands::SelectionKind;
use modeling_module::{
    snap::SnapGeometry,
    topo::name::{GeometryKey as Surface, SubshapeKind},
};
use texts::untranslated;

pub(super) fn resolve(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    built: &BuiltAssembly,
    edit: &Edit,
    picked: Option<Picked<'_>>,
) -> Result<Vec<Snap>, Error> {
    let mut snaps = Vec::new();
    for pick in edit.selections() {
        let [instance] = pick.path.as_slice() else {
            return Err(input(untranslated("A joint takes a pick with one placement in its path, the one directly in this Assembly. Read geometry with that path.")));
        };
        if pick.document != document {
            return Err(Error::Stale);
        }
        let kind = match pick.kind {
            SelectionKind::Face => SubshapeKind::Face,
            SelectionKind::Edge => SubshapeKind::Edge,
            _ => return Err(input(untranslated(
                "A joint takes faces and edges. Pick one with the geometry queries faces or edges.",
            ))),
        };
        let picked = picked.ok_or(Error::Stale)?;
        let key = picked.keys.get(&pick.id).ok_or(Error::Stale)?;
        let inspect = |view| {
            let document = DocumentId::from_uuid(document);
            Inspection::open(view, cache, document, Source::Occurrence(&pick.path))
                .map_err(|_| Error::Stale)
        };
        let placed = inspect(view)?
            .moved_subshape(&inspect(picked.view)?, key, kind)
            .map_err(|_| Error::Stale)?;
        let occurrence = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == *instance && o.copy.is_none())
            .ok_or(Error::Stale)?;
        let reference = occurrence.stored_reference(&placed);
        let at =
            match reference.fingerprint.geometry {
                Surface::Plane { .. } => SnapGeometry::FaceCenter(reference),
                Surface::Cylinder { .. } | Surface::Cone { .. } => {
                    SnapGeometry::CylinderAxis(reference)
                }
                Surface::Sphere { .. } => SnapGeometry::SphereCenter(reference),
                Surface::Circle { .. } => SnapGeometry::CircleCenter(reference),
                _ => return Err(problem(texts::untranslated(
                    "Pick a planar, cylindrical, conical or spherical face, or a circular edge.",
                ))),
            };
        let snap = Snap::new(*instance, at, None);
        if snap.frame(&built.model).is_none() {
            return Err(Error::Stale);
        }
        snaps.push(snap);
    }
    Ok(snaps)
}

pub(super) const fn kind(at: &SnapGeometry) -> &'static str {
    match at {
        SnapGeometry::Origin { .. } => "origin",
        SnapGeometry::FaceCenter(_) => "face_center",
        SnapGeometry::CircleCenter(_) => "circle_center",
        SnapGeometry::CylinderAxis(_) => "cylinder_axis",
        SnapGeometry::CylinderEnd { .. } => "cylinder_end",
        SnapGeometry::SphereCenter(_) => "sphere_center",
        SnapGeometry::EdgeMidpoint(_) => "edge_midpoint",
        SnapGeometry::Vertex { .. } => "vertex",
    }
}
