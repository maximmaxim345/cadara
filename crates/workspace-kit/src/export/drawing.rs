//! What a DXF export writes besides an outline: the checked parts seen from a side.

use super::{landed, ExportError};
use model_cache::{AskedLines, Extras, LinesError, ModelCache, ViewParts};
use model_io::view::ViewDrawing;
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::cell::RefCell;
use std::sync::{Arc, Weak};
use std::time::Duration;
use view_lines::Direction;

/// What a DXF file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Contents {
    /// The face or sketch selected before the dialog opened.
    Selection,
    /// The checked parts seen from a side.
    View,
}

/// The choices of a DXF file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DrawingChoices {
    /// `None` until chosen by hand.
    pub contents: Option<Contents>,
    pub from: Direction,
    pub hidden: bool,
}

impl Default for DrawingChoices {
    fn default() -> Self {
        Self {
            contents: None,
            from: Direction::Top,
            hidden: false,
        }
    }
}

/// The sides a view is drawn from, by name.
pub const SIDES: [(&str, Direction); 6] = [
    ("Top", Direction::Top),
    ("Bottom", Direction::Bottom),
    ("Front", Direction::Front),
    ("Back", Direction::Back),
    ("Left", Direction::Left),
    ("Right", Direction::Right),
];

/// The name of the side `from`.
pub fn side_name(from: Direction) -> &'static str {
    SIDES
        .iter()
        .find(|(_, side)| *side == from)
        .map_or("View", |(name, _)| name)
}

/// The drawing asked for last, whose lines stop being worked out once another one is asked for or
/// this is dropped.
#[derive(Debug, Default)]
pub struct DrawingCache(RefCell<Option<Asked>>);

#[derive(Debug)]
struct Asked {
    model: Weak<BuiltModel>,
    parts: ViewParts,
    from: Direction,
    drawing: Drawing,
}

#[derive(Debug)]
enum Drawing {
    Asked(AskedLines),
    Done(Result<Arc<ViewDrawing>, LinesError>),
}

impl DrawingCache {
    pub fn clear(&self) {
        self.0.take();
    }

    /// Whether the lines asked for last could not be worked out.
    pub fn failed(&self) -> bool {
        let asked = self.0.borrow();
        matches!(
            asked.as_ref().map(|a| &a.drawing),
            Some(Drawing::Done(Err(_)))
        )
    }

    /// `parts` of `data` seen from `from`, `None` while their lines are worked out for longer than
    /// `wait`.
    ///
    /// # Errors
    /// Returns [`ExportError`] without parts, while the model builds or when the kernel fails.
    pub fn drawing(
        &self,
        (cache, view, data): (&Arc<ModelCache>, &Arc<ProjectView>, DataId),
        parts: ViewParts,
        from: Direction,
        wait: Duration,
    ) -> Result<Option<Arc<ViewDrawing>>, ExportError> {
        if parts.is_empty() {
            return Err(ExportError::Empty);
        }
        let now = wait.is_zero();
        let model = match parts {
            ViewParts::All | ViewParts::OnSheet { .. } if now => {
                landed(Some(cache.built_now(view, data)))?
            }
            ViewParts::All | ViewParts::OnSheet { .. } => {
                landed(Some(cache.built_soon(view, data)))?
            }
            ViewParts::Bodies(_) if now => landed(Some(cache.rolled_back_now(view, data)))?,
            ViewParts::Bodies(_) => landed(Some(cache.rolled_back_soon(view, data)))?,
            ViewParts::Instances(_) => {
                let shown = if now {
                    cache.shown_now(view, data)
                } else {
                    cache.shown_soon(view, data)
                };
                Arc::clone(landed(shown)?.model())
            }
        };
        let mut asked = self.0.borrow_mut();
        let asked = match &mut *asked {
            Some(asked)
                if std::ptr::eq(asked.model.as_ptr(), Arc::as_ptr(&model))
                    && asked.parts == parts
                    && asked.from == from =>
            {
                asked
            }
            other => {
                // The old lines stop before the new ones start.
                *other = None;
                let lines = landed(cache.view_lines(
                    view,
                    data,
                    parts.clone(),
                    from.frame(),
                    Extras::default(),
                ))?;
                other.insert(Asked {
                    model: Arc::downgrade(&model),
                    parts,
                    from,
                    drawing: Drawing::Asked(lines),
                })
            }
        };
        if let Drawing::Asked(lines) = &asked.drawing {
            #[cfg(not(target_arch = "wasm32"))]
            let lines = lines.wait(wait);
            #[cfg(target_arch = "wasm32")]
            let lines = lines.get();
            let Some(lines) = lines else {
                return Ok(None);
            };
            asked.drawing = Drawing::Done(lines.map(|lines| Arc::new(ViewDrawing::of(&lines))));
        }
        match &asked.drawing {
            Drawing::Asked(_) => Ok(None),
            Drawing::Done(drawing) => Ok(Some(drawing.clone()?)),
        }
    }
}
