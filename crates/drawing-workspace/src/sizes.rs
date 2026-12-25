//! The size of each model in reach, measured once, since the exact box around curved faces is
//! slow to find.

use modeling_module::persistent_data::BuiltModel;
use std::cell::RefCell;
use std::sync::{Arc, Weak};

/// The sides of the box around a model along X, Y and Z, `None` for an empty one.
pub type Sides = Option<[f64; 3]>;

#[derive(Debug, Default)]
pub struct Sizes(RefCell<Vec<(Weak<BuiltModel>, Sides)>>);

impl Sizes {
    /// The sides of `model`, measured unless they were before.
    pub fn of(&self, model: &Arc<BuiltModel>) -> Sides {
        let mut known = self.0.borrow_mut();
        known.retain(|(model, _)| model.strong_count() > 0);
        let found =
            (known.iter()).find(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(model)));
        if let Some((_, sides)) = found {
            return *sides;
        }
        let sides = measure(model);
        known.push((Arc::downgrade(model), sides));
        sides
    }
}

/// The sides of the exact box around `model`.
pub fn measure(model: &BuiltModel) -> Sides {
    model.shape.faces().next()?;
    let (low, high) = model.shape.bounding_box()?;
    Some([0, 1, 2].map(|axis| high[axis] - low[axis]))
}
