use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange, InstanceTarget};
use assembly_module::flexible::Position;
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::number::Number;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use materials::{built_in_named, library_id, plan_use, srgb8, srgb_hex};
use model_cache::ModelCache;
use model_io::mesh_export::{Refinement, Triangles};
use modeling_module::expression::{LengthUnit, ParameterOverrides};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::import::FileFormat;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, RenameBody, SetBodyMaterial};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use occara::step::{Content, Product};
use project::{Attachment, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::export::files::{archive, archive_within, stems, write_each, Written};
use workspace_kit::export::{
    assembly_product, remote, write, Choices, ExportError, Files, Format, Progress,
};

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
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// A part document at `path` holding a unit cube with its corner at the origin.
    fn cube(&mut self, path: &str) -> DataId {
        let part = self.document::<ModelingModule>(path);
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
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
        part
    }

    /// Gives the only body of `part` the built in material `name`.
    fn paint(&mut self, part: DataId, name: &str) {
        let view = self.view();
        let built = ModelCache::new(modules::kinds())
            .built(&view, part)
            .unwrap();
        let material = built_in_named(name).unwrap().id;
        let mut cb = ChangeBuilder::from(&*view);
        plan_use(&view, library_id(&self.project), material, &mut cb).unwrap();
        view.open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                    id: built.bodies[0].id.clone(),
                    material: Some(material),
                }),
                &mut cb,
            );
        self.project.apply_changes(cb, &self.reg).unwrap();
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
        self.change(
            assembly,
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
                flexible: None,
            }),
        );
    }

    fn change(&mut self, assembly: DataId, change: AssemblyTransaction) {
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(change, &mut cb);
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
    let cube = f.cube("/cube");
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

/// Two parts in PLA and Steel placed twice, once in a sub-assembly, and one without a material.
fn painted() -> (Fixture, DataId) {
    let mut f = Fixture {
        reg: modules::registry(),
        project: Project::new(),
    };
    let [pla, steel, bare] = ["/pla", "/steel", "/bare"].map(|path| f.cube(path));
    f.paint(pla, "PLA");
    f.paint(steel, "Steel");
    let at = |x| Placement {
        translation: [x, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    let sub = f.document::<AssemblyModule>("/sub");
    f.place(sub, 1, steel, "", at(0.0));
    f.place(sub, 2, pla, "", at(10.0));
    let assembly = f.document::<AssemblyModule>("/painted");
    f.place(assembly, 3, pla, "", at(0.0));
    f.place(assembly, 4, bare, "", at(10.0));
    f.place(assembly, 5, steel, "", at(20.0));
    f.place(
        assembly,
        6,
        sub,
        "",
        Placement {
            translation: [30.0, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        },
    );
    (f, assembly)
}

/// The material of each solid of [`painted`] from left to right.
const PAINTED: [Option<&str>; 5] = [Some("PLA"), None, Some("Steel"), Some("Steel"), Some("PLA")];

fn export((f, assembly): &(Fixture, DataId), format: Format) -> Vec<u8> {
    export_of(f, *assembly, format)
}

/// Writes `assembly` as `format` and reads it back.
fn export_of(f: &Fixture, assembly: DataId, format: Format) -> Vec<u8> {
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
    write(&product, choices, &path, &Progress::default()).unwrap();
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
fn the_offered_file_name_holds_no_character_a_system_refuses() {
    for (name, offered) in [
        ("Bracket M8/M10", "Bracket M8-M10.step"),
        (r#"a\b:c*d?e"f<g>h|i"#, "a-b-c-d-e-f-g-h-i.step"),
        ("two\nlines", "two-lines.step"),
        ("Gehäuse v1.2 (alt)", "Gehäuse v1.2 (alt).step"),
    ] {
        assert_eq!(workspace_kit::export::file_name(name, "step"), offered);
    }
}

#[test]
fn a_step_export_names_each_instance_where_it_is_placed() {
    let file = export(&table(), Format::Step);
    assert_placed(step_solids(&file));
    let text = String::from_utf8_lossy(&file);
    assert!(text.contains("'table'") && text.contains("'sub'"), "{text}");
}

#[test]
fn parts_of_an_assembly_that_touch_come_back_from_an_stl_file() {
    let mut f = fixture();
    let cube = f.cube("/cube");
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
        let file = Attachment::new(export_of(&f, assembly, Format::Stl));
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
fn a_step_export_shows_each_flexible_instance_as_it_stands() {
    let mut f = Fixture {
        reg: modules::registry(),
        project: Project::new(),
    };
    let cube = f.cube("/cube");
    let door = f.document::<AssemblyModule>("/door");
    f.place(door, 1, cube, "Post", Placement::default());
    f.place(door, 2, cube, "Leaf", Placement::default());
    let hinge = Uuid::from_u128(10);
    let origin = |instance| {
        let axis = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(Uuid::from_u128(instance), axis, None)))
    };
    f.change(
        door,
        AssemblyTransaction::AddJoint(Joint {
            id: hinge,
            kind: JointKind::Revolute,
            first: origin(2),
            second: origin(1),
            flip: true,
            together: true,
            ..Joint::default()
        }),
    );
    let cabinet = f.document::<AssemblyModule>("/cabinet");
    for (id, x, angle) in [(3, 0.0, 90.0), (4, 10.0, 180.0)] {
        let placement = Placement {
            translation: [x, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        };
        f.place(cabinet, id, door, "", placement);
        let open = Position {
            path: Vec::new(),
            joint: hinge,
            number: Number::Angle,
            value: Some(angle),
        };
        for change in [
            InstanceChange::SetFlexible(true),
            InstanceChange::SetPosition(open),
        ] {
            let id = Uuid::from_u128(id);
            f.change(cabinet, AssemblyTransaction::EditInstance { id, change });
        }
    }

    let file = export_of(&f, cabinet, Format::Step);
    let mut leaves: Vec<[f64; 3]> = (occara::step::read(&file).unwrap().solids.iter())
        .filter(|solid| solid.name.as_deref() == Some("Leaf"))
        .map(|solid| solid.shape.bounding_box().unwrap().0)
        .collect();
    leaves.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let expected = [[-1.0, 0.0, 0.0], [9.0, -1.0, 0.0]];
    assert_eq!(leaves.len(), 2, "{leaves:?}");
    for (at, expected) in leaves.iter().zip(expected) {
        for axis in 0..3 {
            assert!((at[axis] - expected[axis]).abs() < 1e-3, "{leaves:?}");
        }
    }
}

#[test]
fn a_three_mf_export_names_each_instance_where_it_is_placed() {
    assert_placed(three_mf_solids(export(&table(), Format::ThreeMf)));
}

/// A leg at x 3 patterned to six places around the world Z axis.
fn stool() -> (Fixture, DataId) {
    let mut f = Fixture {
        reg: modules::registry(),
        project: Project::new(),
    };
    let cube = f.cube("/cube");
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
    assert_legs(step_solids(&export(&stool(), Format::Step)), 0.0);
    assert_legs(three_mf_solids(export(&stool(), Format::ThreeMf)), 0.0);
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
    assert_legs(step_solids(&export(&room(), Format::Step)), 20.0);
    assert_legs(three_mf_solids(export(&room(), Format::ThreeMf)), 20.0);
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

#[test]
fn an_export_right_after_a_rename_holds_the_new_body_name() {
    let mut f = fixture();
    let part = f.cube("/cube");
    let view = f.view();
    let cube = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let ModelingOperation::Extrude(mut second) = cube.persistent.steps()[1].operation.clone()
    else {
        panic!("a cube is an extruded sketch");
    };
    second.picked_mode = Some(ExtrudeMode::NewBody);
    second.extent = ExtrudeExtent::Blind { depth: 2.0 };
    f.step(part, 3, ModelingOperation::Extrude(second));
    let assembly = f.document::<AssemblyModule>("/table");
    f.place(assembly, 1, part, "", Placement::default());
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let built = cache.built(&f.view(), part).unwrap();
    for name in ["Bolt", "Nut"] {
        let rename = ModelingTransaction::RenameBody(RenameBody {
            id: built.bodies[1].id.clone(),
            new_name: name.into(),
        });
        let view = f.view();
        let renamed = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut cb = ChangeBuilder::from(&renamed);
        renamed.apply_persistent(rename, &mut cb);
        f.project.apply_changes(cb, &f.reg).unwrap();
        assert!(Arc::ptr_eq(&built, &cache.built(&f.view(), part).unwrap()));
        let product = assembly_product(&cache, &f.view(), assembly).unwrap();
        for format in [Format::Step, Format::ThreeMf] {
            let choices = Choices {
                format,
                ..Choices::default()
            };
            let file = folder("renamed").join(format!("{format:?}"));
            write(&product, choices, &file, &Progress::default()).unwrap();
            let bytes = std::fs::read(&file).unwrap();
            let written = match format {
                Format::Step => String::from_utf8(bytes).unwrap(),
                _ => three_mf_model(bytes),
            };
            assert!(written.contains(name), "{format:?} without {name}");
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }
}

#[test]
fn a_saved_name_gets_the_ending_it_lacks() {
    let dir = std::env::temp_dir().join(format!("cadara-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp folder is writable");
    std::fs::write(dir.join("taken.step"), "other").expect("the temp folder is writable");
    let named = |typed: &str| {
        workspace_kit::export::with_extension(dir.join(typed), &["step", "stp"])
            .file_name()
            .expect("the path has a file name")
            .to_string_lossy()
            .into_owned()
    };
    let names = ["lamp", "lamp v1.2", "lamp.step", "LAMP.STP", "taken"].map(named);
    std::fs::remove_dir_all(&dir).expect("the test made the folder");
    assert_eq!(
        names,
        [
            "lamp.step",
            "lamp v1.2.step",
            "lamp.step",
            "LAMP.STP",
            "taken"
        ]
    );
}

#[test]
fn an_exported_project_ends_with_hinagata() {
    let dir = std::path::Path::new("nowhere");
    for (typed, expected) in [
        ("Bench", "Bench.hinagata"),
        ("Bench.hinagata", "Bench.hinagata"),
        // Somebody replaces a backup of before the app's rename.
        ("Bench.cadara", "Bench.cadara"),
    ] {
        let named = workspace_kit::export::with_extension(
            dir.join(typed),
            &storage::files::ARCHIVE_EXTENSIONS,
        );
        assert_eq!(named, dir.join(expected));
    }
}

#[test]
fn an_obj_export_names_each_instance_where_it_is_placed() {
    let file = String::from_utf8(export(&table(), Format::Obj)).unwrap();
    let objects: Vec<(String, [f64; 3])> = file
        .split("\no ")
        .skip(1)
        .map(|object| {
            let min = object
                .lines()
                .filter_map(|line| line.strip_prefix("v "))
                .fold([f64::MAX; 3], |min, vertex| {
                    let mut at = vertex.split(' ').map(|v| v.parse::<f64>().unwrap());
                    min.map(|least| least.min(at.next().unwrap()))
                });
            (object.lines().next().unwrap().replace('_', " "), min)
        })
        .collect();
    assert_placed(objects);
}

/// Solids named `names`, side by side.
fn parts(names: &[&str]) -> Vec<occara::step::Product> {
    use occara::geom::{Direction, Point};
    names
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let base = Point::new(10.0 * n as f64, 0.0, 0.0).plane_axis_with(&Direction::z());
            occara::step::Product {
                name: (*name).into(),
                content: occara::step::Content::Part(
                    occara::shape::Shape::cylinder(&base, 2.0, 5.0).unwrap(),
                    None,
                ),
            }
        })
        .collect()
}

fn folder(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("cadara-{name}-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    path
}

fn names_in(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn parts_of_one_name_or_with_characters_no_file_takes_get_their_own_file_names() {
    let long = "\u{e4}".repeat(300);
    let names = [
        "Lid",
        "lid",
        "Lid (2)",
        "Lid",
        "a/b: c?",
        "..",
        " .hidden. ",
        "con",
        "Com1.old",
        &long,
    ];
    let cut = "\u{e4}".repeat(90);
    assert_eq!(
        stems(names, None),
        [
            "Lid",
            "lid (3)",
            "Lid (2)",
            "Lid (4)",
            "a-b- c-",
            "Part",
            "hidden",
            "_con",
            "_Com1.old",
            &cut,
        ]
    );
}

/// Names macOS gives one file: other letters for a sharp s and a final sigma, and an accent
/// written as one character or as two.
const ONE_FILE_ON_MACOS: [[&str; 2]; 3] = [
    ["Stra\u{df}e", "STRASSE"],
    [
        "\u{39b}\u{39f}\u{393}\u{39f}\u{3a3}",
        "\u{3bb}\u{3bf}\u{3b3}\u{3bf}\u{3c3}",
    ],
    ["Gr\u{fc}n", "Gru\u{308}n"],
];

#[test]
fn names_that_are_one_file_on_macos_get_a_file_each() {
    for pair in ONE_FILE_ON_MACOS {
        assert_eq!(stems(pair, None), [pair[0], &format!("{} (2)", pair[1])]);
        let folder = folder("one-name");
        // The second time every name is one the user agreed to replace.
        let mut agreed = Vec::new();
        for _ in 0..2 {
            let written = write_each(
                parts(&pair),
                None,
                Choices::default(),
                &folder,
                &agreed,
                &Progress::default(),
            )
            .unwrap();
            let Written::Files(files) = written else {
                panic!("{written:?}");
            };
            assert_eq!(files.len(), 2);
            assert_eq!(names_in(&folder).len(), 2, "{files:?}");
            agreed = files;
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn two_export_names_pointing_to_one_file_leave_the_folder_unchanged() {
    use std::os::unix::fs::symlink;
    let folder = folder("same-target");
    let base = folder.join("Base.step");
    let lid = folder.join("Lid.step");
    let check = || {
        let error = write_each(
            parts(&["Base", "Lid"]),
            None,
            Choices::default(),
            &folder,
            &["Base.step".into(), "Lid.step".into()],
            &Progress::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("Base.step") && error.contains("Lid.step"),
            "{error}"
        );
        assert_eq!(names_in(&folder), ["Base.step", "Lid.step"]);
        assert!(base.is_symlink());
    };
    symlink("Lid.step", &base).unwrap();
    std::fs::write(&lid, b"old").unwrap();
    check();
    assert_eq!(std::fs::read(&lid).unwrap(), b"old");

    std::fs::remove_file(&lid).unwrap();
    std::fs::remove_file(&base).unwrap();
    symlink("missing.step", &base).unwrap();
    symlink(folder.canonicalize().unwrap().join("missing.step"), &lid).unwrap();
    check();
    assert!(lid.is_symlink());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// As in a shared folder whose files only their owner may move or remove.
#[cfg(target_os = "macos")]
#[test]
fn files_nothing_may_be_moved_onto_are_written_into() {
    let folder = folder("no-move");
    let names = ["Base.step", "Lid.step"];
    for name in names {
        std::fs::write(folder.join(name), b"old").unwrap();
    }
    let access = |args: &[&str], path: &std::path::Path| {
        let mut chmod = std::process::Command::new("chmod");
        assert!(chmod.args(args).arg(path).status().unwrap().success());
    };
    for name in names {
        access(&["+a", "everyone deny delete"], &folder.join(name));
    }
    access(&["+a", "everyone deny delete_child"], &folder);
    let written = write_each(
        parts(&["Base", "Lid"]),
        None,
        Choices::default(),
        &folder,
        &names.map(String::from),
        &Progress::default(),
    );
    access(&["-R", "-N"], &folder);
    assert_eq!(
        written.unwrap(),
        Written::Files(names.map(String::from).into())
    );
    for name in names {
        let bytes = std::fs::read(folder.join(name)).unwrap();
        assert!(
            bytes.starts_with(b"ISO-10303-21"),
            "{name}: {}",
            bytes.len()
        );
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn two_hard_links_to_one_file_get_a_file_each_unless_their_folder_takes_no_new_one() {
    let folder = folder("hard-links");
    let (base, lid) = (folder.join("Base.step"), folder.join("Lid.step"));
    std::fs::write(&base, b"old").unwrap();
    std::fs::hard_link(&base, &lid).unwrap();
    let export = || {
        write_each(
            parts(&["Base", "Lid"]),
            None,
            Choices::default(),
            &folder,
            &["Base.step".into(), "Lid.step".into()],
            &Progress::default(),
        )
    };
    allow(&folder, 0o500);
    if std::fs::write(folder.join("new"), b"").is_err() {
        let error = export().unwrap_err().to_string();
        assert!(
            error.contains("Base.step") && error.contains("Lid.step"),
            "{error}"
        );
        assert_eq!(std::fs::read(&base).unwrap(), b"old");
    }

    allow(&folder, 0o700);
    export().unwrap();
    let [base, lid] = [&base, &lid].map(|file| std::fs::read(file).unwrap());
    assert!(base.starts_with(b"ISO") && lid.starts_with(b"ISO"));
    assert_ne!(base, lid);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_to_a_missing_file_makes_that_file_only_after_asking() {
    let folder = folder("dangling");
    let link = folder.join("Base.step");
    std::os::unix::fs::symlink("elsewhere.step", &link).unwrap();
    let export = |agreed: &[String]| {
        write_each(
            parts(&["Base", "Lid"]),
            None,
            Choices::default(),
            &folder,
            agreed,
            &Progress::default(),
        )
        .unwrap()
    };

    let Written::Exists(replace) = export(&[]) else {
        panic!("the file was made without the question");
    };
    assert_eq!(replace.existing, ["Base.step"]);
    assert!(link.is_symlink());
    assert_eq!(names_in(&folder), ["Base.step"]);

    assert!(matches!(export(&replace.existing), Written::Files(_)));
    assert!(link.is_symlink() && link.is_file());
    let files = ["Base.step", "Lid.step", "elsewhere.step"];
    assert_eq!(names_in(&folder), files);

    let made = folder.join("elsewhere.step");
    std::fs::remove_file(&made).unwrap();
    let lid = &parts(&["Lid"])[0];
    write(lid, Choices::default(), &link, &Progress::default()).unwrap();
    assert!(link.is_symlink() && made.is_file());
    assert_eq!(names_in(&folder), files);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Runs `meanwhile` once an export starts writing, then lets the writer finish.
/// Stopping as soon as the pipe opens can race the first write. On macOS a blocking read
/// can then wait forever, even after the writer closed and removed the pipe.
#[cfg(unix)]
fn while_writing_pipe<T: Send + 'static>(
    pipe: &std::path::Path,
    export: impl FnOnce() -> T + Send + 'static,
    meanwhile: impl FnOnce(),
) -> T {
    use std::io::{ErrorKind, Read};
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    let made = std::process::Command::new("mkfifo").arg(pipe).status();
    assert!(made.unwrap().success());
    let mut reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(pipe)
        .unwrap();
    let export = std::thread::spawn(export);
    let start = Instant::now();
    let mut meanwhile = Some(meanwhile);
    let mut read = 0;
    let mut buffer = [0; 8192];
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "export stalled after {read} bytes"
        );
        let finished = export.is_finished();
        let next = if read == 0 {
            &mut buffer[..1]
        } else {
            &mut buffer[..]
        };
        match reader.read(next) {
            Ok(0) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("reading the export failed: {e}"),
            Ok(n) => {
                read += n;
                if let Some(action) = meanwhile.take() {
                    action();
                }
                continue;
            }
        }
        // An empty pipe can also mean the writer has not opened it yet.
        if finished {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let result = export.join().unwrap();
    assert!(read >= 1 << 20, "{read} bytes never make the export wait");
    result
}

/// Exports Base, Lid and Pin into `folder`, replacing `agreed`, and runs `meanwhile` once Base
/// takes its place, where a pipe waits for it.
#[cfg(unix)]
fn while_the_first_takes_its_place(
    folder: &std::path::Path,
    agreed: &[&str],
    meanwhile: impl FnOnce(),
) -> Result<Written, ExportError> {
    let agreed: Vec<String> = agreed.iter().map(|&name| name.into()).collect();
    let to = folder.to_owned();
    while_writing_pipe(
        &folder.join("Base.step"),
        move || {
            let mut all = parts(&["Lid", "Pin"]);
            all.insert(0, rods("Base"));
            let progress = Progress::default();
            write_each(all, None, Choices::default(), &to, &agreed, &progress)
        },
        meanwhile,
    )
}

#[cfg(unix)]
#[test]
fn a_file_that_comes_to_the_folder_during_the_export_stays() {
    let folder = folder("late");
    let lid = folder.join("Lid.step");
    let written = while_the_first_takes_its_place(&folder, &["Base.step"], || {
        std::fs::write(&lid, "not ours").unwrap();
    });
    let files = ["Base.step", "Lid (2).step", "Pin.step"].map(String::from);
    assert_eq!(written.unwrap(), Written::Files(files.to_vec()));
    assert_eq!(std::fs::read_to_string(&lid).unwrap(), "not ours");
    assert_eq!(names_in(&folder).len(), 4);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn an_export_that_stops_half_way_says_how_far_it_got() {
    let folder = folder("half-way");
    let agreed = ["Base.step", "Lid.step"];
    let error = while_the_first_takes_its_place(&folder, &agreed, || {
        // No file can take the place of a folder.
        std::fs::create_dir(folder.join("Lid.step")).unwrap();
    })
    .unwrap_err()
    .to_string();
    let start = "Only 1 of 3 files were written, Lid.step could not be: ";
    assert!(error.starts_with(start), "{error}");
    assert_eq!(names_in(&folder), agreed);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A product `name` large enough that even the first 1 MiB write fills the pipe.
#[cfg(unix)]
fn rods(name: &str) -> occara::step::Product {
    let rods = parts(&["Rod"; 240]).into_iter();
    occara::step::Product {
        name: name.into(),
        content: occara::step::Content::Assembly(
            rods.map(|rod| (occara::step::IDENTITY, rod)).collect(),
        ),
    }
}

/// Runs `export` until it writes its first file into `folder`, stops it there and gives its error.
#[cfg(unix)]
fn stopped_while_writing(
    folder: &std::path::Path,
    export: impl FnOnce(&Progress) -> Result<(), ExportError> + Send + 'static,
) -> ExportError {
    let progress = Arc::new(Progress::default());
    let pipe = progress.staged(folder, 0);
    let shared = Arc::clone(&progress);
    while_writing_pipe(&pipe, move || export(&shared), || assert!(progress.stop())).unwrap_err()
}

#[cfg(unix)]
#[test]
fn a_stopped_export_leaves_the_folder_and_the_file_it_would_replace_as_they_were() {
    let folder = folder("stopped");
    let lid = folder.join("Lid.step");
    std::fs::write(&lid, "an older one").unwrap();
    let to = lid.clone();
    let one = stopped_while_writing(&folder, move |progress| {
        write(&rods("Lid"), Choices::default(), &to, progress).map(|_| ())
    });
    let to = folder.clone();
    let each = stopped_while_writing(&folder, move |progress| {
        let agreed = ["Lid.step".to_owned()];
        let both = vec![rods("Base"), rods("Lid")];
        write_each(both, None, Choices::default(), &to, &agreed, progress).map(|_| ())
    });
    for error in [one, each] {
        assert!(matches!(error, ExportError::Stopped), "{error}");
    }
    assert_eq!(names_in(&folder), ["Lid.step"]);
    assert_eq!(std::fs::read_to_string(&lid).unwrap(), "an older one");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
type Export = fn(&std::path::Path) -> Result<(), ExportError>;

/// Exports Lid to `path` alone, or with Base into its folder replacing what is there.
#[cfg(unix)]
const WAYS: [Export; 2] = [
    |path| {
        let lid = &parts(&["Lid"])[0];
        write(lid, Choices::default(), path, &Progress::default()).map(|_| ())
    },
    |path| {
        let (both, choices) = (parts(&["Base", "Lid"]), Choices::default());
        let agreed = ["Base.step", "Lid.step"].map(String::from);
        let folder = path.parent().unwrap();
        write_each(both, None, choices, folder, &agreed, &Progress::default()).map(|_| ())
    },
];

/// Whether the user running the tests is held to permissions, which root is not.
#[cfg(unix)]
fn held_to_permissions(read_only: &std::path::Path) -> bool {
    let open = std::fs::OpenOptions::new().write(true).open(read_only);
    open.is_err()
}

#[cfg(unix)]
fn allow(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_link_and_permissions_and_a_read_only_one_stays() {
    use std::os::unix::fs::PermissionsExt;
    let (folder, shared) = (folder("linked"), folder("shared"));
    let (file, link) = (shared.join("lid"), folder.join("Lid.step"));
    std::fs::write(&file, "an older one").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();

    allow(&file, 0o400);
    if held_to_permissions(&file) {
        let [one, several] = WAYS.map(|export| export(&link).unwrap_err().to_string());
        assert!(one.starts_with("Writing the file failed: "), "{one}");
        assert_eq!(several, format!("Lid.step: {one}"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "an older one");
        assert_eq!(
            names_in(&folder),
            ["Lid.step"],
            "Base is not written either"
        );
    }

    allow(&file, 0o640);
    for export in WAYS {
        std::fs::write(&file, "an older one").unwrap();
        export(&link).unwrap();
        assert!(link.is_symlink() && !file.is_symlink());
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("ISO"));
    }
    assert_eq!(names_in(&shared), ["lid"]);
    assert_eq!(names_in(&folder), ["Base.step", "Lid.step"]);
    for folder in [&shared, &folder] {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_file_whose_folder_takes_no_other_is_written_into() {
    let folder = folder("closed");
    let files = ["Base.step", "Lid.step"].map(|name| folder.join(name));
    for (export, exported) in WAYS.iter().zip([&files[1..], &files]) {
        for file in &files {
            std::fs::write(file, "an older one".repeat(100_000)).unwrap();
        }
        allow(&folder, 0o500);
        let made = export(&files[1]);
        allow(&folder, 0o700);
        made.unwrap();
        for file in exported {
            let text = std::fs::read_to_string(file).unwrap();
            assert!(text.starts_with("ISO") && text.trim_end().ends_with("END-ISO-10303-21;"));
        }
    }
    assert_eq!(names_in(&folder), ["Base.step", "Lid.step"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Two sandboxes give their programs the same process id, and both count their exports from 0.
#[test]
fn a_temporary_file_has_a_name_no_other_program_gives() {
    let progress = Progress::default();
    let staged = progress.staged(std::path::Path::new("folder"), 0);
    let name = staged.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(name.starts_with(".cadara-export-"), "{name}");
    let same = format!("-{}-", std::process::id());
    assert!(!name.contains(&same), "{name}");
}

/// Block creation of one staged file without triggering the fallback for a read-only folder.
fn with_blocked_stage<T>(path: &std::path::Path, export: impl FnOnce() -> T) -> T {
    // On Windows a directory gives PermissionDenied, which permits writing directly instead.
    // An exclusively open file gives a sharing violation.
    #[cfg(windows)]
    let _locked = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    };
    #[cfg(not(windows))]
    std::fs::create_dir(path).unwrap();
    export()
}

#[test]
fn an_export_that_fails_while_writing_leaves_the_folder_as_it_was() {
    let folder = folder("full");
    let progress = Progress::default();
    let taken = progress.staged(&folder, 1);
    let error = with_blocked_stage(&taken, || {
        write_each(
            parts(&["Base", "Lid", "Pin"]),
            None,
            Choices::default(),
            &folder,
            &[],
            &progress,
        )
    })
    .unwrap_err();
    assert!(matches!(error, ExportError::Write(_)), "{error}");
    assert!(taken.exists());
    assert_eq!(names_in(&folder).len(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_missing_folder_or_a_folder_in_the_place_of_a_file_fails_with_nothing_written() {
    let folder = folder("taken");
    std::fs::create_dir(folder.join("Lid.step")).unwrap();
    let agreed = ["Lid.step".to_owned()];
    let export = |to: &std::path::Path| {
        let (both, choices) = (parts(&["Base", "Lid"]), Choices::default());
        write_each(both, None, choices, to, &agreed, &Progress::default()).unwrap_err()
    };
    let missing = export(&folder.join("missing"));
    assert!(matches!(missing, ExportError::Write(_)), "{missing}");
    let error = export(&folder).to_string();
    assert!(
        error.starts_with("Lid.step: Writing the file failed: "),
        "{error}"
    );
    assert_eq!(names_in(&folder), ["Lid.step"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_zip_holds_a_file_per_part_under_its_name() {
    let choices = Choices {
        format: Format::Stl,
        ..Choices::default()
    };
    let bytes = archive(
        parts(&["F\u{fc}\u{df}e", "Lid"]),
        None,
        choices,
        &Progress::default(),
    )
    .unwrap();
    let folder = folder("zipped");
    let Ok(Written::Files(files)) = write_each(
        parts(&["F\u{fc}\u{df}e", "Lid"]),
        None,
        choices,
        &folder,
        &[],
        &Progress::default(),
    ) else {
        panic!("an empty folder takes the files");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(zip.len(), 2);
    for name in files {
        let mut zipped = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&name).unwrap(), &mut zipped).unwrap();
        assert_eq!(zipped, std::fs::read(folder.join(&name)).unwrap(), "{name}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_zip_that_outgrows_the_memory_ends_with_what_to_do_instead() {
    let choices = Choices {
        format: Format::Stl,
        ..Choices::default()
    };
    let zipped = |most| {
        let progress = Progress::default();
        archive_within(
            most,
            parts(&["Base", "Lid", "Pin"]),
            None,
            choices,
            &progress,
        )
    };
    let whole = zipped(usize::MAX).unwrap();
    assert!(zipped(whole.len()).unwrap() == whole);
    let error = zipped(whole.len() / 4).unwrap_err().to_string();
    let says = "All files together are too large for the browser. \
                Export fewer parts at once or choose a lower quality.";
    assert_eq!(error, says);
}

/// The model of a 3MF package.
fn three_mf_model(package: Vec<u8>) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package)).unwrap();
    std::io::read_to_string(archive.by_name("3D/3dmodel.model").unwrap()).unwrap()
}

/// The first attribute `name` of a tag that `xml` starts in.
fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let (tag, _) = xml.split_once('>')?;
    let (_, value) = tag.split_once(&format!("{name}=\""))?;
    value.split('"').next()
}

/// The lowest coordinates of the vertices of a 3MF object.
fn corner(object: &str) -> [f64; 3] {
    object
        .split("<vertex ")
        .skip(1)
        .fold([f64::MAX; 3], |min, vertex| {
            let at = ["x", "y", "z"].map(|axis| attribute(vertex, axis).unwrap());
            std::array::from_fn(|axis| min[axis].min(at[axis].parse().unwrap()))
        })
}

#[test]
fn a_three_mf_export_holds_the_materials_the_view_shows() {
    let model = three_mf_model(export(&painted(), Format::ThreeMf));
    let (resources, objects) = model.split_once("<object ").unwrap();
    let group = resources.split_once("<basematerials ").unwrap().1;
    let bases: Vec<_> = group
        .split("<base ")
        .skip(1)
        .map(|base| (attribute(base, "name"), attribute(base, "displaycolor")))
        .collect();
    assert_eq!(bases.len(), 2, "one per material: {resources}");
    let mut found: Vec<_> = objects
        .split("<object ")
        .map(|object| {
            let base = attribute(object, "pindex").map(|index| {
                assert_eq!(attribute(object, "pid"), attribute(group, "id"));
                bases[index.parse::<usize>().unwrap()]
            });
            (corner(object)[0], base)
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let colors = PAINTED.map(|name| {
        name.map(|name| {
            let look = built_in_named(name).unwrap();
            (name, srgb_hex(look.base_color))
        })
    });
    let expected = colors.each_ref().map(|base| {
        base.as_ref()
            .map(|(name, color)| (Some(*name), Some(color.as_str())))
    });
    let found: Vec<_> = found.into_iter().map(|(_, base)| base).collect();
    assert_eq!(found, expected);
}

#[test]
fn a_step_export_holds_the_colors_the_view_shows() {
    let file = export(&painted(), Format::Step);
    let mut solids: Vec<_> = occara::step::read(&file)
        .unwrap()
        .solids
        .iter()
        .map(|solid| (solid.shape.bounding_box().unwrap().0[0], solid.color))
        .collect();
    solids.sort_by(|a, b| a.0.total_cmp(&b.0));
    let found: Vec<_> = solids.into_iter().map(|(_, color)| color).collect();
    let expected =
        PAINTED.map(|name| name.map(|name| srgb8(built_in_named(name).unwrap().base_color)));
    assert_eq!(found, expected);
}

#[test]
fn an_export_run_by_another_instance_makes_the_same_files() {
    let (f, assembly) = table();
    let table = || {
        assembly_product(
            &Arc::new(ModelCache::new(modules::kinds())),
            &f.view(),
            assembly,
        )
        .unwrap()
    };
    let folder = folder("handed-over");
    let file = folder.join("table");
    for format in [Format::Step, Format::Stl, Format::ThreeMf, Format::Obj] {
        let choices = Choices {
            format,
            ..Choices::default()
        };
        write(&table(), choices, &file, &Progress::default()).unwrap();
        let made =
            remote::serve(&remote::request(&[table()], false, None, choices).unwrap()).unwrap();
        if format == Format::Step {
            // A STEP file says when it was written and counts what this process wrote before.
            assert_placed(step_solids(&made));
        } else {
            assert!(made == std::fs::read(&file).unwrap(), "{format:?} differs");
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();

    let (f, assembly) = painted();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let product = assembly_product(&cache, &f.view(), assembly).unwrap();
    let choices = Choices {
        format: Format::ThreeMf,
        ..Choices::default()
    };
    let made = remote::serve(&remote::request(&[product], false, None, choices).unwrap()).unwrap();
    let materials = |package| three_mf_model(package).matches("displaycolor=").count();
    assert_eq!(materials(made), 2, "the materials go along");

    let error = remote::serve(b"damaged").unwrap_err().to_string();
    assert_eq!(error, "The export was handed over damaged.");

    let choices = Choices {
        format: Format::Obj,
        files: Files::PerPart,
        ..Choices::default()
    };
    let lids = parts(&["Lid", "Lid"]);
    let stamp = Some("2026-12-01 09-30");
    let made = remote::serve(&remote::request(&lids, true, stamp, choices).unwrap()).unwrap();
    assert!(made == archive(lids, stamp, choices, &Progress::default()).unwrap());
}

fn product(shape: Shape) -> Product {
    Product {
        name: "Disc".into(),
        content: Content::Part(shape, None),
    }
}

/// A disc of `radius`, with a fillet of a tenth of that around its top when it is `rounded`.
fn disc(radius: f64, rounded: bool) -> Shape {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let disc = Shape::cylinder(&axis, radius, radius / 5.0).unwrap();
    let top =
        |edge: &Edge| !edge.is_line() && edge.endpoints().is_some_and(|(p, _)| p.point().z() > 0.0);
    if rounded {
        let mut fillet = disc.fillet().unwrap();
        let edge = disc.edges().find(top).unwrap();
        fillet.add(radius / 10.0, &edge).unwrap();
        fillet.build().unwrap()
    } else {
        disc
    }
}

fn ball(radius: f64) -> Shape {
    let [bottom, middle, top] =
        [(0.0, -radius), (radius, 0.0), (0.0, radius)].map(|(x, z)| Point::new(x, 0.0, z));
    let arc = Edge::arc_of_circle(&bottom, &middle, &top).unwrap();
    let line = Edge::line(&top, &bottom).unwrap();
    let half = Wire::new(&[&arc, &line]).unwrap().face().unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    let turned = half.revolve_op(&axis, 2.0 * std::f64::consts::PI);
    turned.shape().unwrap()
}

#[test]
fn an_export_with_too_many_triangles_says_what_to_choose_and_writes_no_file() {
    let folder = folder("too-many");
    let path = folder.join("disc.stl");
    let exported = |shape: &Shape, refinement, format| {
        let choices = Choices {
            format,
            refinement,
            ..Choices::default()
        };
        write(
            &product(shape.clone()),
            choices,
            &path,
            &Progress::default(),
        )
        .map_err(|e| e.to_string())
    };
    let many = "High quality would take about 3.1 million triangles, too many to export. \
                Choose Medium quality in Export, where it takes about 0.6 million.";
    for format in [Format::Stl, Format::ThreeMf, Format::Obj] {
        let refused = exported(&disc(4e3, true), Refinement::High, format);
        assert_eq!(refused, Err(many.into()));
    }
    let fine = "Medium quality is too fine for a part this large. \
                Choose Low quality in Export, where it takes about 0.1 million.";
    let refused = exported(&disc(1e6, false), Refinement::Medium, Format::Stl);
    assert_eq!(refused, Err(fine.into()));
    let hopeless = "Low quality is too fine for a part this large. \
                    Choose STEP.";
    let refused = exported(&disc(1e8, false), Refinement::Low, Format::Stl);
    assert_eq!(refused, Err(hopeless.into()));
    let round = "High quality would take about 2.0 million triangles, too many to export. \
                 Choose Medium quality in Export, where it takes about 0.4 million.";
    let refused = exported(&ball(400.0), Refinement::High, Format::Stl);
    assert_eq!(refused, Err(round.into()));
    assert!(names_in(&folder).is_empty());
    assert!(exported(&disc(1e8, false), Refinement::Low, Format::Step).is_ok());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_late_part_with_too_many_triangles_is_refused_before_any_part_is_made() {
    let folder = folder("late-too-many");
    let choices = Choices {
        format: Format::Stl,
        refinement: Refinement::High,
        ..Choices::default()
    };
    let all = || {
        let mut all = parts(&["Base", "Lid"]);
        all.push(product(disc(4e3, true)));
        all
    };
    let progress = Progress::default();
    let zipped = archive(all(), None, choices, &progress).map(|_| ());
    let written = write_each(all(), None, choices, &folder, &[], &progress).map(|_| ());
    for refused in [zipped, written] {
        let error = refused.unwrap_err().to_string();
        let start = "Disc: High quality would take about 3.1 million triangles";
        assert!(error.starts_with(start), "{error}");
    }
    let progress = format!("{progress:?}");
    assert!(progress.contains("made: 0"), "{progress}");
    assert!(names_in(&folder).is_empty());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_per_part_leaves_the_memory_before_the_next_is_made() {
    let folder = folder("one-at-a-time");
    // No STEP file squeezes a part to nothing, so the second part fails once it is made.
    let nowhere = [[0.0; 4]; 3];
    let broken = Product {
        name: "Broken".into(),
        content: Content::Assembly(vec![(nowhere, parts(&["Lid"]).remove(0))]),
    };
    let export = |progress: &Progress| {
        let mut all = parts(&["Base"]);
        all.push(broken.clone());
        let choices = Choices::default();
        let written = write_each(all, None, choices, &folder, &[], progress);
        written.unwrap_err()
    };
    let error = export(&Progress::default()).to_string();
    assert!(error.starts_with("Broken: "), "{error}");
    assert!(names_in(&folder).is_empty(), "Base went with the export");

    let progress = Progress::default();
    let taken = progress.staged(&folder, 0);
    let error = with_blocked_stage(&taken, || export(&progress));
    assert!(matches!(error, ExportError::Write(_)), "{error}");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_part_of_many_small_round_faces_exports_with_more_triangles_than_one_large_face_may_take() {
    let folder = folder("many-small");
    let mut buttons = Compound::builder();
    let one = disc(2.0, true);
    let each = Triangles::planned(&one, Refinement::High).unwrap().unwrap();
    let (mut planned, mut aside) = (0.0, 0.0);
    while planned < 1.6e6 {
        let by = Transformation::translation(&Vector::new(aside, 0.0, 0.0));
        buttons.add(&one.moved_op(&by).shape().unwrap());
        planned += each.all;
        aside += 5.0;
    }
    let buttons = product(buttons.build());
    let path = folder.join("buttons.stl");
    let choices = Choices {
        format: Format::Stl,
        refinement: Refinement::High,
        ..Choices::default()
    };
    write(&buttons, choices, &path, &Progress::default()).unwrap();
    assert!(path.metadata().unwrap().len() > 60_000_000);
    std::fs::remove_dir_all(&folder).unwrap();
}
