# Document kinds, data and workspaces

Status: accepted, with the open questions decided as recommended.
Supersedes
the earlier unified documents spec, changes `assembly.md`, `projects.md`
and `saved-format.md` (see "Changes to older specs").

Scope: documents with a kind (Part, Assembly, later Drawing) set by their
primary data, a separate assembly module (instances, joints, grounding,
inline parts), inserts by `DataId`, inline parts and "Move to own document",
the loop check, workspaces per module with tabs on data, the shared model
cache, the interfaces editing in place needs, and the cut into branches for
groups A, B and C.

Builds on: the assembly decisions, the `project` log and
views, `modeling-module` inserts and joints as they are today, drafts
(`sketch.md`, `saved-format.md` section 7), `assembly.md` for the joint and
manipulator UX that stays.

Editing a part in place with the rest of the assembly dimmed is in
`edit-in-place.md`. Not in 0.1: flexible sub-assemblies,
drawings, parameters in assemblies (see question 2), importing STEP
assemblies as Assembly documents.

## Before this spec

- `Document { data: Vec<DataId>, path }` has no kind. Every new document gets
  one `ModelingModule` data, and `DocState::new` opens the first
  `ModelingModule` data of a document (`crates/cadara/src/tabs.rs`).
- Inserts and joints are steps of `ModelingModule`: `Insert { source:
  DocumentId, placement, grounded, target }`, `Joint` with `Snap { part:
  PartRef::Own | Insert(step), at, on }`. The walk places inserts as
  `Occurrence`s and solves joints with `joint_solver` in step order
  (`walk/assembly.rs`).
- `ViewInputs` (`modeling-workspace/src/inserts.rs`) builds inserted
  documents depth first with a stack for cycles, memoized only within one
  `ModelNode` run. Which document of a cycle fails depends on where the walk
  entered it.
- `Change::MoveData { id, new_owner }` exists and is unused by the app. One
  `ChangeBuilder` is one log entry, so several changes already land as one
  undoable entry.
- Undo is scoped per document: `LogEntry.document`, `apply_changes_in`,
  `undo_in`, `redo_in`.
- `crates/workspace` has a stub `Workspace` trait (`tools()` returns a dummy
  group, `viewport_plugins()`). All UI lives in `crates/cadara`.

## 1. Document kinds

- Every document has exactly one primary data. Its module is the document's
  kind: `ModelingModule` is a Part, `AssemblyModule` an Assembly, a drawing
  module later a Drawing. `project` stays module agnostic: the kind is a
  `ModuleId`, and `cadara` maps it to a label, a glyph and a workspace.
- Stored in the log, in the change that creates the document:

```rust
pub struct Document {
    pub primary: DataId,
    pub data: Vec<DataId>,
    pub path: Option<Path>,
}

pub enum Change {
    CreateDocument { id: DocumentId, path: Path, primary: DataId },
    // the other variants unchanged
}
```

- The primary data enters the document in the same entry, by `CreateData`
  (a new document) or by `MoveData` (Move to own document, section 3). So
  the kind is fixed when the document is created and never changes. There is
  no conversion between kinds in 0.1.
- Read through the view:

```rust
impl ProjectView {
    /// Records `CreateDocument` plus `CreateData` of its primary data of module `M`.
    pub fn create_document<'a, 'b, M: Module>(
        &'a self, cb: &'b mut ChangeBuilder, path: Path,
    ) -> PlannedDocument<'a, 'b>;
    pub fn module_of(&self, data: DataId) -> Option<ModuleId>;
    pub fn owner_of(&self, data: DataId) -> Option<DocumentId>;
}
impl DocumentView<'_> {
    pub fn primary(&self) -> DataId;
    /// Module of the primary data, `None` while it is missing.
    pub fn kind(&self) -> Option<ModuleId>;
}
pub struct PlannedDocument<'a, 'b> { pub id: DocumentId, pub primary: DataId, /* .. */ }
```

  `TrackedProjectView` and `TrackedDocumentView` get the same methods, each
  recording an access event (`owner_of` the owner of that data, `module_of`
  the data, `primary` and `kind` the document).
- Replay rules that keep every replica identical: `MoveData` of a missing
  data does nothing, `CreateData` or `MoveData` into a missing document
  leaves the data without an owner (today `CreateData` makes an empty
  document), and `DeleteData` also removes the id from its document's
  `data`. A document
  whose primary data is not in its `data` (only after concurrent edits, see
  "Collaboration and branches") has `kind() == None`. The Projects page shows
  it greyed with "This document lost its content" and offers Delete.
- New document asks Part or Assembly, Part first and the default (section 5).
- Part documents have no Insert, no joints and no Ground. Several bodies in a
  part stay, as today.
- `CLAUDE.md`: the principle "no separate part and assembly document types"
  is replaced by the kinds in `refactor/document-kinds`, not before.

## 2. The assembly module

New crate `crates/assembly-module`, `AssemblyModule`, UUID
`bcff03ea-ea75-4f8f-9c7b-8f4129968a03`, name "Assembly", version 1. It
depends on `module`, `project` and `modeling-module` (for `BuiltModel`,
`Occurrence`, `Placement`, `BodyId`, `TopoRef`, `SnapGeometry`, `SavedView`).
There is no step timeline: an assembly is a set of instances, a list of
joints and a list of inline parts.

### Persistent data

