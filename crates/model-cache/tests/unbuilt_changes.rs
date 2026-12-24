//! Changes no build reads, a body's name and material and the material library, walk and mesh
//! nothing, counted by the builds of each kind, while a geometry edit still builds the part and
//! the assembly placing it (plan step 39, `docs/specs/materials.md` acceptance item 5).

use materials::MaterialChange;
use model_cache::{AssemblyKind, Kind, KindBuild, Kinds, ModelCache, PartKind, Shown, SourceError};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, RenameBody, SetBodyMaterial,
};
use project::{DataId, ProjectView, TrackedProjectView};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod common;
use common::Fixture;

/// `K`, counting its builds, each a walk and a mesh of what it builds.
#[derive(Debug)]
struct Counted<K> {
    kind: K,
    builds: Arc<AtomicUsize>,
}

impl<K: Kind> Kind for Counted<K> {
    fn module(&self) -> project::ModuleId {
        self.kind.module()
    }

    fn build(&self, build: &KindBuild<'_>) -> Result<Shown, SourceError> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        self.kind.build(build)
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        self.kind.plain_session(view, data)
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        self.kind.same_session(built, view, data)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        self.kind.read(view, data, session);
    }

    fn empty(&self) -> Shown {
        self.kind.empty()
    }
}

struct Builds {
    parts: Arc<AtomicUsize>,
    assemblies: Arc<AtomicUsize>,
}

impl Builds {
    fn counts(&self) -> (usize, usize) {
        (
            self.parts.load(Ordering::SeqCst),
            self.assemblies.load(Ordering::SeqCst),
        )
    }
}

fn counted() -> (Arc<ModelCache>, Builds) {
    let builds = Builds {
        parts: Arc::default(),
        assemblies: Arc::default(),
    };
    let kinds = Kinds::new()
        .with(Counted {
            kind: PartKind,
            builds: Arc::clone(&builds.parts),
        })
        .with(Counted {
            kind: AssemblyKind,
            builds: Arc::clone(&builds.assemblies),
        });
    (Arc::new(ModelCache::new(kinds)), builds)
}

/// A part placed in an assembly, and a cache that built both as the view, the thumbnails and the
/// export ask for them.
fn placed() -> (Fixture, DataId, DataId, Arc<ModelCache>, Builds) {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 2.0);
    let (cache, builds) = counted();
    let view = f.view();
    let _ = cache.shown_ready(&view, part).unwrap();
    let _ = cache.built(&view, assembly).unwrap();
    assert_eq!(builds.counts(), (1, 1));
    (f, part, assembly, cache, builds)
}

fn models(
    f: &Fixture,
    cache: &Arc<ModelCache>,
    part: DataId,
    assembly: DataId,
) -> [Arc<BuiltModel>; 3] {
    let view = f.view();
    [
        Arc::clone(cache.shown_ready(&view, part).unwrap().model()),
        cache.built(&view, part).unwrap(),
        cache.built(&view, assembly).unwrap(),
    ]
}

fn same(a: &[Arc<BuiltModel>; 3], b: &[Arc<BuiltModel>; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
}

#[test]
fn a_body_rename_builds_nothing() {
    let (mut f, part, assembly, cache, builds) = placed();
    let before = models(&f, &cache, part, assembly);
    let id = before[0].bodies[0].id.clone();
    f.part_change(
        part,
        ModelingTransaction::RenameBody(RenameBody {
            id,
            new_name: "Bracket".into(),
        }),
    );
    assert!(same(&before, &models(&f, &cache, part, assembly)));
    assert_eq!(builds.counts(), (1, 1));
}

#[test]
fn a_parameter_a_depth_reads_still_builds_the_part_again() {
    let (mut f, part, assembly, cache, builds) = placed();
    let mut depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        part,
        ModelingTransaction::SetExpression {
            step_id: uuid::Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let _ = models(&f, &cache, part, assembly);
    let (parts, assemblies) = builds.counts();
    depth.expression = Expression::new("3 mm", Units::default());
    f.modeling(part, ModelingTransaction::SetParameter(depth));
    for model in models(&f, &cache, part, assembly) {
        let (min, max) = model.shape.bounding_box().unwrap();
        assert!((max[2] - min[2] - 3.0).abs() < 1e-6, "a stale model");
    }
    assert_eq!(builds.counts(), (parts + 1, assemblies + 1));
}

#[test]
fn a_geometry_edit_still_builds_the_part_and_its_assembly() {
    let (mut f, part, assembly, cache, builds) = placed();
    let before = models(&f, &cache, part, assembly);
    f.cube(part, 4.0, 3);
    let after = models(&f, &cache, part, assembly);
    assert!(before.iter().zip(&after).all(|(a, b)| !Arc::ptr_eq(a, b)));
    assert_eq!(builds.counts(), (2, 2));
}

#[test]
fn assigning_a_material_and_editing_its_color_and_density_build_nothing() {
    let (mut f, part, assembly, cache, builds) = placed();
    let before = models(&f, &cache, part, assembly);
    let pla = materials::built_in_named("PLA").unwrap().id;
    f.library(|view, library, cb| {
        materials::plan_use(view, library, pla, cb).unwrap();
    });
    f.part_change(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: before[0].bodies[0].id.clone(),
            material: Some(pla),
        }),
    );
    for change in [
        MaterialChange::SetBaseColor([0.1, 0.2, 0.7]),
        MaterialChange::SetDensity(Some(1250.0)),
    ] {
        f.library(|view, library, cb| {
            materials::plan_edit(view, library, pla, change, cb).unwrap();
        });
    }
    assert!(same(&before, &models(&f, &cache, part, assembly)));
    assert_eq!(builds.counts(), (1, 1));
}
