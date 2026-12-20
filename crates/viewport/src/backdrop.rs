//! What a host chain hands to the chain drawn in front of it.

use std::any::Any;
use std::sync::Arc;

/// The output of a host chain's backdrop port ([`crate::SceneGraph::with_backdrop`]).
///
/// The scene graph of the chain in front of the host reads it through any unconnected input of
/// this type. Empty without a host chain, or when the host's scene graph names no backdrop port.
///
/// Two backdrops are equal when they hold equal values of the same type, so a node reading one
/// reruns only when the host's output changed.
#[derive(Clone, Default)]
pub struct Backdrop(Option<Held>);

#[derive(Clone)]
struct Held {
    value: Arc<dyn Any + Send + Sync>,
    eq: fn(&dyn Any, &dyn Any) -> bool,
}

impl Backdrop {
    /// A backdrop holding `value`.
    #[must_use]
    pub fn of<T: PartialEq + Send + Sync + 'static>(value: T) -> Self {
        Self(Some(Held {
            value: Arc::new(value),
            eq: |a, b| {
                a.downcast_ref::<T>()
                    .zip(b.downcast_ref::<T>())
                    .is_some_and(|(a, b)| a == b)
            },
        }))
    }

    /// The value the host handed over, `None` when it is empty or of another type.
    #[must_use]
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.as_ref()?.value.downcast_ref()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

impl PartialEq for Backdrop {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => (a.eq)(&*a.value, &*b.value),
            _ => false,
        }
    }
}

impl std::fmt::Debug for Backdrop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Backdrop")
            .field(&if self.is_empty() { "empty" } else { "held" })
            .finish()
    }
}
