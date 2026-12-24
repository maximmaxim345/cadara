//! Every baseline model draws about the same lines natively and on the web, and no slice of the
//! work is large.
//!
//! `data/lengths.json` holds per model and direction the length of the visible and the hidden
//! lines in millimeters, as a native run with `CADARA_RECORD=1` wrote it
//! (`CADARA_RECORD=1 cargo nextest run -p view-lines --test platforms`). Such a run fails, so a
//! recording run never passes. Both sides mesh the models themselves, and the kernel's triangles
//! differ from platform to platform, so the lengths are compared with a tolerance.

mod common;

use common::baselines;
use std::collections::BTreeMap;
use view_lines::{view_lines, Direction, Options, Placed, Solid, Work};
use wasm_bindgen_test::wasm_bindgen_test;
use web_time::{Duration, Instant};

type Lengths = BTreeMap<String, [f64; 2]>;

/// The most a view may differ in millimeters. A rim turns hidden at a corner of the triangles, which
/// lies a little elsewhere on another platform.
const WITHIN: f64 = 1.5;

const RECORDED: &str = include_str!("data/lengths.json");

fn lengths(solids: &[Solid], from: Direction) -> [f64; 2] {
    let lines = view_lines(solids, from.frame());
    [false, true].map(|hidden| {
        let of = lines.iter().filter(|line| line.hidden == hidden);
        of.map(|line| line.curve.length(0.001)).sum()
    })
}

fn all() -> Lengths {
    let mut all = Lengths::new();
    for name in baselines::names() {
        for (number, (title, shape)) in baselines::models(name).iter().enumerate() {
            let solids = Solid::read_all(shape).unwrap();
            for from in Direction::ALL {
                let key = format!("{name}/{number} {title}/{from:?}");
                all.insert(key, lengths(&solids, from));
            }
        }
    }
    all
}

#[wasm_bindgen_test(unsupported = test)]
fn every_baseline_draws_the_recorded_lengths() {
    wasm_libc::init();
    let all = all();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/lengths.json");
        let round = |length: f64| (length * 1e3).round() / 1e3;
        let all: Lengths = all
            .into_iter()
            .map(|(at, of)| (at, of.map(round)))
            .collect();
        let text = serde_json::to_string_pretty(&all).unwrap();
        std::fs::write(path, text + "\n").unwrap();
        panic!(
            "recorded {} views, run again without CADARA_RECORD",
            all.len()
        );
    }
    let recorded: Lengths = serde_json::from_str(RECORDED).unwrap();
    assert!(all.keys().eq(recorded.keys()));
    let off: Vec<_> = all
        .iter()
        .zip(recorded.values())
        .flat_map(|((view, here), there)| [0, 1].map(|i| (view, here[i], there[i])))
        .filter(|(_, here, there)| (here - there).abs() > WITHIN)
        .collect();
    assert!(off.is_empty(), "{off:#?}");
}

/// The coil and the desk lamp, which take longest.
fn large() -> impl Iterator<Item = Vec<Solid>> {
    let lamp = baselines::models("example-desk-lamp");
    std::iter::once(common::spring(5.0))
        .chain(lamp.into_iter().map(|(_, lamp)| lamp))
        .map(|shape| Solid::read_all(&shape).unwrap())
}

fn work(solids: &[Solid], from: Direction) -> Work<'_> {
    let placed = solids.iter().map(Placed::from);
    Work::new(placed, from.frame(), Options::default())
}

#[wasm_bindgen_test(unsupported = test)]
fn no_slice_goes_over_more_than_twenty_thousand_places() {
    wasm_libc::init();
    for solids in large() {
        for from in Direction::ALL {
            let mut work = work(&solids, from);
            let mut before = 0;
            while work.advance(|| true).is_none() {
                let looks = work.looks() - before;
                before = work.looks();
                assert!(looks < 20_000, "{from:?}: {looks}");
            }
        }
    }
}

/// The shortest time each slice of the work took over some rounds, so that what else the machine
/// does doesn't count.
fn slices(solids: &[Solid], from: Direction) -> Vec<Duration> {
    let mut shortest: Vec<Duration> = Vec::new();
    for _ in 0..5 {
        let mut work = work(solids, from);
        for slice in 0.. {
            let start = Instant::now();
            let done = work.advance(|| true).is_some();
            let took = start.elapsed();
            match shortest.get_mut(slice) {
                Some(shortest) => *shortest = took.min(*shortest),
                None => shortest.push(took),
            }
            if done {
                break;
            }
        }
    }
    shortest
}

#[wasm_bindgen_test(unsupported = test)]
#[ignore = "goes by the clock, so only an idle machine passes it for sure"]
fn no_slice_takes_longer_than_five_milliseconds() {
    wasm_libc::init();
    for solids in large() {
        for from in Direction::ALL {
            let longest = slices(&solids, from).into_iter().max().unwrap();
            assert!(longest < Duration::from_millis(5), "{from:?}: {longest:?}");
        }
    }
}
