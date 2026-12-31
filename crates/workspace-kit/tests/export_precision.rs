//! A mesh that loses its thickness must never replace a file.
#![cfg(not(target_arch = "wasm32"))]

use model_io::mesh_export::Refinement;
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use occara::step::{Content, Product, IDENTITY};
use std::fs;
use workspace_kit::export::{write, Choices, ExportDialog, Format, Output, Progress};

fn slab(z: f64, shift: f64) -> Product {
    let base = Point::new(0., 0., z).plane_axis_with(&Direction::z());
    let solid = Shape::cylinder(&base, 5., 0.01).unwrap();
    let mut place = IDENTITY;
    place[2][3] = shift;
    Product {
        name: "Shim".into(),
        content: Content::Part(solid, None),
    }
    .placed(&place)
}

#[test]
fn export_checks_the_selected_mesh_before_and_after_placement() {
    let dir = std::env::current_dir().unwrap().join(".scratch");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(uuid::Uuid::new_v4().to_string());
    for format in [Format::Stl, Format::ThreeMf, Format::Obj] {
        for refinement in [Refinement::Medium, Refinement::High, Refinement::Low] {
            let choices = Choices {
                format,
                refinement,
                ..Choices::default()
            };
            write(&slab(0., 0.), choices, &path, &Progress::default()).unwrap();
            let good = fs::read(&path).unwrap();
            for bad in [slab(900_000., 0.), slab(0., 900_000.)] {
                let result = write(&bad, choices, &path, &Progress::default());
                assert!(result.is_err(), "{choices:?} wrote a flat shim");
                assert_eq!(fs::read(&path).unwrap(), good);
            }
        }
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn printing_cannot_restore_thickness_lost_before_moving_to_the_plate() {
    let dir = std::env::current_dir()
        .unwrap()
        .join(".scratch")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Shim.3mf");
    fs::write(&path, "original").unwrap();
    std::env::set_var("CADARA_PROJECTS_DIR", &dir);
    let mut dialog = ExportDialog::<u8>::print(vec![], None, &dir);
    dialog.save(
        Ok(Output::Plate {
            name: "Shim".into(),
            plate: slab(900_000., -900_000.),
            folder: dir.clone(),
            slicer: Some(dir.join("absent")),
        }),
        Some(path.clone()),
        true,
    );
    let mut open = Some(dialog);
    let start = std::time::Instant::now();
    loop {
        if let Some(request) = ExportDialog::land(&mut open) {
            assert!(matches!(request, workspace::Request::FileError(_)));
            break;
        }
        assert!(start.elapsed().as_secs() < 15);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(fs::read(path).unwrap() == b"original");
    fs::remove_dir_all(dir).unwrap();
}
