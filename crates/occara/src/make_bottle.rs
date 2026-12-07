use crate::geom::{
    CylindricalSurface, Direction, Direction2D, Ellipse2D, Point, Point2D, Transformation,
    TrimmedCurve2D, Vector,
};
use crate::shape::{Compound, Edge, Loft, Shape, Wire};
use std::f64::consts::PI;

#[doc(hidden)]
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "follows the OCCT bottle tutorial step by step"
)]
pub fn make_bottle_rust(width: f64, height: f64, thickness: f64) -> Shape {
    // Define first half of the profile
    let wire = {
        let point1 = Point::new(-width / 2.0, 0.0, 0.0);
        let point2 = Point::new(-width / 2.0, -thickness / 4.0, 0.0);
        let point3 = Point::new(0.0, -thickness / 2.0, 0.0);
        let point4 = Point::new(width / 2.0, -thickness / 4.0, 0.0);
        let point5 = Point::new(width / 2.0, 0.0, 0.0);

        let arc_of_circle = Edge::arc_of_circle(&point2, &point3, &point4)
            .expect("the arc's points are distinct and not on one line");
        let segment1 = Edge::line(&point1, &point2).expect("the segment's ends are distinct");
        let segment2 = Edge::line(&point4, &point5).expect("the segment's ends are distinct");

        Wire::new(&[&segment1, &arc_of_circle, &segment2])
            .expect("profile edges connect end to end")
    };

    // Mirror the profile to get the full profile
    let mirrored_wire = {
        let axis = Point::origin().axis_with(&Direction::x());
        let transformation = Transformation::mirror(&axis);
        transformation
            .apply(&wire)
            .expect("a mirror transforms any wire")
    };

    // Combine the two for the full profile of the bottle
    let bottle_profile =
        Wire::new(&[&wire, &mirrored_wire]).expect("mirrored halves share their endpoints");

    // Extrude the profile to get the body of the bottle
    let body = {
        let face_profile = bottle_profile
            .face()
            .expect("bottle profile is a closed planar wire");
        let extrude_vec = Vector::new(0.0, 0.0, height);

        face_profile
            .extrude(&extrude_vec)
            .expect("a planar face extrudes along its normal")
    };

    // Chamfer all edges of the bottle
    let body = {
        let fillet_radius = thickness / 12.0;
        let mut fillet_builder = body.fillet().expect("the body is a solid");
        for edge in body.edges() {
            fillet_builder
                .add(fillet_radius, &edge)
                .expect("the edge bounds the body");
        }
        fillet_builder
            .build()
            .expect("bottle fillet radius is valid")
    };

    // Create the neck from a cylinder
    let neck_plane = Point::new(0.0, 0.0, height).plane_axis_with(&Direction::z());
    let neck_radius = thickness / 4.0;
    let neck_height = height / 10.0;

    let neck = Shape::cylinder(&neck_plane, neck_radius, neck_height)
        .expect("the neck's sizes are positive");

    // Fuse the body and the neck
    let body = body.fuse(&neck).expect("the neck stands on the body");

    // Hollow out the body, leaving a hole at the top of the neck
    let body = {
        let face_to_remove = body
            .faces()
            .max_by(|a, b| {
                let z_a = a
                    .surface()
                    .as_plane()
                    .map_or(f64::NEG_INFINITY, |plane| plane.location().z());
                let z_b = b
                    .surface()
                    .as_plane()
                    .map_or(f64::NEG_INFINITY, |plane| plane.location().z());
                z_a.partial_cmp(&z_b).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();

        body.shell()
            .faces_to_remove(&[&face_to_remove])
            .offset(-thickness / 50.0)
            .tolerance(1.0e-3)
            .build()
            .expect("bottle shell offset is valid")
    };

    // Add threading to the neck
    let threading = {
        let positive = "the thread's sizes are positive";
        let cylinder1 = CylindricalSurface::new(&neck_plane, neck_radius * 0.99).expect(positive);
        let cylinder2 = CylindricalSurface::new(&neck_plane, neck_radius * 1.05).expect(positive);

        let axis2d = Point2D::new(2.0 * PI, neck_height / 2.0)
            .axis2d_with(&Direction2D::new(2.0 * PI, neck_height / 4.0).expect(positive));

        let major = 2.0 * PI;
        let minor = neck_height / 10.0;

        let ellipse1 = Ellipse2D::new(&axis2d, major, minor).expect(positive);
        let ellipse2 = Ellipse2D::new(&axis2d, major, minor / 4.0).expect(positive);
        let arc1 = ellipse1.curve().trim(0.0, PI).expect(positive);
        let arc2 = ellipse2.curve().trim(0.0, PI).expect(positive);

        let segment =
            TrimmedCurve2D::line(&ellipse1.value(0.0), &ellipse1.value(PI)).expect(positive);

        let on_cylinder = |curve: &TrimmedCurve2D, cylinder: &CylindricalSurface| {
            Edge::new_with_surface(&curve.into(), &cylinder.into())
                .expect("a 2D curve lies on any surface")
        };
        let threading_wire1 = Wire::new(&[
            &on_cylinder(&arc1, &cylinder1),
            &on_cylinder(&segment, &cylinder1),
        ])
        .and_then(Wire::build_curves_3d)
        .expect("threading curves connect on the cylinder");
        let threading_wire2 = Wire::new(&[
            &on_cylinder(&arc2, &cylinder2),
            &on_cylinder(&segment, &cylinder2),
        ])
        .and_then(Wire::build_curves_3d)
        .expect("threading curves connect on the cylinder");

        Loft::new_solid()
            .add_wires(&[&threading_wire1, &threading_wire2])
            .ensure_wire_compatibility(false)
            .build()
            .expect("threading wires are loftable")
    };

    Compound::builder().add(&body).add(&threading).build()
}
