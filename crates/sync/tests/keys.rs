//! Sets of entry keys against a plain set.

mod common;

use common::Rng;
use project::{LogKey, SessionId};
use std::collections::BTreeSet;
use sync::Keys;
use uuid::Uuid;

const fn key(session: u128, lamport: u64) -> LogKey {
    LogKey {
        lamport,
        session: SessionId::from_uuid(Uuid::from_u128(session)),
    }
}

#[test]
fn random_sets_hold_what_was_put_in() {
    for seed in 0..200 {
        let mut rng = Rng(seed);
        let mut keys = Keys::default();
        let mut plain = BTreeSet::new();
        for _ in 0..120 {
            let key = key(rng.below(2) as u128, rng.below(40) as u64);
            if rng.chance(70) {
                keys.insert(key);
                plain.insert(key);
            } else {
                keys.remove(&key);
                plain.remove(&key);
            }
            assert_eq!(keys.count(), plain.len() as u64);
        }
        for session in 0..2 {
            for clock in 0..41 {
                let key = key(session, clock);
                assert_eq!(keys.contains(&key), plain.contains(&key));
            }
        }
        // The same set has one form, however it was made.
        assert_eq!(keys, plain.iter().copied().collect());
        let json = serde_json::to_string(&keys).unwrap();
        assert_eq!(serde_json::from_str::<Keys>(&json).unwrap(), keys);
    }
}

#[test]
fn clocks_next_to_each_other_are_one_run() {
    let keys: Keys = [key(1, 4), key(1, 5), key(1, 6), key(1, 9)]
        .into_iter()
        .collect();
    let json = serde_json::to_value(&keys).unwrap();
    let session = Uuid::from_u128(1).to_string();
    assert_eq!(json, serde_json::json!({ session: [[4, 6], [9, 9]] }));
}

#[test]
fn runs_out_of_order_do_not_read() {
    let session = Uuid::from_u128(1);
    for runs in [
        "[[5,4]]",
        "[[1,3],[3,5]]",
        "[[4,5],[1,2]]",
        "[[1]]",
        "[[-1,2]]",
    ] {
        let json = format!("{{\"{session}\":{runs}}}");
        assert!(serde_json::from_str::<Keys>(&json).is_err(), "{runs}");
    }
    // The highest clocks there are.
    let json = format!("{{\"{session}\":[[0,{0}]]}}", u64::MAX);
    let mut keys: Keys = serde_json::from_str(&json).unwrap();
    assert_eq!(keys.count(), u64::MAX);
    keys.insert(key(1, u64::MAX));
    keys.remove(&key(1, u64::MAX));
    assert!(!keys.contains(&key(1, u64::MAX)));
}
