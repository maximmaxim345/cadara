//! The models of the baseline projects in `crates/cadara/tests/data/baselines`.

use occara::shape::Shape;
use std::sync::Arc;

macro_rules! baselines {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("../../../cadara/tests/data/baselines/", $name, ".cadara")).as_slice())),*]
    };
}

const ALL: [(&str, &[u8]); 16] = baselines![
    "coil",
    "Drybox",
    "Drybox-1",
    "example",
    "example-desk-lamp",
    "holes",
    "pin-in-hole",
    "polygons",
    "settled-angle",
    "settled-sketch",
    "sketch-fillets",
    "sketch-offset",
    "sweep-chain",
    "tester-a",
    "tester-b",
    "tester-b-limits",
];

pub fn names() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|(name, _)| *name)
}

/// Every Part and Assembly of the baseline `name` that has a body, with its title.
pub fn models(name: &str) -> Vec<(String, Shape)> {
    let (_, bytes) = ALL.iter().find(|(of, _)| *of == name).unwrap();
    let reg = modules::registry();
    let archive = storage::files::unarchive_project(bytes).unwrap();
    let project = storage::files::deserialize_project(&archive.project_file, &reg).unwrap();
    let view = Arc::new(project.create_view(&reg).unwrap());
    let cache = model_cache::ModelCache::new(modules::kinds());
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|document| (document.path().cloned(), document.id));
    let mut models = Vec::new();
    for document in documents {
        for data in document.data() {
            let Ok(built) = cache.built(&view, *data) else {
                continue;
            };
            if !built.shape.is_null() && built.shape.faces().next().is_some() {
                models.push((document.name().into_owned(), built.shape.clone()));
            }
        }
    }
    models
}
