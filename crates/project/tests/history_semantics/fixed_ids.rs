//! Data created on first use, its root, the branch list and the render setup of a copy: spec
//! sections 5, 9 and 14, examples 36 to 43.

use crate::prototype::entry::DataId;
use crate::prototype::log::State;
use crate::prototype::{send, sync_all, Entry, Key, Op, Payload, Peer, Value, MAIN};
use crate::support::{assert_converged, three_peers, DEPTH, E1, PART};
use wasm_bindgen_test::wasm_bindgen_test;

const PART_B: &str = "Bracket";
const E2: &str = "e2";
const DETAIL: &str = "detail";
const REVIEW: &str = "review";
const OPEN: &str = "open branch";

fn libraries(state: &State) -> Vec<&String> {
    state
        .data
        .iter()
        .filter(|(_, d)| d.purpose.as_deref() == Some("material library"))
        .map(|(id, _)| id)
        .collect()
}

/// A and B with a part each and no library, every peer holding both parts.
fn two_parts() -> (Peer, Peer, Peer) {
    let (mut a, mut b, mut c) = three_peers();
    b.create_part(PART_B, E2);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    (a, b, c)
}

#[wasm_bindgen_test(unsupported = test)]
fn first_use_on_two_peers_gives_one_library_with_both_definitions() {
    let (mut a, mut b, mut c) = two_parts();
    let steel = a.use_material(E1, "Steel", 7850);
    b.use_material(E2, "PLA", 1240);
    send(&b, &mut c);
    send(&a, &mut c);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let state = &s.states[MAIN];
    let lib = c.library();
    assert_eq!(libraries(state), vec![&lib]);
    assert_eq!(state.number(&lib, "Steel.density"), Some(7850));
    assert_eq!(state.number(&lib, "PLA.density"), Some(1240));
    assert_eq!(
        state.value(E1, "material"),
        Some(&Value::Text("Steel".into()))
    );
    assert_eq!(
        state.value(E2, "material"),
        Some(&Value::Text("PLA".into()))
    );
    assert!(c.items(MAIN).is_empty());

    assert_eq!(
        a.log().get(&steel).map(|e| e.scope.clone()),
        Some(Some(E1.into()))
    );
    a.undo(Some(E1));
    // The next Undo in the part's scope takes back A's 5 mm, never the library.
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let state = c.state(MAIN);
    assert_eq!(state.value(E1, "material"), None);
    assert_eq!(
        state.number(&lib, "Steel.density"),
        Some(7850),
        "creation outlives its first use"
    );
    assert_eq!(state.number(&lib, "PLA.density"), Some(1240));
    assert_eq!(
        state.value(E2, "material"),
        Some(&Value::Text("PLA".into()))
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn one_built_in_material_on_two_peers_is_one_definition() {
    let (mut a, mut b, mut c) = two_parts();
    a.use_material(E1, "PLA", 1240);
    b.use_material(E2, "PLA", 1240);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    let lib = c.library();
    let state = c.state(MAIN);
    assert_eq!(libraries(&state).len(), 1);
    assert_eq!(
        state.data[&lib].fields.keys().collect::<Vec<_>>(),
        vec!["PLA.density"]
    );
    assert!(c.items(MAIN).is_empty());

    a.set_num(&lib, "PLA.density", 1250);
    b.set_num(&lib, "PLA.density", 1230);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        c.items(MAIN).len(),
        1,
        "two densities compete like any field"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn creating_data_at_a_fixed_id_keeps_its_contents_and_refuses_another_kind() {
    let (mut a, mut b, mut c) = two_parts();
    a.use_material(E1, "Steel", 7850);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let lib = a.library();
    b.change(
        Some(&lib),
        vec![Op::EnsureData {
            id: lib.clone(),
            module: "materials".into(),
            owner: None,
            purpose: "material library".into(),
        }],
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    // The stored form ties a purpose to its module and kind of owner, so a faulty writer's
    // `EnsureData` of another kind is refused on receipt (`saved-format.md` section 14.11).
    let other = Entry {
        key: Key::new(b.clock(), "B"),
        scope: Some(lib.clone()),
        seen: Some(b.heads()),
        payload: Payload::Changes(vec![Op::EnsureData {
            id: lib.clone(),
            module: "modeling".into(),
            owner: Some(PART.into()),
            purpose: "material library".into(),
        }]),
    };
    for p in [&mut a, &mut c] {
        assert_eq!(p.receive(std::slice::from_ref(&other)).refused, 1);
    }
    let state = c.state(MAIN);
    assert_eq!(state.number(&lib, "Steel.density"), Some(7850));
    assert_eq!(state.data[&lib].module, "materials");
    assert!(state.reports.is_empty(), "{:?}", state.reports);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_of_a_project_keeps_its_library() {
    let (mut a, _, _) = two_parts();
    a.use_material(E1, "Steel", 7850);
    let lib = a.library();
    let mut copy = a.copy_project("D");
    assert_eq!(copy.library(), lib, "the copy derives the same id");
    copy.use_material(E2, "PLA", 1240);
    let state = copy.state(MAIN);
    assert_eq!(libraries(&state), vec![&lib]);
    assert_eq!(state.number(&lib, "PLA.density"), Some(1240));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_using_a_library_first_on_a_branch_forked_before_it_keeps_one_library() {
    let (mut a, mut b, mut c) = two_parts();
    a.fork(DETAIL);
    a.switch(MAIN);
    a.use_material(E1, "Steel", 7850);
    sync_all(&mut [&mut a, &mut b, &mut c]);

    let mut copy = a.copy_project("D");
    copy.switch(DETAIL);
    assert!(
        !copy.state(DETAIL).data.contains_key(&copy.library()),
        "Detail was forked before the library"
    );
    copy.use_material(E2, "PLA", 1240);
    copy.switch(MAIN);
    copy.merge(DETAIL);
    let state = copy.state(MAIN);
    assert_eq!(libraries(&state).len(), 1, "{:?}", libraries(&state));
    let lib = copy.library();
    assert_eq!(state.number(&lib, "Steel.density"), Some(7850));
    assert_eq!(state.number(&lib, "PLA.density"), Some(1240));
}

fn branch_names(peer: &Peer, branch: &str) -> Vec<(String, Value)> {
    peer.state(branch).data[&peer.branch_list()]
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn the_branch_list_shows_every_branch_on_every_branch() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(DETAIL);
    b.fork(REVIEW);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    let want = vec![
        (DETAIL.to_string(), Value::Text(MAIN.into())),
        (REVIEW.to_string(), Value::Text(MAIN.into())),
    ];
    for branch in [MAIN, DETAIL, REVIEW] {
        assert_eq!(
            branch_names(&c, branch),
            want,
            "one list on {branch}, though Detail and Review were made apart"
        );
    }
    assert!(c.items(MAIN).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn the_fork_is_outside_the_undo_of_its_branch() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(DETAIL);
    a.set_num(E1, DEPTH, 8);
    a.undo(Some(E1));
    a.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(
        c.num(DETAIL, E1, DEPTH),
        Some(5),
        "the next project Undo on a new branch does not empty it"
    );
    assert!(c.state(DETAIL).documents.contains_key(PART));
    assert_eq!(branch_names(&c, MAIN).len(), 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_open_branch_is_user_state_of_each_user_on_every_branch() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(DETAIL);
    let list = a.branch_list();
    a.user_state(&list, OPEN, Value::Text(DETAIL.into()));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.user_state(&list, OPEN, Value::Text(MAIN.into()));
    a.set_num(E1, DEPTH, 8);
    a.undo(Some(E1));
    a.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    for branch in [MAIN, DETAIL] {
        assert_eq!(
            c.user_value(branch, "A", &list, OPEN),
            Some(Value::Text(DETAIL.into())),
            "A's open branch reads the same on {branch} and outlives A's Undo"
        );
        assert_eq!(
            c.user_value(branch, "B", &list, OPEN),
            Some(Value::Text(MAIN.into()))
        );
    }
    assert!(c.items(MAIN).is_empty() && c.items(DETAIL).is_empty());
}

fn lists(state: &State) -> Vec<&String> {
    state
        .data
        .iter()
        .filter(|(_, d)| d.module == "branches")
        .map(|(id, _)| id)
        .collect()
}

/// The roots the sessions of `p`'s log recorded.
fn roots(p: &Peer) -> std::collections::BTreeSet<String> {
    p.log()
        .entries()
        .filter_map(|e| match &e.payload {
            Payload::NewSession { root: Some(r), .. } => Some(r.clone()),
            _ => None,
        })
        .collect()
}

/// An old file on three devices, each continued by an old build apart and upgraded apart, using
/// a material and creating a branch, and a guest with nothing: every order of first deliveries
/// before a full exchange ends with one root and one library.
#[wasm_bindgen_test(unsupported = test)]
fn an_old_file_on_three_devices_and_a_guest_share_one_root_in_every_order() {
    let mut base = Peer::new("O");
    base.legacy = true;
    base.create_part(PART, E1);
    base.set_num(E1, DEPTH, 5);
    let mut peers: Vec<Peer> = ["A", "B", "C"]
        .iter()
        .map(|n| base.copy_project(n))
        .collect();
    for (i, (d, depth)) in peers.iter_mut().zip([6, 7, 8]).enumerate() {
        d.set_num(E1, DEPTH, depth);
        assert!(d.upgrade().is_empty(), "an old build wrote it");
        d.use_material(E1, &format!("M{i}"), 1000 + depth);
        d.fork(&format!("branch {i}"));
        d.switch(MAIN);
    }
    peers.push(Peer::join("G", &peers[0]));
    for order in crate::support::permutations(&[0usize, 1, 2, 3]) {
        let mut ps = peers.clone();
        for w in order.windows(2) {
            let from = ps[w[0]].clone();
            send(&from, &mut ps[w[1]]);
        }
        let mut refs: Vec<&mut Peer> = ps.iter_mut().collect();
        sync_all(&mut refs);
        let s = assert_converged(&ps.iter().collect::<Vec<_>>());
        assert_eq!(libraries(&s.states[MAIN]).len(), 1, "order {order:?}");
        assert_eq!(roots(&ps[0]).len(), 1, "order {order:?}");
    }
}

/// Every peer derives one library holding both definitions and one branch list naming both
/// branches, on every branch.
fn assert_one_library_and_one_list(peers: &[&Peer], branches: &[&str]) {
    assert_converged(peers);
    let p = peers[0];
    let lib = p.library();
    for branch in [MAIN].iter().chain(branches) {
        let state = p.state(branch);
        assert_eq!(libraries(&state), vec![&lib], "on {branch}");
        assert_eq!(lists(&state), vec![&p.branch_list()], "on {branch}");
        let names: Vec<&String> = state.data[&p.branch_list()].fields.keys().collect();
        assert_eq!(names, branches.to_vec(), "on {branch}");
    }
    let state = p.state(MAIN);
    assert_eq!(state.number(&lib, "Steel.density"), Some(7850));
    assert_eq!(state.number(&lib, "PLA.density"), Some(1240));
}

#[wasm_bindgen_test(unsupported = test)]
fn copies_of_an_empty_project_share_one_library_and_one_branch_list() {
    // The app saves a new project with an empty log. B is a copy of that file, C joins before
    // the first edit: each starts its own first entry.
    let mut a = Peer::new("A");
    let mut b = a.copy_project("B");
    let mut c = Peer::new("C");
    a.create_part(PART, E1);
    a.use_material(E1, "Steel", 7850);
    a.fork(DETAIL);
    a.switch(MAIN);
    b.create_part(PART_B, E2);
    b.use_material(E2, "PLA", 1240);
    b.fork(REVIEW);
    b.switch(MAIN);
    c.user_state("camera", "zoom", Value::Num(2));
    assert_eq!(a.library(), b.library(), "derived before they meet");
    for p in [&a, &b, &c] {
        let first = p.log().entries().next().expect("a first entry");
        assert!(
            matches!(&first.payload, Payload::NewSession { root: Some(r), .. } if r == "P"),
            "each first entry records the project id"
        );
    }
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_one_library_and_one_list(&[&a, &b, &c], &[DETAIL, REVIEW]);
    assert_eq!(
        a.log()
            .entries()
            .filter(|e| matches!(e.payload, Payload::NewSession { root: Some(_), .. }))
            .count(),
        3,
        "a session records the root only when its history holds none"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn old_copies_of_an_empty_project_continued_apart_share_one_root() {
    let mut a = Peer::new("A");
    a.legacy = true;
    let mut b = a.copy_project("B");
    a.create_part(PART, E1);
    b.create_part(PART_B, E2);
    assert_ne!(
        a.log().entries().next().map(|e| &e.key),
        b.log().entries().next().map(|e| &e.key),
        "two first entries"
    );
    assert!(a.upgrade().is_empty(), "an old build wrote it");
    assert!(b.upgrade().is_empty(), "an old build wrote it");
    a.use_material(E1, "Steel", 7850);
    a.fork(DETAIL);
    a.switch(MAIN);
    b.use_material(E2, "PLA", 1240);
    b.fork(REVIEW);
    b.switch(MAIN);
    let mut c = Peer::new("C");
    send(&b, &mut c);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_one_library_and_one_list(&[&a, &b, &c], &[DETAIL, REVIEW]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_under_a_new_project_id_keeps_the_root_its_log_holds() {
    let (mut a, _, _) = two_parts();
    a.use_material(E1, "Steel", 7850);
    let lib = a.library();
    let mut d = a.as_new_project("D", "Q");
    assert_eq!(
        d.library(),
        lib,
        "the root is the one recorded, not the new id"
    );
    d.fork(DETAIL);
    d.use_material(E2, "PLA", 1240);
    d.switch(MAIN);
    d.merge(DETAIL);
    assert_eq!(libraries(&d.state(MAIN)), vec![&lib]);

    let empty = Peer::in_project("E", "R");
    let mut f = empty.as_new_project("F", "S");
    f.create_part(PART, E1);
    assert_eq!(
        f.root(),
        "S",
        "a copy made before any root was recorded gets its own"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn two_examples_from_one_bundled_log_get_their_own_roots() {
    let mut bundle = Peer::new("bundle");
    bundle.legacy = true;
    bundle.create_part(PART, E1);
    bundle.set_num(E1, DEPTH, 5);
    let mut one = bundle.as_new_project("U", "example of U");
    let mut two = bundle.as_new_project("V", "example of V");
    for p in [&mut one, &mut two] {
        assert!(p.upgrade().is_empty(), "the bundled log is old");
        p.use_material(E1, "Steel", 7850);
    }
    assert_ne!(one.library(), two.library());
    let mut laptop = one.copy_project("U2");
    laptop.use_material(E1, "PLA", 1240);
    assert_eq!(
        laptop.library(),
        one.library(),
        "a copy of one example is that project"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn entries_pass_only_between_peers_of_one_project_id() {
    // D is a copy of A's empty project under the new id Q, as the example is made.
    let a0 = Peer::in_project("A", "P");
    let mut d = a0.as_new_project("D", "Q");
    let mut a = a0;
    a.create_part(PART, E1);
    a.use_material(E1, "Steel", 7850);
    d.create_part(PART_B, E2);
    d.use_material(E2, "PLA", 1240);
    let mut c = Peer::in_project("C", "P");
    let got = send(&d, &mut c);
    assert!(got.other_project, "the connection is refused");
    assert_eq!(c.log().len(), 0, "and passes nothing");
    sync_all(&mut [&mut d, &mut c]);
    assert_eq!(c.log().len(), 0);
    send(&a, &mut c);
    c.use_material(E1, "ABS", 1050);
    let state = c.state(MAIN);
    assert_eq!(libraries(&state), vec![&a.library()]);
    assert_eq!(state.number(&a.library(), "ABS.density"), Some(1050));
    assert_ne!(d.library(), a.library(), "Q is another project");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_takes_the_hosts_project_id_before_writing() {
    let mut host = Peer::in_project("H", "P");
    let mut guest = Peer::join("G", &host);
    guest.user_state("camera", "zoom", Value::Num(2));
    host.create_part(PART, E1);
    host.use_material(E1, "Steel", 7850);
    guest.create_part(PART_B, E2);
    guest.use_material(E2, "PLA", 1240);
    sync_all(&mut [&mut host, &mut guest]);
    assert_converged(&[&host, &guest]);
    assert_eq!(libraries(&host.state(MAIN)), vec![&host.library()]);
    assert_eq!(guest.library(), host.library());
}

/// A guest joining a copy made under a new project id, before receiving anything: it derives
/// its fixed ids from the root its host gave it, so its first material lands in the host's
/// library.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_joining_a_copy_under_a_new_id_uses_the_hosts_library() {
    let (mut a, _, _) = two_parts();
    a.use_material(E1, "Steel", 7850);
    let lib = a.library();
    let mut host = a.as_new_project("H", "Q");
    let mut guest = Peer::join("G", &host);
    assert_eq!(guest.library(), lib, "the root of the host's log, not Q");
    guest.create_part("Plate", "e3");
    guest.use_material("e3", "PLA", 1240);
    let first = guest.log().entries().next().expect("a first entry");
    assert!(
        matches!(&first.payload, Payload::NewSession { root: Some(r), .. } if r == "P"),
        "the guest records the root it was given"
    );
    host.use_material(E2, "ABS", 1050);
    sync_all(&mut [&mut host, &mut guest]);
    let s = assert_converged(&[&host, &guest]);
    let state = &s.states[MAIN];
    assert_eq!(libraries(state), vec![&lib]);
    for (material, density) in [("Steel", 7850), ("PLA", 1240), ("ABS", 1050)] {
        assert_eq!(
            state.number(&lib, &format!("{material}.density")),
            Some(density)
        );
    }
    assert!(host.items(MAIN).is_empty());
    assert_eq!(roots(&host).len(), 1);
}

fn render_setups<'a>(state: &'a State, doc: &str) -> Vec<&'a DataId> {
    state
        .data
        .iter()
        .filter(|(_, d)| {
            d.purpose.as_deref() == Some("render setup") && d.owner.as_deref() == Some(doc)
        })
        .map(|(id, _)| id)
        .collect()
}

const COPY: &str = "Copy";

/// Duplicate gives the copy's render setup the id derived for the copy as its owner, so the
/// next view saved on the copy, on any peer and offline too, lands in that one setup.
#[wasm_bindgen_test(unsupported = test)]
fn a_duplicate_s_render_setup_takes_the_id_derived_for_the_copy() {
    let (mut a, mut b, mut c) = three_peers();
    a.save_view(PART, "front", Value::Num(1));
    a.duplicate(PART, COPY, "/Copy");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let setup = c.render_setup(COPY);
    let state = c.state(MAIN);
    assert_eq!(render_setups(&state, COPY), vec![&setup]);
    assert_eq!(state.number(&setup, "front"), Some(1));
    assert!(state.documents[COPY].data.contains(&setup));
    assert_eq!(render_setups(&state, PART), vec![&c.render_setup(PART)]);

    let before = a.log().len();
    a.save_view(COPY, "top", Value::Num(2));
    assert_eq!(
        a.log().len(),
        before + 1,
        "the setup exists, only the view is written"
    );
    b.save_view(COPY, "side", Value::Num(3));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let state = &s.states[MAIN];
    assert_eq!(render_setups(state, COPY), vec![&setup]);
    for (view, n) in [("front", 1), ("top", 2), ("side", 3)] {
        assert_eq!(state.number(&setup, view), Some(n), "{view}");
    }
    assert!(c.items(MAIN).is_empty());
}

/// A copy duplicated before its source had a render setup gets one on its first saved view,
/// on two peers offline, and both views land in the one setup.
#[wasm_bindgen_test(unsupported = test)]
fn the_first_views_of_a_copy_on_two_peers_offline_make_one_render_setup() {
    let (mut a, mut b, mut c) = three_peers();
    a.duplicate(PART, COPY, "/Copy");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(render_setups(&c.state(MAIN), COPY).is_empty());
    a.save_view(COPY, "top", Value::Num(2));
    b.save_view(COPY, "side", Value::Num(3));
    b.save_view(PART, "front", Value::Num(1));
    send(&b, &mut c);
    send(&a, &mut c);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let state = &s.states[MAIN];
    let setup = c.render_setup(COPY);
    assert_eq!(render_setups(state, COPY), vec![&setup]);
    assert_eq!(state.number(&setup, "top"), Some(2));
    assert_eq!(state.number(&setup, "side"), Some(3));
    assert_eq!(render_setups(state, PART), vec![&c.render_setup(PART)]);

    let primary = c.state(MAIN).documents[COPY].primary.clone();
    assert_eq!(primary, format!("{E1}@{COPY}"));
    for p in [&mut a, &mut b] {
        p.undo(Some(&primary));
        p.undo(Some(&primary));
    }
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let state = c.state(MAIN);
    assert_eq!(
        state.value(&setup, "top"),
        None,
        "the copy's tab undoes its view"
    );
    assert_eq!(state.value(&setup, "side"), None);
    assert_eq!(
        render_setups(&state, COPY),
        vec![&setup],
        "and its next Undo keeps the setup both made"
    );
}

/// A duplicate whose map names data with a fixed id, or leaves out data with a random id, is
/// reported incomplete and copies nothing.
#[wasm_bindgen_test(unsupported = test)]
fn a_duplicate_mapping_fixed_id_data_is_incomplete() {
    let (mut a, mut b, _) = three_peers();
    a.save_view(PART, "front", Value::Num(1));
    let setup = a.render_setup(PART);
    for map in [
        vec![
            (E1.to_string(), format!("{E1}@{COPY}")),
            (setup.clone(), format!("{setup}@{COPY}")),
        ],
        Vec::new(),
    ] {
        let taken = a.heads();
        a.change(
            None,
            vec![Op::Duplicate {
                source: PART.into(),
                branch: MAIN.into(),
                taken,
                doc: COPY.into(),
                path: "/Copy".into(),
                map,
            }],
        );
    }
    sync_all(&mut [&mut a, &mut b]);
    let state = b.state(MAIN);
    assert!(!state.documents.contains_key(COPY));
    assert_eq!(state.reports.len(), 2, "{:?}", state.reports);
    assert_converged(&[&a, &b]);
}

/// A log holding two roots, which entries passing within one project id never give: the lowest
/// recording entry by key decides, in every order of arrival.
#[wasm_bindgen_test(unsupported = test)]
fn a_log_holding_two_roots_derives_from_the_lowest_in_every_order() {
    let mut a = Peer::new("A");
    a.create_part(PART, E1);
    let other = Entry {
        key: Key::new(0, "Z"),
        scope: None,
        seen: Some(Vec::new()),
        payload: Payload::NewSession {
            user: "Z".into(),
            branch: MAIN.into(),
            root: Some("Q".into()),
        },
    };
    let mut first = Peer::in_project("D", "P");
    first.receive(std::slice::from_ref(&other));
    assert_eq!(first.root(), "Q", "the only root it holds");
    first.receive(&a.entries());
    let mut last = Peer::in_project("E", "P");
    last.receive(&a.entries());
    last.receive(std::slice::from_ref(&other));
    a.receive(&[other]);
    for p in [&a, &first, &last] {
        assert_eq!(p.root(), "P", "{}", p.name);
        assert_eq!(p.library(), a.library());
    }
}

/// A start at a lower key recording another root, which the whole log then derives from, does
/// not make a branch list entry refused in one order of arrival and taken in the other: its
/// fixed id is judged under the root of its own history, as the copy's render setup is derived.
/// Both orders accept the same entries and end with the same views.
#[wasm_bindgen_test(unsupported = test)]
fn a_second_root_arriving_first_refuses_nothing_the_other_order_takes() {
    let mut a = Peer::new("A");
    a.create_part(PART, E1);
    a.save_view(PART, "front", Value::Num(1));
    a.fork(DETAIL);
    a.duplicate(PART, COPY, "/Copy");
    let other = Entry {
        key: Key::new(0, "0Z"),
        scope: None,
        seen: Some(Vec::new()),
        payload: Payload::NewSession {
            user: "Z".into(),
            branch: MAIN.into(),
            root: Some("Q".into()),
        },
    };
    let mut first = Peer::in_project("D", "P");
    assert_eq!(first.receive(std::slice::from_ref(&other)).refused, 0);
    assert_eq!(first.receive(&a.entries()).refused, 0);
    let mut last = Peer::in_project("E", "P");
    assert_eq!(last.receive(&a.entries()).refused, 0);
    assert_eq!(last.receive(std::slice::from_ref(&other)).refused, 0);
    let (list, setup) = (a.branch_list(), a.render_setup(COPY));
    for p in [&first, &last] {
        assert!(p.refused().is_empty(), "{}: {:?}", p.name, p.refused());
        let state = p.state(DETAIL);
        assert_eq!(state.data[&list].fields.len(), 1, "{}", p.name);
        assert_eq!(render_setups(&state, COPY), vec![&setup], "{}", p.name);
        assert_eq!(state.number(&setup, "front"), Some(1), "{}", p.name);
    }
    assert_converged(&[&first, &last]);
}
