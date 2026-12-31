//! The exploded views of an assembly as the views of a drawing show them.

use crate::panels::name_of;
use crate::DrawingWorkspace;
use assembly_module::explosion::Explosion;
use assembly_module::AssemblyModule;
use drawing_module::Drawing;
use project::{DataId, ProjectView};
use uuid::Uuid;

/// Those of `source`, none for a part.
pub fn explosions_of(view: &ProjectView, source: DataId) -> &[Explosion] {
    view.open_data_by_id::<AssemblyModule>(source)
        .map_or(&[], |assembly| assembly.persistent.explosions())
}

pub fn explosion_of(view: &ProjectView, source: DataId, id: Uuid) -> Option<&Explosion> {
    explosions_of(view, source).iter().find(|e| e.id == id)
}

/// What the dialog of such a view says, which is where another one is chosen.
pub const GONE: &str = "The exploded view it showed is gone, so its parts stand together. Choose another one or Assembled.";

/// Why the view `id` of `drawing` shows its parts together, and what helps. A side view shows what
/// the view it belongs to does, so that one is to be edited.
pub fn gone_text(drawing: &Drawing, id: Uuid) -> String {
    let mut base = id;
    while let Some(of) = drawing.view(base).and_then(|(_, view)| view.parent()) {
        base = of;
    }
    let edit = if base == id {
        "it".into()
    } else {
        name_of(drawing, base)
    };
    let name = name_of(drawing, id);
    format!("{name} showed an exploded view that is gone, so its parts stand together. Edit {edit} and choose another one or Assembled.")
}

impl DrawingWorkspace {
    /// Whether the exploded view the view `id` of `drawing` is to show is gone, not all of its
    /// assembly.
    pub(crate) fn misses_explosion(view: &ProjectView, drawing: &Drawing, id: Uuid) -> bool {
        let shown = drawing.seen(id).zip(drawing.explosion(id));
        shown.is_some_and(|((source, _), explosion)| {
            view.module_of(source).is_some() && explosion_of(view, source, explosion).is_none()
        })
    }
}
