//! STEP files with random changes, read in a child process and built in this one, which a crash of
//! the kernel would end.
// Only unix ends the process without the teardown of the kernel under a build that hangs.
#![cfg(unix)]

#[path = "common/altered.rs"]
#[allow(dead_code)]
mod altered;
#[path = "common/reader.rs"]
#[allow(dead_code)]
mod reader;

use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::{ImportError, WalkError};
use occara::shape::Shape;
use occara::step::{Content, Product};
use reader::{built, is_child, reader};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

#[test]
#[ignore = "the other test starts it"]
fn child_that_reads() {
    if is_child() {
        model_io::step_reader::serve();
    }
}

/// How a file ended.
#[derive(Default, Debug)]
struct Counts {
    built: AtomicU64,
    /// The reader ended or stood still.
    damaged: AtomicU64,
    /// The kernel took the file but the build of it or a later step stood still, which Stop in the
    /// app is for.
    hung: AtomicU64,
}

/// What a user may do next with the bodies of a file, which crashes on some shapes.
fn go_on_with(built: &BuiltModel) {
    for body in &built.bodies {
        let part = Product {
            name: String::new(),
            content: Content::Part(body.shape.clone(), None),
        };
        let _ = occara::step::write(&part);
        for edge in body.shape.edges().take(3) {
            let fillet = body.shape.fillet().and_then(|mut fillet| {
                fillet.add(0.5, &edge)?;
                fillet.build()
            });
            drop(fillet);
        }
        for face in body.shape.faces().take(3) {
            let face = Shape::from_face(&face);
            let _ = body.shape.offset_faces_op(&[face], 0.3).shape();
        }
    }
}

/// Runs 100 files, or those of the seeds asked for:
///
/// ```bash
/// STEP_FUZZ=1000-3000 cargo nextest run -p model-io --test step_fuzz --no-capture
/// ```
#[test]
fn no_altered_file_ends_the_app() {
    // Far less than the app waits, since some files keep the kernel busy for good.
    let patience = Duration::from_secs(5);
    reader("child_that_reads").with_patience(patience).install();
    let seeds = std::env::var("STEP_FUZZ").map_or(0..100, |asked| {
        let (from, to) = asked.split_once('-').expect("two seeds, as in 1000-3000");
        from.parse::<u64>().expect("a seed")..to.parse().expect("a seed")
    });
    let next = AtomicU64::new(seeds.start);
    let counts = Counts::default();
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| loop {
                let seed = next.fetch_add(1, Relaxed);
                if seed >= seeds.end {
                    break;
                }
                // Of the seeds named last one ended the process, when it ends.
                eprintln!("seed {seed}");
                let (tell, told) = mpsc::channel();
                std::thread::spawn(move || {
                    let built = built(&altered::altered(seed));
                    go_on_with(&built);
                    let _ = tell.send(built.errors.iter().any(|error| {
                        [ImportError::Damaged, ImportError::TooSlow]
                            .map(WalkError::from)
                            .contains(&error.error)
                    }));
                });
                // The build waits for its reader first.
                let count = match told.recv_timeout(patience * 4) {
                    Ok(true) => &counts.damaged,
                    Ok(false) => &counts.built,
                    Err(RecvTimeoutError::Timeout) => &counts.hung,
                    Err(RecvTimeoutError::Disconnected) => panic!("building seed {seed} panicked"),
                };
                count.fetch_add(1, Relaxed);
            });
        }
    });
    eprintln!("{counts:?}");
    assert!(
        counts.damaged.load(Relaxed) > 0,
        "no change reaches a crash"
    );
    assert!(counts.built.load(Relaxed) > 0, "no file is read any more");
    if counts.hung.load(Relaxed) > 0 {
        // SAFETY: a build that hangs still runs in the kernel, whose teardown would crash it.
        unsafe { libc::_exit(0) }
    }
}
