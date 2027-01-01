//! The assembly's own parts: making a new one and opening it in its tab,
//! moving one into a document of its own and deleting one.

use crate::{AssemblyWorkspace, Cx};
use modeling_module::placement::Placement;
use project::ChangeBuilder;
use std::sync::Arc;
use workspace::{Read, Request};

impl AssemblyWorkspace {
    /// Makes a new part placed beside the parts already placed and edits it in place there.
    pub(crate) fn new_part(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        self.picker = None;
        self.close_analysis(&cx.read());
        Self::put_together(cx, "place parts");
        let view = Arc::clone(cx.view);
        let placement = self
            .cache
            .built_ready(cx.view, self.data)
            .map_or_else(Placement::default, |scene| {
                assembly_module::build::placement_beside(&scene, None)
            });
        let mut cb = ChangeBuilder::from(view.as_ref());
        match assembly_module::new_inline_part(&view, &mut cb, cx.data, placement) {
            Ok(part) => {
                if !cx.commit(cb) {
                    return;
                }
                let read = cx.read();
                let mut instances = Self::assembly(&read).instances().iter();
                if let Some(instance) = instances.find(|i| i.source == part).map(|i| i.id) {
                    cx.request(Request::EditInPlace {
                        way: vec![instance],
                    });
                }
            }
            Err(e) => cx.request(Request::FileError(format!("Making the part failed. {e}"))),
        }
    }

    /// Moves the inline part `part` into a Part document of its own, its instances still placing it.
    pub(crate) fn move_to_own_document(cx: &mut Cx<'_>, part: project::DataId) {
        let view = Arc::clone(cx.view);
        let mut cb = ChangeBuilder::from(view.as_ref());
        match assembly_module::move_to_own_document(&view, &mut cb, cx.data, part) {
            Ok(_) => {
                cx.commit(cb);
            }
            Err(e) => cx.request(Request::FileError(format!(
                "Moving the part to its own document failed. {e}"
            ))),
        }
    }

    /// Deletes the inline part `part` with its instances and the joints on them, keeping the parts
    /// these held where the view shows them, as one undo step.
    pub(crate) fn delete_part(&self, cx: &mut Cx<'_>, part: project::DataId) {
        let view = Arc::clone(cx.view);
        let built = self.built(&cx.read());
        let mut cb = ChangeBuilder::from(view.as_ref());
        match assembly_module::delete_inline_part(&view, &mut cb, cx.data, part, built.as_deref()) {
            Ok(()) => {
                Self::remember_names(cx);
                cx.shared.preview_guards.forget(cx.path, part);
                cx.commit(cb);
            }
            Err(e) => cx.request(Request::FileError(format!("Deleting the part failed. {e}"))),
        }
    }

    /// Whether `source` is one of this assembly's own parts.
    pub(crate) fn is_inline(cx: &crate::ViewCx<'_>, source: project::DataId) -> bool {
        Self::assembly(cx).parts().iter().any(|p| p.data == source)
    }
}
