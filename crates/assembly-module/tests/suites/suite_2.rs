// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../hung.rs"]
mod hung;
#[path = "../interference.rs"]
mod interference;
#[path = "../joint_tool.rs"]
mod joint_tool;
#[path = "../joints.rs"]
mod joints;
#[path = "../linkages.rs"]
mod linkages;
#[path = "../loops.rs"]
mod loops;
#[path = "../mechanism.rs"]
mod mechanism;
#[path = "../mechanism_balls.rs"]
mod mechanism_balls;
#[path = "../mechanism_ties.rs"]
mod mechanism_ties;
#[path = "../motion_link_tool.rs"]
mod motion_link_tool;
#[path = "../motion_links.rs"]
mod motion_links;
