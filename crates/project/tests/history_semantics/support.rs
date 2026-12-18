use crate::prototype::peer::Snapshot;
use crate::prototype::{sync_all, Entry, Key, Peer, MAIN};

pub const PART: &str = "Part";
pub const E1: &str = "e1";
pub const DEPTH: &str = "depth";

/// A, B and C with Extrude 1 at 5 mm on Main and a session each, every entry delivered.
pub fn three_peers() -> (Peer, Peer, Peer) {
    let mut a = Peer::new("A");
    let mut b = Peer::new("B");
    let mut c = Peer::new("C");
    a.create_part(PART, E1);
    a.set_num(E1, DEPTH, 5);
    b.receive(&a.entries());
    c.receive(&a.entries());
    b.open_session();
    c.open_session();
    sync_all(&mut [&mut a, &mut b, &mut c]);
    (a, b, c)
}

pub fn depth(peer: &Peer, branch: &str) -> Option<i64> {
    peer.num(branch, E1, DEPTH)
}

pub fn depth_on_main(peer: &Peer) -> Option<i64> {
    depth(peer, MAIN)
}

/// Equal entries, views and open review items on every peer, and nothing held aside.
pub fn assert_converged(peers: &[&Peer]) -> Snapshot {
    let first = peers[0].snapshot();
    assert_eq!(first.held, 0, "{} holds entries aside", peers[0].name);
    for p in &peers[1..] {
        let s = p.snapshot();
        assert_eq!(s, first, "{} differs from {}", p.name, peers[0].name);
    }
    first
}

/// The entries of `peer` with these keys.
pub fn pick(peer: &Peer, keys: &[Key]) -> Vec<Entry> {
    keys.iter().map(|k| peer.entry(k)).collect()
}

/// Every order of `items`.
pub fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, first.clone());
            out.push(p);
        }
    }
    out
}

/// Every way to cut `entries` into packets without reordering them.
pub fn packetings(entries: &[Entry]) -> Vec<Vec<Vec<Entry>>> {
    let n = entries.len();
    if n == 0 {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for mask in 0..(1u32 << (n - 1)) {
        let mut packets = vec![vec![entries[0].clone()]];
        for (i, e) in entries.iter().enumerate().skip(1) {
            if mask & (1 << (i - 1)) != 0 {
                packets.push(Vec::new());
            }
            packets
                .last_mut()
                .expect("one packet at least")
                .push(e.clone());
        }
        out.push(packets);
    }
    out
}

/// A small deterministic generator, so a failing seed can be run again.
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}
