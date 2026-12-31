//! How a guest finds and proves itself to the host of a session, and how it comes back
//! (`docs/specs/joining.md`), without a network, a clock or a UI.
//!
//! - A [`Code`] is what people pass on. Its first half names a room of the signaling service, its
//!   second half never leaves the devices.
//! - [`Host`] and [`Guest`] hold what each side does. The caller hands them what arrived and does
//!   the steps they return: it moves the messages of the service (`signaling`) and of the control
//!   channel, and makes the `WebRTC` connection from the descriptions they pass on.
//! - [`proof`] is all the cryptography.
//!
//! A guest asks once with the code. The host's user admits it, and it gets a [`Pass`], with which it
//! comes back without asking.
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

/// Gives types a `Debug` output with nothing but their name, since they hold secrets or addresses.
macro_rules! hidden {
    ($($name:ident),*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($name))
            }
        }
    )*};
}

mod code;
mod control;
mod guest;
mod host;
pub mod proof;

pub use code::{Code, Ending, NoCode, Pass, Secret};
pub use control::{
    unfit, BadName, Control, Description, Inquiry, Name, Person, Receipt, MAX_CONTROL, MAX_NAME,
    MAX_RECEIPTS,
};
pub use guest::{Guest, GuestStep, Refusal, Way, MOST_HOSTS};
pub use host::{Caller, Host, HostState, HostStep, NotAdmitted, Return, Via, MOST_WRONG};
pub use proof::{HostId, HostKey};
pub use signaling::CODE_SIGNS;

/// Random bytes of the system, for a secret.
fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}

/// A new random name of 128 bits in hex.
fn random_name<T: TryFrom<String>>() -> T {
    hex(&random::<16>())
}

/// The name of these 128 bits.
fn hex<T: TryFrom<String>>(bits: &[u8]) -> T {
    let name = T::try_from(data_encoding::HEXLOWER.encode(bits));
    name.ok().expect("the type is for 128 bits in hex")
}
