//! The place of a part inserted before its model was built, which it takes once that lands.

use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::placement_beside_others;
use assembly_module::session::{DraftItem, DraftOrigin, SessionChange};
use assembly_module::tool::Writes;
use model_cache::Soon;
use modeling_module::placement::Placement;
use modeling_workspace::viewport::state::ModelingViewportState;
use module::tool::Write;
use project::{DataId, HistoryMark};
use uuid::Uuid;
use workspace::Read;

/// Places closer than this are the same, in mm.
const SAME: f64 = 1e-6;

/// A part Insert placed by the models built so far.
#[derive(Debug)]
pub struct Placing {
    instance: Uuid,
    source: DataId,
    placed: Placement,
    accepted: Option<Accepted>,
}

/// The insert as it was accepted.
#[derive(Debug)]
struct Accepted {
    changes: Vec<AssemblyTransaction>,
    /// The history right after it.
    mark: HistoryMark,
}

/// What to do about the place of an inserted part.
enum Next {
    /// The user has the part, or it is gone.
    Leave,
    Wait,
    Place(Placement),
}

impl Placing {
    pub const fn of(instance: &Instance) -> Self {
        Self {
            instance: instance.id,
            source: instance.source,
            placed: instance.placement,
            accepted: None,
        }
    }
}

impl AssemblyWorkspace {
    /// Notes that `writes` accepted the insert of `id`, whose part may still build.
    pub(crate) fn note_accepted(&mut self, cx: &Cx<'_>, id: Uuid, changes: Writes) {
        let Some(placing) = self.placing.as_mut().filter(|p| p.instance == id) else {
            return;
        };
        let changes = changes.into_iter().filter_map(|write| match write {
            Write::Persistent(change) => Some(change),
            Write::Session(_) => None,
        });
        placing.accepted = Some(Accepted {
            changes: changes.collect(),
            mark: cx.project.history_mark(),
        });
    }

    /// Puts the part inserted last beside the others once their models are built, unless the user
    /// moved it, joined it or changed anything else since.
    pub(crate) fn place_inserted(&mut self, cx: &mut Cx<'_>) {
        let Some(placing) = self.placing.take() else {
            return;
        };
        match self.next_place(&cx.read(), &placing) {
            Next::Leave => {}
            Next::Wait => self.placing = Some(placing),
            Next::Place(place) => match placing.accepted {
                None => Self::place_draft(cx, placing.placed, place),
                Some(accepted) => Self::accept_again(cx, accepted.changes, place),
            },
        }
    }

    fn next_place(&self, cx: &ViewCx<'_>, placing: &Placing) -> Next {
        let untouched = placing.accepted.as_ref().map_or_else(
            || self.is_untouched_draft(cx, placing),
            |accepted| {
                accepted.mark == cx.project.history_mark()
                    && (Self::assembly(cx).instance(placing.instance))
                        .is_some_and(|instance| instance.placement == placing.placed)
                    && cx.project.write_refusal().is_none()
                    && !Self::draft_uses(cx, placing.instance)
            },
        );
        if !untouched || !Self::session(cx).drag.is_empty() {
            return Next::Leave;
        }
        let dragging = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|state| state.tools.manipulator_drag.is_some());
        if cx.read_only.is_some() || dragging {
            return Next::Wait;
        }
        let scene = self.cache.built_now(cx.view, self.data);
        let source = self.cache.built_now(cx.view, placing.source);
        let (scene, source) = match (scene, source) {
            (Soon::Built(Ok(scene)), Soon::Built(source)) => (scene, source.ok()),
            (Soon::Building, _) | (_, Soon::Building) => return Next::Wait,
            _ => return Next::Leave,
        };
        let place = placement_beside_others(&scene, placing.instance, source.as_deref());
        let moves = (place.translation.iter().zip(placing.placed.translation))
            .any(|(to, from)| (to - from).abs() > SAME);
        if moves {
            Next::Place(place)
        } else {
            Next::Leave
        }
    }

    /// Whether the Insert dialog of `placing` is open and the user left its place alone.
    fn is_untouched_draft(&self, cx: &ViewCx<'_>, placing: &Placing) -> bool {
        let Some(draft) = Self::draft(cx) else {
            return false;
        };
        let DraftItem::Instance(instance) = &draft.draft.item else {
            return false;
        };
        instance.id == placing.instance
            && matches!(draft.draft.origin, DraftOrigin::New(()))
            && instance.placement == placing.placed
            && instance.expressions.is_empty()
            && self.numbers.is_empty()
    }

    /// Whether the open dialog changes the part `id` or may join it.
    fn draft_uses(cx: &ViewCx<'_>, id: Uuid) -> bool {
        match Self::draft(cx).map(|draft| &draft.draft.item) {
            None => false,
            Some(DraftItem::Joint(joint)) => {
                let mut snaps = joint.first.iter().chain(&joint.second);
                snaps.any(|snap| snap.instance == id)
            }
            Some(_) => true,
        }
    }

    /// Puts the part of the Insert dialog at `to`, also in its undo steps that have it at `from`.
    fn place_draft(cx: &mut Cx<'_>, from: Placement, to: Placement) {
        let Some(mut open) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let steps = (open.draft.history.iter_mut())
            .chain(&mut open.draft.redo)
            .map(|step| &mut step.snapshot);
        for item in steps.chain([&mut open.draft.item]) {
            if let DraftItem::Instance(instance) = item {
                if instance.placement == from {
                    instance.apply_change(InstanceChange::SetPlacement(to));
                }
            }
        }
        Self::commit_session(cx, SessionChange::OpenDraft(open));
    }

    /// Accepts the insert `changes` made again with its part at `to` in place of the first time,
    /// so it stays one undo step.
    fn accept_again(cx: &mut Cx<'_>, mut changes: Vec<AssemblyTransaction>, to: Placement) {
        for change in &mut changes {
            if let AssemblyTransaction::AddInstance(instance) = change {
                instance.placement = to;
            }
        }
        cx.step_history(false);
        Self::commit(cx, |data, cb| {
            for change in changes {
                data.apply_persistent(change, cb);
            }
        });
    }
}
