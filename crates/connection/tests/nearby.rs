//! Two apps that find each other over multicast, within this device.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, network, person, Bell};
use connection::{
    GuestEvent, HostEvent, Hosting, Nearby, NotJoined, Search, ServiceState, Stored, Visiting,
};
use joining::{Host, Refusal, Via, Way};
use std::time::Instant;
use uuid::Uuid;

/// The machines of GitHub may have no multicast.
fn skipped() -> bool {
    let skipped = std::env::var_os("GITHUB_ACTIONS").is_some();
    if skipped {
        eprintln!("Skipped, since it needs multicast.");
    }
    skipped
}

fn says(bell: &Bell, host: &mut Hosting, guest: &mut Visiting) -> GuestEvent {
    let start = Instant::now();
    bell.wait("the guest", || {
        for event in host.pump(1) {
            if let HostEvent::Asks { caller, .. } = event {
                host.admit(caller, Uuid::from_u128(1), name("Workshop"))
                    .unwrap();
            }
        }
        guest.pump(1 + start.elapsed().as_secs()).pop()
    })
}

#[test]
fn a_guest_finds_the_host_without_a_service() {
    if skipped() {
        return;
    }
    let (network, bell) = network();
    let nearby = Nearby::new(&network).unwrap();
    let host = Host::new(name("Robin"), 1);
    let code = host.code().unwrap().clone();
    let mut host = Hosting::new(
        host,
        network.clone(),
        None,
        Box::new(|_| Stored::Now(Ok(()))),
    );
    host.listen_nearby(Via(1), nearby.address().clone(), nearby.name());
    // Discovery can finish before the host has even asked to open its room.
    bell.wait("the nearby service", || match host.pump(1).as_slice() {
        [] => None,
        [HostEvent::Service {
            via: Via(1),
            state: ServiceState::Reached,
        }] => Some(()),
        _ => panic!("unexpected host event before the guest starts"),
    });
    let visit = |way| {
        let search = Some(Search::new(&network));
        Visiting::new(network.clone(), None, search, None, way, person("Alex"))
    };
    let mut guest = visit(Way::Code(code));
    let event = says(&bell, &mut host, &mut guest);
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
    let GuestEvent::Admitted { pass, .. } = says(&bell, &mut host, &mut guest) else {
        panic!("not admitted");
    };
    drop(guest);
    let mut guest = visit(Way::Pass(pass.clone()));
    let robin = name("Robin");
    let event = says(&bell, &mut host, &mut guest);
    assert!(matches!(&event, GuestEvent::Welcome { host, .. } if *host == robin));
    drop(guest);

    // Nobody finds it any more, or only until the announcement is taken back.
    drop(nearby);
    let mut guest = visit(Way::Pass(pass));
    let event = says(&bell, &mut host, &mut guest);
    let away =
        [Refusal::Absent, Refusal::Lost].map(|why| GuestEvent::Ended(NotJoined::Refused(why)));
    assert!(away.contains(&event), "{event:?}");
}

#[test]
fn an_announcement_tells_nothing_but_a_port_and_goes_with_the_session() {
    if skipped() {
        return;
    }
    let (network, _bell) = network();
    let nearby = [0, 1].map(|_| Nearby::new(&network).unwrap());
    let port = |nearby: &Nearby| {
        let address = nearby.address().as_str().trim_end_matches('/').to_owned();
        address.rsplit(':').next().unwrap().parse::<u16>().unwrap()
    };
    let ports = nearby.each_ref().map(port);
    let daemon = mdns_sd::ServiceDaemon::new().unwrap();
    let events = daemon.browse("_cadara._tcp.local.").unwrap();
    let wait = std::time::Duration::from_secs(10);
    // Another test or app may announce one too.
    let mut hosts = std::collections::HashMap::new();
    while hosts.len() < 2 {
        let event = events.recv_timeout(wait).expect("both are announced");
        if let mdns_sd::ServiceEvent::ServiceResolved(host) = event {
            if ports.contains(&host.get_port()) {
                hosts.insert(host.get_port(), host);
            }
        }
    }
    let mut names = nearby.each_ref().map(|nearby| {
        let host = &hosts[&port(nearby)];
        assert!(host.get_properties().is_empty());
        let name = nearby.name();
        assert!(Uuid::try_parse(name).is_ok(), "{name}");
        assert_eq!(host.get_hostname(), format!("{name}.local."));
        host.get_fullname().to_owned()
    });
    assert_ne!(names[0], names[1]);

    // With the end of a session its announcement goes.
    let [first, second] = nearby;
    drop(first);
    drop(second);
    let mut gone = Vec::new();
    while gone.len() < 2 {
        let event = events.recv_timeout(wait).expect("both are taken back");
        if let mdns_sd::ServiceEvent::ServiceRemoved(_, name) = event {
            if names.contains(&name) {
                gone.push(name);
            }
        }
    }
    gone.sort();
    names.sort();
    assert_eq!(gone, names);
    let _ = daemon.shutdown();
}
