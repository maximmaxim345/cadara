//! The colors a STEP file gives its solids. The files are written by the kernel and get their
//! styles here, since its writer only colors whole parts.

use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use occara::step::{read_tree, Content, Product, ReadWatch, Srgb, StepTree, TreeContent, IDENTITY};
use wasm_bindgen_test::wasm_bindgen_test;

#[path = "common/styled.rs"]
mod styled;
use styled::Styled;

const RED: Srgb = [255, 0, 0];
const GREEN: Srgb = [0, 255, 0];
const BLUE: Srgb = [0, 0, 255];

fn styled(product: &Product) -> Styled {
    Styled::new(occara::step::write(product).unwrap())
}

fn read(file: &Styled) -> StepTree {
    read_tree(file.text.as_bytes(), &ReadWatch::new()).unwrap()
}

/// The color of each solid where the file places it.
fn colors(file: &Styled) -> Vec<Option<Srgb>> {
    let solids = &read(file).flat.solids;
    solids.iter().map(|solid| solid.color).collect()
}

/// A cylinder of height 2 whose axis passes `x`.
fn rod(radius: f64, x: f64) -> Shape {
    let base = Point::new(x, 0.0, 0.0).plane_axis_with(&Direction::z());
    Shape::cylinder(&base, radius, 2.0).unwrap()
}

fn cube() -> Shape {
    let corners =
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point::new(x, y, 0.0));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

fn part(shape: Shape) -> Product {
    Product {
        name: "Part".into(),
        content: Content::Part(shape, None),
    }
}

fn assembly(name: &str, components: impl IntoIterator<Item = Product>) -> Product {
    Product {
        name: name.into(),
        content: Content::Assembly(
            components
                .into_iter()
                .map(|component| (IDENTITY, component))
                .collect(),
        ),
    }
}

/// Two solids of one part.
fn pair() -> Shape {
    Compound::builder()
        .add(&rod(1.0, 0.0))
        .add(&rod(1.0, 10.0))
        .build()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_solid_takes_its_own_color_over_the_one_of_its_part() {
    wasm_libc::init();
    let mut file = styled(&part(pair()));
    assert_eq!(colors(&file), [None, None]);
    let solids = file.all("MANIFOLD_SOLID_BREP");
    file.color(&solids[1], RED);
    assert_eq!(colors(&file), [None, Some(RED)]);
    // The kernel reads the color of a whole part only next to that of a solid or face.
    let whole = file.all("SHAPE_REPRESENTATION").remove(0);
    file.color(&whole, BLUE);
    assert_eq!(colors(&file), [Some(BLUE), Some(RED)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_placement_colors_what_it_places_over_all_other_colors() {
    wasm_libc::init();
    let mut file = styled(&assembly("Row", [part(rod(1.0, 0.0)), part(rod(2.0, 0.0))]));
    let solids = file.all("MANIFOLD_SOLID_BREP");
    let usages = file.all("NEXT_ASSEMBLY_USAGE_OCCURRENCE");
    file.color(&solids[0], BLUE);
    file.color(&solids[1], BLUE);
    file.color_placed(&usages[1], &solids[1], RED);
    assert_eq!(colors(&file), [Some(BLUE), Some(RED)]);

    let tree = read(&file);
    let TreeContent::Assembly(placed) = &tree.products[tree.roots[0].product].content else {
        panic!("the file holds an assembly");
    };
    assert_eq!(
        placed.iter().map(|placed| placed.color).collect::<Vec<_>>(),
        [None, Some(RED)]
    );
    let TreeContent::Part { solids, .. } = &tree.products[placed[1].product].content else {
        panic!("the assembly places a part");
    };
    assert_eq!(solids[0].color, Some(BLUE), "the part keeps its own color");
}

/// The color of the placement around an assembly is what other programs show it in.
#[wasm_bindgen_test(unsupported = test)]
fn the_outermost_colored_placement_wins() {
    wasm_libc::init();
    let inner = assembly("Inner", [part(rod(1.0, 0.0)), part(rod(2.0, 0.0))]);
    let mut file = styled(&assembly("Outer", [inner]));
    let solids = file.all("MANIFOLD_SOLID_BREP");
    // Of the outer assembly, which only knows its component as a representation.
    let usages = file.all("NEXT_ASSEMBLY_USAGE_OCCURRENCE");
    let outer = usages
        .iter()
        .find(|usage| {
            let start = file.text.find(&format!("\n{usage} = ")).unwrap();
            let entity = file.text[start..].split(';').next().unwrap();
            let owner = entity.split(',').nth(3).unwrap().trim();
            let root = file.all("PRODUCT_DEFINITION");
            owner == root[0]
        })
        .expect("the outer assembly places the inner one")
        .clone();
    let inside: Vec<_> = usages.iter().filter(|usage| **usage != outer).collect();
    file.color_placed(inside[0], &solids[0], GREEN);
    assert_eq!(colors(&file), [Some(GREEN), None]);
    file.color_placed(&outer, &solids[0], RED);
    assert_eq!(colors(&file), [Some(RED); 2]);
}

#[wasm_bindgen_test(unsupported = test)]
fn colored_faces_color_a_solid_they_are_most_of() {
    wasm_libc::init();
    // Its side is two thirds of its surface.
    let file = styled(&part(rod(1.0, 0.0)));
    let faces = file.all("ADVANCED_FACE");
    assert_eq!(faces.len(), 3);
    let painted = |colors: [Option<Srgb>; 3]| {
        let mut file = file.clone();
        for (face, color) in faces.iter().zip(colors) {
            if let Some(color) = color {
                file.color(face, color);
            }
        }
        file
    };
    let side = (0..3)
        .find(|side| {
            let mut only = [None; 3];
            only[*side] = Some(RED);
            colors(&painted(only)) == [Some(RED)]
        })
        .expect("the side is most of the surface");
    let mut faces_in = [Some(BLUE); 3];
    faces_in[side] = Some(RED);
    assert_eq!(colors(&painted(faces_in)), [Some(RED)]);
    faces_in[side] = None;
    assert_eq!(
        colors(&painted(faces_in)),
        [None],
        "most of it has no color"
    );

    // A color of the solid itself is its color, whatever its faces have.
    let mut whole = painted([Some(BLUE); 3]);
    assert_eq!(colors(&whole), [Some(BLUE)]);
    let solid = whole.all("MANIFOLD_SOLID_BREP").remove(0);
    whole.color(&solid, GREEN);
    assert_eq!(colors(&whole), [Some(GREEN)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_of_equal_area_give_the_color_of_the_first_one() {
    wasm_libc::init();
    let mut file = styled(&part(cube()));
    let faces = file.all("ADVANCED_FACE");
    assert_eq!(faces.len(), 6);
    for (i, face) in faces.iter().enumerate() {
        file.color(face, if i % 2 == 0 { BLUE } else { RED });
    }
    assert_eq!(colors(&file), [Some(BLUE)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_value_halfway_between_two_codes_goes_up() {
    wasm_libc::init();
    let mut file = styled(&part(rod(1.0, 0.0)));
    let solid = file.all("MANIFOLD_SOLID_BREP").remove(0);
    file.color_exactly(&solid, [0.5, 0.1, 1.5 / 255.0]);
    assert_eq!(colors(&file), [Some([128, 26, 2])]);
}
