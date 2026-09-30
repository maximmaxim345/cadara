use super::naming::cap_name;
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::SketchRegion;
use crate::operation::sweep::Sweep;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Edge, OperationError, Shape};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles or path builds nothing.
        let Some(path_entity) = s.path_entity else {
            return;
        };
        if matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty()) {
            return;
        }
        let Some(profile) = self.sketch_outputs.get(&s.profile_sketch) else {
            self.fail(step, ProfileError::MissingSketch(ProfileFeature::Sweep));
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            profile.frame.clone(),
            profile.regions.clone(),
            profile.sketch.clone(),
        );
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail(step, ProfileError::MissingPathSketch);
            return;
        };
        let Some(path_edge) = path.entity_edges.get(&path_entity).cloned() else {
            self.fail(step, ProfileError::MissingPath);
            return;
        };
        let Ok(spine) = occara::shape::Wire::new(&[&path_edge]) else {
            self.fail(step, ProfileError::PathWire);
            return;
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Sweep,
            &s.regions,
            s.profile_sketch,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(s.regions, RegionSelection::All) {
                self.fail(step, ProfileError::NoRegions(ProfileFeature::Sweep));
            }
            return;
        }
        let path_key = CurveFragmentKey {
            entity: path_entity,
            fragment: 0,
        };
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = sweep_region(region, step, &spine, &path_edge, path_key) else {
                self.fail(step, ProfileError::Kernel(ProfileFeature::Sweep));
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, s.mode, ProfileFeature::Sweep);
    }
}

/// Sweeps one region along the spine, naming caps like extrudes and side
/// faces from (profile fragment, path fragment) pairs.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    spine: &occara::shape::Wire,
    path_edge: &Edge,
    path_key: CurveFragmentKey,
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
    let spine_sub = Shape::from_edge(path_edge);
    for (boundary, edge) in &region.boundary_edges {
        for face in op.generated_pipe(&spine_sub, &Shape::from_edge(edge)) {
            if face.as_face().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SweepSide {
                        profile: *boundary,
                        path: path_key,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    Ok((solid, names))
}
