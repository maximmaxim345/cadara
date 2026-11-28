use super::naming::{cap_name, face_touches_edge_endpoints};
use super::sweep::ChainError;
use super::WalkState;
use crate::operation::loft::Loft;
use crate::operation::sketch::SketchRegion;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, NameTag, RegionKey, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::pipe_shell::PipeShell;
use occara::shape::Shape;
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
                self.fail(step, ProfileError::MissingSketch(ProfileFeature::Loft));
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
        let wires: Vec<&occara::shape::Wire> = sections.iter().map(|r| &r.outer).collect();
        let built = if l.centerline.curves.is_empty() {
            let mut loft = occara::shape::Loft::new_solid();
            loft.add_wires(&wires).ensure_wire_compatibility(true);
            loft.build()
                .map(|solid| (solid, loft.first_shape(), loft.last_shape()))
                .map_err(|_| ProfileError::LoftSections)
        } else {
            match self.chain_wire(&l.centerline) {
                Ok(spine) => {
                    let pipe = PipeShell::loft(&wires, &spine);
                    pipe.shape()
                        .map(|solid| (solid, pipe.first_shape(), pipe.last_shape()))
                        .map_err(|_| ProfileError::LoftCenterline)
                }
                Err(ChainError::Missing) => Err(ProfileError::MissingCenterline),
                Err(ChainError::Wire) => Err(ProfileError::CenterlineWire),
            }
        };
        let (solid, first, last) = match built {
            Ok(built) => built,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let mut names = NameRegistry::default();
        if let Some(cap) = first {
            names.insert(cap_name(step, &sections[0], CapSide::Start), cap);
        }
        if let Some(cap) = last {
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
            'sections: for (ordinal, region) in (0..).zip(&sections) {
                for (key, edge) in &region.boundary_edges {
                    if face_touches_edge_endpoints(&sub, edge) {
                        names.insert(
                            TopoName {
                                step,
                                kind: SubshapeKind::Face,
                                tag: NameTag::LoftSide {
                                    section: ordinal,
                                    boundary: *key,
                                },
                                parents: vec![],
                            },
                            sub,
                        );
                        break 'sections;
                    }
                }
            }
        }
        self.merge_feature_tool(
            step,
            vec![(solid, names)],
            l.mode,
            ProfileFeature::Loft,
            false,
        );
    }
}
