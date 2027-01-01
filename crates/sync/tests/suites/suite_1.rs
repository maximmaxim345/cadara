// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../admission.rs"]
mod admission;
#[path = "../exchange.rs"]
mod exchange;
#[path = "../files.rs"]
mod files;
#[path = "../files_total.rs"]
mod files_total;
#[path = "../hostile.rs"]
mod hostile;
#[path = "../interrupted.rs"]
mod interrupted;
#[path = "../keys.rs"]
mod keys;
#[path = "../limits.rs"]
mod limits;
#[path = "../other_projects.rs"]
mod other_projects;
#[path = "../random.rs"]
mod random;
#[path = "../random_guests.rs"]
mod random_guests;
#[path = "../stuck.rs"]
mod stuck;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../unsaved.rs"]
mod unsaved;
#[path = "../versions.rs"]
mod versions;
