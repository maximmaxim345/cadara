//! The walk cache keeps a clone of the names for every step of a part, so a clone must not copy them.

use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::geom::Point;
use occara::shape::{Edge, Shape};
use std::cell::Cell;
use uuid::Uuid;

/// Counts the bytes each thread allocates.
struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to the system allocator with the arguments it was given.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATED.with(|a| a.set(a.get() + layout.size()));
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn name(index: u32) -> TopoName {
    TopoName {
        step: Uuid::from_u128(1),
        kind: SubshapeKind::Edge,
        tag: NameTag::SplitPiece { index },
        parents: Vec::new(),
    }
}

fn edge(at: u32) -> Shape {
    let x = f64::from(at);
    Shape::from_edge(&Edge::line(&Point::new(x, 0.0, 0.0), &Point::new(x, 1.0, 0.0)).unwrap())
}

#[test]
fn a_clone_copies_no_names_and_changes_on_its_own() {
    let mut names = NameRegistry::default();
    for index in 0..100 {
        names.insert(name(index), edge(index));
    }

    let before = ALLOCATED.with(Cell::get);
    let kept = names.clone();
    let copied = ALLOCATED.with(Cell::get) - before;
    assert!(copied < 100, "a clone allocated {copied} bytes");

    names.insert(name(100), edge(100));
    assert_eq!(names.resolve(&name(100)).len(), 1);
    assert!(kept.resolve(&name(100)).is_empty());
    assert_eq!(kept.resolve(&name(99)).len(), 1);
}
