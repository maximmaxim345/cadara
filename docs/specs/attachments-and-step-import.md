# Attachments and STEP import

Goal: projects can hold binary files (attachments), and a STEP file imports
as a new document whose bodies work with every later step. Reference images
build on attachments too.

## Before this spec

How projects were stored and read before, with the names of that time.

- A project is one `Vec<LogEntry>`, serialized as JSON into its `.cadara`
  file. Every commit replays the log into a new `ProjectView`, every
  autosave rewrites the whole file, and in the browser the file is one
  `IndexedDB` record written on every save.
- Storage is a small file API (`storage::fs`): the file system natively, a
  `MemoryFs` mirrored record by record into `IndexedDB` in the browser.
  Thumbnails already live outside the project files, in
  `<projects root>/.library/thumbnails/<document>.png`.
- Export offers a copy of the `.cadara` file, Import copies a picked file
  into the projects root.
- The walk reads other documents through `InsertSource`, implemented over a
  `ProjectView` or a `TrackedProjectView` by `ProjectInserts`.
- STEP export uses `STEPCAFControl_Writer` and writes into a stream, so
  the browser writes it too (Part 3).

## Part 1: attachments

### Decisions

- An attachment is an immutable byte blob identified by its BLAKE3 hash
  (`AttachmentId`, 32 bytes, written as 64 hex digits). The log only ever
  carries the hash. BLAKE3 is fast, pure Rust on wasm, licensed
  Apache-2.0/CC0, and its verified streaming (Bao, used by iroh blobs) lets a
  future peer check a blob chunk by chunk while fetching it.
- Blobs are stored once per projects root, content addressed:
  `<projects root>/.library/attachments/<hash>`. Natively a file, in the
  browser one record of a separate `blobs` object store, keyed the
  same way. A blob is written once and never again, so saves keep writing
  only the log.
- A `.cadara` file copied by hand loses its blobs: the shared store stays
  behind, and the steps using them show the missing file. Export is the
  self-contained way to move a project.
- Nothing is ever deleted. Undo, history and other branches can still
  reference a blob.
- Export always writes a zip with the project file and its blobs, Import
  reads it.

### In `project`

- `ChangeBuilder::add_attachment(bytes) -> AttachmentId` records the bytes
  as a pending change. `apply_changes` moves them into the project's store
  and logs `Change::AddAttachment(id)` in the same entry as the changes that
  reference it, so a document and its file arrive atomically.
- Replay ignores `AddAttachment`: it changes no view state and copies no
  bytes. The entry exists so the project knows its attachments without
  asking modules: loading, export and a future peer read the ids from the
  log (`Project::attachment_ids`, `Project::missing_attachments`).
- `Project` keeps `attachments: Arc<HashMap<AttachmentId, Arc<Attachment>>>`
  (not serialized). `create_view` clones the outer `Arc`, so a view costs
  no copy and keeps a consistent snapshot. Adding a blob copies the map of
  pointers only while views share it (`Arc::make_mut`).
- `Project::insert_attachment(id, bytes) -> Result<(), InsertAttachmentError>`
  puts bytes the log already references back into the store without a log
  entry (reading them from storage now, receiving them from a peer later).
  It rejects bytes that do not hash to `id` and ids the log does not
  reference.
- `fork_replica` shares the store, `merge_remote` takes the union.
- Reading: `ProjectView::attachment(id) -> Option<&Arc<Attachment>>`.
  `TrackedProjectView::attachment` records `AccessEvent::Attachment(id)`,
  whose cache stays valid while the id is present (or absent) in both views.
  The bytes behind an id never change, so presence is all a cache depends
  on. A blob arriving later invalidates the step that missed it.
- `Attachment::memo::<T>(|bytes| ...) -> Arc<T>` computes a value from the
  bytes once per type and keeps it with the attachment (a map keyed by
  `TypeId`), so decoded files survive rebuilds and are freed with the
  project. `project` stays module agnostic: the STEP reader and reference
  images each memoize their own type.
- `Attachment` derefs to `[u8]` and is `Send + Sync`. `tests/thread_safety.rs`
  covers it and `AttachmentId`.

### In `cadara`

- Opening a project requests every id of `Project::missing_attachments`
  from the store and inserts the bytes that arrive. Natively they arrive
  before the open returns. In the browser blobs are never loaded at start
  and never mirrored into `MemoryFs`: each is read from `IndexedDB` when a
  project listing it opens, arrives a few frames later, and the project
  store holds the only copy in memory. A missing or corrupt blob does not
  fail the open: the step that needs it fails with its own error.
- `Autosave` remembers the ids already on disk. Before writing the log it
  writes each new blob, so a crash never leaves a log pointing at an
  unwritten blob. Natively a blob file that exists with the same bytes is
  kept, a corrupt one is replaced. In the browser file writes reach
  `IndexedDB` only once every blob written before them is stored, so a
  failed blob keeps the last saved project file and is retried.