```rust
pub struct Assembly {
    instances: Vec<Instance>,
    joints: Vec<Joint>,
    parts: Vec<InlinePart>,
}

pub struct Instance {
    pub id: Uuid,
    /// The primary data of a Part or Assembly document, or an inline part of this assembly.
    pub source: DataId,
    pub target: InstanceTarget,
    /// Empty: the name follows the source, numbered when it is placed several times.
    pub name: String,
    pub placement: Placement,
    /// Joints never move a grounded instance.
    pub grounded: bool,
}

pub enum InstanceTarget { Whole, Body(BodyId) }

pub struct InlinePart { pub data: DataId, pub name: String }

pub struct Joint {
    pub id: Uuid,
    pub name: String,
    pub kind: JointKind,
    pub moving: Option<Snap>,
    pub fixed: Option<Snap>,
    pub offset: [f64; 3],
    pub angle_deg: f64,
    pub flip: bool,
}

/// A point with a Z axis on one instance, named in the instance's source.
pub struct Snap { pub instance: Uuid, pub at: SnapGeometry, pub on: Option<TopoRef> }
```

- Joints reference (instance, stable name): `SnapGeometry` and `on` hold
  `TopoRef`s in the source's names, as `PartRef::Insert` snaps do today.
  `PartRef::Own` is gone, an assembly has no own body.
- `Placement`, `SnapGeometry`, `Occurrence` and the frame of a snap on one
  part stay in `modeling-module`, since they describe part geometry
  (`snap.rs` gets `frame_at(names, shape, at, on)` that `snap_frame` and the
  assembly both call). `JointKind`, `Joint`, `Snap`, `JointConstraint` and
  the solver live in `assembly-module`.
- Instance and joint values are plain numbers in mm and degrees in 0.1
  (question 2). The number fields still accept units ("2 in").

### Transactions

```rust
pub enum AssemblyTransaction {
    AddInstance(Instance),
    EditInstance { id: Uuid, change: InstanceChange },
    /// Also removes every joint with a snap on it.
    RemoveInstance(Uuid),
    AddJoint(Joint),
    EditJoint { id: Uuid, change: JointChange },
    RemoveJoint(Uuid),
    AddInlinePart(InlinePart),
    RenameInlinePart { data: DataId, name: String },
    RemoveInlinePart(DataId),
}
pub enum InstanceChange { SetPlacement(Placement), SetGrounded(bool), SetTarget(InstanceTarget), Rename(String) }
// JointChange as today plus Rename(String)
```

- Edits of a missing instance or joint do nothing. `supersedes` follows
  `saved-format.md` section 5: two `SetPlacement`s of one instance, two
  `SetOffset`s of one joint and so on.
- Undo names: "Insert Leg", "Move Leg 1", "Ground Leg 1", "Add joint",
  "Edit Revolute 1", "New part", "Rename part".
- `AssemblyModule` implements `project::DataReferences` (section 3): its
  references are the sources of its instances.

### Session data, user data, drafts

```rust
pub struct AssemblySession {
    pub draft: Option<AssemblyDraft>,
    pub hidden: BTreeSet<Uuid>,
    pub draft_notice: Option<String>,
    pub drag: Option<DraftItem>,
    pub animated: Vec<Joint>,
}

pub struct AssemblyDraft {
    pub draft: module::draft::Draft<DraftItem>, // item: Instance(Instance) | Joint(Joint),
                                                // origin: New(()) | Edit { edits: Vec<AssemblyTransaction> },
                                                // preview, history, redo
    pub parameters_only: bool,
}

pub struct AssemblyUserData {
    pub view: Option<SavedView>,
    pub sections: Vec<SectionView>,
    pub hidden: BTreeSet<Uuid>,
}
```

- Drafts work like step drafts: `SessionChange::{OpenDraft, EditDraft,
  CheckpointDraft, UndoDraft, RedoDraft, SetDraftPreview, NoteDraft,
  CloseDraft}` plus `ToggleHidden(Uuid)`. `accept` returns `AddInstance` or
  `AddJoint` for a new draft, the recorded edits for an edit draft, as one
  entry. `rebased` replays recorded edits onto the current item, a vanished
  item turns an edit draft into a new one with a notice.
- Insert is a new instance draft (picker, then the manipulator and the
  placement fields). Move (M) is an edit draft of one instance's placement.
  Joint is a new or edit joint draft. Ground is a direct change, no draft.
- Drafts never reach the log before Accept, Cancel leaves nothing, undo is
  one step per draft, as decided for drafts in collaboration.
- Hidden instances are saved per user in `AssemblyUserData` and copied
  into the session when the assembly opens, like hidden parts.

### Building

```rust
pub trait Sources {
    /// The model of `data` built to its end, ignoring its session.
    fn built(&self, data: DataId) -> Result<Arc<BuiltModel>, SourceError>;
}

pub enum SourceError { Missing, NotInsertable, Loop, Empty, MissingBody, Placement }

impl Assembly {
    pub fn build(&self, session: Option<&AssemblySession>, sources: &dyn Sources) -> BuiltAssembly;
}

pub struct BuiltAssembly {
    /// The placed instances as one compound, `occurrences` holding each instance.
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
    pub joint_errors: Vec<(Uuid, JointError)>,
    pub joint_moves: Vec<(Uuid, Option<Uuid>)>,
}
```

- With a session, the draft is spliced in (a new item appended, an edited
  one replaced) unless its preview is off, and hidden instances are left out
  of the shape.
- Instances in list order: take the source's built model, select the body
  for `InstanceTarget::Body`, place it. Faces and edges are named `TopoName
  { step: instance.id, tag: NameTag::Inserted, parents: [source name] }`
  exactly as `Occurrence::placed` does now, so picking, snaps, STEP export
  and thumbnails keep working on `model`. `Occurrence.id` holds the
  instance id.
- Joints in list order (creation order, there is no timeline): the same
  propagation and Levenberg-Marquardt solve as `walk/assembly.rs`, with
  groups of instances and a group grounded when one of its instances is.
  A joint that can't hold fails with `JointError::Conflict` naming the
  joint holding its parts, the newer joint fails, as today. The rule "joint
  not above its inserts" disappears.
