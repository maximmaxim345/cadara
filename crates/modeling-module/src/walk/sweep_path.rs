//! The curves a sweep runs along.

use super::sketch::ArcSpan;
use super::WalkState;
use crate::operation::sketch::ResolvedFrame;
use crate::operation::sweep::Sweep;
use crate::step_error::ProfileError;
use crate::topo::name::{CurveFragmentKey, FragmentStart};
use occara::shape::Edge;
use uuid::Uuid;

/// The curves of a sweep path in the order they join.
pub(super) struct SweepPath {
    pub edges: Vec<Edge>,
    /// What names the faces swept along each edge.
    pub keys: Vec<CurveFragmentKey>,
    /// The only curve of the path when it is an arc, with the frame it is drawn in.
    pub arc: Option<(ArcSpan, ResolvedFrame)>,
}

/// Why a path gives no curves, with the sketch it misses.
pub(super) type PathFailure = (ProfileError, Option<Uuid>);

impl WalkState<'_> {
    /// The curves `sweep` runs along.
    pub(super) fn sweep_path(&self, sweep: &Sweep) -> Result<SweepPath, PathFailure> {
        let path = self
            .sketch_outputs
            .get(&sweep.path_sketch)
            .ok_or((ProfileError::MissingPathSketch, Some(sweep.path_sketch)))?;
        if sweep
            .path
            .iter()
            .any(|entity| !path.entity_edges.contains_key(entity))
        {
            return Err((ProfileError::MissingPath, None));
        }
        let order = path
            .sketch
            .joined_path(&sweep.path)
            .map_err(|error| (error.into(), None))?;
        let arc = match sweep.path[..] {
            [entity] => path
                .sketch
                .entity(entity)
                .and_then(|entity| ArcSpan::of(&entity, &path.sketch))
                .map(|arc| (arc, path.frame.clone())),
            _ => None,
        };
        Ok(SweepPath {
            edges: order
                .iter()
                .filter_map(|entity| path.entity_edges.get(entity).cloned())
                .collect(),
            keys: order.into_iter().map(key).collect(),
            arc,
        })
    }
}

/// The key naming the faces swept along the curve `entity`.
const fn key(entity: Uuid) -> CurveFragmentKey {
    CurveFragmentKey {
        entity,
        start: FragmentStart::Own,
    }
}
