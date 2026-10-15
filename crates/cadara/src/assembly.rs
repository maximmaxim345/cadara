//! The Assembly workspace: places parts and joins them together.

mod boundary;

pub use boundary::Message;

use std::sync::Arc;

/// The Assembly workspace's context while it handles a message.
pub type Cx<'a> = workspace::Context<'a, Shared>;
/// The Assembly workspace's context while it is drawn.
pub type ViewCx<'a> = workspace::ViewContext<'a, Shared>;

/// The Assembly workspace of one tab.
pub struct AssemblyWorkspace {
    data: project::DataId,
    cache: Arc<model_cache::ModelCache>,
}

impl AssemblyWorkspace {
    /// The workspace of the assembly `data`, building its models in `cache`.
    pub const fn new(data: project::DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self { data, cache }
    }
}

/// The assembly workspace's state shared by all its tabs.
pub struct Shared;
