//! A part drawn in front of the assembly it is edited in, the assembly's chain as its host.

use std::any::Any;
use std::sync::Arc;

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use model_cache::ModelCache;
use modeling_module::placement::Placement;
use modeling_module::session_data;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::{ModelingViewportPlugin, RenderPrimitive, SharedCache};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use project::DataId;
use uuid::Uuid;
use viewport::{DynamicViewportPlugin, Viewport, ViewportPipeline};
use workspace::{DrawMode, Embedding, Hosting, InPlace};

#[path = "../../model-cache/tests/common/mod.rs"]
mod fixture;

/// A table placing a leg at the origin and, turned a quarter about Z, 5 mm along X.
fn table() -> (fixture::Fixture, DataId, DataId, Isometry3<f64>) {
    let mut f = fixture::Fixture::new();
    let leg = f.part(0.0).1;
    let table = f.assembly();
    f.place(table, 1, leg, 0.0);
    f.place(table, 2, leg, 0.0);
    let placement = Placement {
        translation: [5.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(2),
            change: InstanceChange::SetPlacement(placement),
        },
    );
    let isometry = Isometry3::from_parts(
        Translation3::new(5.0, 0.0, 0.0),
        UnitQuaternion::from_axis_angle(&Vector3::z_axis(), std::f64::consts::FRAC_PI_2),
    );
    (f, leg, table, isometry)
}

fn plugin(cache: &Arc<ModelCache>, data: DataId, embedding: Embedding) -> DynamicViewportPlugin {
    DynamicViewportPlugin::new(
        ModelingViewportPlugin {
            data_uuid: data,
            cache: SharedCache(Arc::clone(cache)),
            embedding,
        }
        .into(),
    )
    .unwrap()
}

fn frame(viewport: &Viewport, check: impl FnOnce(&RenderPrimitive)) {
    let primitive = viewport.compute_primitive().unwrap();
    let primitive: &dyn Any = &*primitive;
    check(
        primitive
            .downcast_ref()
            .expect("the modeling plugin draws its primitive"),
    );
}

/// A viewport drawing `leg` in front of `table`, which hosts it as instance 2 at `placement`.
fn embedded(
    f: &fixture::Fixture,
    leg: DataId,
    table: DataId,
    placement: Isometry3<f64>,
) -> Viewport {
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let mut viewport = Viewport::new(f.view());
    viewport
        .pipeline
        .add_dynamic_plugin(plugin(
            &cache,
            leg,
            Embedding {
                placement,
                in_place: Some(InPlace {
                    host: table,
                    instance: Uuid::from_u128(2),
                }),
                ..Embedding::default()
            },
        ))
        .unwrap();
    let mut host = ViewportPipeline::default();
    host.add_dynamic_plugin(plugin(
        &cache,
        table,
        Embedding {
            mode: DrawMode::Dimmed,
            hosting: Some(Hosting {
                instance: Uuid::from_u128(2),
                source: leg,
            }),
            ..Embedding::default()
        },
    ))
    .unwrap();
    viewport.pipeline.set_host(Some(host));
    viewport
}

/// The height of the part drawn in front.
fn own_height(frame: &RenderPrimitive) -> f32 {
    let z = frame.scene.geometry.world_positions().iter().map(|p| p.z);
    z.clone().fold(f32::MIN, f32::max) - z.fold(f32::MAX, f32::min)
}

/// The height of each instance the host hands over.
fn backdrop_heights(frame: &RenderPrimitive) -> Vec<f32> {
    let geometry = &frame
        .scene
        .backdrop
        .as_ref()
        .expect("the host hands over its surface")
        .geometry;
    geometry
        .occurrences()
        .iter()
        .map(|o| {
            let z = geometry.world_positions()[o.world.vertices.clone()]
                .iter()
                .map(|p| p.z);
            z.clone().fold(f32::MIN, f32::max) - z.fold(f32::MAX, f32::min)
        })
        .collect()
}

#[test]
fn a_part_edited_in_place_draws_its_host_around_it_in_its_own_frame() {
    let (f, leg, table, placement) = table();
    let viewport = embedded(&f, leg, table, placement);
    frame(&viewport, |frame| {
        let own: Vec<_> = frame
            .scene
            .geometry
            .occurrences()
            .iter()
            .map(|o| o.path.clone())
            .collect();
        assert_eq!(own, [Vec::<Uuid>::new()], "the part draws itself");
        let backdrop = frame
            .scene
            .backdrop
            .as_ref()
            .expect("the host hands over its surface");
        let placed: Vec<_> = backdrop
            .geometry
            .occurrences()
            .iter()
            .map(|o| o.path.clone())
            .collect();
        assert_eq!(
            placed,
            [vec![Uuid::from_u128(1)]],
            "the edited instance is left out"
        );
        // The edited instance's corner (1, 0, 0) sits at (5, 1, 0) in the table.
        let corner = backdrop
            .transform
            .transform_point3(glam::DVec3::new(5.0, 1.0, 0.0));
        assert!(
            corner.distance(glam::DVec3::X) < 1e-9,
            "the table moves into the part's frame: {corner}"
        );
    });
}

#[test]
fn a_part_on_its_own_draws_no_backdrop() {
    let (f, leg, _, _) = table();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let mut viewport = Viewport::new(f.view());
    viewport
        .pipeline
        .add_dynamic_plugin(plugin(&cache, leg, Embedding::default()))
        .unwrap();
    frame(&viewport, |frame| assert!(frame.scene.backdrop.is_none()));
}

#[test]
fn the_host_follows_a_draft_of_the_edited_part_opened_after_the_first_frame() {
    let (mut f, leg, table, placement) = table();
    let mut viewport = embedded(&f, leg, table, placement);
    let other = |viewport: &Viewport| {
        let mut heights = Vec::new();
        frame(viewport, |frame| heights = backdrop_heights(frame));
        let [height] = heights[..] else {
            panic!("the host shows its other instance alone: {heights:?}");
        };
        height.round()
    };
    assert_eq!(other(&viewport), 1.0, "the committed leg");
    let extrude = Uuid::from_u128(2);
    f.open_depth_draft(leg, extrude, 3.0);
    viewport.update(f.view());
    assert_eq!(other(&viewport), 3.0, "the draft opened");
    f.type_depth(leg, extrude, 4.0);
    viewport.update(f.view());
    assert_eq!(other(&viewport), 4.0, "the draft changed");
    f.session::<ModelingModule>(leg, session_data::SessionChange::CloseDraft);
    viewport.update(f.view());
    assert_eq!(other(&viewport), 1.0, "the draft closed");
}

#[test]
fn the_part_edited_in_place_draws_with_the_overrides_of_its_instance() {
    use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
    use modeling_module::number::{Input, Number};
    use modeling_module::persistent_data::ModelingTransaction;
    let (mut f, leg, table, placement) = table();
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let mut viewport = embedded(&f, leg, table, placement);
    let height = |viewport: &Viewport| {
        let mut height = 0.0;
        frame(viewport, |frame| height = own_height(frame));
        height.round()
    };
    assert_eq!(height(&viewport), 1.0, "no override yet");
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(2),
            change: InstanceChange::SetOverrides(ParameterOverrides::from([(
                depth.id,
                Expression::new("4 mm", Units::default()),
            )])),
        },
    );
    viewport.update(f.view());
    assert_eq!(height(&viewport), 4.0, "the instance's override");
}
