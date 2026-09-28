# Unified documents: data model

Status: proposal, awaiting the owner's decisions (see the end).

Goal: documents can be whatever the user needs, Fusion style, instead of
separate part and assembly kinds. See `projects.md` and `assembly.md` for the
UX.

## Today

- `project` already allows several data per document (`Document { data:
  Vec<DataId>, path }`) and has no document type. The app infers the kind:
  `OpenDocument` prefers `AssemblyModule` data, `NewPartDocument` and
  `NewAssemblyDocument` create one data each, and the Projects page splits
  documents into Parts and Assemblies.
- `AssemblyModule` stores instances with translation-only offsets and mates
  (`Fixed`, `Fastened`, `Distance`) between instance origins. There are no
  geometry references, no rotation and no names, so assembly geometry can't
  be picked.
- Opening an assembly leaves `data_uuid` pointing at the previous part's
  modeling data, so `export_step` and `steps()` read the wrong data.
- `read_project` fails with `LoadError::NoPart` on a project that only has
  assemblies.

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
pub enum InsertTarget { #[default] Whole }

pub struct Joint {
    pub kind: JointKind,
    pub moving: Snap,
    pub fixed: Snap,
    pub offset: [f64; 3],
    pub angle_deg: f64,
    pub flip: bool,
}
pub enum JointKind { Rigid, Revolute, Slider }
pub struct Snap { pub part: PartRef, pub at: SnapGeometry }
pub enum PartRef { Own, Insert(Uuid) }
pub enum SnapGeometry {
    FaceCenter(TopoRef), CircleCenter(TopoRef), EdgeMidpoint(TopoRef),
    EdgeEnd { edge: TopoRef, end: u8 }, Vertex(TopoRef),
    Origin { axis: Axis },
}
```

`ModelingTransaction` gains `EditInsert` and `EditJoint`, following the
existing `Edit*` pattern.

## Walk

```rust
pub trait InsertSource {
    fn built(&self, doc: DocumentId) -> Result<Arc<BuiltModel>, InsertError>;
}
pub enum InsertError { Missing, Cycle, Empty }
```

- Insert step: take the source's `BuiltModel`, transform it, and register
  every subshape as `TopoName { step: insert_id, tag: NameTag::Inserted,
  parents: vec![source_name] }`, like `PatternInstance`. Inserted
  fingerprints are stored in the occurrence's local frame.
- Joint step: resolve both snaps to frames, then compute
  `moving_world = fixed_world * T(offset) * Rz(angle) * flip *
  inverse(moving_local)` and apply it to the moving rigid group (union-find
  over earlier joints). If the moving group is grounded or `Own`, move the
  other group. If both groups are grounded, check consistency and report
  `StepProblem::Error` on a conflict. At rest, Revolute and Slider place like
  Rigid, so phase 1 needs no numeric solver.
- `BuiltModel.shape` is the compound of the own body and the transformed
  occurrences. Meshing, picking, STEP export and thumbnails keep working.

## References across documents

- `Insert.source` is a `DocumentId`, so it survives renames and moves. It is
  always built to the end, ignoring the source's session rollback.
- `modeling-workspace` gets `ProjectInsertSource`, which resolves inserts
  depth-first from the open document with a stack for cycle detection, and a
  `BuildCache` keyed by document with transitive `CacheValidator` records.
  `ModelNode` uses them, and `AssemblyModelNode` is deleted.
- The UI greys out the current document and every document that uses it
  (`users_of`). A cycle created by a merge fails deterministically at the
  insert that closes it.
- A deleted or changed source falls back to fingerprint repair, then to a
  repairable reference error. Undoing the delete restores everything.

## Migration of saved files

- Part documents already fit the model, so nothing changes.
- Empty documents get one `ModelingModule` data when opened.
- `AssemblyModule` stays registered as a legacy module, because saved logs
  replay its transactions. Its UI is removed.
- `assembly_module::migrate::to_design` converts one assembly document on
  open. It derives UUID v5 ids from the old ids, bakes placements from
  `solve_positions`, and maps the old types:
  - `Fixed` becomes grounded.
  - `Fastened` becomes a Rigid joint on origin snaps.
  - `Distance` becomes a Slider joint. The two axes that used to be free are
    now locked.

  The conversion runs in its own session, so undo never unwinds it.
- `project`: `Change::CreateData` becomes idempotent, so concurrent
  migrations converge.

## Phasing

1. One New document. It always creates a Design data, the Projects page
   shows one list, the stale `data_uuid` is fixed and `LoadError::NoPart` is
   removed. Legacy assemblies still open the old way.
2. `project`: idempotent `CreateData`.
3. Inserts: the operation and walk, `ProjectInsertSource` and `BuildCache`,
   then the Assemble group, the Insert dialog, timeline rows and placement
   fields.
4. Joints (Rigid, Revolute, Slider): snaps, propagation and conflicts,
   snap-point picking, then the Joint dialog.
5. Migrate legacy assemblies on open, then delete the old assembly UI and
   plugin.
6. UX only: manipulator, component-then-face selection, drag and drop, and a
   numeric solver for phase 2 joints.

## Decisions for the owner

1. Extend `ModelingModule` (display name "Design") instead of a new module
   UUID. Recommended: extend.
2. Migrate legacy assemblies on document open. Recommended: on open.
3. Live references, with version pinning later. Recommended: live.
4. Phase 1 joints by propagation, numeric solver later. Recommended:
   propagation.
5. Inserted fingerprints in the local frame. Recommended: local.
6. Insert whole documents only until bodies have identity. Recommended: yes.
7. Allow deleting a used document behind the confirm dialog. Recommended:
   allow.
8. "Joint not above its inserts" enforced in the UI only, with the walk
   tolerating violations as errors. Recommended: yes.
9. Inserted documents always build to the end, ignoring their session
   rollback. Recommended: yes.
10. Cross-project inserts stay out of scope. Recommended: out of scope.
