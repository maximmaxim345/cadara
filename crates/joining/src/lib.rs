//! How a guest finds and proves itself to the host of a session, and how it comes back
//! (`docs/specs/joining.md`), without a network, a clock or a UI.
//!
//! - A [`Code`] is what people pass on. Its first half names a room of the signaling service, its
//!   second half never leaves the devices.
//! - [`proof`] is all the cryptography.
//!
//! A guest comes with the code the first time, and with a [`Pass`] later.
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
pub mod proof;

pub use code::{Code, Ending, NoCode, Pass, Secret};

/// Random bytes of the system, for a secret.
fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}

/// A new random name of 128 bits in hex.
fn random_name<T: TryFrom<String>>() -> T {
    let name = T::try_from(data_encoding::HEXLOWER.encode(&random::<16>()));
    name.ok().expect("the type is for 128 bits in hex")
}
