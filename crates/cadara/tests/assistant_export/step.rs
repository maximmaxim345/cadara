//! A valid model can still produce an invalid STEP solid at a join in a Sweep.
use super::{common, json, Error, Window};
use modeling_module::{
    operation::{
        extrude::ExtrudeMode,
        sketch::{Point2D, Sketch, SketchEntity, SketchPoint},
        sketch_spline::SplinePoint,
        sweep::{RoundProfile, Sweep},
        ModelingOperation as Operation,
    },
    ModelingModule,
};
use occara::step;
use std::sync::Arc;
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn tube(rise: f64) -> (common::Fixture, Uuid) {
    let mut f = common::Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let path = Sketch {
        points: [
            (10, -65.),
            (11, -49.),
            (12, -29.),
            (13, 29.),
            (14, 49.),
            (15, 65.),
        ]
        .map(|(i, x)| {
            (
                id(i),
                SketchPoint {
                    pos: Point2D::new(x, if x > 0. { rise / 2. } else { -rise / 2. }),
                    fixed: true,
                },
            )
        })
        .into(),
        entities: vec![
            (
                id(20),
                SketchEntity::Line {
                    start: id(10),
                    end: id(11),
                },
            ),
            (
                id(21),
                SketchEntity::Spline {
                    through: (11..=14).map(|p| SplinePoint::new(id(p))).collect(),
                    closed: false,
                },
            ),
            (
                id(22),
                SketchEntity::Line {
                    start: id(14),
                    end: id(15),
                },
            ),
        ],
        ..Sketch::default()
    };
    f.step(data, 1, Operation::Sketch(path));
    f.step(
        data,
        2,
        Operation::Sweep(Sweep {
            mode: ExtrudeMode::NewBody,
            chain: false,
            path_sketch: id(1),
            path: vec![id(20), id(21), id(22)],
            round: Some(RoundProfile {
                diameter: 10.,
                wall: Some(1.5),
            }),
            ..Sweep::default()
        }),
    );
    (f, doc.uuid())
}

// A plain cargo test can run the held reader below alongside the
// reference writer. Do not validate reference files through the worker.
fn reference_bytes(part: &step::Product) -> Vec<u8> {
    loop {
        match step::write(part) {
            Err(step::StepWriteError::Reading) => (),
            result => return result.unwrap(),
        }
    }
}

fn all_solid(bytes: &[u8]) -> bool {
    step::read(bytes).is_ok_and(|model| {
        model.skipped == 0
            && model.solids.len() == 1
            && model.solids[0].shape.is_closed_solid()
            && model.solids[0].shape.is_valid()
    })
}

#[test]
fn the_approved_file_must_reopen_as_a_valid_solid() {
    // At 44 mm the kernel can lose validity on the way through STEP.
    // At 30 mm the same sweep makes a bad mesh but a good STEP file.
    // Decide from the actual transfer on this platform.
    for rise in [44., 30.] {
        let (f, doc) = tube(rise);
        let mut w = Window::new();
        w.project = f.project().fork_replica(f.project().user());
        let view = f.view();
        let data = view
            .open_document(project::DocumentId::from_uuid(doc))
            .unwrap()
            .primary();
        let model = design_tools::inspection::complete(&w.cache, &view, data).unwrap();
        let shape = &model.bodies[0].shape;
        assert!(shape.is_valid() && shape.is_closed_solid());
        let part = step::Product {
            name: "Tube".into(),
            content: step::Content::Part(shape.clone(), None),
        };
        let baseline = reference_bytes(&part);
        let channel = w.connect();
        let handle = w.request(channel, doc, "step");
        let file = w.dir.join("tube.step");
        w.auth.approve_export(channel, handle, &file).unwrap();
        let args = json!({"handle":handle});
        let done = w.run(channel, "export_file", args.clone());
        let reply = w.finish(channel, done);
        if all_solid(&baseline) {
            assert_eq!(reply.unwrap()["result"]["state"], "exported");
            assert!(all_solid(&std::fs::read(file).unwrap()));
        } else {
            assert!(matches!(reply, Err(Error::Design(_))));
            assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 0);
        }
        assert!(matches!(
            w.begin(channel, "export_file", args),
            Err(Error::Stale)
        ));
    }
}

