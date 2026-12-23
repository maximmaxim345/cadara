//! Numbers with an expression that a joint can't take, as the other joints of its loop hold it.

use crate::build::BuiltAssembly;
use crate::linkage::Bodies;
use crate::number::Number;
use uuid::Uuid;

/// The largest difference, in degrees and millimeters, at which a joint follows its expression.
const FOLLOWED: f64 = 1e-6;

/// The number of a joint that does not stand where its expression puts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldNumber {
    pub joint: Uuid,
    pub number: Number,
    /// Where it stands instead.
    pub at: f64,
}

impl BuiltAssembly {
    /// The numbers with an expression the other joints keep from their value, in joint order.
    /// Those of a joint that closes a loop follow the others anyway, so they never count, nor do
    /// those of a joint inside a flexible instance.
    pub fn held_numbers(&self) -> &[HeldNumber] {
        self.held.get_or_init(|| self.find_held())
    }

    fn find_held(&self) -> Vec<HeldNumber> {
        let own = |joint: Uuid| self.joint_path(joint).0.is_empty();
        let bound: Vec<_> = (self.applied.iter().zip(&self.moves))
            .filter(|(joint, (_, moves))| moves.is_some() && joint.bound.contains(&true))
            .filter(|(joint, _)| own(joint.id))
            .map(|(joint, _)| joint)
            .collect();
        if bound.is_empty() {
            return Vec::new();
        }
        let bodies = Bodies::of(self.jointed());
        (bound.into_iter())
            .flat_map(|joint| {
                let stands = bodies.value(joint);
                (Number::JOINT.into_iter().zip(joint.bound))
                    .zip(joint.stored())
                    .map(move |((number, bound), set)| (number, bound, stands.get(number), set))
                    .filter(|(_, bound, at, set)| *bound && (at - set).abs() > FOLLOWED)
                    .map(|(number, _, at, _)| HeldNumber {
                        joint: joint.id,
                        number,
                        at,
                    })
            })
            .collect()
    }
}
