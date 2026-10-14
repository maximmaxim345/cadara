# Unified documents: data model

Status: superseded by `document-kinds.md` (2026-10-14). Accepted by the owner on 2026-09-28, with the changes noted under Decisions.

Goal: documents can be whatever the user needs, Fusion style, instead of
separate part and assembly kinds. See `projects.md` and `assembly.md` for the
UX.

## Today

- `project` allows several data per document (`Document { data:
  Vec<DataId>, path }`) and has no document type. A new document gets one
  Design (`ModelingModule`) data, opening a document shows its first Design
  data, and the Projects page lists every document the same way.
- Inserts and joints are steps of `ModelingModule` (see Types). The
  `assembly-module` crate is gone.
- `read_project` fails only on a file it can't read or parse, or on a module
  it doesn't know.

## Options

- A. Two data per document (Modeling and Assembly) plus a document-level
  order. The order list references ids in other sections, so concurrent
  edits can leave dangling entries (a cross-section CRDT invariant). The
  walk has to stop at every insert or joint anyway.
- B. One module whose steps include inserts and joints. One ordered list in
  one section keeps today's tested CRDT semantics. Undo, rollback, drafts,
  reorder and rename work unchanged.
- C. A generic document timeline across modules. It has the same CRDT issues
  as A plus a type-erased build protocol, and it is speculative while only
  one module produces geometry.

Recommendation: B. Orthogonal modules (drawings, BOM) stay separate data in
the same document, as `Notes.md` envisions. Lift the step list to a
document-level protocol only once a second geometry-producing module exists.

## Types (in `modeling-module`)

`modeling-module` depends on `project` for `DocumentId` (no cycle, since
`project` depends only on `module`).

```rust
pub enum ModelingOperation { /* existing */, Insert(Insert), Joint(Joint) }

pub struct Insert {
    pub source: project::DocumentId,
    pub placement: Placement,
    pub grounded: bool,
    #[serde(default)] pub target: InsertTarget,
}
pub struct Placement { pub translation: [f64; 3], pub rotation_deg: [f64; 3] }
pub enum InsertTarget { #[default] Whole, Body(BodyId) }

pub struct Joint {
    pub kind: JointKind,
    pub moving: Option<Box<Snap>>,
    pub fixed: Option<Box<Snap>>,
    pub offset: [f64; 3],
    pub angle_deg: f64,
    pub flip: bool,
}
pub enum JointKind { Rigid, Revolute, Slider }
pub struct Snap { pub part: PartRef, pub at: SnapGeometry, pub on: Option<TopoRef> }
pub enum PartRef { Own, Insert(Uuid) }
pub enum SnapGeometry {
    FaceCenter(TopoRef), CircleCenter(TopoRef), EdgeMidpoint(TopoRef),
    EdgeEnd { edge: TopoRef, end: u8 },
    Origin { axis: WorldAxis },
}
```

`ModelingTransaction` gains `EditInsert` and `EditJoint`, following the
existing `Edit*` pattern.

## Walk

```rust
pub trait InsertSource {
    fn built(&self, doc: DocumentId) -> Result<Arc<BuiltModel>, InsertError>;
}
pub enum InsertError { Missing, Cycle, Empty, MissingBody }
```

- Insert step: take the source's `BuiltModel`, transform it, and register
  every subshape as `TopoName { step: insert_id, tag: NameTag::Inserted,
  parents: vec![source_name] }`, like `PatternInstance`. Inserted
  fingerprints are stored in the occurrence's local frame.
- Joint step: resolve both snaps to frames, then compute
  `moving_world = fixed_world * T(offset) * Rz(angle) * flip *
  inverse(moving_local)` and apply it to the moving rigid group (union-find
  over earlier joints). If the moving group is grounded or `Own`, move the
  other group. If both parts share a group or both groups are grounded, a
  Levenberg-Marquardt solve over every joint of those groups moves their
  parts that are not grounded, starting from the current placements, and
  reports a `JointError::Conflict` naming the conflicting joint when the joints
  can't all hold. Revolute and Slider rest at their angle and offset.
- `BuiltModel.shape` is the compound of the own body and the transformed
  occurrences. Meshing, picking, STEP export and thumbnails keep working.

## References across documents

- `Insert.source` is a `DocumentId`, so it survives renames and moves. It is
  always built to the end, ignoring the source's session rollback.
- `modeling-workspace` gets `ProjectInserts`, which resolves inserts
  depth-first from the open document with a stack for cycle detection, and
  records every document it reads on the tracked project view.
  `ModelNode` uses it, and `AssemblyModelNode` is deleted.
- The UI greys out the current document and every document that uses it
  (`users_of`). A cycle created by a merge fails deterministically at the
  insert that closes it.
- A deleted or changed source falls back to fingerprint repair, then to a
  repairable reference error. Undoing the delete restores everything.

## Saved files

There are no users yet, so legacy assembly documents are not converted. The
`assembly-module` crate, its UI and its viewport plugin are deleted. Saved
projects that contain `AssemblyModule` data no longer load. Part documents
already fit the model and load unchanged.

## Phasing

1. One New document. It always creates a Design data, the Projects page
   shows one list, the stale `data_uuid` is fixed and `LoadError::NoPart` is
   removed. Legacy assemblies still open the old way.
2. Inserts: the operation and walk, `ProjectInserts`,
   then the Assemble group, the Insert dialog, timeline rows and placement
   fields.
3. Joints (Rigid, Revolute, Slider): snaps, propagation and conflicts,
   snap-point picking, then the Joint dialog.
4. Delete the old assembly UI, plugin and `assembly-module` crate.
5. Stable body identity through the walk (shared with the Parts panel), then
   `InsertTarget::Body` to insert single bodies. Ships in the same release.
6. UX only: manipulator, component-then-face selection, drag and drop, and a
   numeric solver for phase 2 joints.

## Decisions

The owner accepted the recommendations below on 2026-09-28, except where noted.

1. Extend `ModelingModule` (display name "Design") instead of a new module
   UUID.
2. Legacy assemblies are not migrated. The old assembly code is deleted,
   since there are no users yet (owner's change).
3. Live references, with version pinning later.
4. Phase 1 joints by propagation, numeric solver later.
5. Inserted fingerprints in the local frame.
6. Insert whole documents first. Stable body identity is built right away
   and ships in the same release, so single bodies can be inserted (owner's
   change).
7. Deleting a used document is allowed behind the confirm dialog.
8. "Joint not above its inserts" is enforced in the UI only, and the walk
   tolerates violations as errors.
9. Inserted documents always build to the end, ignoring their session
   rollback.
10. Cross-project inserts stay out of scope.
