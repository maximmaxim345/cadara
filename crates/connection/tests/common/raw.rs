//! A guest that can do what this app does not.
#![allow(dead_code)]

use connection::{Connection, ConnectionEvent, Ice, Network, ServiceAddress, Socket};
use joining::{Guest, GuestStep, Person, Way};

/// A guest whose program has the connection in its own hands.
pub struct Raw {
    network: Network,
    pub guest: Guest,
    socket: Socket,
    pub connection: Option<Connection>,
    pub hold_confirmation: bool,
    /// Whether the connection to the service ended.
    pub is_cut_off: bool,
}

impl Raw {
    pub fn new(network: &Network, service: &ServiceAddress, way: Way, person: Person) -> Self {
        Self {
            network: network.clone(),
            guest: Guest::new(way, person),
            socket: Socket::new(network, service),
            connection: None,
            hold_confirmation: false,
            is_cut_off: false,
        }
    }

    /// Goes on until there is nothing more to do now, and tells the steps it did.
    pub fn pump(&mut self) -> Vec<GuestStep> {
        let mut done = Vec::new();
        loop {
            let event = self.connection.as_mut().and_then(Connection::event);
            let steps = if let Some(event) = event {
                match event {
                    ConnectionEvent::Described(own) => self.guest.offered(own),
                    ConnectionEvent::Open => self.guest.connected(),
                    ConnectionEvent::Control(message) => self.guest.control(&message),
                    ConnectionEvent::Closed => self.guest.disconnected(),
                }
            } else {
                match self.socket.receive() {
                    Ok(Some(message)) => self.guest.service(message),
                    Ok(None) => return done,
                    Err(_) => {
                        self.is_cut_off = true;
                        return done;
                    }
                }
            };
            for step in steps {
                match &step {
                    GuestStep::Service(message)
                    | GuestStep::Confirm(message)
                    | GuestStep::Identify(message) => self.socket.send(message.clone()),
                    GuestStep::MakeOffer => {
                        let offer = Connection::offer(&self.network, Ice::default());
                        self.connection = Some(offer);
                    }
                    GuestStep::Connect(answer) => {
                        self.connection.as_mut().unwrap().accept(answer.clone());
                    }
                    GuestStep::Control(message) if !self.hold_confirmation => {
                        self.connection.as_ref().unwrap().send_control(message);
                    }
                    _ => {}
                }
                done.push(step);
            }
        }
    }
}
