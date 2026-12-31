//! Two builds share a project only when they read and write the same.

mod common;

use common::messages::{HELLO, REFUSAL};
use common::World;
use project::{ModuleId, ModuleRegistry};
use sync::{Channel, LinkError, VersionMismatch, Versions, PROTOCOL_VERSION, UNSAVED_VERSION};
use wasm_bindgen_test::wasm_bindgen_test;

fn part() -> ModuleId {
    ModuleId::from_module::<modeling_module::ModelingModule>()
}

/// Connects a device with the modules of `theirs` to one of this build, returning what each says.
fn meet(theirs: &ModuleRegistry) -> [Option<VersionMismatch>; 2] {
    let mut world = World::new(2);
    world.devices[1].peer = sync::Peer::new(theirs);
    let before = world.devices[1].keys();
    let reg = modules::registry();
    world.devices[0]
        .part
        .commit(&reg, common::peers::depth(9.0));
    world.devices[0].save(&reg);
    let cable = world.connect(0, 1);
    world.run();
    let refused = world.cables[cable].errors.each_ref().map(|error| {
        error.as_ref().map(|error| match error {
            LinkError::Versions(mismatch) | LinkError::Refused(Some(mismatch)) => *mismatch,
            error => panic!("{error}"),
        })
    });
    if refused[0].is_some() {
        assert_eq!(world.devices[1].keys(), before);
        assert_eq!(
            world.messages(cable),
            3,
            "nothing but the versions and a refusal was sent"
        );
    }
    refused
}