// Each helper has its own approval. A readback on one connection
// must not make the other lose its turn to write.
#[test]
fn separate_approvals_can_export_at_the_same_time() {
    use super::{design, Dispatch, ModelCache};
    use std::time::Duration;

    let mut w = Window::new();
    let assembly = w.boxes(40);
    let requests = ["first", "second", "third"].map(|name| {
        let channel = w.connect();
        let handle = w.request(channel, assembly, "step");
        let file = w.dir.join(format!("{name}.step"));
        w.auth.approve_export(channel, handle, &file).unwrap();
        let args = json!({"handle":handle});
        let Dispatch::Run(work) = w.begin(channel, "export_file", args.clone()).unwrap() else {
            panic!("expected worker")
        };
        (channel, file, args, work)
    });
    let workers = requests.map(|(channel, file, args, work)| {
        let worker = work
            .spawn(
                Arc::new(ModelCache::new(modules::kinds())),
                Default::default(),
                design::execute,
            )
            .unwrap();
        (channel, file, args, worker)
    });
    for (channel, file, args, worker) in workers {
        let done = worker.recv_timeout(Duration::from_secs(90)).unwrap();
        assert_eq!(
            w.finish(channel, done).unwrap()["result"]["state"],
            "exported"
        );
        assert!(file.is_file());
        assert!(matches!(
            w.begin(channel, "export_file", args),
            Err(Error::Stale)
        ));
    }
}

#[test]
fn a_file_that_loses_a_face_is_rejected_even_when_the_solid_count_matches() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use step::{Content, Product};
    let axis = Point::new(0., 0., 0.).plane_axis_with(&Direction::z());
    let cylinder = Shape::cylinder(&axis, 2., 4.).unwrap();
    let face = cylinder.children().remove(0).children().remove(0);
    let body = |name: &str, shape| Product {
        name: name.into(),
        content: Content::Part(shape, None),
    };
    let pair = Product {
        name: "Pair".into(),
        content: Content::Bodies {
            placed: None,
            bodies: vec![body("Solid", cylinder), body("Surface", face)],
        },
    };
    let original = step::read(&reference_bytes(&pair)).unwrap();
    assert_eq!(original.solids.len(), 1);
    assert!(original.skipped > 0);
    assert!(matches!(
        super::design::export::checked_step(&pair, || Some(Arc::default())),
        Err(Error::Design(_))
    ));
}

// Hold the kernel's translator exactly as an uncached imported Part
// does during a rebuild. No destination has been touched at this point.
#[test]
fn an_import_can_finish_while_an_approved_export_waits() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use std::sync::{Barrier, Condvar, Mutex, Once};
    use std::time::Duration;

    static READY: Barrier = Barrier::new(2);
    static FIRST: Once = Once::new();
    static RELEASE: Condvar = Condvar::new();
    static WAITING: Mutex<bool> = Mutex::new(true);
    let axis = Point::new(0., 0., 0.).plane_axis_with(&Direction::z());
    let cylinder = step::Product {
        name: "Pin".to_owned(),
        content: step::Content::Part(Shape::cylinder(&axis, 2., 4.).unwrap(), None),
    };
    let reader = std::thread::spawn(|| {
        let watch = step::ReadWatch::reporting(|percent| {
            if percent > 0 {
                FIRST.call_once(|| {
                    READY.wait();
                    let _ = RELEASE.wait_timeout_while(
                        WAITING.lock().unwrap(),
                        Duration::from_secs(10),
                        |held| *held,
                    );
                });
            }
        });
        step::read_tree(
            include_bytes!("../../../occara/tests/data/bracket.step"),
            &watch,
        )
        .unwrap();
    });
    READY.wait();
    let tries = std::cell::Cell::new(0);
    let cancel = super::design::export::checked_step(&cylinder, || {
        tries.set(tries.get() + 1);
        (tries.get() == 1).then(Arc::default)
    });
    let attempted = std::cell::Cell::new(false);
    let result = super::design::export::checked_step(&cylinder, || {
        if attempted.replace(true) {
            *WAITING.lock().unwrap() = false;
            RELEASE.notify_one();
        }
        Some(Arc::default())
    });
    reader.join().unwrap();
    assert!(matches!(cancel, Err(Error::Cancelled)));
    assert_eq!(tries.get(), 2);
    assert!(all_solid(&result.unwrap()));
}

#[test]
fn stop_interrupts_the_readback_itself() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use std::sync::OnceLock;

    // The approval is still live at the start of the read. Withdraw it
    // on the first progress report from inside the kernel.
    static READ: OnceLock<Arc<step::ReadWatch>> = OnceLock::new();
    let watch = READ.get_or_init(|| {
        Arc::new(step::ReadWatch::reporting(|percent| {
            if percent > 0 {
                if let Some(read) = READ.get() {
                    read.stop();
                }
            }
        }))
    });
    let axis = Point::new(0., 0., 0.).plane_axis_with(&Direction::z());
    let cylinder = step::Product {
        name: "Pin".to_owned(),
        content: step::Content::Part(Shape::cylinder(&axis, 2., 4.).unwrap(), None),
    };
    let result = super::design::export::checked_step(&cylinder, || Some(Arc::clone(watch)));
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(watch.stopped());
}
