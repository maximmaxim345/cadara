use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::WorldAxis;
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
use workspace_kit::export::{assembly_product, write, Choices, Format};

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
                faces_oriented: true,
                ends_on_plane: true,
            }),
        );
        part
    }

    fn place(
        &mut self,
        assembly: DataId,
        id: u128,
        source: DataId,
        name: &str,
        placement: Placement,
    ) {
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(
            AssemblyTransaction::AddInstance(Instance {
                id: Uuid::from_u128(id),
                source,
                target: InstanceTarget::Whole,
                name: name.into(),
                number: data.persistent.next_number(source),
                placement,
                grounded: false,
                expressions: Default::default(),
                overrides: ParameterOverrides::new(),
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }
}

/// Two unnamed cubes, and a sub-assembly placing a cube named Lid, at their placements.
fn table() -> (Fixture, DataId) {
    let reg = modules::registry();
    let mut f = Fixture {
        reg,
        project: Project::new(),
    };
    let cube = f.cube();
    let assembly = f.document::<AssemblyModule>("/table");
    f.place(assembly, 1, cube, "", Placement::default());
    f.place(
        assembly,
        2,
        cube,
        "",
        Placement {
            translation: [5.0, 2.0, 3.0],
            rotation_deg: [0.0, 0.0, 90.0],
        },
    );
    let sub = f.document::<AssemblyModule>("/sub");
    let at = |translation| Placement {
        translation,
        rotation_deg: [0.0; 3],
    };
    f.place(sub, 3, cube, "Lid", at([0.0, 0.0, 10.0]));
    f.place(assembly, 4, sub, "", at([20.0, 0.0, 0.0]));
    (f, assembly)
}

/// Writes `assembly` as `format` and reads it back.
fn export((f, assembly): (Fixture, DataId), format: Format) -> Vec<u8> {
    let product = assembly_product(
        &std::sync::Arc::new(ModelCache::new(modules::kinds())),
        &f.view(),
        assembly,
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!("cadara-export-{}-{format:?}", Uuid::new_v4()));
    let choices = Choices {
        format,
        ..Choices::default()
    };
    write(&product, choices, &path).unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

const PLACED: [(&str, [f64; 3]); 3] = [
    ("cube", [0.0, 0.0, 0.0]),
    ("cube 2", [4.0, 2.0, 3.0]),
    ("Lid", [20.0, 0.0, 10.0]),
];

fn assert_placed(mut solids: Vec<(String, [f64; 3])>) {
    solids.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    assert_eq!(solids.len(), PLACED.len(), "{solids:?}");
    for ((name, min), (expected_name, expected_min)) in solids.iter().zip(PLACED) {
        assert_eq!(name, expected_name, "{solids:?}");
        for axis in 0..3 {
            assert!((min[axis] - expected_min[axis]).abs() < 1e-3, "{solids:?}");
        }
    }
}

#[test]
fn a_step_export_names_each_instance_where_it_is_placed() {
    let file = export(table(), Format::Step);
    assert_placed(step_solids(&file));
    let text = String::from_utf8_lossy(&file);
    assert!(text.contains("'table'") && text.contains("'sub'"), "{text}");
}

#[test]
fn a_three_mf_export_names_each_instance_where_it_is_placed() {
    assert_placed(three_mf_solids(export(table(), Format::ThreeMf)));
}

/// A leg at x 3 patterned to six places around the world Z axis.
fn stool() -> (Fixture, DataId) {
    let mut f = Fixture {
        reg: modules::registry(),
        project: Project::new(),
    };
    let cube = f.cube();
    let stool = f.document::<AssemblyModule>("/stool");
    let at = Placement {
        translation: [3.0, 0.0, 0.0],
        rotation_deg: [0.0; 3],
    };
    f.place(stool, 1, cube, "Leg", at);
    let view = f.view();
    let data = view.open_data_by_id::<AssemblyModule>(stool).unwrap();
    let mut cb = ChangeBuilder::from(&data);
    data.apply_persistent(
        AssemblyTransaction::AddPattern(InstancePattern {
            id: Uuid::from_u128(9),
            name: "Pattern 1".into(),
            parts: vec![Uuid::from_u128(1)],
            kind: InstancePatternKind::Circular {
                axis: PatternAxis::world(WorldAxis::Z),
                count: 6,
                angle_deg: 360.0,
            },
            skipped: Vec::new(),
            expressions: Default::default(),
        }),
        &mut cb,
    );
    f.project.apply_changes(cb, &f.reg).unwrap();
    (f, stool)
}

/// Asserts the legs of [`stool`] by name, each where its turn about the axis `x` puts it.
fn assert_legs(solids: Vec<(String, [f64; 3])>, x: f64) {
    let mut named: Vec<_> = solids.into_iter().collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    let names: Vec<&str> = named.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["Leg", "Leg #2", "Leg #3", "Leg #4", "Leg #5", "Leg #6"]
    );
    for (index, (name, min)) in named.iter().enumerate() {
        let (sin, cos) = (60.0 * index as f64).to_radians().sin_cos();
        // The least corner of the unit cube at x 3, turned about the axis.
        let corners = [(3.0, 0.0), (4.0, 0.0), (4.0, 1.0), (3.0, 1.0)];
        let turned = corners.map(|(a, b)| (a * cos - b * sin, a * sin + b * cos));
        let expected = turned.iter().fold([f64::MAX; 2], |least, c| {
            [least[0].min(c.0 + x), least[1].min(c.1)]
        });
        for axis in 0..2 {
            assert!(
                (min[axis] - expected[axis]).abs() < 1e-3,
                "{name}: {min:?}, not {expected:?}"
            );
        }
    }
}

#[test]
fn exports_name_the_copies_of_a_pattern_after_their_part() {
    assert_legs(step_solids(&export(stool(), Format::Step)), 0.0);
    assert_legs(three_mf_solids(export(stool(), Format::ThreeMf)), 0.0);
}

#[test]
fn exports_of_an_assembly_placing_a_patterned_one_name_its_copies() {
    let room = || {
        let (mut f, stool) = stool();
        let room = f.document::<AssemblyModule>("/room");
        let at = Placement {
            translation: [20.0, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        };
        f.place(room, 1, stool, "", at);
        (f, room)
    };
    assert_legs(step_solids(&export(room(), Format::Step)), 20.0);
    assert_legs(three_mf_solids(export(room(), Format::ThreeMf)), 20.0);
}

/// The name and least corner of each solid of the STEP `file`.
fn step_solids(file: &[u8]) -> Vec<(String, [f64; 3])> {
    occara::step::read(file)
        .unwrap()
        .solids
        .iter()
        .map(|solid| {
            (
                solid.name.clone().unwrap_or_default(),
                solid.shape.bounding_box().unwrap().0,
            )
        })
        .collect()
}

/// The name and least corner of each object of the 3MF `file`.
fn three_mf_solids(file: Vec<u8>) -> Vec<(String, [f64; 3])> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut model = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("3D/3dmodel.model").unwrap(),
        &mut model,
    )
    .unwrap();
    let attribute = |tag: &str, name: &str| -> f64 {
        let start = tag.find(&format!("{name}=\"")).unwrap() + name.len() + 2;
        tag[start..].split('"').next().unwrap().parse().unwrap()
    };
    model
        .split("<object ")
        .skip(1)
        .map(|object| {
            let name = object.split("name=\"").nth(1).unwrap().split('"').next();
            let min = object
                .split("<vertex ")
                .skip(1)
                .fold([f64::MAX; 3], |min, v| {
                    let at = [attribute(v, "x"), attribute(v, "y"), attribute(v, "z")];
                    std::array::from_fn(|axis| min[axis].min(at[axis]))
                });
            (name.unwrap().to_owned(), min)
        })
        .collect()
}