#[wasm_bindgen_test(unsupported = test)]
fn the_older_build_is_told_to_update_and_nothing_is_sent() {
    let mut newer = modules::registry();
    newer.pretend_newer_version(part());
    let [ours, theirs] = meet(&newer);
    assert_eq!(ours, Some(VersionMismatch::OursIsOlder));
    assert_eq!(theirs, Some(VersionMismatch::TheirsIsOlder));
    let ours = ours.unwrap().to_string();
    assert_eq!(ours, "Update Hinagata to join this session.");
    assert_eq!(meet(&modules::registry()), [None, None]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_build_without_a_module_is_the_older_one() {
    let bare = ModuleRegistry::new();
    let refused = meet(&bare);
    assert_eq!(refused[0], Some(VersionMismatch::TheirsIsOlder));
    assert_eq!(refused[1], Some(VersionMismatch::OursIsOlder));
}

#[wasm_bindgen_test(unsupported = test)]
fn each_version_counts() {
    let ours = Versions::of(&modules::registry());
    let with = |change: fn(&mut Versions)| {
        let mut theirs = ours.clone();
        change(&mut theirs);
        ours.agree(&theirs).unwrap_err()
    };
    assert_eq!(with(|v| v.protocol += 1), VersionMismatch::OursIsOlder);
    assert_eq!(with(|v| v.format += 1), VersionMismatch::OursIsOlder);
    assert_eq!(with(|v| v.unsaved += 1), VersionMismatch::OursIsOlder);
    assert_eq!(with(|v| v.format -= 1), VersionMismatch::TheirsIsOlder);
    let both = with(|v| {
        v.format -= 1;
        v.unsaved += 1;
    });
    assert_eq!(both, VersionMismatch::BothDiffer);
}

/// Builds with the first version of the messages read names of faces nested about 54 deep, and lost
/// the connection over a deeper one.
#[wasm_bindgen_test(unsupported = test)]
fn a_build_that_reads_no_deep_names_is_told_to_update() {
    let reg = modules::registry();
    let first = Versions {
        protocol: 1,
        ..Versions::of(&reg)
    };
    let json = serde_json::to_vec(&first).unwrap();
    let (answer, end) = say(&reg, [&[0, 0], &json[..]].concat());
    assert_eq!(
        answer,
        Some([&[0, 1], &br#"{"reason":"older"}"#[..]].concat())
    );
    assert!(
        matches!(
            end,
            Some(LinkError::Versions(VersionMismatch::TheirsIsOlder))
        ),
        "{end:?}"
    );
}

/// The bytes of the first message and of a refusal. Builds of every version read them, so when
/// this fails the change is wrong, not the test. Later builds may add fields and reasons.
#[wasm_bindgen_test(unsupported = test)]
fn the_first_message_and_a_refusal_keep_their_bytes() {
    let format = project::format::FORMAT_VERSION;
    let hello = |fields: &str| {
        let json = format!("{{{fields}}}");
        [&[0, 0], json.as_bytes()].concat()
    };
    let refusal = |json: &str| [&[0, 1], json.as_bytes()].concat();
    assert_eq!([HELLO, REFUSAL], [0, 1]);

    // What this build says first.
    let mut world = World::new(2);
    let mut only = ModuleRegistry::new();
    only.register::<modeling_module::ModelingModule>();
    world.devices[0].peer = sync::Peer::new(&only);
    let cable = world.connect(0, 1);
    world.pump(cable, 0);
    let first = world.cables[cable].wire.borrow_mut().to[1].pop_front();
    let modules = [
        "04d338d9-b7a9-4f5a-b04d-724466f4058f",
        "ceff8557-a244-47a1-9f61-7e6e0cbfe813",
    ];
    let version = |id: &str| {
        let module: ModuleId = serde_json::from_value(id.into()).unwrap();
        format!("\"{id}\":{}", only.version(module).unwrap())
    };
    let modules = modules.map(version).join(",");
    let plain = format!(
        "\"protocol\":{PROTOCOL_VERSION},\"format\":{format},\"modules\":{{{modules}}},\"unsaved\":{UNSAVED_VERSION}"
    );
    assert_eq!(first, Some((Channel::Reliable, hello(&plain))));

    // What it answers to a later and to an older build, and what it reads of their answers.
    let answers = [
        (
            "\"format\":999",
            r#"{"reason":"newer"}"#,
            VersionMismatch::OursIsOlder,
        ),
        (
            "\"format\":1",
            r#"{"reason":"older"}"#,
            VersionMismatch::TheirsIsOlder,
        ),
        (
            "\"format\":999,\"unsaved\":0",
            r#"{"reason":"different"}"#,
            VersionMismatch::BothDiffer,
        ),
    ];
    for (change, answer, mismatch) in answers {
        let theirs = plain.replace(&format!("\"format\":{format}"), change);
        let theirs = if change.contains("unsaved") {
            theirs.replace(&format!(",\"unsaved\":{UNSAVED_VERSION}"), "")
        } else {
            theirs
        };
        let (answered, end) = say(&only, hello(&format!("{theirs},\"new\":[1]")));
        assert_eq!(answered, Some(refusal(answer)));
        assert!(
            matches!(end, Some(LinkError::Versions(m)) if m == mismatch),
            "{end:?}"
        );
    }
    let told = [
        (r#"{"reason":"older"}"#, Some(VersionMismatch::OursIsOlder)),
        (
            r#"{"reason":"newer"}"#,
            Some(VersionMismatch::TheirsIsOlder),
        ),
        (
            r#"{"reason":"different"}"#,
            Some(VersionMismatch::BothDiffer),
        ),
        (r#"{"reason":"later","new":[1]}"#, None),
    ];
    for (json, mismatch) in told {
        let (_, end) = say(&only, refusal(json));
        assert!(
            matches!(&end, Some(LinkError::Refused(m)) if *m == mismatch),
            "{end:?}"
        );
        let text = end.unwrap().to_string();
        let expected = mismatch.map_or_else(
            || "The other peer refused the connection.".to_owned(),
            |m| m.to_string(),
        );
        assert_eq!(text, expected);
    }
}

/// Says `frame` to a new peer of a build with the modules of `reg`, returning what it answers
/// after its own first message and how it ends the connection.
fn say(reg: &ModuleRegistry, frame: Vec<u8>) -> (Option<Vec<u8>>, Option<LinkError>) {
    let mut world = World::new(2);
    world.devices[0].peer = sync::Peer::new(reg);
    let cable = world.connect(0, 1);
    world.cables[cable].wire.borrow_mut().to[0].push_back((Channel::Reliable, frame));
    world.pump(cable, 0);
    let answer = world.cables[cable].wire.borrow_mut().to[1].remove(1);
    let end = world.cables[cable].errors[0].take();
    (answer.map(|(_, frame)| frame), end)
}
