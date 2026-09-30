use super::naming::{cap_name, face_touches_edge_endpoints};
use super::{ProfileFeature, WalkState};
use crate::operation::loft::Loft;
use crate::operation::sketch::SketchRegion;
use crate::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::Shape;
use uuid::Uuid;

impl WalkState<'_> {
    #[allow(clippy::cast_possible_truncation)]
    pub(super) fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section builds nothing.
        if l.sections.len() < 2 {
            return;
        }
        let mut sections: Vec<SketchRegion> = Vec::new();
        for sketch_id in &l.sections {
            let Some(output) = self.sketch_outputs.get(sketch_id) else {
                self.fail(step, "Loft references a sketch step that does not exist.");
                return;
            };
            let [region] = output.regions.as_slice() else {
                self.fail(
                    step,
                    "Each loft section sketch must contain exactly one region.",
                );
                return;
            };
            sections.push(region.clone());
        }
        let mut loft = occara::shape::Loft::new_solid();
        let wires: Vec<&occara::shape::Wire> = sections.iter().map(|r| &r.outer).collect();
        loft.add_wires(&wires).ensure_wire_compatibility(true);
        let Ok(solid) = loft.build() else {
            self.fail(
                step,
                "The loft sections are incompatible or failed in the kernel.",
            );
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
        // section fragment it was skinned from.
        for face in solid.faces() {
            let sub = Shape::from_face(&face);
            if names.name_of(&sub).is_some() {
                continue;
            }
            'sections: for (ordinal, region) in sections.iter().enumerate() {
                for (key, edge) in &region.boundary_edges {
                    if face_touches_edge_endpoints(&sub, edge) {
                        names.insert(
                            TopoName {
                                step,
                                kind: SubshapeKind::Face,
                                tag: NameTag::LoftSide {
                                    section: ordinal as u32,
                                    boundary: *key,
                                },
                                parents: vec![],
                            },
                            sub.clone(),
                        );
                        break 'sections;
                    }
                }
            }
        }
        self.merge_feature_tool(step, vec![(solid, names)], l.mode, ProfileFeature::Loft);
    }
}
