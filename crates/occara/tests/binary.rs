use occara::{
    geom::{Point, Vector},
    shape::{Compound, Edge, Shape, Wire},
};
use wasm_bindgen_test::*;

fn unit_box() -> Shape {
    let corners =
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_read_back_keeps_the_subshapes_it_shares() {
    wasm_libc::init();
    let solid = unit_box();
    let face = Shape::from_face(&solid.faces().next().unwrap());
    let both = Compound::builder().add(&solid).add(&face).build();

    let read = Shape::read_binary(&both.write_binary().unwrap()).unwrap();

    let [solid, face] = <[Shape; 2]>::try_from(read.children()).unwrap();
    assert!(solid.faces().any(|f| Shape::from_face(&f).is_same(&face)));
}
