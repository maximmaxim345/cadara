// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../background.rs"]
mod background;
#[path = "../caching.rs"]
mod caching;
#[path = "../compile_fail.rs"]
mod compile_fail;
#[path = "../context.rs"]
mod context;
#[path = "../dependencies.rs"]
mod dependencies;
#[path = "../fallible.rs"]
mod fallible;
#[path = "../generics.rs"]
mod generics;
#[path = "../graph_construction.rs"]
mod graph_construction;
#[path = "../graph_manipulation.rs"]
mod graph_manipulation;
#[path = "../macros.rs"]
mod macros;
#[path = "../metadata.rs"]
mod metadata;
#[path = "../thread_safety.rs"]
mod thread_safety;
