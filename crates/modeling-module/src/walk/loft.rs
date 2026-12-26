use super::naming::{boundary_name, cap_name, face_touches_edge_endpoints, insert_told_apart};
use super::sweep::ChainError;
use super::WalkState;
use crate::operation::loft::Loft;
use crate::operation::sketch::{BoundaryEdge, SketchRegion};
use crate::step_error::{ListPick, ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, RegionKey, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::pipe_shell::PipeShell;
use occara::shape::{Edge, Face, Shape, Wire};
use uuid::Uuid;

impl WalkState<'_> {
    /// Notes the `sections` of `step` whose sketch is gone, not one that is there and failed.
    fn lose_sections(&mut self, step: Uuid, sections: &[Uuid]) {
        for section in sections {
            if !self.sketch_outputs.contains_key(section)
                && self.errors.iter().all(|e| e.step != *section)
            {
                self.lose(step, ListPick::Step(*section));
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section builds nothing.
        if l.sections.len() < 2 {
            return;
        }
        let mut sections: Vec<SketchRegion> = Vec::new();
        for sketch_id in &l.sections {
            let Some(output) = self.sketch_outputs.get(sketch_id) else {
                self.lose_sections(step, &l.sections);
                self.fail_without(
                    step,
                    *sketch_id,
                    ProfileError::MissingSketch(ProfileFeature::Loft),
                );
                return;
            };
            let mut curves = output.regions.iter().filter(|r| r.text.is_none());
            let (Some(region), None) = (curves.next(), curves.next()) else {
                self.fail(
                    step,
                    if output.regions.is_empty() {
                        ProfileError::NoRegions(ProfileFeature::Loft)
                    } else {
                        ProfileError::LoftSection
                    },
                );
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
                .map(|solid| (solid, loft.first_shape(), loft.last_shape(), Vec::new()))
                .map_err(|_| ProfileError::LoftSections)
        } else {
            match self.chain_wire(&l.centerline) {
                Ok(spine) => {
                    let pipe = PipeShell::loft(&wires, &spine);
                    let swept: Vec<Vec<Shape>> = sections[0]
                        .boundary_edges
                        .iter()
                        .map(|b| {
                            pipe.generated(&Shape::from_edge(&b.edge))
                                .into_iter()
                                .filter(|face| face.as_face().is_some())
                                .collect()
                        })
                        .collect();
                    match pipe.shape() {
                        Err(_) => Err(ProfileError::LoftCenterline),
                        Ok(solid) if broken_ring(&solid, &spine) => {
                            Err(ProfileError::LoftClosedCenterline)
                        }
                        Ok(solid) => Ok((solid, pipe.first_shape(), pipe.last_shape(), swept)),
                    }
                }
                Err(ChainError::Missing) => Err(ProfileError::MissingCenterline),
                Err(ChainError::Wire) => Err(ProfileError::CenterlineWire),
            }
        };
        let (solid, first, last, swept) = match built {
            Ok(built) => built,
            Err(error) => {
                self.lose_curves(step, l.centerline.sketch, &l.centerline.curves);
                self.fail_without(step, l.centerline.sketch, error);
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
        let mut sides: Vec<(TopoName, (u32, CurveFragmentKey), Shape)> = Vec::new();
        if swept.is_empty() {
            // The kernel remakes lateral edges, so lateral faces are attributed
            // geometrically: a lateral face has corners at both endpoints of the
            // section fragment it was skinned from, and runs along it.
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
        } else {
            sides = centerline_sides(step, &sections[0], &swept);
        }
        insert_told_apart(&mut names, &sides);
        let Ok(parts) = self.owned_parts(step, vec![(solid, names)]) else {
            self.fail(step, ProfileError::LoftSections);
            return;
        };
        self.merge_feature_tool(step, parts, l.mode, ProfileFeature::Loft, None, None);
    }
}

/// Whether a loft closed around `spine` came out without volume or with an edge that leaves its faces, which meshes for over a minute and with gaps.
fn broken_ring(solid: &Shape, spine: &Wire) -> bool {
    // The kernel's checks can crash on a solid without volume.
    Shape::from_wire(spine).is_closed() && (solid.volume() <= 0.0 || !solid.is_valid())
}

/// Side faces along a centerline, one per first-section fragment and centerline curve in curve order.
fn centerline_sides(
    step: Uuid,
    first: &SketchRegion,
    swept: &[Vec<Shape>],
) -> Vec<(TopoName, (u32, CurveFragmentKey), Shape)> {
    let mut sides = Vec::new();
    for (boundary, faces) in first.boundary_edges.iter().zip(swept) {
        for (curve, face) in (0..).zip(faces) {
            let name = boundary_name(boundary, |key| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::LoftSide {
                    section: 0,
                    boundary: key,
                },
                parents: vec![],
            });
            sides.push((name, (curve, boundary.key), face.clone()));
        }
    }
    sides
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
