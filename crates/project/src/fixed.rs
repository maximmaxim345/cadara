//! Data with an id fixed by its purpose and owner, which every writer of a project derives alike.

use crate::{DataId, DocumentId, ModuleId};
use uuid::Uuid;

/// The namespace of fixed ids.
pub const NAMESPACE: Uuid = Uuid::from_u128(0x49ac_e14a_f4be_4fd4_b661_2d8c_b180_5e50);

/// The purpose of the project's material library.
pub const MATERIAL_LIBRARY: &str = "material library";
/// The purpose of the project's branch list.
pub const BRANCH_LIST: &str = "branch list";
/// The purpose of a document's render setup.
pub const RENDER_SETUP: &str = "render setup";
/// The purpose of a document's comments.
pub const ANNOTATIONS: &str = "annotations";
/// The purpose of what the project says about itself.
pub const PROJECT_INFO: &str = "project info";

/// The purposes of data that belongs to the project and to no document.
///
/// [`Access::OwnBranch`](crate::Access::OwnBranch) refuses to write it. Every branch shows the same
/// branch list. The material library has the same id on every branch, but each branch holds its
/// own content.
pub const PROJECT_PURPOSES: [&str; 2] = [MATERIAL_LIBRARY, BRANCH_LIST];

/// The Materials module, which holds the material library.
pub const MATERIALS_MODULE: ModuleId =
    ModuleId::from_uuid(Uuid::from_u128(0x6d8a_1de6_4086_42b7_9e56_c53a_4175_b4f4));
/// The Branches module, which holds the branch list.
pub const BRANCHES_MODULE: ModuleId =
    ModuleId::from_uuid(Uuid::from_u128(0xceff_8557_a244_47a1_9f61_7e6e_0cbf_e813));
/// The Render setup module, which holds a document's render setup.
pub const RENDER_SETUP_MODULE: ModuleId =
    ModuleId::from_uuid(Uuid::from_u128(0x3694_6b0c_3443_4d5d_8558_afb3_613a_8cfa));
/// The Annotations module, which holds a document's comments.
pub const ANNOTATIONS_MODULE: ModuleId =
    ModuleId::from_uuid(Uuid::from_u128(0x4784_30b9_8af3_46ec_ae47_3ad0_dda8_56da));
/// The Project info module, which holds what the project says about itself.
pub const PROJECT_INFO_MODULE: ModuleId =
    ModuleId::from_uuid(Uuid::from_u128(0xf532_d60a_0fd6_4fca_99ea_b336_a51b_1586));

/// The id of the data serving `purpose` for `owner`, `None` for the project, under `root`.
#[must_use]
pub fn fixed_id(root: Uuid, owner: Option<DocumentId>, purpose: &str) -> DataId {
    let mut name = Vec::with_capacity(32 + purpose.len());
    name.extend_from_slice(root.as_bytes());
    name.extend_from_slice(owner.map_or(Uuid::nil(), DocumentId::uuid).as_bytes());
    name.extend_from_slice(purpose.as_bytes());
    DataId::from_uuid(Uuid::new_v5(&NAMESPACE, &name))
}

/// The module and whether it has an owner, of a purpose this version knows.
#[must_use]
pub fn known_purpose(purpose: &str) -> Option<(ModuleId, bool)> {
    match purpose {
        MATERIAL_LIBRARY => Some((MATERIALS_MODULE, false)),
        BRANCH_LIST => Some((BRANCHES_MODULE, false)),
        RENDER_SETUP => Some((RENDER_SETUP_MODULE, true)),
        ANNOTATIONS => Some((ANNOTATIONS_MODULE, true)),
        PROJECT_INFO => Some((PROJECT_INFO_MODULE, false)),
        _ => None,
    }
}
