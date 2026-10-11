use super::naming::cap_name;
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::SketchRegion;
use crate::operation::sweep::Sweep;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, SubshapeKind, TopoName,
};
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
        let path_key = CurveFragmentKey {
            entity: path_entity,
            start: FragmentStart::Own,
        };
        self.apply_region_feature(
            step,
            ProfileFeature::Sweep,
            s.profile_sketch,
            &s.regions,
            s.mode,
            |_, _, selected| {
                selected
                    .iter()
                    .map(|region| sweep_region(region, step, &spine, &path_edge, path_key))
                    .collect::<Result<_, _>>()
                    .map_err(|_| ProfileError::Kernel(ProfileFeature::Sweep))
            },
        );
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
