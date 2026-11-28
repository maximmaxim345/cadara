use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use cadara_lib::export::{assembly_shape, write, Choices, Format};
use model_cache::ModelCache;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use std::sync::Arc;
use uuid::Uuid;

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
}

impl Fixture {
    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn document<M: module::Module>(&mut self, path: &str) -> DataId {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        let data = view
            .create_document::<M>(&mut cb, path.try_into().unwrap())
            .primary;
        self.project.apply_changes(cb, &self.reg).unwrap();
        data
    }

    fn step(&mut self, data: DataId, id: u128, operation: ModelingOperation) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// A part document holding a unit cube with its corner at the origin.
    fn cube(&mut self) -> DataId {
        let part = self.document::<ModelingModule>("/cube");
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: (0..4u128)
                .map(|i| {
                    let (x, y) = corners[i as usize];
                    (
                        Uuid::from_u128(100 + i),
                        SketchPoint {
                            pos: Point2D::new(x, y),
                            fixed: false,
                        },
                    )
                })
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    (
                        Uuid::from_u128(110 + i),
                        SketchEntity::Line {
                            start: Uuid::from_u128(100 + i),
                            end: Uuid::from_u128(100 + (i + 1) % 4),
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        };
        self.step(part, 1, ModelingOperation::Sketch(sketch));
        self.step(
            part,
            2,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(1),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
            }),
        );
        part
    }

    fn place(&mut self, assembly: DataId, id: u128, source: DataId, placement: Placement) {
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(
            AssemblyTransaction::AddInstance(Instance {
                id: Uuid::from_u128(id),
                source,
                target: InstanceTarget::Whole,
                name: String::new(),
                placement,
                grounded: false,
                overrides: ParameterOverrides::new(),
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }
}

#[test]
fn a_step_export_holds_each_instance_as_a_solid_where_it_is_placed() {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let mut f = Fixture {
        reg,
        project: Project::new(),
    };
    let cube = f.cube();
    let assembly = f.document::<AssemblyModule>("/assembly");
    f.place(assembly, 1, cube, Placement::default());
    f.place(
        assembly,
        2,
        cube,
        Placement {
            translation: [5.0, 2.0, 3.0],
            rotation_deg: [0.0, 0.0, 90.0],
        },
    );

    let shape = assembly_shape(&ModelCache::new(), &f.view(), assembly).unwrap();
    let path = std::env::temp_dir().join(format!("cadara-export-{}.step", std::process::id()));
    let choices = Choices {
        format: Format::Step,
        ..Choices::default()
    };
    write(&shape, choices, &path).unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    let mut bounds: Vec<([f64; 3], [f64; 3])> = occara::step::read(&file)
        .unwrap()
        .solids
        .iter()
        .map(|solid| solid.shape.bounding_box().unwrap())
        .collect();
    bounds.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let expected = [
        ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
        ([4.0, 2.0, 3.0], [5.0, 3.0, 4.0]),
    ];
    assert_eq!(bounds.len(), expected.len(), "{bounds:?}");
    for ((min, max), (expected_min, expected_max)) in bounds.iter().zip(expected) {
        for axis in 0..3 {
            assert!((min[axis] - expected_min[axis]).abs() < 1e-3, "{bounds:?}");
            assert!((max[axis] - expected_max[axis]).abs() < 1e-3, "{bounds:?}");
        }
    }
}
