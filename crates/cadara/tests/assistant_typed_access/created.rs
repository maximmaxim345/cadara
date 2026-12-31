//! A new Hole, Fillet, Chamfer or Shell counts as the step of an assistant in History only when a
//! command could have made it.
use super::{common::Fixture, revert, ModelingModule, ModelingTransaction, Window};
use modeling_module::operation::{
    chamfer::{Chamfer, ChamferTarget},
    extrude::ExtrudeExtent,
    fillet::{Fillet, FilletTarget},
    hole::{Hole, SketchPoints},
    shell::Shell,
    sketch::{Point2D, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::Create;
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;
use project::ProjectSource;
use uuid::Uuid;

/// Whether a batch of an assistant may have made `operation`, named `name`.
fn counts(f: &Fixture, data: project::DataId, name: &str, operation: ModelingOperation) -> bool {
    let request = Uuid::new_v4();
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let mut w = Window::new(f.project().fork_replica(author));
    w.manual(
        &f.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        ModelingTransaction::Create(Create {
            id: Uuid::from_u128(3),
            name: name.into(),
            operation,
            before: None,
            folder: None,
            part_number: None,
            joins_touching: true,
        }),
    );
    revert::committed(&w.project, request)
}

#[test]
fn picked_and_drilled_steps_count_only_as_a_command_makes_them() {
    let mut f = Fixture::new();
    let (_, data) = f.part(2.);
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let around = model.neighbors();
    let edge = model.shape.edges().next().unwrap();
    let edge: TopoRef = around.reference(&Shape::from_edge(&edge)).unwrap();
    let face = model.shape.faces().next().unwrap();
    let face: TopoRef = around.reference(&Shape::from_face(&face)).unwrap();
    let many = |pick: &TopoRef| vec![pick.clone(); 33];

    let hole = |change: &dyn Fn(&mut Hole)| {
        let mut hole = Hole::new(0.2);
        hole.centers = vec![Point2D::new(0.5, 0.5)];
        hole.extent = ExtrudeExtent::ThroughAll;
        change(&mut hole);
        ModelingOperation::Hole(hole)
    };
    let points = |sketch: u128, count: u128| {
        move |hole: &mut Hole| {
            hole.centers.clear();
            hole.points = Some(SketchPoints {
                sketch: Uuid::from_u128(sketch),
                points: (1..=count).map(Uuid::from_u128).collect(),
            });
        }
    };
    let fillet = |radius: f64, target| ModelingOperation::Fillet(Fillet::new(radius, target));
    let chamfer = |distance: f64, edges| {
        ModelingOperation::Chamfer(Chamfer {
            distance,
            target: ChamferTarget::Edges(edges),
            uneven: None,
        })
    };
    let shell = |thickness: f64, faces| ModelingOperation::Shell(Shell { thickness, faces });
    let one = |pick: &TopoRef| vec![pick.clone()];

    for operation in [
        hole(&|_| {}),
        hole(&points(1, 64)),
        hole(&|hole| hole.extent = ExtrudeExtent::UpToDatum(Uuid::from_u128(1))),
        fillet(0.1, FilletTarget::Edges(one(&edge))),
        chamfer(0.1, one(&edge)),
        shell(0.1, one(&face)),
    ] {
        assert!(counts(&f, data, "Step", operation.clone()), "{operation:?}");
        assert!(!counts(&f, data, " ", operation.clone()), "{operation:?}");
        assert!(!counts(&f, data, "a\u{202e}b", operation));
    }
    let own = Uuid::from_u128(3);
    for operation in [
        hole(&|hole| hole.centers = vec![Point2D::new(0.5, 0.5); 65]),
        hole(&|hole| hole.centers = vec![Point2D::new(2e6, 0.)]),
        hole(&|hole| hole.centers.clear()),
        hole(&points(1, 65)),
        hole(&points(3, 1)),
        hole(&|hole| hole.plane = SketchPlane::Datum(own)),
        hole(&|hole| hole.extent = ExtrudeExtent::UpToDatum(own)),
        hole(&|hole| hole.extent = ExtrudeExtent::UpToNext),
        fillet(0.1, FilletTarget::WholeBody),
        fillet(0.1, FilletTarget::Face(Box::new(face.clone()))),
        fillet(0.1, FilletTarget::Edges(Vec::new())),
        fillet(0.1, FilletTarget::Edges(many(&edge))),
        fillet(0., FilletTarget::Edges(one(&edge))),
        chamfer(-1., one(&edge)),
        chamfer(0.1, Vec::new()),
        chamfer(0.1, many(&edge)),
        shell(0., one(&face)),
        shell(0.1, Vec::new()),
        shell(0.1, many(&face)),
    ] {
        assert!(
            !counts(&f, data, "Step", operation.clone()),
            "{operation:?}"
        );
    }
}
