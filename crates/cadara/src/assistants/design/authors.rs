//! Who wrote a batch, told by the user of its session.
use project::UserId;

// A new assistant session for each batch. The request names a past change
// even after reopening. This marker grants no access and never selects a branch.
pub const BATCH: [u8; 4] = *b"MCB1";
// Distinguish the richer inverse even for a plan that only sets an extent.
pub const TYPED: [u8; 4] = *b"MCT1";

/// Whether `user` is the author of a batch.
pub fn is_batch(user: UserId) -> bool {
    user.uuid().get_version_num() == 5
        && [BATCH, TYPED]
            .iter()
            .any(|tag| user.uuid().as_bytes().starts_with(tag))
}
