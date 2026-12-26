//! The colors an imported STEP file gives its bodies, in the Material dialog and in what Export
//! writes (`docs/specs/materials.md` sections 1 and 4).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use materials::{library, library_id};
use model_cache::ModelCache;
use model_io::step_import::{add_assembly, add_document};
use modeling_module::operation::import::{read_ahead, FileFormat};
use occara::step::{ReadWatch, Srgb};
use project::{Attachment, ChangeBuilder, DataId, FolderPath, Project, ProjectView};
use std::path::Path;
use std::sync::Arc;
use storage::files::{archive_project, serialize_project};
use workspace_kit::export::{assembly_product, write, Choices, Format, Progress};

#[path = "../../occara/tests/common/styled.rs"]
mod styled;
use styled::Styled;

const PLATE: Srgb = [0, 160, 80];
const PIN: Srgb = [30, 60, 220];
const SECOND_PIN: Srgb = [200, 30, 30];

/// A plate and a pin placed twice, the second time in a color of its own.
fn bracket() -> Arc<Attachment> {
    let mut file = Styled::new(include_bytes!("../../occara/tests/data/bracket.step").to_vec());
    let solids = file.all("MANIFOLD_SOLID_BREP");
    let usages = file.all("NEXT_ASSEMBLY_USAGE_OCCURRENCE");
    file.color(&solids[0], PLATE);
    file.color(&solids[1], PIN);
    file.color_placed(&usages[2], &solids[1], SECOND_PIN);
    Arc::new(Attachment::new(file.text.into_bytes()))
}

fn view(project: &Project) -> Arc<ProjectView> {
    Arc::new(project.create_view(&modules::registry()).unwrap())
}

/// A project with the file imported as an Assembly or as one Part, and its primary data.
fn imported(as_assembly: bool) -> (Project, DataId) {
    let mut project = Project::new();
    let view_before = view(&project);
    let mut cb = ChangeBuilder::from(&*view_before);
    let (root, file) = (FolderPath::Root, Path::new("bracket.step"));
    let contents = bracket();
    let id = if as_assembly {
        let outline = read_ahead(&contents, &ReadWatch::new()).unwrap().unwrap();
        add_assembly(
            &view_before,
            &mut cb,
            &root,
            file,
            contents,
            &outline,
            modeling_module::expression::LengthUnit::Millimeter,
        )
    } else {
        add_document(
            &view_before,
            &mut cb,
            &root,
            file,
            contents,
            FileFormat::Step,
            modeling_module::expression::LengthUnit::Millimeter,
        )
    };
    project.apply_changes(cb, &modules::registry()).unwrap();
    (project, id.unwrap().1)
}

/// The Part of the whole file, open in the app.
fn part() -> WorkspaceHarness {
    let (project, part) = imported(false);
    let file = serialize_project(&project, &modules::registry()).unwrap();
    let files = project.attachments().map(|(id, bytes)| (id, &bytes[..]));
    WorkspaceHarness::import(&archive_project(&file, files).unwrap(), part)
}

/// What the dialog says of the color of the picked bodies.
fn from_file(part: &WorkspaceHarness) -> Option<String> {
    part.dump().into_iter().find_map(|line| {
        let color = line.strip_prefix("debug dump material color: ")?;
        Some(color.to_owned())
    })
}

fn pick(part: &mut WorkspaceHarness, rows: &[usize]) {
    part.msg("material");
    for row in rows {
        part.msg(&format!("part:{row}"));
    }
}

#[test]
fn use_my_own_makes_a_material_of_the_color_of_the_file() {
    let mut part = part();
    pick(&mut part, &[1]);
    assert_eq!(from_file(&part).unwrap(), "\"From bracket.step\" #1E3CDC");
    part.msg("materialown");
    assert_eq!(from_file(&part), None, "it has a material now");
    part.msg("accept");
    let view = part.view();
    let library = library(view, library_id(part.project())).expect("a library");
    let [own] = library.materials() else {
        panic!("one material: {:?}", library.materials());
    };
    assert_eq!(own.name, "Material 1");
    assert_eq!(materials::srgb8(own.look.base_color), PIN);

    pick(&mut part, &[1]);
    assert_eq!(from_file(&part), None);
    part.msg("material:none");
    assert_eq!(from_file(&part).unwrap(), "\"From bracket.step\" #1E3CDC");
}

#[test]
fn bodies_of_several_colors_show_no_single_one() {
    let mut part = part();
    pick(&mut part, &[0, 1]);
    assert_eq!(from_file(&part).unwrap(), "\"From bracket.step\" several");
}

/// The file `project` exports `assembly` as.
fn export(project: &Project, assembly: DataId, format: Format) -> Vec<u8> {
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let product = assembly_product(&cache, &view(project), assembly).unwrap();
    let name = format!("cadara-file-colors-{}-{format:?}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let choices = Choices {
        format,
        ..Choices::default()
    };
    write(&product, choices, &path, &Progress::default()).unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

#[test]
fn an_exported_assembly_reads_back_in_the_colors_of_its_file() {
    let (project, assembly) = imported(true);
    let step = occara::step::read(&export(&project, assembly, Format::Step)).unwrap();
    let colors: Vec<_> = step.solids.iter().map(|solid| solid.color).collect();
    assert_eq!(colors, [Some(PLATE), Some(PIN), Some(SECOND_PIN)]);
}

#[test]
fn a_three_mf_export_names_the_colors_of_a_file_by_their_codes() {
    let (project, assembly) = imported(true);
    let package = std::io::Cursor::new(export(&project, assembly, Format::ThreeMf));
    let mut package = zip::ZipArchive::new(package).unwrap();
    let model = package.by_name("3D/3dmodel.model").unwrap();
    let model = std::io::read_to_string(model).unwrap();
    for code in ["#00A050", "#1E3CDC", "#C81E1E"] {
        let base = format!(r#"<base name="{code}" displaycolor="{code}"/>"#);
        assert_eq!(model.matches(&base).count(), 1, "{base} in {model}");
    }
}
