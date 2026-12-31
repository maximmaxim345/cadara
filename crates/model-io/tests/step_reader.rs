//! STEP files are read in a child process, so a damaged one fails its import or its step and
//! leaves this process running.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/altered.rs"]
#[allow(dead_code)]
mod altered;
mod common;
#[path = "common/reader.rs"]
#[allow(dead_code)]
mod reader;

use altered::{altered, without, FILES};
use common::prism;
use model_io::step_reader::{confine, serve, Reader};
use modeling_module::operation::import::{answer, read_ahead};
use modeling_module::step_error::{ImportError, WalkError};
use occara::step::{Content, Product, ReadWatch, IDENTITY};
use project::Attachment;
use reader::{built, is_child, reader, AS_CHILD};
use std::f64::consts::TAU;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PLATE: &str = FILES[0].1;

#[test]
#[ignore = "the other tests start it"]
fn child_that_reads() {
    if is_child() {
        serve();
    }
}

/// Reads the file it gets in its own process, as a program without a reader does.
#[test]
#[ignore = "the other tests start it"]
fn child_that_reads_itself() {
    if is_child() {
        let mut from = std::io::stdin().lock();
        let mut head = [0; 9];
        from.read_exact(&mut head).unwrap();
        let length = u64::from_le_bytes(head[1..].try_into().unwrap());
        let mut file = vec![0; usize::try_from(length).unwrap()];
        from.read_exact(&mut file).unwrap();
        let read = answer(&file, false, &ReadWatch::new());
        println!("went on with {:?}", read.map(|tree| tree.len()));
    }
}

