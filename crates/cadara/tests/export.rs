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

/// The name of every solid in the STEP `file` with the lowest corner of its bounding box.
fn placed_in_step(file: &[u8]) -> Vec<(String, [f64; 3])> {
    occara::step::read(file)
        .unwrap()
        .solids
        .into_iter()
        .map(|solid| {
            (
                solid.name.unwrap_or_default(),
                solid.shape.bounding_box().unwrap().0,
            )
        })
        .collect()
}

#[test]
fn a_step_export_names_each_instance_where_it_is_placed() {
    let file = export(Format::Step);
    assert_placed(placed_in_step(&file));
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

/// Exports Base, Lid and Pin into `folder`, replacing `agreed`, and runs `meanwhile` once Base
/// takes its place, where a pipe waits for it.
#[cfg(unix)]
fn while_the_first_takes_its_place(
    folder: &std::path::Path,
    agreed: &[&str],
    meanwhile: impl FnOnce(),
) -> Result<Written, ExportError> {
    let pipe = folder.join("Base.step");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let agreed: Vec<String> = agreed.iter().map(|&name| name.into()).collect();
    let to = folder.to_owned();
    let export = std::thread::spawn(move || {
        let mut all = parts(&["Lid", "Pin"]);
        all.insert(0, rods("Base"));
        let progress = Progress::default();
        write_each(all, None, Choices::default(), &to, &agreed, &progress)
    });
    let mut reader = std::fs::File::open(&pipe).unwrap();
    meanwhile();
    let read = std::io::copy(&mut reader, &mut std::io::sink()).unwrap();
    assert!(read > 1 << 17, "{read} bytes never make the export wait");
    export.join().unwrap()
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

/// A product `name` whose file no pipe buffers whole.
#[cfg(unix)]
fn rods(name: &str) -> occara::step::Product {
    let rods = parts(&["Rod"; 60]).into_iter();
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
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let shared = Arc::clone(&progress);
    let export = std::thread::spawn(move || export(&shared));
    let mut reader = std::fs::File::open(&pipe).unwrap();
    assert!(progress.stop());
    std::io::copy(&mut reader, &mut std::io::sink()).unwrap();
    export.join().unwrap().unwrap_err()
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

#[test]
fn an_export_that_fails_while_writing_leaves_the_folder_as_it_was() {
    let folder = folder("full");
    let progress = Progress::default();
    let taken = progress.staged(&folder, 1);
    std::fs::create_dir(&taken).unwrap();
    let error = write_each(
        parts(&["Base", "Lid", "Pin"]),
        None,
        Choices::default(),
        &folder,
        &[],
        &progress,
    )
    .unwrap_err();
    assert!(matches!(error, ExportError::Write(_)), "{error}");
    assert!(taken.is_dir());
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
            assert_placed(placed_in_step(&made));
        } else {
            assert!(made == std::fs::read(&file).unwrap(), "{format:?} differs");
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();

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
