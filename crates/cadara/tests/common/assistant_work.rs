use crate::authority::{Completion, Work};
use desktop_mcp::policy::{Error, Tool};
use model_cache::ModelCache;
use project::Project;
use serde_json::Value;
use std::sync::Arc;

impl Work {
    pub(super) fn run(
        self,
        execute: impl FnOnce(&mut Project, &Tool) -> Result<Value, Error> + Send + 'static,
    ) -> Completion {
        let cache = Arc::new(ModelCache::new(modules::kinds()));
        self.spawn(cache, Default::default(), move |project, tool, _, _| {
            execute(project, tool)
        })
        .unwrap()
        .recv()
        .unwrap()
    }
}