#[test]
#[ignore = "the other tests start it"]
fn child_that_hangs() {
    while is_child() {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Takes far more memory than its file asks for.
#[test]
#[ignore = "the other tests start it"]
fn child_that_takes_much() {
    if is_child() {
        std::hint::black_box(vec![1_u8; 400 << 20]);
    }
    while is_child() {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Answers a part of `kind` that says it holds `length` bytes.
fn say(kind: u8, length: u64, bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let head = [b"\0STEP:\xff\x01", &[kind][..], &length.to_le_bytes()].concat();
    // The reader may have ended this process already.
    let _ = out.write_all(&head).and_then(|()| out.write_all(bytes));
    let _ = out.flush();
}

#[test]
#[ignore = "the other tests start it"]
fn child_that_answers_nonsense() {
    if is_child() {
        say(b'r', 0, &[]);
        say(b'x', 3, b"???");
        std::thread::sleep(Duration::from_secs(600));
    }
}

#[test]
#[ignore = "the other tests start it"]
fn child_that_never_stops_answering() {
    if is_child() {
        say(b'r', 0, &[]);
        say(b't', u64::MAX, &[]);
    }
    while is_child() {
        say(b' ', 0, &[0; 1 << 16]);
    }
}

#[test]
#[ignore = "the other tests start it"]
fn child_that_repeats_its_percent() {
    if is_child() {
        say(b'r', 0, &[]);
    }
    while is_child() {
        say(b'p', 1, &[7]);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Ends the way a reader does when it is not confined.
#[test]
#[ignore = "the other tests start it"]
fn child_that_is_confined() {
    if !is_child() {
        return;
    }
    let beside = std::env::temp_dir().join(format!("confined-{}", std::process::id()));
    std::fs::write(&beside, "kept").expect("nothing is confined yet");
    confine();
    let escaped = std::fs::File::open(&beside).is_ok()
        || std::net::UdpSocket::bind("127.0.0.1:0").is_ok()
        || std::process::Command::new("true").status().is_ok()
        || (cfg!(target_os = "macos") && std::fs::remove_file(&beside).is_ok());
    assert!(!escaped);
}

fn read(file: &str) -> Result<Vec<u8>, ImportError> {
    reader("child_that_reads").read(file.as_bytes(), false, &ReadWatch::new())
}

#[test]
fn a_healthy_file_reads_the_same_as_in_this_process() {
    for (name, file) in FILES {
        for as_kernel in [false, true] {
            let away =
                reader("child_that_reads").read(file.as_bytes(), as_kernel, &ReadWatch::new());
            let here = answer(file.as_bytes(), as_kernel, &ReadWatch::new());
            assert!(away.is_ok(), "{name}: {away:?}");
            assert!(away == here, "{name}, as the kernel reads it: {as_kernel}");
        }
    }
}

#[test]
fn a_file_that_crashes_the_kernel_is_damaged() {
    let missing = [
        ("plate", 55, "the VECTOR of a line"),
        ("plate", 56, "the DIRECTION of a vector"),
        ("bracket", 10, "a SHAPE_REPRESENTATION"),
        ("mirrored", 862, "an ORIENTED_EDGE"),
    ];
    for (name, entity, what) in missing {
        let file = FILES.iter().find(|file| file.0 == name).unwrap().1;
        let read = read(&without(file, entity));
        assert_eq!(read, Err(ImportError::Damaged), "{name} without {what}");
    }
}

/// How a child ended that was asked to read `file` as the app asks, and what it said.
fn ended(child: &str, file: &str) -> (String, String) {
    let program = std::env::current_exe().unwrap();
    let mut child = Command::new(program)
        .args(["--exact", child, AS_CHILD, "--ignored", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Open until the child is gone, as one ends once its app closes it.
    let mut stdin = child.stdin.take().unwrap();
    let length = (file.len() as u64).to_le_bytes();
    let input = [&[0][..], &length, file.as_bytes()].concat();
    stdin.write_all(&input).unwrap();
    let output = child.wait_with_output().unwrap();
    drop(stdin);
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    // On Windows as `exit code: 0xc0000005`, the code of an access violation.
    (output.status.to_string(), said)
}

/// On Windows `catch (...)` in C++ takes an access violation too, and the reader answered that the
/// file is not readable, or could have gone on to answer half of it.
#[test]
fn a_crash_of_the_kernel_ends_the_reader_before_it_answers() {
    let (status, said) = ended("child_that_reads", &without(PLATE, 55));
    let answered = ["\0STEP:\u{fffd}\u{1}e", "\0STEP:\u{fffd}\u{1}t"];
    assert!(said.contains("\0STEP:\u{fffd}\u{1}r"), "{status}: {said:?}");
    assert!(
        !answered.iter().any(|part| said.contains(part)),
        "it answered after the crash and ended with {status}: {said:?}"
    );
    let crashed = if cfg!(windows) { "0xc0000005" } else { "139" };
    assert!(status.contains(crashed), "{status}: {said:?}");
}

#[test]
fn a_program_that_reads_a_file_itself_does_not_go_on_after_a_crash() {
    let went_on = "went on with Ok(";
    let (status, said) = ended("child_that_reads_itself", PLATE);
    assert!(said.contains(went_on), "a healthy file, {status}: {said}");
    let (status, said) = ended("child_that_reads_itself", &without(PLATE, 55));
    assert!(!said.contains("went on"), "{status}: {said}");
    let crashed = if cfg!(windows) {
        "0xc0000005"
    } else {
        "signal"
    };
    assert!(status.contains(crashed), "{status}: {said}");
}

/// The kernel reads and draws the first, but a fillet on it crashes. The second has the
/// number only in a curve on the surface of a spline.
#[test]
fn a_file_with_points_that_are_no_numbers_can_not_be_used() {
    reader("child_that_reads").install();
    let numbers = |file: &str| {
        let outline = read_ahead(&Attachment::new(file.into()), &ReadWatch::new()).unwrap();
        assert_eq!(outline.unwrap().for_import(), Err(ImportError::Numbers));
        let built = built(file);
        let errors: Vec<_> = built.errors.iter().map(|error| &error.error).collect();
        assert_eq!(errors, [&WalkError::Import(ImportError::Numbers)]);
        assert!(built.bodies.is_empty());
    };
    numbers(&altered(336));
    let on_surface = "#65 = CARTESIAN_POINT('',(0.,";
    assert!(altered::SPLINES.contains(on_surface));
    let odd = "#65 = CARTESIAN_POINT('',(1E400,";
    let spline = altered::SPLINES.replacen(on_surface, odd, 1);
    numbers(&spline);
}

/// The kernel's own check calls its solid invalid.
#[test]
fn a_file_of_triangles_still_reads() {
    let file = include_str!("../../occara/tests/data/triangles-only.step");
    let away = read(file);
    assert!(away.is_ok(), "{away:?}");
    let here = answer(file.as_bytes(), false, &ReadWatch::new());
    assert!(away == here);
}

#[test]
fn a_file_the_kernel_refuses_says_so_as_before() {
    assert_eq!(read("no STEP file"), Err(ImportError::Unreadable));
}

#[test]
fn a_damaged_file_fails_its_import_and_its_step_with_the_reason() {
    reader("child_that_reads").install();
    let file = without(PLATE, 55);
    let outline = read_ahead(&Attachment::new(file.clone().into()), &ReadWatch::new());
    assert_eq!(outline, Some(Err(ImportError::Damaged)));

    let built = built(&file);
    let errors: Vec<_> = built.errors.iter().map(|error| &error.error).collect();
    assert_eq!(errors, [&WalkError::Import(ImportError::Damaged)]);
    assert!(built.bodies.is_empty());
}

#[test]
fn a_read_counts_its_percent_and_ends_when_stopped() {
    let watch = ReadWatch::new();
    let read = reader("child_that_reads").read(PLATE.as_bytes(), false, &watch);
    assert!(read.is_ok());
    assert!(watch.percent() > 40, "{watch:?}");

    let watch = ReadWatch::new();
    std::thread::scope(|threads| {
        let hangs = threads.spawn(|| {
            let hangs = reader("child_that_hangs");
            hangs.read(PLATE.as_bytes(), false, &watch)
        });
        std::thread::sleep(Duration::from_millis(100));
        watch.stop();
        assert!(hangs.join().unwrap().is_err());
    });
}

#[test]
fn a_reader_that_stands_still_or_does_not_start_is_given_up() {
    let read = |reader: Reader| reader.read(PLATE.as_bytes(), false, &ReadWatch::new());
    let hangs = reader("child_that_hangs").with_patience(Duration::from_millis(300));
    assert_eq!(read(hangs), Err(ImportError::TooSlow));

    assert_eq!(read(reader("no_such_test")), Err(ImportError::NoReader));
    let missing = Reader::new("/no/such/program".into(), Vec::new());
    assert_eq!(read(missing), Err(ImportError::NoReader));
}

/// Logs, as the app does, since that once waited for the child.
#[test]
fn a_child_that_went_wrong_is_ended() {
    struct Logs;
    impl log::Log for Logs {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            eprintln!("{}", record.args());
        }
        fn flush(&self) {}
    }
    let _ = log::set_logger(&Logs);
    log::set_max_level(log::LevelFilter::Info);

    let read = |name| {
        let since = Instant::now();
        let reader = reader(name).with_patience(Duration::from_secs(3));
        let read = reader.read(PLATE.as_bytes(), false, &ReadWatch::new());
        assert!(since.elapsed() < Duration::from_secs(60), "{name}");
        read
    };
    let damaged = Err(ImportError::Damaged);
    assert_eq!(read("child_that_answers_nonsense"), damaged);
    assert_eq!(read("child_that_never_stops_answering"), damaged);
    let slow = Err(ImportError::TooSlow);
    assert_eq!(read("child_that_repeats_its_percent"), slow);
}

#[test]
fn files_that_don_t_fit_the_memory_together_are_read_one_after_another() {
    let patience = Duration::from_secs(1);
    let since = Instant::now();
    std::thread::scope(|threads| {
        for _ in 0..3 {
            threads.spawn(|| {
                let reader = reader("child_that_hangs").with_patience(patience);
                let read = reader.with_memory(1).read(b"", false, &ReadWatch::new());
                assert_eq!(read, Err(ImportError::TooSlow));
            });
        }
    });
    assert!(since.elapsed() >= patience * 3);
}

#[test]
fn a_file_that_took_much_memory_before_is_read_alone() {
    let patience = Duration::from_secs(2);
    let read = |file: &[u8]| {
        let reader = reader("child_that_takes_much").with_patience(patience);
        let read = reader
            .with_memory(2 << 30)
            .read(file, false, &ReadWatch::new());
        assert_eq!(read, Err(ImportError::TooSlow));
    };
    let both = || {
        let since = Instant::now();
        std::thread::scope(|threads| {
            for file in [b"one", b"two"] {
                threads.spawn(|| read(file));
            }
        });
        since.elapsed()
    };
    both();
    assert!(both() >= patience * 2, "both together don't fit any more");
}

/// Each mirrored placement is a copy of the part, so what is read takes far more than the file.
#[test]
fn a_small_file_that_places_a_mirrored_part_many_times_is_read() {
    let corners: Vec<_> = (0..240)
        .map(|i| (f64::from(i) * TAU / 240.0).sin_cos())
        .collect();
    let part = |name: &str, content| Product {
        name: name.into(),
        content,
    };
    let mut product = part("Gear", Content::Part(prism(&corners, 1.0), None));
    for _ in 0..3 {
        product = part("Row", Content::Assembly(vec![(IDENTITY, product)]));
    }
    let written = String::from_utf8(occara::step::write(&product).unwrap()).unwrap();
    // Each row places what it does eight times, and mirrored, which the kernel doesn't write.
    let mirror =
        "CARTESIAN_TRANSFORMATION_OPERATOR_3D('','','',#900001,#900002,#900004,1.,#900003)";
    let mut entities = written.split_inclusive(";\n");
    let mut file = String::new();
    while let Some(entity) = entities.next() {
        if !entity.contains("= CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(") {
            file += entity;
            continue;
        }
        let first: u32 = entity[1..entity.find(' ').unwrap()].parse().unwrap();
        let mut placement = entity.to_owned();
        for _ in 0..4 {
            placement += entities.next().unwrap();
        }
        let at = placement.find("ITEM_DEFINED_TRANSFORMATION(").unwrap();
        let end = at + placement[at..].find(';').unwrap();
        placement.replace_range(at..end, mirror);
        for copy in 0..8 {
            file += &(first..first + 5).fold(placement.clone(), |text, own| {
                let new = own + copy * 100_000;
                let text = text.replace(&format!("#{own} "), &format!("#{new} "));
                let text = text.replace(&format!("#{own},"), &format!("#{new},"));
                text.replace(&format!("#{own})"), &format!("#{new})"))
                    .replace(&format!("#{own}\n"), &format!("#{new}\n"))
            });
        }
    }
    let end = file.rfind("ENDSEC;").unwrap();
    file.insert_str(
        end,
        "#900001 = DIRECTION('',(1.,0.,0.));\n#900002 = DIRECTION('',(0.,1.,0.));\n\
         #900003 = DIRECTION('',(0.,0.,-1.));\n#900004 = CARTESIAN_POINT('',(0.,0.,0.));\n",
    );
    let read = read(&file).unwrap();
    assert!(file.len() < 1 << 20, "{}", file.len());
    // What was too much before.
    let limit = (64 << 20) + 8 * file.len();
    assert!(read.len() > limit, "{} of {limit}", read.len());
}

#[test]
fn a_read_that_waits_for_its_turn_can_be_stopped() {
    let [first, second, third] = std::array::from_fn(|_| ReadWatch::new());
    let read = |name, watch| reader(name).with_memory(1).read(b"", false, watch);
    std::thread::scope(|threads| {
        let hangs = threads.spawn(|| read("child_that_hangs", &first));
        std::thread::sleep(Duration::from_millis(200));
        let waits = threads.spawn(|| read("child_that_reads", &second));
        let after = threads.spawn(|| read("child_that_reads", &third));
        second.stop();
        assert!(waits.join().unwrap().is_err());
        assert!(!hangs.is_finished());
        first.stop();
        assert!(hangs.join().unwrap().is_err());
        // It holds nothing, but it had its turn.
        assert_eq!(after.join().unwrap(), Err(ImportError::Unreadable));
    });
}

#[test]
fn more_files_than_are_read_at_once_all_come() {
    std::thread::scope(|threads| {
        let reads = [(); 12].map(|()| threads.spawn(|| read(PLATE).is_ok()));
        assert_eq!(reads.map(|read| read.join().unwrap()), [true; 12]);
    });
}

#[cfg(unix)]
#[test]
fn the_child_opens_no_file_and_starts_nothing() {
    let args = ["--exact", "child_that_is_confined", AS_CHILD, "--ignored"];
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(args)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
}
