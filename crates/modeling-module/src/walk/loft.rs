use super::naming::{boundary_name, cap_name, face_touches_edge_endpoints, insert_told_apart};
use super::WalkState;
use crate::operation::loft::Loft;
use crate::operation::sketch::{BoundaryEdge, SketchRegion};
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, RegionKey, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Edge, Face, Shape};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section builds nothing.
        if l.sections.len() < 2 {
            return;
        }
        let mut sections: Vec<SketchRegion> = Vec::new();
        for sketch_id in &l.sections {
            let Some(output) = self.sketch_outputs.get(sketch_id) else {
                self.fail_without(
                    step,
                    *sketch_id,
                    ProfileError::MissingSketch(ProfileFeature::Loft),
                );
                return;
            };
            let [region] = output.regions.as_slice() else {
                self.fail(step, ProfileError::LoftSection);
                return;
            };
            // The caps are named by the sketch's only region, whatever its outline.
            let key = RegionKey {
                sketch: region.key.sketch,
                boundary: Vec::new(),
                ordinal: 0,
            };
            sections.push(SketchRegion {
                key,
                ..region.clone()
            });
        }
        let mut loft = occara::shape::Loft::new_solid();
        let wires: Vec<&occara::shape::Wire> = sections.iter().map(|r| &r.outer).collect();
        loft.add_wires(&wires).ensure_wire_compatibility(true);
        let Ok(solid) = loft.build() else {
            self.fail(step, ProfileError::LoftSections);
            return;
        };
        let mut names = NameRegistry::default();
        if let Some(cap) = loft.first_shape() {
            names.insert(cap_name(step, &sections[0], CapSide::Start), cap);
        }
        if let Some(cap) = loft.last_shape() {
            let last = sections.len() - 1;
            names.insert(cap_name(step, &sections[last], CapSide::End), cap);
        }
        // The kernel remakes lateral edges, so lateral faces are attributed
        // geometrically: a lateral face has corners at both endpoints of the
        // section fragment it was skinned from, and runs along it.
        let mut sides: Vec<(TopoName, (u32, CurveFragmentKey), Shape)> = Vec::new();
        for face in solid.faces() {
            let sub = Shape::from_face(&face);
            if names.name_of(&sub).is_some() {
                continue;
            }
            let touching: Vec<(u32, &BoundaryEdge)> = (0..)
                .zip(&sections)
                .flat_map(|(ordinal, region)| {
                    region.boundary_edges.iter().map(move |b| (ordinal, b))
                })
                .filter(|(_, b)| face_touches_edge_endpoints(&sub, &b.edge))
                .collect();
            let Some(&(ordinal, first)) = touching.first() else {
                continue;
            };
            let source = touching
                .iter()
                .find(|(_, b)| runs_along(&face, &b.edge))
                .map_or((ordinal, first.key), |(ordinal, b)| (*ordinal, b.key));
            let name = boundary_name(first, |boundary| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::LoftSide {
                    section: ordinal,
                    boundary,
                },
                parents: vec![],
            });
            sides.push((name, source, sub));
        }
        insert_told_apart(&mut names, &sides);
        self.merge_feature_tool(
            step,
            vec![(solid, names)],
            l.mode,
            ProfileFeature::Loft,
            false,
        );
    }
}

/// Whether `face` has an edge lying where `edge` does.
fn runs_along(face: &Face, edge: &Edge) -> bool {
    let Some((at, length)) = edge.centroid_and_length() else {
        return false;
    };
    face.edges().any(|e| {
        e.centroid_and_length().is_some_and(|(c, l)| {
            (l - length).abs() < 1e-7 && (0..3).all(|i| (c[i] - at[i]).abs() < 1e-7)
        })
    })
}
