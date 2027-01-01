//! What reading a large STEP file gave is kept as bytes that a later session loads instead.

use modeling_module::operation::import::{contents, read_ahead, unkept, KEPT_FROM};
use occara::step::{ReadWatch, StepTree, TreeContent};
use project::Attachment;
use std::collections::BTreeSet;

const FILES: [&[u8]; 4] = [
    include_bytes!("../../occara/tests/data/bracket.step"),
    include_bytes!("../../occara/tests/data/frame-shared.step"),
    include_bytes!("../../occara/tests/data/mirrored.step"),
    include_bytes!("../../occara/tests/data/plate.step"),
];

/// `file` with empty lines after its end, up to the size from which a read is kept.
fn large(file: &[u8]) -> Attachment {
    let mut file = file.to_vec();
    file.resize(KEPT_FROM, b'\n');
    Attachment::new(file)
}

/// The bytes kept of what `file` holds.
fn kept_of(file: &[u8]) -> Vec<u8> {
    let file = large(file);
    assert!(contents(&file).is_ok());
    unkept(&file).unwrap().to_bytes().unwrap()
}

/// Everything `tree` says, with the fingerprints of its shapes.
fn described(tree: &StepTree) -> String {
    let products = tree.products.iter().map(|product| {
        let content = match &product.content {
            TreeContent::Part { solids, skipped } => {
                let solids = solids.iter().map(|s| (measured(&s.shape), s.color));
                let solids: Vec<_> = solids.collect();
                format!("{solids:?} {skipped}")
            }
            TreeContent::Assembly(occurrences) => format!("{occurrences:?}"),
        };
        (product.name.clone(), content)
    });
    let products: Vec<_> = products.collect();
    let solids = tree.flat.solids.iter();
    let solids: Vec<_> = solids
        .map(|s| (&s.name, measured(&s.shape), s.color))
        .collect();
    format!(
        "{products:#?} {:?} {solids:#?} {} {:?} {:?} {}",
        tree.roots, tree.flat.skipped, tree.missing_files, tree.misplaced, tree.distorts
    )
}

fn measured(solid: &occara::shape::Shape) -> (usize, usize, String) {
    if solid.faces().next().is_none() {
        return (0, 0, "damaged".into());
    }
    let volume = solid.volume();
    let counts = (solid.faces().count(), solid.edges().count());
    (counts.0, counts.1, format!("{volume:.9}"))
}

#[test]
fn a_kept_read_holds_everything_the_file_does() {
    for file in FILES {
        let read = contents(&large(file));
        let later = large(file);
        later.keep_read(kept_of(file));
        let loaded = contents(&later);
        assert!(unkept(&later).is_none(), "the file itself is not read");
        assert_eq!(
            described(loaded.as_ref().as_ref().unwrap()),
            described(read.as_ref().as_ref().unwrap())
        );
        assert!(later.kept_read().is_none(), "the bytes are dropped");
    }
}

#[test]
fn a_kept_read_holds_which_parts_are_damaged_or_misplaced_and_their_place_among_the_others() {
    let mut damaged = String::from_utf8(FILES[1].to_vec()).unwrap();
    let placement = damaged.find("CARTESIAN_POINT('',(4.").unwrap();
    // On the rim of a round part.
    let rim = damaged
        .find("CARTESIAN_POINT('',(4.,-9.797174393179E-16,10.)")
        .unwrap();
    for from in [placement, rim] {
        let at = from + damaged[from..].find("('',(").unwrap() + "('',(".len();
        let end = at + damaged[at..].find(',').unwrap();
        damaged.replace_range(at..end, &format!("{:>1$}", "2E11", end - at));
    }
    let damaged = damaged.as_bytes();
    let read = contents(&large(damaged));
    let read = read.as_ref().as_ref().unwrap();
    let solids = read.flat.solids.iter();
    let parts: BTreeSet<_> = (solids.filter(|solid| solid.is_damaged()))
        .map(|solid| &solid.name)
        .collect();
    assert_eq!((parts.len(), read.misplaced.len()), (1, 1));
    let later = large(damaged);
    later.keep_read(kept_of(damaged));
    let loaded = contents(&later);
    assert_eq!(
        described(loaded.as_ref().as_ref().unwrap()),
        described(read)
    );
}

#[test]
fn what_was_kept_of_another_file_is_not_taken() {
    let file = large(FILES[0]);
    file.keep_read(kept_of(FILES[3]));
    let read = contents(&large(FILES[0]));
    assert_eq!(
        described(contents(&file).as_ref().as_ref().unwrap()),
        described(read.as_ref().as_ref().unwrap())
    );
    assert!(unkept(&file).is_some(), "the new read replaces it");
}

#[test]
fn a_file_is_read_again_when_what_was_kept_is_damaged_or_of_another_version() {
    let kept = kept_of(FILES[0]);
    let head = kept.iter().position(|byte| *byte == b'\n').unwrap();
    let changed = |at: usize| {
        let mut kept = kept.clone();
        kept[at] ^= 1;
        kept
    };
    let damaged = [
        changed(head - 1),
        changed(head + 1),
        changed(head + 70),
        changed(kept.len() / 2),
        changed(kept.len() - 1),
        kept[..kept.len() / 2].to_vec(),
        kept[..head + 10].to_vec(),
        Vec::new(),
    ];
    for damaged in damaged {
        let file = large(FILES[0]);
        file.keep_read(damaged);
        let outline = read_ahead(&file, &ReadWatch::new()).unwrap();
        assert!(outline.is_ok(), "{outline:?}");
        let again = unkept(&file).expect("the new read replaces the damaged one");
        assert_eq!(again.to_bytes().unwrap().len(), kept.len());
    }
}

#[test]
fn only_what_was_read_here_from_a_large_file_is_kept_and_once() {
    let small = Attachment::new(FILES[0].to_vec());
    assert!(contents(&small).is_ok());
    assert!(unkept(&small).is_none());

    let file = large(FILES[0]);
    assert!(unkept(&file).is_none(), "nothing read it yet");
    let _ = contents(&file);
    assert!(unkept(&file).is_some());
    assert!(unkept(&file).is_none());

    let later = large(FILES[0]);
    later.keep_read(kept_of(FILES[0]));
    let _ = contents(&later);
    assert!(unkept(&later).is_none(), "a session before kept it");

    let unreadable = large(b"no STEP file");
    assert!(contents(&unreadable).is_err());
    assert!(unkept(&unreadable).is_none());
}

#[test]
fn threads_that_need_a_file_at_once_all_get_what_was_kept_of_it() {
    let file = large(FILES[0]);
    file.keep_read(kept_of(FILES[0]));
    std::thread::scope(|threads| {
        let asked = [(); 4].map(|()| threads.spawn(|| contents(&file).is_ok()));
        assert_eq!(asked.map(|thread| thread.join().unwrap()), [true; 4]);
    });
    assert!(unkept(&file).is_none(), "none of them read the file itself");
}
