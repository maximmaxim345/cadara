use occara::{
    geom::{Point, Vector},
    shape::{AddableToWire, Edge, Shape, Wire},
};
use wasm_bindgen_test::*;

/// The prism over `corners`, 12 tall.
fn prism(corners: &[(f64, f64)]) -> Shape {
    let points: Vec<Point> = corners
        .iter()
        .map(|(x, y)| Point::new(*x, *y, 0.0))
        .collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 12.0))
        .unwrap()
}

/// A stem of 4 standing on a bar of 20.
fn tee() -> Shape {
    prism(&[
        (-10.0, 0.0),
        (10.0, 0.0),
        (10.0, 5.0),
        (2.0, 5.0),
        (2.0, 20.0),
        (-2.0, 20.0),
        (-2.0, 5.0),
        (-10.0, 5.0),
    ])
}

/// Runs `attempt` on each edge of a tee and returns on how many it wrote into the tee, which `restore` takes back.
fn wrote_and_restored(attempt: impl Fn(&Shape, &Edge)) -> usize {
    let tee = tee();
    let saved = tee.write_binary().unwrap();
    let state = tee.state();
    let edges: Vec<Edge> = tee.edges().collect();
    edges
        .iter()
        .filter(|edge| {
            attempt(&tee, edge);
            let wrote = tee.write_binary().unwrap() != saved;
            state.restore();
            assert!(tee.write_binary().unwrap() == saved);
            wrote
        })
        .count()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_restored_solid_is_as_it_was_before_a_fillet() {
    wasm_libc::init();
    let wrote = wrote_and_restored(|tee, edge| {
        let mut builder = tee.fillet().unwrap();
        builder.add(1.0, edge).unwrap();
        builder.build().unwrap();
    });
    assert!(wrote > 0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_restored_solid_is_as_it_was_before_a_shell() {
    wasm_libc::init();
    let wrote = wrote_and_restored(|tee, edge| {
        let face = tee
            .faces()
            .find(|face| {
                face.edges()
                    .any(|e| Shape::from_edge(&e).is_same(&Shape::from_edge(edge)))
            })
            .expect("a face holds the edge");
        let mut builder = tee.shell();
        builder.faces_to_remove(&[&face]).offset(-0.5);
        builder.build().unwrap();
    });
    assert!(wrote > 0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_restored_solid_is_as_it_was_before_a_cut() {
    wasm_libc::init();
    let wrote = wrote_and_restored(|tee, _| {
        let block = prism(&[(-20.0, 5.0), (20.0, 5.0), (20.0, 7.0), (-20.0, 7.0)]);
        tee.subtract(&block).unwrap();
    });
    assert!(wrote > 0);
}