- Sub-assemblies: an instance whose source is an Assembly's primary data
  takes that assembly's built `model` as one rigid part (its own joints
  solved, then frozen). Joints in the outer assembly may snap onto any face
  of it, the names chain through the inner instance ids. Flexible
  sub-assemblies come later. `InstanceTarget::Body` is only for parts.
- The first instance of an assembly is grounded on creation (assembly.md
  decision 2, with the toast offering Unground).

### The shared model cache

New crate `crates/model-cache` (depends on `project`, `modeling-module`,
`assembly-module`), so neither module crate knows the other's build and a
drafting module can use it later.

```rust
pub struct ModelCache { /* Mutex<HashMap<(DataId, Build), Entry>> */ }

pub enum Shown { Part(Arc<BuiltModel>), Assembly(Arc<BuiltAssembly>) }

impl ModelCache {
    /// Built to its end, ignoring the session: what instances, thumbnails and export use.
    pub fn built(&self, view: &Arc<ProjectView>, data: DataId) -> Result<Arc<BuiltModel>, SourceError>;
    /// As this session shows it: draft, rollback bar, hidden parts.
    pub fn shown(&self, view: &Arc<ProjectView>, data: DataId) -> Shown;
}
impl Shown { pub fn model(&self) -> &Arc<BuiltModel>; }
```

- As built: `Shown` is a struct of the model and what the data's kind
  built beside it, read with `Shown::output` (`BuiltAssembly` for an
  assembly). The cache builds each data through the `model_cache::Kind` of
  its module, listed in `modules::kinds`.

- One `Arc<ModelCache>` per open project, owned by `cadara`, handed to every
  workspace and viewport plugin of that project. Every build of a part or an
  assembly goes through it, so a part used by three assemblies and open in
  its own tab is built once per change.
- An entry keeps the view it was built from and the `CacheValidator` of a
  `TrackedProjectView` the build read through, and stays valid while
  `is_cache_valid(old, new)` holds and, for a `shown` entry, while its
  session holds what the build read of it (the draft's undo history left
  out). `built` reads only persistent data, so
  session changes (typing in a dialog) never rebuild instances elsewhere.
  An assembly's entry also lists the entries of its sources and stays valid
  only while they do, since their reads went through the cache and not
  through the assembly's tracked view.
  `shown` of a data without a draft, at the end and with nothing hidden
  returns the `built` entry.
- Its `Sources` adapter answers `Loop` and `NotInsertable` (section 3) before
  building, and builds sources through the cache. No lock is held while a
  build runs, since building an assembly builds its sources.
- `modeling-module` keeps `ProjectInputs` for attachments only. Part data
  references no other data in 0.1.
- `ModelCache` is shared across threads, so `model-cache` carries a
  `tests/thread_safety.rs`.

## 3. References, inline parts and loops

### Insert by `DataId`

- `Instance.source` is a `DataId`. It survives renames, folder moves and
  moving the data into another document. `DocumentId` is not used by
  instances.
- A data may be placed in an assembly when it is the primary data of a Part
  or Assembly document, or a non-primary data of the assembly's own document
  (one of its inline parts), and placing it closes no loop
  (`assembly_module::insertable(view, host, source) -> Result<(), SourceError>`).
- The build applies the same rule, so an instance that a merge or a move
  made invalid shows an error instead of building something the UI would
  have refused.

### References in `project`

```rust
/// Modules whose persistent data reads other data of the project.
pub trait DataReferences: Module {
    fn references(data: &Self::PersistentData) -> Vec<DataId>;
}
impl ModuleRegistry { pub fn register_references<M: DataReferences>(&mut self); }
impl ProjectView {
    pub fn references(&self, data: DataId) -> Vec<DataId>;
    /// Whether `to` is `from` or read by it, directly or through others.
    pub fn reaches(&self, from: DataId, to: DataId) -> bool;
    /// Data that read `data`, directly or through others.
    pub fn users(&self, data: DataId) -> BTreeSet<DataId>;
}
```

- The view keeps the reference functions of the registry it was created
  with (a skipped field, like `attachments`). Data of modules without
  references reads nothing. Tracked views record persistent access to every
  data a query visits.
- Uses: the loop check, "Delete Crankshaft? Engine assembly uses it.",
  greying the Insert picker, and later drawings (a drawing references the
  designs it shows, and since parts and assemblies never reference drawings
  no loop can pass through one).

### Inline parts

- An inline part is a `ModelingModule` data in an Assembly document that is
  not its primary data, listed in the assembly's `parts` with its name. Only
  parts are inline in 0.1, never sub-assemblies.
