//! STEP files with random changes, read in a child process and built in this one, which a crash of
//! the kernel would end, and files with odd numbers, built in children that may end.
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
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::Duration;

#[test]
#[ignore = "the other test starts it"]
fn child_that_reads() {
    if is_child() {
        model_io::step_reader::serve();
    }
}

/// Numbers no shape can have or the kernel can't work with, and one the reader still takes.
const ODD: [&str; 6] = ["1E400", "-1E308", "1E100", "-1E30", "1.1E11", "9E10"];

/// The files each number of which is tried.
fn numbered() -> impl Iterator<Item = (&'static str, &'static str)> {
    altered::FILES
        .into_iter()
        .chain([("splines", altered::SPLINES)])
}

/// The file at `case` of those with one of [`ODD`] in place of one of their numbers, and what
/// makes it odd.
fn with_an_odd_number(mut case: usize) -> (String, String) {
    for (name, file) in numbered() {
        let numbers = altered::numbers(file);
        if let Some(at) = numbers.get(case / ODD.len()) {
            let odd = ODD[case % ODD.len()];
            let line = file[..at.start].rfind('\n').expect("a line before") + 1;
            let entity = file[line..].lines().next().unwrap_or_default();
            let what = format!("{odd} at {} in {name}: {entity}", at.start - line);
            let mut file = file.to_owned();
            file.replace_range(at.clone(), odd);
            return (what, file);
        }
        case -= numbers.len() * ODD.len();
    }
    panic!("there are fewer")
}

/// Ends this process before it takes the memory of the whole computer.
fn end_above(megabytes: libc::c_long) {
    std::thread::spawn(move || loop {
        // SAFETY: the system fills the struct, and the end needs no teardown.
        unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_SELF, &raw mut usage);
            let unit = if cfg!(target_os = "macos") { 20 } else { 10 };
            if usage.ru_maxrss >> unit > megabytes {
                libc::_exit(9);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    });
}

/// Builds the cases its arguments name one after the other, and says what it is on.
#[test]
#[ignore = "the other tests start it"]
fn child_that_builds() {
    if !is_child() {
        return;
    }
    end_above(1500);
    let cases = std::env::args().skip_while(|arg| arg != reader::AS_CHILD);
    for case in cases.filter_map(|arg| arg.parse().ok()) {
        let (_, file) = with_an_odd_number(case);
        // A crash of this is one of the reader, which the app survives.
        println!("\nreads {case}");
        let _ = occara::step::read(file.as_bytes());
        println!("\nbuilds {case}");
        let _ = built(&file);
        println!("\nbuilt {case}");
    }
}

/// Builds `cases`, starting another child where one ended or stood still. Adds what the build of the
/// model did not survive to `lost`, and says which one takes long, as a skewed shape can. Stop in
/// the app is for that.
fn build(mut cases: &[usize], lost: &Mutex<Vec<String>>) {
    while !cases.is_empty() {
        let mut child = std::process::Command::new(std::env::current_exe().expect("it runs"))
            .args(["--exact", "child_that_builds", reader::AS_CHILD])
            .args(cases.iter().map(ToString::to_string))
            .args(["--ignored", "--nocapture"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("this program starts");
        let out = BufReader::new(child.stdout.take().expect("it is piped"));
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            // The kernel prints bytes that are no text.
            for line in out.split(b'\n').map_while(Result::ok) {
                let _ = tell.send(String::from_utf8_lossy(&line).into_owned());
            }
        });
        let (mut done, mut builds) = (0, false);
        // One that takes all memory ends the child before.
        let slow = loop {
            let patience = Duration::from_secs(if builds { 20 } else { 4 });
            match told.recv_timeout(patience) {
                Ok(line) => match line.split(' ').next() {
                    Some("reads") => builds = false,
                    Some("builds") => builds = true,
                    Some("built") => (done, builds) = (done + 1, false),
                    _ => {}
                },
                Err(error) => break error == RecvTimeoutError::Timeout,
            }
        };
        let _ = child.kill();
        let ended = child.wait();
        if done < cases.len() {
            if builds {
                let what = with_an_odd_number(cases[done]).0;
                if slow {
                    eprintln!("slow: {what}");
                } else {
                    let mut lost = lost.lock().expect("nothing panics with it");
                    lost.push(format!("{what} ({ended:?})"));
                }
            }
            done += 1;
        }
        cases = &cases[done..];
    }
}

/// Tries one in 150 cases, or one in as many as asked for:
///
/// ```bash
/// STEP_NUMBERS=1 cargo nextest run -p model-io --test step_fuzz --no-capture odd_number
/// ```
#[test]
fn no_odd_number_in_a_file_ends_the_app_that_builds_it() {
    let one_in =
        std::env::var("STEP_NUMBERS").map_or(150, |asked| asked.parse().expect("a number"));
    let fields: usize = numbered()
        .map(|(_, file)| altered::numbers(file).len())
        .sum();
    // An odd step comes to each of the odd numbers.
    let cases: Vec<usize> = (0..fields * ODD.len()).step_by(one_in | 1).collect();
    let chunks = Mutex::new(cases.chunks(40));
    let lost = Mutex::new(Vec::new());
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| loop {
                let next = chunks.lock().expect("nothing panics with it").next();
                let Some(cases) = next else { break };
                build(cases, &lost);
            });
        }
    });
    let lost = lost.into_inner().expect("nothing panics with it");
    assert!(
        lost.is_empty(),
        "{} of {}: {lost:#?}",
        lost.len(),
        cases.len()
    );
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
                        [
                            ImportError::Damaged,
                            ImportError::Numbers,
                            ImportError::TooSlow,
                        ]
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
