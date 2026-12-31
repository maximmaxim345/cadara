//! A mesh that loses its thickness must never replace a file.
#![cfg(not(target_arch = "wasm32"))]

use model_io::mesh_export::Refinement;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Compound, Edge, Shape, Wire};
use occara::step::{Content, Product, IDENTITY};
use std::fs;
use workspace_kit::export::{write, Choices, ExportDialog, Format, Output, Progress};

const MESHES: [Format; 3] = [Format::Stl, Format::ThreeMf, Format::Obj];

fn slab(z: f64, shift: f64) -> Product {
    disc(z, shift, 0.01)
}

fn disc(z: f64, shift: f64, height: f64) -> Product {
    let base = Point::new(0., 0., z).plane_axis_with(&Direction::z());
    let solid = Shape::cylinder(&base, 5., height).unwrap();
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
    for format in MESHES {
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

/// A cube of 1 mm with its corner at (`at`, `at`, 0).
fn block(at: f64) -> Shape {
    let corners = [(0., 0.), (1., 0.), (1., 1.), (0., 1.)];
    let corner = |i: usize| Point::new(at + corners[i % 4].0, at + corners[i % 4].1, 0.);
    let edges = [0, 1, 2, 3].map(|i| Edge::line(&corner(i), &corner(i + 1)).unwrap());
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|edge| edge as _).collect();
    let face = Wire::new(&edges).unwrap().face().unwrap();
    face.extrude(&Vector::new(0., 0., 1.)).unwrap()
}

/// Whether `product` exports in every mesh format, with what it says when it doesn't.
fn exports(product: &Product) -> Result<(), String> {
    let dir = std::env::current_dir().unwrap().join(".scratch");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(uuid::Uuid::new_v4().to_string());
    let write = |format| {
        let choices = Choices {
            format,
            ..Choices::default()
        };
        write(product, choices, &path, &Progress::default())
    };
    let written = MESHES.map(write).into_iter().collect::<Result<Vec<_>, _>>();
    let _ = fs::remove_file(path);
    written.map(|_| ()).map_err(|error| error.to_string())
}

#[test]
fn a_foil_a_little_off_and_bodies_that_touch_still_export() {
    // Rounding takes 0.25% of the copper of a circuit board 3 m from the origin.
    exports(&disc(0., 3000., 0.035)).unwrap();
    exports(&disc(0., 0., 1e-3)).unwrap();
    // Four triangles meet at the edge the two blocks share.
    let touching = Compound::builder().add(&block(0.)).add(&block(1.)).build();
    exports(&Product {
        name: "Touching".into(),
        content: Content::Part(touching, None),
    })
    .unwrap();
}

#[test]
fn a_refused_export_names_the_body() {
    let good = Product {
        name: "Frame".into(),
        ..disc(0., 0., 5.)
    };
    let both = Product {
        name: "Machine".into(),
        content: Content::Assembly(vec![(IDENTITY, good), (IDENTITY, slab(900_000., 0.))]),
    };
    let error = exports(&both).unwrap_err();
    assert!(error.starts_with("Shim: "), "{error}");
    assert!(!exports(&slab(900_000., 0.)).unwrap_err().contains("Shim"));
}
