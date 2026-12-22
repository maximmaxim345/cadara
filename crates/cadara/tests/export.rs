use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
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
use workspace_kit::export::files::{archive, stems, write_each, Written};
use workspace_kit::export::{assembly_product, write, Choices, ExportError, Format};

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

/// Writes the table as `format` and reads it back.
fn export(format: Format) -> Vec<u8> {
    let (f, assembly) = table();
    let product = assembly_product(
        &std::sync::Arc::new(ModelCache::new(modules::kinds())),
        &f.view(),
        assembly,
    )
    .unwrap();
    let path =
        std::env::temp_dir().join(format!("cadara-export-{}-{format:?}", std::process::id()));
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

#[test]
fn an_obj_export_names_each_instance_where_it_is_placed() {
    let file = String::from_utf8(export(Format::Obj)).unwrap();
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
            "a_b_ c_",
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
            let written =
                write_each(parts(&pair), None, Choices::default(), &folder, &agreed).unwrap();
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
fn a_link_to_a_missing_file_is_replaced_only_after_asking() {
    let folder = folder("dangling");
    let link = folder.join("Base.step");
    std::os::unix::fs::symlink(folder.join("gone/Base.step"), &link).unwrap();
    let export = |agreed: &[String]| {
        write_each(
            parts(&["Base", "Lid"]),
            None,
            Choices::default(),
            &folder,
            agreed,
        )
        .unwrap()
    };

    let Written::Exists(replace) = export(&[]) else {
        panic!("the link was replaced without the question");
    };
    assert_eq!(replace.existing, ["Base.step"]);
    assert!(link.is_symlink());
    assert_eq!(names_in(&folder), ["Base.step"]);

    assert!(matches!(export(&replace.existing), Written::Files(_)));
    assert!(!link.is_symlink() && link.is_file());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The name of the file an export writes part `at` to before it takes its place.
fn staged(at: usize) -> String {
    format!(".cadara-export-{}-{at}", std::process::id())
}

#[cfg(unix)]
#[test]
fn a_file_that_comes_to_the_folder_during_the_export_stays() {
    let folder = folder("late");
    // Writing the first part waits until this pipe is read, since it holds more than one buffers.
    let pipe = folder.join(staged(0));
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let to = folder.clone();
    let choices = Choices {
        format: Format::Stl,
        ..Choices::default()
    };
    let export = std::thread::spawn(move || {
        let base = occara::step::Product {
            name: "Base".into(),
            content: occara::step::Content::Assembly(
                parts(&["Rod"; 60])
                    .into_iter()
                    .map(|rod| (occara::step::IDENTITY, rod))
                    .collect(),
            ),
        };
        let mut both = parts(&["Lid"]);
        both.insert(0, base);
        write_each(both, None, choices, &to, &[]).unwrap()
    });
    let mut reader = std::fs::File::open(&pipe).unwrap();
    std::fs::write(folder.join("Lid.stl"), "not ours").unwrap();
    let read = std::io::copy(&mut reader, &mut std::io::sink()).unwrap();
    assert!(read > 1 << 17, "{read} bytes never make the export wait");

    assert_eq!(
        export.join().unwrap(),
        Written::Files(vec!["Base.stl".into(), "Lid (2).stl".into()])
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("Lid.stl")).unwrap(),
        "not ours"
    );
    assert_eq!(names_in(&folder), ["Base.stl", "Lid (2).stl", "Lid.stl"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_export_that_fails_while_writing_leaves_the_folder_as_it_was() {
    let folder = folder("full");
    std::fs::create_dir(folder.join(staged(1))).unwrap();
    let error = write_each(
        parts(&["Base", "Lid", "Pin"]),
        None,
        Choices::default(),
        &folder,
        &[],
    )
    .unwrap_err();
    assert!(matches!(error, ExportError::Write(_)), "{error}");
    assert_eq!(names_in(&folder), [staged(1)]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_folder_that_takes_no_file_gets_none_and_the_error_says_how_far_it_got() {
    let missing = std::env::temp_dir().join("cadara-no-such-folder");
    let choices = Choices::default();
    assert!(matches!(
        write_each(parts(&["Base", "Lid"]), None, choices, &missing, &[]),
        Err(ExportError::Write(_))
    ));

    // A folder in the place of the second file, which no file can take.
    let folder = folder("half-way");
    std::fs::create_dir_all(folder.join("Lid.step/inside")).unwrap();
    let agreed = ["Lid.step".to_owned()];
    let error = write_each(
        parts(&["Base", "Lid", "Pin"]),
        None,
        choices,
        &folder,
        &agreed,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("Only 1 of 3 files were written, Lid.step could not be: "),
        "{error}"
    );
    assert_eq!(names_in(&folder), ["Base.step", "Lid.step"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_zip_holds_a_file_per_part_under_its_name() {
    let choices = Choices {
        format: Format::Stl,
        ..Choices::default()
    };
    let bytes = archive(parts(&["F\u{fc}\u{df}e", "Lid"]), None, choices).unwrap();
    let folder = folder("zipped");
    let Ok(Written::Files(files)) = write_each(
        parts(&["F\u{fc}\u{df}e", "Lid"]),
        None,
        choices,
        &folder,
        &[],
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