- Export: `Name.cadara` is always a zip holding `project.log` (stored, it
  is deflated already) and `attachments/<hash>` (deflated), also for a
  project without attachments, so
  export has one format. STEP text compresses well, and the archive opens
  with any zip tool. Import accepts that zip, or a plain project file copied
  out of a projects root, and stores its blobs. In the browser, Export
  reads the blobs the project has not loaded yet from `IndexedDB` before
  writing the archive.
- The Projects listing never reads blobs.

### Rejected

- Blobs inside the log or the `.cadara` JSON (base64): every replay, save
  and `IndexedDB` write would copy them, which is the problem to solve.
- A zip or folder as the on-disk project: a zip rewrites all blobs on each
  save. A `.cadara` folder changes how every project is scanned, renamed
  and listed, for no gain the hidden store does not give.
- A store per project (`.Name.attachments/`): every rename and move would
  have to carry it along, and the same file imported into two projects
  would be stored twice. The shared store needs neither, and a hand-copied
  `.cadara` loses its blobs either way (the step shows the missing file).
- SHA-256: equally fine, but without verified streaming for later sync.
- JSON with base64 blobs as the export format: a third larger and
  uncompressed.

Known cost: an open project holds all its blobs in memory.

## Part 2: STEP import

### Import step

```rust
// modeling-module, operation/import.rs
pub struct Import {
    pub attachment: project::AttachmentId,
    pub file_name: String,
    pub placed_as_written: bool,
}
```

`ModelingOperation::Import(Import)`. It has no editable inputs, so it has
no change type. `placed_as_written` is set on every new step and says that
mirrored and scaled parts come in as the file means them (below). The step is named after the file (`bracket.step`). Opening
it shows a read-only dialog with the file name and its size.

### Reading STEP in occara

- `occara::step::read_tree(bytes, &ReadWatch) -> Result<StepTree,
  StepReadError>` gives the products of the file, each once, and where it
  places them: a part with its solids and the count of its loose surfaces, or
  an assembly with its occurrences (name, product, placement, scale).
  `StepTree::flat` holds every solid where the file places it, depth first
  through the assemblies, with the name of its part, which is what an Import
  step shows. `occara::step::read` gives only that list.
- C++ side: `STEPCAFControl_Reader::ReadStream` over the bytes (no file
  system on wasm), transfer into an XCAF document, then one walk over its
  free shapes. A failure is reported as a value, like in the STEP writer.
- A `ReadWatch` counts the percent of the file read and stops the read from
  another thread, while the file is parsed (its first 13 %) and while the
  shapes are made (from 40 % on). Only the step between the two, which makes
  the entities, runs to its end.
- One STEP file is read or written at a time natively, since the kernel's
  translators share unguarded global state. A read waiting for its turn stops
  too. A write during a read doesn't wait for it, since the read may take
  long and the write runs on the drawing thread: the export says "A STEP file
  is being read. Try again once it is read, or stop it."
- Parts that lie in other files are left out and their files named, also when
  such a file lies on this machine, since a project must build the same
  everywhere. No path of a file is looked up on the disk either. A part with
  a shape that refers to another file (a drawing) misses nothing.
- The kernel reads a `cartesian_transformation_operator_3d` without the mirror
  its second axis tells and divides by its scale. The reader rewrites those
  operators in memory before the shapes are made, so mirrored and scaled parts
  come in as the file means them. Their scale and mirror go into the geometry
  of the solids. An Import step saved before `Import::placed_as_written`
  keeps what the kernel read (`read_tree_as_kernel`) and warns: "The file
  mirrors or scales parts and they came in wrong. Import the file again to
  correct them."
- A placement without a name reads as unnamed, where the kernel would name it
  by its id.
- Our native OCCT build already has XCAF (`TKXCAF`, `STEPCAFControl_Reader`
  in `TKDESTEP`), so bodies get product names. The wasm build gets
  `TKDESTEP` and its dependency closure (`TKXSBase`, `TKDE`, `TKXCAF`,
  `TKCAF`, `TKLCAF`, `TKCDF`, `TKVCAF`, `TKV3d`, `TKService`), so native and
  wasm run the same reader and body order and names never differ between
  them. The wasm build turns off `USE_XLIB`, which OCCT would otherwise
  assume for this target. The stripped, gzipped dev wasm grows by about
  2 MB.
