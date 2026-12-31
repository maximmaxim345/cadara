// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../direct.rs"]
mod direct;
#[path = "../encrypted.rs"]
mod encrypted;
#[path = "../foreign.rs"]
mod foreign;
#[path = "../listener.rs"]
mod listener;
#[path = "../nearby.rs"]
mod nearby;
#[path = "../relay.rs"]
mod relay;
#[path = "../rules.rs"]
mod rules;
#[path = "../secrets.rs"]
mod secrets;
#[path = "../sessions.rs"]
mod sessions;
#[path = "../several.rs"]
mod several;
#[path = "../thread.rs"]
mod thread;
#[path = "../thread_safety.rs"]
mod thread_safety;
