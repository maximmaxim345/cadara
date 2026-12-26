use occara::{
    geom::{Direction, PlaneAxis, Point, Transformation, Vector},
    shape::{Edge, Shape, ShapeType, Wire},
};
use wasm_bindgen_test::*;

fn unit_box() -> Shape {
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(1.0, 0.0, 0.0);
    let p3 = Point::new(1.0, 1.0, 0.0);
    let p4 = Point::new(0.0, 1.0, 0.0);
    let wire = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap();
    wire.face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn box_has_expected_subshape_counts() {
    wasm_libc::init();
    let b = unit_box();
    assert_eq!(b.faces().count(), 6);
    assert_eq!(b.edges().count(), 12);
    assert_eq!(b.vertices().count(), 8);
}

#[wasm_bindgen_test(unsupported = test)]
fn face_area_and_centroid_match_unit_box() {
    wasm_libc::init();
    let b = unit_box();
    let total_area: f64 = b.faces().map(|f| f.area().unwrap()).sum();
    assert!((total_area - 6.0).abs() < 1e-9, "total area: {total_area}");
    for face in b.faces() {
        let c = face.centroid().unwrap();
        let coords = [c.x(), c.y(), c.z()];
        // Every box face centroid has one coordinate on the surface (0 or 1)
        // and the other two at the face center (0.5).
        let on_surface = coords
            .iter()
            .filter(|v| v.abs() < 1e-9 || (*v - 1.0).abs() < 1e-9)
            .count();
        let centered = coords.iter().filter(|v| (*v - 0.5).abs() < 1e-9).count();
        assert_eq!((on_surface, centered), (1, 2), "centroid: {coords:?}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn edge_length_and_endpoints_match_unit_box() {
    wasm_libc::init();
    let b = unit_box();
    for edge in b.edges() {
        assert!((edge.length().unwrap() - 1.0).abs() < 1e-9);
        let (first, last) = edge.endpoints().unwrap();
        let dist = ((first.x() - last.x()).powi(2)
            + (first.y() - last.y()).powi(2)
            + (first.z() - last.z()).powi(2))
        .sqrt();
        assert!((dist - 1.0).abs() < 1e-9, "endpoint distance: {dist}");
        let c = edge.centroid().unwrap();
        let mid = [
            f64::midpoint(first.x(), last.x()),
            f64::midpoint(first.y(), last.y()),
            f64::midpoint(first.z(), last.z()),
        ];
        assert!((c.x() - mid[0]).abs() < 1e-9);
        assert!((c.y() - mid[1]).abs() < 1e-9);
        assert!((c.z() - mid[2]).abs() < 1e-9);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_edge_out_of_a_face_runs_the_way_the_face_s_boundary_does() {
    wasm_libc::init();
    let b = unit_box();
    let up = Direction::z();
    let mirror = Transformation::plane_mirror(&Point::new(0.0, 0.0, 0.0).plane_axis_with(&up));
    let mirrored = b.transform_op(&mirror).shape().unwrap();
    for face in b.faces().chain(mirrored.faces()) {
        let wires = Shape::from_face(&face).children();
        let edges = face.edges().chain(wires.iter().flat_map(Shape::edges));
        let ends: Vec<_> = edges
            .map(|edge| {
                let ends = edge.ends().unwrap();
                assert_eq!(Some(ends), face.edge_ends(&edge));
                ends
            })
            .collect();
        assert_eq!(ends.len(), 8);
        // Each corner is the start of one edge and the end of another.
        for (start, _) in &ends[..4] {
            assert_eq!(ends[..4].iter().filter(|(_, end)| end == start).count(), 1);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn mapped_mesh_spans_align_with_iterators() {
    wasm_libc::init();
    let b = unit_box();
    let mesh = b.mesh_mapped(0.01).unwrap();

    let spans = mesh.face_spans();
    let polylines = mesh.edge_polylines();
    assert_eq!(spans.len(), b.faces().count());
    assert_eq!(polylines.len(), b.edges().count());

    // Spans tile `indices` exactly: cumulative starts, counts sum to the total.
    let indices = mesh.indices();
    let mut expected_start = 0;
    for span in &spans {
        assert_eq!(span.start, expected_start);
        assert!(span.count > 0);
        assert_eq!(span.count % 3, 0);
        expected_start += span.count;
    }
    assert_eq!(expected_start, indices.len());
}

#[wasm_bindgen_test(unsupported = test)]
fn mapped_mesh_triangles_lie_on_their_faces() {
    wasm_libc::init();
    let b = unit_box();
    let mesh = b.mesh_mapped(0.01).unwrap();
    let vertices = mesh.vertices();
    let indices = mesh.indices();

    for (span, face) in mesh.face_spans().iter().zip(b.faces()) {
        // A box face is planar with one constant coordinate, read off its centroid.
        let c = face.centroid().unwrap();
        let centroid = [c.x(), c.y(), c.z()];
        let axis = centroid
            .iter()
            .position(|v| v.abs() < 1e-9 || (v - 1.0).abs() < 1e-9)
            .expect("box face centroid has a coordinate on the surface");
        for &vertex_index in &indices[span.start..span.start + span.count] {
            let coords = vertices[vertex_index];
            assert!(
                (coords[axis] - centroid[axis]).abs() < 1e-6,
                "triangle vertex off its face plane: {coords:?}"
            );
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn mapped_mesh_edge_polylines_match_edge_endpoints() {
    wasm_libc::init();
    let b = unit_box();
    let mesh = b.mesh_mapped(0.01).unwrap();

    for (polyline, edge) in mesh.edge_polylines().iter().zip(b.edges()) {
        assert!(polyline.len() >= 2);
        let (first, last) = edge.endpoints().unwrap();
        let ends = [
            [first.x(), first.y(), first.z()],
            [last.x(), last.y(), last.z()],
        ];
        let poly_ends = [polyline.first().unwrap(), polyline.last().unwrap()];
        let dist = |a: &[f64; 3], b: &[f64; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        let straight = dist(&ends[0], poly_ends[0]) < 1e-6 && dist(&ends[1], poly_ends[1]) < 1e-6;
        let flipped = dist(&ends[0], poly_ends[1]) < 1e-6 && dist(&ends[1], poly_ends[0]) < 1e-6;
        assert!(straight || flipped, "polyline endpoints do not match edge");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn disconnected_edges_fail_wire_building() {
    wasm_libc::init();
    let e1 = Edge::line(&Point::new(0.0, 0.0, 0.0), &Point::new(1.0, 0.0, 0.0)).unwrap();
    let e2 = Edge::line(&Point::new(5.0, 5.0, 0.0), &Point::new(6.0, 5.0, 0.0)).unwrap();
    assert!(Wire::new(&[&e1, &e2]).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn open_wire_fails_face_building() {
    wasm_libc::init();
    let e1 = Edge::line(&Point::new(0.0, 0.0, 0.0), &Point::new(1.0, 0.0, 0.0)).unwrap();
    let e2 = Edge::line(&Point::new(1.0, 0.0, 0.0), &Point::new(1.0, 1.0, 0.0)).unwrap();
    let wire = Wire::new(&[&e1, &e2]).unwrap();
    assert!(wire.face().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn is_same_distinguishes_subshapes() {
    wasm_libc::init();
    let b = unit_box();
    let faces: Vec<_> = b.faces().collect();
    let f0 = Shape::from_face(&faces[0]);
    let f0_again = Shape::from_face(&b.faces().next().unwrap());
    let f1 = Shape::from_face(&faces[1]);
    assert!(f0.is_same(&f0_again));
    assert!(!f0.is_same(&f1));
    assert_eq!(f0.shape_type(), ShapeType::Face);
    assert!(f0.as_face().is_some());
    assert!(f0.as_edge().is_none());
}

#[wasm_bindgen_test(unsupported = test)]
fn identity_hash_agrees_with_is_same() {
    wasm_libc::init();
    let solid = unit_box();
    let edges: Vec<Shape> = solid.edges().map(|e| Shape::from_edge(&e)).collect();
    let edges_of_faces: Vec<Shape> = solid
        .faces()
        .flat_map(|f| {
            Shape::from_face(&f)
                .edges()
                .map(|e| Shape::from_edge(&e))
                .collect::<Vec<_>>()
        })
        .collect();
    for edge in &edges_of_faces {
        let same: Vec<&Shape> = edges.iter().filter(|e| e.is_same(edge)).collect();
        assert_eq!(same.len(), 1);
        assert_eq!(same[0].identity_hash(), edge.identity_hash());
    }
    let mut hashes: Vec<u64> = edges.iter().map(Shape::identity_hash).collect();
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(hashes.len(), edges.len());
}

#[wasm_bindgen_test(unsupported = test)]
fn degenerate_faces_report_no_centroid() {
    wasm_libc::init();
    let p = |x, y| Point::new(x, y, 0.0);
    let (a, b, c) = (p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0));
    let flat = Wire::new(&[
        &Edge::line(&a, &b).unwrap(),
        &Edge::line(&b, &c).unwrap(),
        &Edge::line(&c, &a).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude_op(&Vector::new(0.0, 0.0, f64::NAN))
    .shape()
    .unwrap();
    assert!(flat.faces().any(|f| f.centroid().is_none()));
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_and_edges_report_their_geometry() {
    use occara::shape::{CurveType, SurfaceType};
    wasm_libc::init();
    let b = unit_box();
    let top = b
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.z() - 1.0).abs() < 1e-9))
        .unwrap();
    let Some(SurfaceType::Plane { normal }) = top.surface_type() else {
        panic!("the top face is planar");
    };
    assert!((normal[2] - 1.0).abs() < 1e-9, "outward normal: {normal:?}");
    let bottom = b
        .faces()
        .find(|f| f.centroid().is_some_and(|c| c.z().abs() < 1e-9))
        .unwrap();
    let Some(SurfaceType::Plane { normal }) = bottom.surface_type() else {
        panic!("the bottom face is planar");
    };
    assert!((normal[2] + 1.0).abs() < 1e-9, "outward normal: {normal:?}");
    assert!(b
        .edges()
        .all(|e| matches!(e.curve_type(), Some(CurveType::Line { .. }))));
}

#[wasm_bindgen_test(unsupported = test)]
fn revolution_axis_runs_through_the_middle_of_cones_and_cylinders() {
    use occara::geom::Direction;
    use occara::shape::SurfaceType;
    wasm_libc::init();
    let base = Point::new(2.0, 1.0, 0.0).plane_axis_with(&Direction::new(0.0, 0.0, 1.0).unwrap());
    for solid in [
        Shape::cone(&base, 2.0, 1.0, 4.0).unwrap(),
        Shape::cylinder(&base, 1.0, 4.0).unwrap(),
    ] {
        let side = solid
            .faces()
            .find(|f| {
                matches!(
                    f.surface_type(),
                    Some(SurfaceType::Cone { .. } | SurfaceType::Cylinder { .. })
                )
            })
            .unwrap();
        let axis = side.revolution_axis().unwrap();
        let (x, y, z) = axis.location().get_coordinates();
        assert!(
            (x - 2.0).abs() < 1e-9 && (y - 1.0).abs() < 1e-9 && (z - 2.0).abs() < 1e-9,
            "axis: {axis}"
        );
        assert!((axis.direction().get_components().2.abs() - 1.0).abs() < 1e-9);
    }
    assert!(unit_box().faces().all(|f| f.revolution_axis().is_none()));
}

#[wasm_bindgen_test(unsupported = test)]
fn the_seam_of_a_cylinder_lies_where_its_x_axis_points() {
    wasm_libc::init();
    let base = Point::new(1.0, 2.0, 3.0);
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    // Slanted along the axis, which only leaves the part across it.
    let x = Direction::new(3.0, 4.0, 5.0).unwrap();
    let axis = PlaneAxis::with_x(&base, &up, &x).unwrap();
    let cylinder = Shape::cylinder(&axis, 5.0, 2.0).unwrap();
    assert_eq!(cylinder.vertices().count(), 2);
    for vertex in cylinder.vertices() {
        let (x, y, _) = vertex.point().get_coordinates();
        assert!(
            (x - 4.0).abs() < 1e-9 && (y - 6.0).abs() < 1e-9,
            "({x}, {y})"
        );
    }
    assert!(PlaneAxis::with_x(&base, &up, &up).is_err());
    let down = Direction::new(0.0, 0.0, -1.0).unwrap();
    assert!(PlaneAxis::with_x(&base, &up, &down).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn moved_shape_reuses_the_source_triangulation() {
    wasm_libc::init();
    let axis = PlaneAxis::new(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
    );
    let cylinder = Shape::cylinder(&axis, 1.0, 1.0).unwrap();
    let fine = cylinder.mesh_mapped(0.01).unwrap().indices().len();
    let moved = cylinder
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let mesh = moved.mesh_mapped(0.5).unwrap();
    assert_eq!(mesh.indices().len(), fine);
    assert!(mesh.vertices().iter().all(|p| (8.9..=11.1).contains(&p[0])));
}

/// Asserts that every planar face of `solid` has its surface normal, turned by its orientation,
/// along its normal at its centroid, and that the plane axis disagrees on at least one.
fn assert_surface_normals_face_out(solid: &Shape) {
    let components = |d: &Direction| {
        let (x, y, z) = d.get_components();
        [x, y, z]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut turned = 0;
    for face in solid.faces() {
        let Some(plane) = face.surface().as_plane() else {
            continue;
        };
        let sign = if face.is_reversed() { -1.0 } else { 1.0 };
        let normal = components(&face.normal_at(&face.centroid().unwrap()).unwrap());
        let surface = components(&plane.surface_normal());
        assert!(
            (sign * dot(surface, normal) - 1.0).abs() < 1e-9,
            "{surface:?} {normal:?}"
        );
        if sign * dot(components(&plane.axis()), normal) < 0.0 {
            turned += 1;
        }
    }
    assert!(turned > 0, "no face has a left-handed plane");
}

#[wasm_bindgen_test(unsupported = test)]
fn revolved_caps_take_their_normal_from_the_surface() {
    use occara::geom::Axis;
    wasm_libc::init();
    let corners = [
        Point::new(5.0, 0.0, 0.0),
        Point::new(25.0, 0.0, 0.0),
        Point::new(25.0, 0.0, 30.0),
        Point::new(5.0, 0.0, 30.0),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let wire = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)]).unwrap();
    let z = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    let solid = wire
        .face()
        .unwrap()
        .revolve_op(&z, std::f64::consts::TAU)
        .shape()
        .unwrap();
    assert_surface_normals_face_out(&solid);
}

#[wasm_bindgen_test(unsupported = test)]
fn mirrored_faces_take_their_normal_from_the_surface() {
    wasm_libc::init();
    let mirror = Transformation::plane_mirror(&PlaneAxis::new(
        &Point::new(2.0, 0.0, 0.0),
        &Direction::new(1.0, 0.0, 0.0).unwrap(),
    ));
    let solid = unit_box().transform_op(&mirror).shape().unwrap();
    assert_surface_normals_face_out(&solid);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_tip_of_a_cone_has_no_edge_polyline() {
    wasm_libc::init();
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&up);
    let cone = Shape::cone(&base, 2.0, 0.0, 3.0).unwrap();
    let mesh = cone.mesh_mapped(0.01).unwrap();
    let drawn: Vec<_> = mesh
        .edge_polylines()
        .into_iter()
        .filter(|polyline| !polyline.is_empty())
        .collect();
    assert_eq!(drawn.len(), 2, "the rim and the seam");
    for polyline in drawn {
        assert!(
            polyline.iter().any(|point| *point != polyline[0]),
            "an edge of one point draws as a dot: {polyline:?}"
        );
    }
}

#[test]
#[wasm_bindgen_test]
fn an_arc_around_an_axis_extrudes_to_a_cylinder() {
    // Turned by 37 degrees and far away, where three points of so small an arc don't give its axis exactly.
    let [x, y] = [1963.7, -1741.3];
    let at = |along: f64, up: f64| Point::new(along.mul_add(0.8, x), along.mul_add(0.6, y), up);
    let (center, normal) = (at(0.0, 5.0), Direction::new(-0.6, 0.8, 0.0).unwrap());
    let (start, end) = (at(0.03, 5.0), at(0.0, 4.97));
    let arc = Edge::arc_around(&center, &normal, &start, &end).expect("the end is on the circle");
    let quarter = 0.03 * std::f64::consts::FRAC_PI_2;
    assert!((arc.length().unwrap() - quarter).abs() < 1e-9);
    let ring = Wire::new(&[
        &arc,
        &Edge::line(&end, &center).unwrap(),
        &Edge::line(&center, &start).unwrap(),
    ])
    .unwrap();
    let bend = ring.face().unwrap();
    let bend = bend.extrude(&Vector::new(-6.0, 8.0, 0.0)).unwrap();
    let round: Vec<f64> = bend
        .faces()
        .filter_map(|face| face.cylinder_radius())
        .collect();
    assert_eq!(round.len(), 1);
    assert!((round[0] - 0.03).abs() < 1e-9);
    let whole = Edge::arc_around(&center, &normal, &start, &start).expect("it is a circle");
    assert!((whole.length().unwrap() - 4.0 * quarter).abs() < 1e-9);
    let off = at(0.05, 5.0);
    assert!(Edge::arc_around(&center, &normal, &start, &off).is_none());
    assert!(Edge::arc_around(&center, &normal, &center, &end).is_none());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_hollow_counts_until_something_opens_it() {
    wasm_libc::init();
    let cylinder = |from: f64, radius: f64, height: f64| {
        let axis = PlaneAxis::new(&Point::new(0.0, 0.0, from), &Direction::z());
        Shape::cylinder(&axis, radius, height).unwrap()
    };
    let can = cylinder(0.0, 10.0, 20.0);
    assert_eq!(can.hollows(), 0);
    let hollow = can.subtract(&cylinder(2.0, 8.0, 16.0)).unwrap();
    assert_eq!(hollow.hollows(), 1);
    let open = hollow.subtract(&cylinder(10.0, 3.0, 20.0)).unwrap();
    assert_eq!(open.hollows(), 0);
}