- The toolkits need more of the C library than `wasm-libc` had: number
  parsing (`strtol`, `strtod` and friends, `atoi`), the printf family (one
  formatter on top of Rust's float formatting), `gettimeofday` and
  `localtime`. File system, user, host and dynamic loading calls are stubs
  returning C's failure values, since reading STEP from memory never uses
  them.
- Part names that OCCT's own writer puts on unnamed parts ("Open CASCADE
  STEP translator …") count as no name, so files without names import
  numbered.
- `BRepAlgoAPI_Defeaturing` is in `TKBO`, which both builds already link.
  Direct edits stay out of scope.

### Walk

- `apply_import` reads the attachment, decodes it, and adds each solid as a
  new body next to the existing ones, never fused (like Extrude New body).
- Errors are a typed `ImportError` in `WalkError`: the file is missing from
  the project, it is not a readable STEP file, it holds no solids, or its
  parts all lie in other files, which the error names. Free
  shells and faces are left out with a `StepWarning`.
- A warning also names the files with parts this one leaves out.
- Decoding goes through `Attachment::memo`, since every rebuild of the
  document (each drag, each edit) would otherwise parse the file again. The
  walk copies the cached shapes before using them, since meshing writes into
  a shape.
- The walk gets attachments through the trait `ProjectInputs`
  (`attachment(id)`, `modeling-module/src/inputs.rs`), which the model cache
  implements. `NoProject` builds a model without a project.

### Naming

```rust
NameTag::Imported { body: u32, index: u32 }
```

- `body` is the solid's position in the file's solid list (the traversal
  above), `index` the position of the face, edge or vertex in that solid's
  `TopExp::MapShapes` order for its kind. `step` is the Import step.
- Names otherwise never encode B-Rep indices. Here the indices are the
  identity: the input is fixed by its hash, and the same bytes always read
  to the same topology. An OCCT upgrade that reorders it is caught by the
  existing fingerprint repair.
- `BodyId` seeds come from these names, so each imported body keeps its
  identity, and later steps track the names through their kernel history
  as for any other face.
- Bodies get a `label` from the STEP part name, kept while later steps
  change the body, like the part number. The Parts panel shows the user's
  name, else the label, else `Part N`. Repeated names stay as they are.
  Colors and assembly structure are ignored.

### UI

- Project page: `Import STEP…` in the Project card under `Export project…`,
  and in the page and folder context menus. A file picker (`.step`, `.stp`), natively through
  `rfd`, in the browser through `ui::upload::pick`.
- The file is read before the project changes, natively on a thread and on
  the web in the project's Web Worker (`Replica::read`), so the app stays
  usable. After 0.3 s a notice at the bottom of every page counts it,
  "Reading gearbox.step, 40 %", with `Stop`, which leaves the project as it
  was. Several files can be read at once, each with its notice. A folder
  moved or renamed meanwhile still gets the file.
- A file that can't be read or holds no solids adds nothing. The file banner
  says "Importing notes.step failed." and why.
- Once read, one change creates the attachment, a document named after the
  file stem (numbered when taken) in the folder shown when it was picked, its
  Design data and the Import step (`model_io::step_import::add_document`,
  which the shell's `crates/cadara/src/step_import.rs` calls). Like
  `+ New document`, it opens in a tab and the camera fits the bodies, unless
  the user went to another page meanwhile, where a banner says "gearbox.step
  was imported into Winch."
- The file is not read again for the first build:
  `ChangeBuilder::add_shared_attachment` adds the attachment with what was
  read from it, and the worker keeps the last three files it read, each
  until the change that adds it arrives. A file stopped while it waits
  behind a build is never read.
- In the browser a worker that runs out of memory on a file fails its import
  only, and the builds waiting behind it go to a new worker.
- Debug driver: `msg importstep:<path>` imports a file into the shown
  project and folder without the picker, `msg stopread` presses `Stop` of the
  oldest read, and `dump` and `shot` wait for files being read.

### Verification

A small STEP file written by our own export (unnamed parts, so numbered),
plus `occara/tests/data/bracket.step`, an assembly written by OCCT's XCAF
writer with named parts. The occara test reading it also runs on wasm
(`cargo make test-wasm`).
Screenshots of the imported bodies in the Parts panel, a sketch on an
imported face with a subtracting extrude, and checks of fillet, chamfer,
project edge, measure, section, export, insert into another document and a
joint on an imported body.

## Part 3: STEP export in the browser

- The Export dialog offers STEP in the browser as on the desktop and opens
  on it, so the note "STEP export needs the desktop app." goes away.
- Export downloads `<document>.step` and the notice reads "Downloading
  Untitled 1.step", as for STL and 3MF. The file is the one the desktop
  writes (`occara::step::write`): the same product names, assembly
  structure and millimeters.
- The page's thread writes the file from the model the build worker sent,
  like STL and 3MF, so the page waits until it is written (about 0.1 s for
  a 900 KB file on the first export, 0.06 s after, in headless Chromium on
  a Mac). Like STL and 3MF it refuses a model still building.
- Nothing new is stored.
- The file ends in `.step`, as on the desktop.
- Left out: writing in a web worker and a progress indicator. Colors and
  other STEP options are left out on the desktop too.

## Out of scope

- Garbage collection of blobs.
- Fetching missing blobs from a peer.
- Replacing the file of an Import step, re-import of a newer revision.
- Direct edits (delete face, defeaturing), colors, importing assemblies as
  inserted documents, IGES, STL and other formats.
- Importing STEP into an existing document from its toolbar.
