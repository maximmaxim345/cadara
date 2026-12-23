use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use modeling_module::expression::{LengthUnit, ParameterOverrides};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::import::FileFormat;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{Attachment, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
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
                origin: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }
}

fn fixture() -> Fixture {
    Fixture {
        reg: modules::registry(),
        project: Project::new(),
    }
}

/// Two unnamed cubes, and a sub-assembly placing a cube named Lid, at their placements.
fn table() -> (Fixture, DataId) {
    let mut f = fixture();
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

/// Writes the table as `format` and reads it back.
fn export(format: Format) -> Vec<u8> {
    let (f, assembly) = table();
    exported(&f, assembly, format)
}

fn exported(f: &Fixture, assembly: DataId, format: Format) -> Vec<u8> {
    let product = assembly_product(
        &std::sync::Arc::new(ModelCache::new(modules::kinds())),
        &f.view(),
        assembly,
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!("cadara-export-{}", Uuid::new_v4()));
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
    let file = export(Format::Step);
    assert_placed(
        occara::step::read(&file)
            .unwrap()
            .solids
            .iter()
            .map(|solid| {
                (
                    solid.name.clone().unwrap_or_default(),
                    solid.shape.bounding_box().unwrap().0,
                )
            })
            .collect(),
    );
    let text = String::from_utf8_lossy(&file);
    assert!(text.contains("'table'") && text.contains("'sub'"), "{text}");
}

#[test]
fn parts_of_an_assembly_that_touch_come_back_from_an_stl_file() {
    let mut f = fixture();
    let cube = f.cube();
    let sub = f.document::<AssemblyModule>("/sub");
    // Face on face, along an edge and at a corner.
    let places = [[0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 2.0]];
    for (id, translation) in (1..).zip(places) {
        let rotation_deg = [0.0; 3];
        let placement = Placement {
            translation,
            rotation_deg,
        };
        f.place(sub, id, cube, "", placement);
    }
    let tilted = f.document::<AssemblyModule>("/tilted");
    let tilt = Placement {
        translation: [3.0, -2.0, 5.0],
        rotation_deg: [20.0, 35.0, 50.0],
    };
    f.place(tilted, 5, sub, "", tilt);
    for assembly in [sub, tilted] {
        let file = Attachment::new(exported(&f, assembly, Format::Stl));
        let contents = FileFormat::Stl(LengthUnit::Millimeter).contents(&file);
        let solids = &contents.as_ref().as_ref().unwrap().flat.solids;
        assert_eq!(solids.len(), places.len());
        for solid in solids {
            assert!(solid.shape.is_valid());
            assert_eq!(solid.shape.faces().count(), 6);
            assert!((solid.shape.volume() - 1.0).abs() < 1e-5);
        }
    }
}

#[test]
fn a_three_mf_export_names_each_instance_where_it_is_placed() {
    let file = export(Format::ThreeMf);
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
    assert_placed(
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
            .collect(),
    );
}