- New part (in an assembly): one entry with `CreateData` (owner the
  assembly's document), `AddInlinePart { name: "Part N" }` and `AddInstance`
  with its origin where Insert places a part, 10 mm past the parts already
  placed on +X (the origin in an empty assembly, grounded when it is the
  first instance), as one undo step. The part opens in its own tab ("Part
  1 (in Table)"). N counts on past every `Part N` the assembly lists as
  its own part, every name its Parts rows show and every document in its
  folder, so a part moved to its own document ("Part 1") and the next new
  part ("Part 2") never share a name.
- It can have any number of instances in its assembly, and can't be placed
  in any other assembly (rule above). The assembly holding it can still be
  placed elsewhere: Table with an inline Leg placed in Room is fine.
- Delete (inline part): one entry with `RemoveInstance` for each of its
  instances, `RemoveInlinePart` and `DeleteData`, behind a confirm that lists
  the instances and joints that go.
- An inline part without instances stays until deleted.

### Move to own document

- One log entry: `CreateDocument { id, path, primary: part }`, `MoveData {
  id: part, new_owner: id }` and `RemoveInlinePart(part)` in the host
  assembly. The new document is a Part named after the inline part, in the
  assembly's folder (`Leg`, then `Leg (2)` when taken).
- Every instance keeps pointing to the same `DataId`, so nothing else
  changes: the instances now show "from Leg" and the rule above holds
  because the data is now a primary data. An open "Leg (in Table)" tab
  becomes the "Leg" tab (tabs are keyed by data, the shell updates
  `Tab::document` after every message).
- `project` offers the generic half, `assembly-module` the combined helper:

```rust
impl<M: Module> DataView<'_, M> {
    /// Plans moving this data into a new document at `path` as its primary data.
    pub fn move_to_new_document(&self, cb: &mut ChangeBuilder, path: Path)
        -> Result<DocumentId, MoveDataError>;
}
pub enum MoveDataError { Primary, NameTaken }

pub fn move_to_own_document(view: &ProjectView, cb: &mut ChangeBuilder,
    assembly: DataId, part: DataId) -> Result<DocumentId, OwnDocumentError>;
pub enum OwnDocumentError { NotInlinePart, Name(PathCreationError), Move(MoveDataError) }
```

- Undo of the entry moves the data back and removes the document. The undo
  scope is the data whose tab the user chose it in (section 4), or the
  project's own history when chosen on the Projects page.

### The loop check

- An assembly never contains itself, directly or through others.
- On insert: the Insert picker greys the host's own document and every
  document whose primary data reaches the host (`view.reaches(source,
  host)`), with "Table already uses this assembly".
- After merges, branch switches and moves: the build fails every instance
  whose source reaches its host with `SourceError::Loop` ("Drawer contains
  this assembly, so it can't be placed here."). The rule depends only on the
  view, never on which tab built first, so every replica shows the same
  errors. Each assembly on the loop shows the error on the instance that
  closes it and still builds its other instances.

### Collaboration and branches

Nothing here needs live collaboration in 0.1, but every case replays to one
result:
- Edits of an inline part are transactions on its `DataId` and land
  wherever the data lives, also when another user moved it meanwhile.
- Two users moving the same inline part out: both entries apply in lamport
  order, the data ends in the later document, the earlier document has no
  content (`kind() == None`, shown greyed with Delete).
- Moving out while another user deletes the part: the later of the two wins
  by the replay rules in section 1, never a dangling owner.
- A placement or a merge that closes a loop shows `Loop` errors as above.
- Branches see only their own moves, a merge replays them like any entry.

## 4. Workspaces and tabs

### Tabs

```rust
pub struct Tab {
    pub path: PathBuf,             // project folder
    pub document: DocumentId,
    pub data: DataId,              // primary data, or an inline part
    pub workspace: WorkspaceState, // in cadara: the data's kind and its workspace
    /// Editing in place: the assembly this data is edited inside, always `None` in 0.1.
    pub host: Option<Box<Host>>,
}
pub struct Host { pub data: DataId, pub instance: Uuid, pub workspace: WorkspaceState }
```

- A tab is document plus active data plus workspace. Opening a data focuses
  its tab if one is open. The workspace follows the data's module.
- `WorkspaceState` is an enum in `cadara` (static dispatch). Each variant
  implements the trait below, and `cadara` constructs it with what that
  workspace needs (the model cache, the plugins), so the trait has no
  constructor.
- As built: `WorkspaceState` holds the data's `Kind` and its workspace as
  a trait object. Each workspace implements `KindWorkspace` in `cadara`,
  which opens it with the model cache and makes the `Shared` state its tabs
  share, and `workspaces::kinds` lists them.

### The `Workspace` trait

In `crates/workspace` (depends on `project`, `viewport`, `iced`, `icara`):

```rust
pub trait Workspace {
    type Message: Clone + Debug + Send + 'static;
    /// What the open tabs of this workspace share, owned by the shell.
    type Shared;

    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<DynamicViewportPlugin>;
    /// Groups after the shell's history group: Create, Sketch, Constrain, Assemble, ...
    fn toolbar(&self, cx: &ViewContext<'_, Self::Shared>) -> Vec<icara::ToolGroup<Self::Message>>;
    /// Label of the history group and whether Undo and Redo work.
    fn history(&self, cx: &ViewContext<'_, Self::Shared>) -> History<Self::Message>;
    fn panels<'a>(&'a self, cx: &ViewContext<'a, Self::Shared>) -> Panels<'a, Self::Message>;
    fn update(&mut self, cx: &mut Context<'_, Self::Shared>, message: Self::Message) -> iced::Task<Self::Message>;
    /// Catches up with the data and the viewport after every message the shell handled.
    fn refresh(&mut self, cx: &mut Context<'_, Self::Shared>) -> iced::Task<Self::Message>;
    fn shortcut(&self, cx: &ViewContext<'_, Self::Shared>, key: &Key, modifiers: Modifiers) -> Option<Self::Message>;
    fn subscription(&self, cx: &ViewContext<'_, Self::Shared>) -> iced::Subscription<Self::Message>;
    /// Undo or redo of the open draft, else of the data's history through
    /// `Context::step_history`, naming what it changed for a notice.
    fn undo(&mut self, cx: &mut Context<'_, Self::Shared>, redo: bool) -> Option<String>;
    /// One level of the Esc ladder.
    fn escape(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// Closes an open row menu of the side panels, `false` when none was open.
    fn close_menu(&mut self) -> bool;
    /// The side panels went off screen, so no row of them stays under the pointer.
    fn side_panels_hidden(&mut self) {}
    /// The tab comes to the front, newly opened or from the background.
    fn enter(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The tab goes to the background or closes: save the view.
    fn leave(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The data has an open draft the recovery file keeps, for the pencil mark.
    fn has_draft(view: &ProjectView, data: DataId) -> bool;
    /// The data's open draft for the recovery file, read without an open tab.
    fn kept_draft(view: &ProjectView, data: DataId) -> Result<Option<serde_json::Value>, serde_json::Error>;
    /// Reopens a kept draft while the project loads, before any tab exists.
    fn restore_draft(view: &ProjectView, data: DataId, draft: serde_json::Value, held: bool, cb: &mut ChangeBuilder) -> Result<(), RestoreError>;
    /// Default: none. Runs a debug driver message by name, it may need state.
    fn debug_message(&mut self, cx: &mut Context<'_, Self::Shared>, name: &str, arg: &str) -> Option<iced::Task<Self::Message>>;
    /// Default: none. The lines the debug driver logs for its `dump` or `meshdump` command.
    fn debug_dump(&self, cx: &ViewContext<'_, Self::Shared>, command: &str) -> Vec<String>;
}

/// Write access, for handling a message.
pub struct Context<'a, S> {
    pub path: &'a Path,
    pub document: DocumentId,
    pub data: DataId,
    pub project: &'a mut Project,
    pub view: &'a mut Arc<ProjectView>,
    pub reg: &'a ModuleRegistry,
    pub viewport: &'a mut viewport::Viewport,
    pub shared: &'a mut S,
    pub thumbnails: &'a HashMap<DataId, image::Handle>,
    /// Attachments are still being read.
    pub loading: bool,
    /// The tab is on screen rather than behind the Projects page.
    pub shown: bool,
    /// Where the floating panels and the dialog lie.
    pub layout: Layout,
    pub requests: &'a mut Vec<Request>,
}
impl<S> Context<'_, S> {
    /// Applies `cb` into this data's undo history and refreshes `view`.
    pub fn commit(&mut self, cb: ChangeBuilder);
    pub fn commit_user_state(&mut self, cb: ChangeBuilder);
    pub fn step_history(&mut self, redo: bool);
    pub fn request(&mut self, request: Request);
}
/// The same fields as shared references, `Copy`, for drawing: `view(&self)`
/// cannot lend `&mut`. Its viewport's plugin state still changes through
/// interior mutability.
pub struct ViewContext<'a, S> { /* ... */ }
/// Implemented by both contexts, so helpers serve updating and drawing alike.
pub trait Read<S> { fn read(&self) -> ViewContext<'_, S>; }

pub enum Request {
    OpenTab { document: DocumentId, data: DataId },
    FileError(String),
    Thumbnails,
    ForceTouchDensity(bool),
    /// A short notice at the bottom of the document page in place of the file error banner.
    Notice(String),
    /// Opens the dialog's sheet to its short height when it shows only its title row.
    ShowDialogInputs,
    /// Closes the popover of a dialog shown as a chip, so the view takes a pick.
    HideDialogPopover,
    /// Closes the drawer on Compact and Phone, so the view shows.
    ShowView,
}

pub struct Panels<'a, M> {
    /// On the viewport, under the header and the panels.
    pub annotations: Vec<Element<'a, M>>,
    pub empty_state: Option<Element<'a, M>>,
    /// Under the shell's title box in the left column.
    pub side: Vec<Element<'a, M>>,
    /// The last side panel folded to its title row, shown in its place while the panels don't fit.
    pub side_folded: Option<Element<'a, M>>,
    /// The controls under the view cube, which the shell's drawer covers.
    pub view_controls: Option<Element<'a, M>>,
    /// Above the panels, placed by the workspace, each kept in its slot while hidden.
    pub overlays: Vec<Element<'a, M>>,
    /// The open dialog, placed by the shell by size class. While a modal one
    /// shows, only it and Undo and Redo take presses and keys.
    pub dialog: Option<Dialog<'a, M>>,
    /// Entries of the title box menu after Rename.
    pub title_menu: Vec<icara::MenuItem<M>>,
    /// The suggestion bar at the bottom of the viewport.
    pub bar: Option<SuggestionBar<M>>,
    /// Tools the shell shows on the suggestion bar where the window has no toolbar.
    pub strip: Vec<icara::Tool<M>>,
    /// A short notice the shell floats above the suggestion bar.
    pub notice: Option<String>,
}
pub struct History<M> {
    pub label: &'static str,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_tip: Option<&'static str>,
    pub redo_tip: Option<&'static str>,
    /// What Undo takes back and Redo brings back, named in their tips.
    pub undo_name: Option<String>,
    pub redo_name: Option<String>,
    pub export: Option<M>,
    pub export_tip: Option<&'static str>,
    /// Ends the open sketch, shown as Finish before Undo where Undo and Redo float.
    pub finish: Option<M>,
    pub can_finish: bool,
}
```

- As built in `refactor/workspace-boundary`: `ViewContext` and `Read` exist
  because iced draws through `view(&self)`, `Shared` holds what all tabs of
  a workspace share (panel collapse, last sizes, the preview guards for the
  Part workspace) so the shell keeps no workspace fields of its own, and the
  workspace's dispatch is `WorkspaceState` with `Lend` and `Show`
  (`crates/workspace-kit/src/kinds.rs`). The Part workspace lives in
  `crates/part-workspace` and the Assembly workspace in
  `crates/assembly-workspace`.
- The shell's Undo always goes through `undo`: the Part workspace steps its
  draft, else the data's history, and keeps its rollback across the step.
- The workspace's state is the former `DocState` minus what the shell keeps.
  The shell owns the tab's `Viewport` (it composes plugins from the host and
  the active workspace, draws the shader as the bottom layer and feeds it
  the project view), a workspace reads its plugin state through
  `cx.viewport`.
- Messages nest: `Message::Workspace(WorkspaceMessage)`, which holds a
  message of one workspace's type that only a workspace of that kind takes. Shortcuts first go to the workspace, then to the shell's own
  (tabs, Ctrl+Z, Ctrl+Y, Ctrl+S, Esc, Ctrl+W). F and O stay with the camera
  in the viewport plugin and the Part workspace.
- Section and Measure are shared analysis tools that both workspaces offer,
  since both show a `BuiltModel` (`crates/workspace-kit/src/analysis.rs`,
  `section-measure.md`).

What stays in `cadara` (the shell): the window, the Projects page and its
explorer, search and recents, tabs and the tab strip, the header frame and
its history group (Undo, Redo, Export), the title box with rename and its
menu, autosave, storage, the recovery file, thumbnails, project import and
export, file pickers, the debug driver (it asks the active workspace for
`debug_message` and `debug_dump`), and the `ModelCache` per project.

Moves behind the trait: the toolbar groups, dialogs, the Design tree, the
Parts and Parameters panels, sketch tools, constraints and drafts into the
Part workspace, the insert and joint UI into the Assembly workspace (A5).

Checked against drafting without building it: a drafting workspace returns a
sheet viewport plugin, a Views and Sheets panel, Annotate tools and its own
drafts, reads the designs it shows from the `ModelCache`, and needs nothing
else from the shell. It never hosts or is hosted.

The UI-free tool layer after 0.1 sits below this trait: tools become state
machines a workspace drives, the trait stays the frontend boundary.

### Nested workspaces

```rust
// crates/workspace/src/embedding.rs
pub struct Embedding {
    pub placement: Isometry3<f64>,
    pub mode: DrawMode,
    pub hosting: Option<Hosting>,
    pub in_place: Option<InPlace>,
}
pub enum DrawMode { Normal, Dimmed }
pub struct InPlace { pub host: DataId, pub instance: Uuid }
```

- What editing in place does for the user is in `edit-in-place.md`. It
  is a tab whose `host` is set: the tab's data, document, workspace and
  viewport are the part's, and `Tab::host` keeps the Assembly's (its
  data, document, workspace and viewport with its camera) for Back.
  `Tab::home` is the Assembly's, which the tab strip, the tab's name and
  opening a document go by.
- `Request::EditInPlace { instance }` asks the shell to enter, and
  `Context::in_place` and `ViewContext::in_place` tell the part's
  workspace which placement it edits. The part's workspace keeps its
  saved camera out of it, so Back returns to the Assembly's camera.
- The view has two chains (`ViewportPipeline::set_host`): the Assembly's
  plugins draw `Dimmed` with the edited instance hidden through the
  `Hosting` build, and the part's plugins draw the edited data's
  `InPlace` build, the part with the instance's overrides, in the part's
  own coordinates. The Assembly is moved by the inverse of the
  placement, so picks, the camera and the view cube work in the part's
  coordinates.
- The shell reads the placement from the `Hosting` build each refresh.
  When the joints move the instance, the camera moves with it, so the
  Assembly stays put on screen.
- A `shown` build stops at the open draft's step (`Plan::drafted`), so it
  can't stand in for the other placements or for the joints: with Leg's
  first sketch open it holds no Extrude. While a draft is open in place
  the cache builds the edited data a third way, the draft spliced in and
  every step built to the end, once with the part's own values and once
  per distinct set of effective overrides among its instances, keyed as
  `Build::Overridden` keys them so equal overrides share one. The host's
  build places every instance of the edited data, the edited one too,
  from those, and solves its joints on them (`edit-in-place.md` section
  3.1).
- Outside editing in place every plugin takes an `Embedding` with the
  identity, `Normal` and neither `hosting` nor `in_place`, and `Tab.host`
  is `None`.

## 5. UI

Projects page:
- `+ New document` opens a small menu: `Part` (first, highlighted, Enter
  picks it) with "One part, modeled step by step", and `Assembly` with "Parts
  placed and joined together". The folder and empty-space context menus get
  `New part here` and `New assembly here`. The empty project state shows
  `New part` and `New assembly` pills.
- Document rows show a small kind glyph before the name (cube, two cubes).
- An assembly with inline parts gets a chevron, collapsed by default. Inline
  parts are indented under it with thumbnail and name, their menu has
  `Open`, `Rename`, `Move to own document`, `Delete`. Search and the
  recent documents list them as "Leg in Table".
- Delete of a used document names its users (`ProjectView::users`).
- Pencil marks follow the data with the draft, so an inline part's draft
  marks its own row and tab, not its assembly's.

Assembly tab:
- Header: history group, then Assemble (`New part`, `Insert`, `Joint`,
  `Ground`), then the analysis tools.
- Left column: title box ("Table", small "Assembly"), `Parts` panel (one row
  per instance with pin, error dot and eye, inline parts marked "in this
  assembly", inline parts without instances greyed with `Place`), `Joints`
  panel (one row per joint, glyph per type, hover highlights both snaps,
  error state). No Design timeline, no Parameters panel.
- A Parts row's menu holds `Rename`, `Move`, `Parameters`, `Ground`,
  `Open`, `Edit in place` (`edit-in-place.md` section 1), `Move to own
  document` for an inline part, and `Delete`.
- Parts rows: pin when grounded, `free` for a part no joint or grounding
  holds, an error badge with the reasons as its tip (its own and "Revolute
  1 failed: ..." per failed joint on it), eye, a name and note too long for
  the row ending in an ellipsis with a tip showing them whole. A part with
  nothing modeled yet shows no error dot. With one part placed and no
  dialog open a note under `+ Insert` says that a second part joins them.
- Joints rows: hover shows both snaps and outlines both parts,
  double-click edits, a press selects the row until a press outside the
  rows, a view selection or Esc, and Delete then deletes the joint as one
  undo step. A snap repaired or found by its position draws a warning
  mark, "Snap 1 was found by its position, check it." as its tip and in
  the Joint dialog with Pick again, until that snap is picked again.
- Empty state: "Start with a new part, or insert one from this project" with
  `New part` and `Insert`.
- Insert picker as `assembly.md` section 1, listing Part and Assembly
  documents and an "In this assembly" group with its inline parts. Inline
  parts of other assemblies never show.
- Instance row menu: `Rename`, `Move` (M), `Ground` or `Unground`, `Open`
  (its document tab or its inline tab), `Move to own document` (inline
  only), `Delete`. Double-click opens.

Part tab:
- No Assemble group and no centered empty state: the origin planes and
  the suggestion bar's `Sketch` start the first sketch.
- An inline part's tab is named "Leg (in Table)", its title box shows "Leg"
  with "in Table" below, its title menu adds `Move to own document` and
  `Show assembly`. Rename renames the inline part.

Debug driver messages (group A adds them with the UI): `newdoc[:folder]`
stays Part, `newassembly[:folder]`, `newpart` (inline, in the open
assembly), `owndoc` (Move to own document for the active inline tab),
`opendata:<n>` (the n-th data of the open document). `dump` lists the
active data, its kind, instances with grounding and errors, and joints.

## 6. How it was built (branches)

### Shared types and who defines them first

| Type or trait | Crate | Defined by |
|---|---|---|
| `Document.primary`, `CreateDocument { primary }`, `create_document::<M>`, `primary()`, `kind()`, `module_of`, `owner_of` | `project` | B, `refactor/document-kinds` |
| `LogEntry.scope: Option<DataId>`, `apply_changes_in`, `undo_in`, `redo_in` on `DataId` | `project` | B, `refactor/document-kinds` |
| `DataReferences`, `register_references`, `references`, `reaches`, `users` | `project` | B, `refactor/document-kinds` |
| `move_to_new_document`, `MoveDataError`, replay rules for missing data | `project` | B, `feat/inline-parts` |
| `AssemblyModule`, `Assembly`, `Instance`, `Joint`, `Snap`, transactions, session, drafts, `Sources`, `BuiltAssembly`, `insertable`, `move_to_own_document` | `assembly-module` | C, `feat/assembly-module` |
| `ModelCache`, `Shown` | `model-cache` | C, `feat/assembly-module` |
| `Embedding`, `DrawMode` | `workspace` (own file) | C, `feat/assembly-viewport` |
| `Workspace`, `Context`, `Request`, `Panels`, `History` | `workspace` | A, `refactor/workspace-boundary` |

B and C never import anything A defines. A codes against B's and C's types
once they are merged.

### Group B (`project`, format)

- B1 `refactor/document-kinds` (M): kinds and primary data, per data undo
  scope, references and their queries, the `CLAUDE.md` principle. Call sites
  in `cadara` and the tests change mechanically (`create_document`,
  `apply_changes_in` and friends), nothing else in `cadara`. `DocState::new`
  opens the primary data.
- B2 `feat/inline-parts` core (S): `move_to_new_document`, the replay rules
  for missing data and documents.

### Group C (`modeling-module`, `assembly-module`, `model-cache`, `modeling-workspace`)

- C1 `feat/assembly-module` (L): the crate and its data, transactions,
  session and drafts, the build with joints and sub-assemblies, the solver,
  `model-cache`. The solver and the joint code are copied from
  `modeling-module`, which keeps its old insert and joint steps until C3 so
  `cadara` keeps compiling without C touching it. The parts that need B
  (`DataReferences` impl, `insertable`, the loop rule in the cache,
  `move_to_own_document`) come last in the branch, after B1 and B2 merged.
- C2 `feat/assembly-viewport` (M): `Embedding` and `DrawMode`, the modeling
  viewport plugin takes an `Arc<ModelCache>` and an `Embedding`, `ModelNode`
  reads `ModelCache::shown`, and the nodes that read `ModelingModule` data
  (sketch overlay, reference images, update state) do nothing for other
  data, so the same plugin shows assemblies. Snap picking on instances kept
  `PartRef::Insert(id)` with the instance id until C3.
- C3 `refactor/drop-part-inserts` (S, after A5): delete `Insert`, `Joint`,
  `walk/assembly.rs`, `joint_solver.rs`, `ViewInputs`, `users_of`,
  `ProjectInputs::built`, `PartId::Insert`, `PartRef`, rename
  `Occurrence.step` to `id`, delete `JointGrounding` (`joint_moves`
  replaces it, `joint-alignment.md` section 5). Only
  mechanical call sites in `cadara`. After it the solver exists once.
- Between and after these, `feat/preview-diff` and the cores of
  `pick-fields` and `axis-plane-fields` as planned. `feat/joint-alignment`
  (phase 5) builds on the assembly module.

### Group A (`cadara`)

- A1 `refactor/viewport-messages` and A2 `refactor/doc-state` (no spec,
  running).
- A3 `refactor/workspace-boundary` (L): the trait, `Context`, tabs keyed by
  data, `WorkspaceState` with only the Part workspace, the modeling UI moved
  behind the trait, recovery entries per module (`KeptDraft { data, module,
  draft }`), thumbnails keyed by data.
- A4 `feat/document-kinds-ui` (S, needs B1 and C1): New document kind
  choice, kind glyphs, Assembly documents open the Assembly workspace (empty
  state only at first).
- A5 `feat/assembly-ui` (L, needs C1 and C2): the Assembly workspace
  (Insert picker by `DataId`, instance rows, Move draft with the
  manipulator, Joint dialog and panel, Ground), the Part workspace loses its
  Assemble group and the insert and joint dialogs.
- A6 `feat/inline-parts-ui` (M, needs B2 and C1): New part, inline rows on
  the Projects page and in the Parts panel, "Leg (in Table)" tabs, Move to
  own document, Delete with confirm.

### Merge order

B1, B2, C1 (rebased onto B2 before its last commits), C2, then A3 when it
is ready (it needs nothing from B or C beyond rebasing onto B1's renamed
`project` calls), A4, A5, C3, A6. A1 and A2 merge whenever they finish.
Only C3 waits for A (A5), and nothing in B or C waits for A before it. B1
and B2 stay inside `project` and its call sites, so C1 starts right away on
the parts that don't need them.

### Tests that move

- `modeling-module/tests/joint.rs` to `assembly-module/tests/joints.rs`,
  rewritten on instances. The two own-body cases
  (`an_insert_joins_onto_the_documents_own_body`,
  `a_moving_own_body_stays_and_the_insert_moves`) go, an assembly has no own
  body. `a_snap_on_a_part_inserted_later_fails` becomes "a snap on a removed
  instance fails".
- `modeling-module/tests/insert.rs` to `assembly-module/tests/instances.rs`
  (placement, naming, occurrences, unbuildable source).
  `later_features_leave_the_inserted_model_alone` goes, assemblies have no
  features. The `InstanceTarget::Body` case from `tests/bodies.rs` moves
  there too.
- The joint case in `modeling-module/tests/dependencies.rs` goes,
  assemblies have no step dependencies.
- `modeling-workspace/tests/inserts.rs`: `users_include_...` to
  `project/tests/references.rs`, `inserting_a_user_fails_as_a_cycle` to
  `assembly-module/tests/loops.rs` (with the deterministic rule),
  `nested_inserts_add_up_their_placements` to sub-assemblies in
  `instances.rs`, `editing_an_inserted_document_invalidates_its_users` to
  `model-cache/tests/cache.rs`, `new_inserts_sit_beside_earlier_parts` with
  `placement_beside` into `assembly-module`. The picking and snap tests stay
  in `modeling-workspace` on an assembly fixture (C2).
- `project/tests/undo_redo.rs` document scoped cases become data scoped,
  other `project` tests change `create_document` mechanically (B1).
- New: `project/tests/document_kinds.rs`, `project/tests/move_data.rs`,
  `assembly-module/tests/drafts.rs`, `model-cache/tests/thread_safety.rs`.

## Changes to older specs

The unified documents spec (superseded, removed):
- Options: B (one module with insert and joint steps) is replaced by a
  separate assembly module, as decided.
- Types: `Insert` and `Joint` leave `ModelingOperation`, `Insert.source:
  DocumentId` becomes `Instance.source: DataId`, `PartRef` goes.
- Walk: the part walk no longer places inserts or solves joints, the
  assembly build does, through `Sources` and the `ModelCache`.
- References across documents: cycles fail deterministically at every
  instance on the loop, not at the one where the walk entered.
- Its decisions 1 (extend `ModelingModule`), 8 (joint not above inserts)
  and 9 (insert ignores rollback, now `built` ignores the session) are
  replaced. These stand: references to other documents are live, with
  version pinning later. Inserted fingerprints are in the local frame. An
  instance places a whole document or one body of a part
  (`InstanceTarget`). Deleting a used document is allowed behind the
  confirm dialog. Cross-project inserts stay out of scope.

`assembly.md`:
- Scope: assembly content lives in Assembly documents, not unified ones.
- 1. Inserting: the picker lists documents and the assembly's inline parts,
  greying follows the loop rule.
- 2. Placing and moving: unchanged, the Move draft edits the instance.
- 3. Joints: no timeline rows, joints are rows in the `Joints` panel and
  apply in creation order. Editing a joint no longer rolls back.
- 4. Grounding: "own parts are always grounded" goes (no own parts), the
  first instance is grounded.
- 5. Timeline and Parts panel: replaced by the `Parts` and `Joints` panels
  of section 5. "A sketch on a face of an inserted part" becomes editing in
  place after 0.1.
- 6. First-time user: the empty state offers `New part` and `Insert`.
- Acceptance criteria 2, 6 and 8 change with the panels and the empty
  state, `msg insert:<doc index>` stays.

`projects.md`:
- Project page: `+ New document` asks Part or Assembly, rows show a kind
  glyph, assemblies list their inline parts.
- Document tabs: one tab per data, inline parts as "Leg (in Table)".
- Unified documents: replaced by section 1 and 5 of this spec.
- Decision 4 (no assembly badge): replaced by the kind glyph.
- Acceptance criterion 10: `msg newdoc` opens a Part without the Assemble
  group.

`saved-format.md`:
- Section 2: `LogEntry.document` becomes `scope: Option<DataId>`,
  `CreateDocument` gains `primary`. The format version stays 1 before 0.1,
  old projects stop opening.
- Section 7: recovery entries carry the module of their draft, assembly
  drafts are kept like step drafts.

## Decided questions

Decided as recommended below.


1. Where does the workspace UI code live in 0.1? Recommendation: the trait
   and its types in `crates/workspace`, the Part and Assembly workspaces as
   modules `crates/cadara/src/part/` and `crates/cadara/src/assembly/`. Moving
   them into their own crates also needs the shared UI helpers (number
   fields, pick fields, dialog layout) out of `cadara` first, which fits
   better with the tool layer after 0.1, or phase 8 for build times.
2. Parameters in assemblies: today an insert placement or a joint offset can
   use the document's parameters. Recommendation: plain values with units in
   0.1, assembly parameters later (they need the parameter table outside the
   part module).
   After 0.1: `assembly-parameters.md`.
3. Undo per data: an inline part's tab gets its own undo history, separate
   from its assembly's, and the history follows the part when it moves to
   its own document. Recommendation: yes, as specified. The alternative,
   one history per document, makes Ctrl+Z in the Table tab undo the last
   edit made in the "Leg (in Table)" tab.
