# Attachments and STEP import

Goal: projects can hold binary files (attachments), and a STEP file imports
as a Part whose bodies work with every later step, or as an Assembly with a
Part for each part of the file. An STL file imports as a solid (Part 6).
Reference images build on attachments too.

## Before this spec

How projects were stored and read before, with the names of that time.

- A project is one `Vec<LogEntry>`, serialized as JSON into its `.cadara`
  file. Every commit replays the log into a new `ProjectView`, every
  autosave rewrites the whole file, and in the browser the file is one
  `IndexedDB` record written on every save.
- Storage is a small file API (`storage::fs`): the file system natively, a
  `MemoryFs` mirrored record by record into `IndexedDB` in the browser.
  Thumbnails already live outside the project files, in
  `<projects root>/.library/thumbnails/<project folder>/<data>.png`,
  `<data>-<branch>.png` on another branch than Main.
- Export offers a copy of the `.cadara` file, Import copies a picked file
  into the projects root.
- The walk reads other documents through `InsertSource`, implemented over a
  `ProjectView` or a `TrackedProjectView` by `ProjectInserts`.
- STEP export uses `STEPCAFControl_Writer` and writes into a stream, so
  the browser writes it too (Part 5).

## Part 1: attachments

### Decisions

- An attachment is an immutable byte blob identified by its BLAKE3 hash
  (`AttachmentId`, 32 bytes, written as 64 hex digits). The log only ever
  carries the hash. BLAKE3 is fast, pure Rust on wasm, licensed
  Apache-2.0/CC0, and its verified streaming (Bao, used by iroh blobs) could
  let a peer check a blob chunk by chunk while fetching it. Today a peer
  checks the hash once it holds the whole file.
- Blobs are stored once per projects root, content addressed:
  `<projects root>/.library/attachments/<hash>`. Natively a file, in the
  browser one record of a separate `blobs` object store, keyed the
  same way. A blob is written once and never again, so saves keep writing
  only the log.
- Copying only a project folder leaves the shared attachment store behind.
  Steps that need those files show them as missing. Use `Export project…`
  to move the project with its available attachments.
- A blob stays as long as a log names it, since Undo, history and other
  branches can still reference it. What no log names any more is removed
  (below).
- Export always writes a zip with the project file and its blobs, Import
  reads it.

### In `project`

- `ChangeBuilder::add_attachment(bytes) -> AttachmentId` records the bytes
  as a pending change. `apply_changes` moves them into the project's store
  and logs `Change::AddAttachment(id)` in the same entry as the changes that
  reference it, so a document and its file arrive atomically.
- Replay ignores `AddAttachment`: it changes no view state and copies no
  bytes. The entry exists so the project knows its attachments without
  asking modules: loading, export and a peer of a live session read the ids
  from the log (`Project::attachment_ids`, `Project::missing_attachments`).
- `Project` keeps `attachments: Arc<HashMap<AttachmentId, Arc<Attachment>>>`
  (not serialized). `create_view` clones the outer `Arc`, so a view costs
  no copy and keeps a consistent snapshot. Adding a blob copies the map of
  pointers only while views share it (`Arc::make_mut`).
- `Project::insert_attachment(id, bytes) -> Result<(), InsertAttachmentError>`
  puts bytes the log already references back into the store without a log
  entry, read from storage or received from a peer.
  It rejects bytes that do not hash to `id` and ids the log does not
  reference.
- `Project::hold_attachment(bytes) -> AttachmentId` puts a file into the store
  without logging it, so views, previews and the web worker read it like any
  other. `Project::attachments` leaves it out, so it is neither saved nor
  exported nor shared until `add_attachment` adds it. A font opened in the Text
  dialog waits there until its sketch is accepted (`sketch-text.md`).
- `fork_replica` shares the store, `merge_remote` takes the union.
- Reading: `ProjectView::attachment(id) -> Option<&Arc<Attachment>>`.
  `TrackedProjectView::attachment` records `AccessEvent::Attachment(id)`,
  whose cache stays valid while the id is present (or absent) in both views.
  The bytes behind an id never change, so presence is all a cache depends
  on. A blob arriving later invalidates the step that missed it.
- `Attachment::memo::<T>(|bytes| ...) -> Arc<T>` computes a value from the
  bytes once per type and keeps it with the attachment (a map keyed by
  `TypeId`), so decoded files survive rebuilds and are freed with the
  project. Threads asking for it at once wait for one to compute it, so parts
  of one file that build at the same time read it once. `project` stays
  module agnostic: the STEP reader and reference images each memoize their
  own type.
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
- Export: `Name.hinagata` is always a zip holding `project.log` (stored, it
  is deflated already) and `attachments/<hash>` (deflated), also for a
  project without attachments, so
  export has one format. STEP text compresses well, and the archive opens
  with any zip tool. Import reads only `project.log` and files named
  `attachments/<hash>` from the zip. It skips other entries without
  unpacking them. Each file it reads must have the length the zip gives
  and pass its checksum before any blobs are stored. Natively a thread reads,
  unpacks and compresses it. After 0.3 s a notice says "Reading
  Winch.hinagata" with `Cancel`, and Esc on the Projects page cancels it too.
  Nothing is written before all of the file is read, so a canceled import or
  a closed window leaves nothing behind. The project then opens, unless the
  user switched to something else. In that case a banner says "Imported
  Winch. Open it from the Projects tab." In the browser the page reads
  the file (web.md). There, Export
  reads the blobs the project has not loaded yet from `IndexedDB` before
  writing the archive.
- The Projects listing never reads blobs.

### What was read from a large file

Reading a STEP file of 49 MB takes 9 s, and loading what was read from it as
the kernel's own bytes 0.2 s. So a session keeps what it read, and the next
one that opens the project loads it (`import::unkept`, `kept.rs` of
`modeling-module`):

- It lies in `<projects root>/.library/reads/<hash>`, named like the file. In
  the browser it is a record of a database of its own, `cadara-cache`.
- It is written like a thumbnail (`Store::write_cached`): once, and a failed
  write is logged and lost, for example when the space the page may use is
  full. No save, no import and no closing page waits for it, and since
  another database holds it, not even while it hangs. A project waits at most
  2 s for what was kept of its files.
- Files of 1 MB or more get one, once a project holds them. A smaller file
  reads in a fraction of a second.
- It is a cache. It starts with its format and a hash of the reader's own
  source and the kernel's commit (`occara::step::READER`) and the hash of the
  file, then a hash of the rest. One of another version of the reader, of
  another file or a damaged one is dropped, the file is read as before, and a
  new one takes its place. Nothing tells the
  user, and deleting the folder only costs time.
- `Store::request_blob` reads it with the file, `Attachment::keep_read` holds
  it until a step asks for the file, and `ViewChanges` carries it to the web
  worker with the file. The worker posts what it read back once it answered
  the build, so the page stores it and hands it to a worker that replaces
  this one.
- Neither the log nor a `.hinagata` archive holds it. The first session with an
  imported archive reads its files.
- The sweep below deletes it when its file is gone from the store.

### Files nothing uses

A log is never shortened, so a blob is unused only when its project was
deleted, or an import stored it and its log was never saved. Once per start,
in the background (`storage::unused::sweep`):

- The ids are collected from every project log, backup, recovery file and file
  of entries that wait beside a log in the projects folder, wherever a 64
  digit id stands in one. If a file or
  folder there can't be read, as a project saved by a newer version or a
  link to a drive that is not connected, nothing is removed. A link to an
  empty folder counts as such a drive.
- An unused blob stored more than a day ago moves to `.library/unused/`,
  where it is deleted after 30 days. A project that asks for it before gets
  it back, as one restored from the system's Trash. After the 30 days it
  shows the file as missing. The same holds for a project folder moved out
  of the projects folder: brought back later than that, its imported files
  are gone. `Export project…` writes a `.hinagata` file that holds them, so
  that is how to put a project away.
- The day protects a blob another window has stored just before its log. An
  import that finds its blob in the store already renews the date. A date
  that can't be read or lies ahead of the clock counts as new.
- In the browser an unused blob stays where it is, and the time a sweep first
  found it unused is noted in an empty file of its name in `.library/unused/`
  of the `files` store. It is deleted 30 days after that. The date it was
  stored is an empty file at its own path. `storage::fs::sweep_unused` reads
  and deletes in one transaction, past the mirror of the tab, so what another
  tab saved counts. A blob an older build stored without a date gets one
  first. Without a blob older than a day it reads no log at all.
- A project another window or tab deleted while it is open here is written
  again by the next edit, and its blobs with it (`Autosave`).
- Nothing tells the user of it. The desktop app logs each file that is moved
  or deleted and where it went, the browser how many.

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
    /// `None` for every solid of the file, where the file places it.
    pub part: Option<FilePart>,
    /// The names of its faces, edges and vertices once the file was replaced (Part 4).
    pub names: Option<project::AttachmentId>,
    /// STEP, or STL with its unit (Part 6).
    pub format: FileFormat,
}

/// A part of a file, found by its name.
pub struct FilePart {
    pub product: String,
    /// How many parts of the same name come before it in the file.
    pub nth: u32,
    /// 1 unless the file scales it, below 0 when the file mirrors it.
    pub scale: Scale,
}
```

`ModelingOperation::Import(Import)`. Its only edit is a new file
(Part 4). `placed_as_written` is set on every new step and says that
mirrored and scaled parts come in as the file means them (below). The step
is named after the file (`bracket.step`). Opening it shows a dialog
with the file name, its size, the part it takes and `Replace file…`.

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
- One STEP file is read or written at a time in a process, since the kernel's
  translators share unguarded global state. A read waiting for its turn stops
  too. A write during a read doesn't wait for it, since the read may take
  long: the export says "A STEP file is being read. Try again once it is
  read, or stop it." The desktop app reads in other processes (below), so its
  exports never meet that.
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
  mirrors or scales parts and they came in wrong. Use Replace file… with the
  same file to correct them."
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
  Delete face is in `delete-face.md`.

### A damaged file

One line missing from a STEP file can crash the kernel, and a crash ends the
process it happens in. Such a file fails its import or its step, and the app
goes on. This holds for every way a file is read: an import, `Replace file…`,
an insert into an Assembly, the build of a part somebody else changed, a
thumbnail and an export, and also for a file the app wrote itself.

- The desktop app starts itself once more for each STEP file it reads
  (`model_io::step_reader`). The child gets the bytes, reads them and sends back
  what it read, as the bytes a session keeps of a large file (Part 1). The app
  loads those and never gives a file to the kernel's STEP reader. A healthy file
  gives the same bodies and names as before. Starting the child takes about 0.1 s.
- What was read, or that the file is damaged, stays with the attachment, so a
  rebuild starts no child. A large file starts none in a later session either, since what
  was read from it was kept.
- When the child crashes, the step and the import say "The imported file can't be
  read and is probably damaged. Export it again from the program it comes from."
  An import says before it which file failed. The step keeps its file, so
  `Replace file…` takes a better one.
- Other damaged files keep the kernel busy for good. A child whose percent stands
  still for 30 s, and 2 s more for each MB of the file, is ended: "Reading the imported file took too long and was stopped."
  Time the computer sleeps doesn't count. `Stop` of an import ends the child at once.
  `Stop` of a build leaves the step out at once, but its child reads on until it
  is done or its time is up, since another part may wait for the same file.
- A file can give numbers no shape can have, such as after a number too large to
  hold, or ones above 1e11 (in mm, which is 100,000 km), with which a build can
  take all memory or crash. The largest map coordinates, those with the zone
  number in front, reach 6.1e10. The limit is part of what saved projects rely
  on (`saved-format.md` section 11). The child looks at every number a solid
  holds: its points, curves and surfaces of every kind, curves on surfaces,
  triangles and placements. A body with such a number is damaged and left out
  alone, the others of its part come in as usual. So is a part the kernel can make
  no solid of. The import and the step say
  which part lacks how many: "Bodies of the file were left out, as their geometry
  is broken or beyond 100,000 km: Wheel, Gearbox (1 of 3 bodies). Move them
  closer to the origin or export the file again in the program it comes from." A
  part without a count lacks all its bodies. In an Assembly it is a Part document
  whose step fails with "Nothing can be imported, as the geometry is
  broken or beyond 100,000 km. …". So does
  the import of a file all of whose parts are damaged. The kernel's own check of
  a shape (`BRepCheck`) refuses no part, since shapes that work well can fail
  it.
- A part or assembly whose placement holds such a number lies at the origin of
  the assembly that places it, not turned, mirrored or scaled. The import and a
  step for the whole file say so: "Parts of the file lie at the origin of their
  assembly, as a number in their placement is broken or beyond 100,000 km:
  Wheel. …". A step for that part alone never uses the placement. Placements
  that only together lead beyond the limit leave the part without a shape in a
  step for the whole file. The import dialog doesn't offer One Part when that
  leaves no body at all, and an open Part refuses the file.
- A part the file scales is checked again once it is scaled. So one far away can
  come in at its own size and be left out of the step that makes it larger.
- A pick on a body that was left out is lost, and the step holding it says so. It
  never moves to another body that lies there, which a pick on a face that is gone
  may do with a warning (`naming.md`). The same holds when the whole step brings in
  nothing, as its file is damaged or took too much time or memory to read.
- Up to four files are read at once, as long as together they need no more than a
  quarter of the memory of the computer, counting 64 MB and 12 times its size for
  each file, or what its last read took since the app started. One that needs more is
  read alone. The others wait in the order they came, so small files also wait behind
  a large one that waits. Without that order small ones could hold it up for good.
- When the system ends a child, as it does when memory runs out, the message is
  "Reading the imported file was cut off, most likely because memory ran out.
  Close other programs, then import or open it again." This says nothing about the
  file, so it is not saved, but the app remembers it: a change of the part doesn't
  read the file again. Importing the file and opening the part in a tab again do.
- A child that can't be started, or one of another version after an update
  replaced the app's file while it ran, gives "Hinagata could not start reading
  the imported file. Close Hinagata, open it again and retry." It is not kept
  either. The app never reads the file itself instead.
- On macOS and Linux the app may be moved while it runs, as from Downloads to
  Applications, and still reads files. On Windows it has to be opened again.
- A child ends when the app does. What it answers may take 1 GB, or a quarter of the
  memory of the computer where that is more, and a child that answers more or nonsense
  is ended. The limit only stops a child that went wrong: a small file that
  places a mirrored part many times gives a large answer, since each placement is a copy.
- In the browser the worker of the project reads the file. When that crashes, the
  import says "The browser could not read it. It may be damaged, or too large for
  the memory a page gets." A step that ends the worker twice is left out
  (`pending-nodes.md`, "Stopping a build").
- A damaged file the kernel reads can still trouble the app later. A build that
  never ends has `Stop`, and one that crashes ends the app, whose next start leaves
  the step out (`pending-nodes.md`, "Stopping a build" and "After the app closed
  during a build"). A crash in an export has no such net. Of 4600 altered files
  about 1000 ended or hung their reader. Fillets, offsets and a STEP export of the
  others crashed for 40, all with points that are no numbers, which the reader
  refuses now. With one odd number in a file, no model of a part the reader took
  crashed or took all memory. But a build, a later fillet or an offset can still take
  minutes or never end on a shape that a large number skewed, such as a spline with one
  point 10 km away. Other files that crash may exist.
- Only STEP files go through the kernel's reader. STL files, images, DXF files
  and fonts are read by Rust code, which reports a damaged file.

### Walk

- `apply_import` reads the attachment, decodes it, and adds each solid as a
  new body next to the existing ones, never fused (like Extrude New body).
- Errors are a typed `ImportError` in `WalkError`: the file is missing from
  the project, it is not a readable STEP or STL file, it is damaged (above), it
  holds no solids, its parts
  all lie in other files, which the error names, or it lacks the step's part.
  Free
  shells and faces are left out with a `StepWarning`.
- A step for the whole file also warns which files hold parts this one leaves
  out.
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
  A body shows the color the file gives it (`materials.md`, Import).
- With `part` set, `body` counts the solids of that part only, which lie where
  the part has them, not where the file places it.

### UI

- Project page: `Import STEP or STL…` in the Project card under `Export project…`,
  and `Import STEP or STL here…` in the page and folder context menus. A file
  picker (`.step`, `.stp`, `.stl`), natively through
  `rfd`, in the browser through `ui::upload::pick`.
- The file is read before the project changes, natively on a thread and on
  the web in the project's Web Worker (`Replica::read`), so the app stays
  usable. After 0.3 s a notice at the bottom of every page counts it,
  "Reading gearbox.step, 40 %", with `Stop`, which leaves the project as it
  was. Several files can be read at once, each with its notice. A folder
  moved or renamed meanwhile still gets the file.
- A file that can't be read or holds no solids adds nothing. The file banner
  says "Importing notes.step failed." and why.
- A file that places several parts asks first how to import it (Part 3).
- Otherwise, once read, one change creates the attachment, a document named after the
  file stem (numbered when taken) in the folder shown when it was picked, its
  Design data and the Import step (`model_io::step_import::add_document`,
  which the shell's `crates/cadara/src/step_import.rs` calls). Like
  `+ New document`, it opens in a tab, starts in the unit of new
  documents (`design-panel.md`) and the camera fits the bodies, unless
  the user went to another page meanwhile, where a banner says "gearbox.step
  was imported into Winch."
- The file is not read again for the first build:
  `ChangeBuilder::add_shared_attachment` adds the attachment with what was
  read from it, and the worker keeps the last three files it read, each
  until the change that adds it arrives. A file stopped while it waits
  behind a build is never read.
- A new file is also deflated where it is read (`Attachment::keep_deflated`), so
  saving the project doesn't stop the view for it.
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

## Part 3: a STEP file as an Assembly

### Dialog

Once a file that places more than one part is read, a dialog on the page of
its project asks what it becomes, before the project changes:

```
┌ Import gearbox.step ───────────────────────┐
│ Import as  [ Assembly | One Part ]         │
│ 14 parts, placed 37 times, 2 subassemblies │
│ Size 212 x 140 x 96 mm                     │
│ 3 loose surfaces are left out.             │
│ Makes the folder "gearbox" with 14 Parts   │
│ and 3 Assemblies.                          │
│                    [ Cancel ] [ Import ]   │
└────────────────────────────────────────────┘
```

- The size shows a file with wrong units before it is in the project.
- `One Part` makes one Part with every body, as for a file with one part, and
  the last line says how many.
- A size below 1 mm shows its first digit that isn't 0 ("0.04 mm"), so a
  file read in the wrong unit is seen.
- Parts in other files are named as left out.
- A long file name breaks into lines within the dialog.
- With more than 200 different parts the dialog opens on `One Part`, and
  `Assembly` says "412 different parts. As an Assembly this will be slow.",
  since every part becomes a document.
- On Phone it is a bottom sheet. Enter imports, Esc cancels.
- When the user went elsewhere or opened a Delete or Copy to project dialog
  while the file was read, no dialog covers what
  they do: a notice says "gearbox.step is ready to import." with `Import…`,
  which goes to the project's page and opens the dialog, and `Cancel`. A
  second file waits in such a notice until the dialog of the first is closed.

### What it makes

- One change makes a folder named after the file (numbered when taken) in the
  folder shown when it was picked, a Part for each part of the file and an
  Assembly for each assembly of it (`model_io::step_import::add_assembly`).
  All of them read the one attachment. It is one entry in the project's own
  undo history. The top Assembly opens in a tab.
- A part or assembly the file places several times is one document with
  several instances. Copies a program wrote as separate parts stay separate.
- Every instance is grounded, since the file has no joints and the first drag
  would pull the assembly apart. `assembly.md` section 3 offers `Unground`
  when a joint needs it.
- Documents are named after the file's products, numbered when the project
  has a document of that name. A nameless one is "Part 3" or "Assembly 2",
  counted in the order of the file. An instance takes the name of its
  placement, unless that is the part's own name, where it follows the Part.
- The top Assembly is the file's own when the file places one assembly
  unmoved, else one named after the file placing what the file does.
- An instance can't mirror or scale, so a part the file mirrors or scales is
  a Part of its own, "Bracket (mirrored)" or "Bracket (scaled)", with
  `FilePart::scale`. An assembly it mirrors or scales gets one of its own the
  same way, with such parts in it.
- A part without solids gets no document, nor does an assembly of only such
  parts.
- A Part whose part of the file has loose surfaces warns on its Import step
  that they are left out. The files the import lacked are saved with the
  top Assembly (`ImportedFile::missing_files`), and its Parts panel says below
  the parts "Left out, since they lie in other files: wheel.step", since no
  step stands for them.
- The Assembly keeps which file it came from (`Assembly::files`) and each
  instance where the file placed it (`Instance::origin`), for replacing the
  file later. Moving an instance leaves its `origin` as it was.
- Debug driver: `msg stepimport:assembly`, `part`, `accept`, `cancel` and
  `open` (`docs/debug-driver.md`).

### Into an open document

- `Import` in the Create group of a Part asks for a file, reads it under the
  same notice as above and adds an Import step where the history marker
  stands, which moves past it. A file with several parts comes in as bodies
  without asking, since a Part places nothing.
- `From file…` in the Insert dialog of an Assembly closes it and asks for a
  file. A file with one part makes a Part, a larger one asks as above, on the
  page of the Assembly, and its last line ends in "placed here once". The new
  Part or top Assembly is placed once, beside the parts already there, and
  grounded when it is the first. When the Assembly still builds, it is placed
  once that is done. The new documents go into the folder of the Assembly.
- `Import…` in the notice goes to the document. It leaves History and a part
  edited in place, where no dialog can show.
- Either is one entry of that document's undo history, so one Undo takes the
  step, or the instance with the new documents, back.
- `Stop`, a file that can't be read and `Cancel` leave the project as it was.
  There is no draft to accept: nothing about the step could be set in one.
- The user may go on while the file is read, also with a dialog open, whose
  draft stays as it is. The dialog of a file with several parts waits in the
  notice until that one closed. When the user went to another page, a banner
  says "motor.step was imported into Winch."
- Once built, the view pans the new bodies out from under the panels, and
  zooms out when they don't fit.
- Debug driver: `msg importinto:<path>` imports into the document on screen
  without the picker, `msg insert:file` presses `From file…`.

## Part 4: a new file for an Import step

A supplier sends revision B. The step takes it, and later steps keep what they
use of the part wherever it is still the same.

### Dialog

`Replace file…` is a button in the dialog of an Import step and an entry of its
row menu in the Design tree. It asks for a STEP file, reads it like Part 2 with
"Reading gearbox_revB.step, 34 %" and `Stop` in the dialog, and compares:

```
┌ Import ────────────────────────────────────┐
│ File: gearbox_revB.step (4 MB)             │
│ was gearbox.step                           │
│ Part  [ Housing                          ] │
│ 214 of 220 faces kept                      │
│ 6 changed or gone, 9 new                   │
│ [ Replace file… ]                          │
│                    [ Cancel ] [ Accept ]   │
└────────────────────────────────────────────┘
```

- Nothing is saved and the view keeps showing the old file until Accept, which
  waits until the comparison is done. It writes one change with the file, its
  names and the step, so one Undo brings the old file back. Undo in the open
  dialog drops the new file, and Esc keeps it like any other change.
- `Part` shows for a step that imports one part. It holds the part of the same
  product name and `nth`, else the only part the new file has
  (`Outline::counterpart`). Without either it is empty, Accept is off and a
  line asks for the part that takes its place. Pressing it lists the parts of
  the new file. A mirrored or scaled part stays mirrored or scaled.
- A step still named after its file takes the name of the new one.
- "Nothing lies where it lay. The file may use another origin." when no face is
  kept. Accept stays on, and nearly every pick of the part asks again.
- A file that can't be read or holds no solids says so in the dialog, which goes
  on with the old file.
- A part that was damaged in the old file ("A damaged file" in Part 2) keeps no
  new file out. It has no faces to compare, so the dialog says "Damaged in the
  file before, so not compared: Wheel. Steps and joints that use their faces or
  edges say so and need a new pick." A part that lacked only some of its bodies
  is named with their number, as in the warning. The body stays the same one when
  its place or its part name pairs it (below).
- A new file that would leave the step without any body "can't be used", with
  the reason. One that lacks some of the bodies can, and the step says so.
- When someone else replaces the file while the dialog is open, it compares
  again with what they left.
- Two people replacing at once: the later change wins as a whole
  (`ImportChange::ReplaceFile`), so the file of one never meets the names of the
  other. Their new faces have different numbers, so a pick on a face only one of
  them has asks again in the merge. The name of the step is a change of its
  own, so it may be the name of the other file.

### Names

A position in one file says nothing about another file. So the names of the new
part are compared once, when the file is replaced, and saved
(`import::compare`, `ImportNames`).

- A face keeps its name when it is surely the same: each of the two lies on the
  surface of the other within 1e-5 mm, both face the same way, they overlap, and
  no other face of either file does (`occara::matching::Matches`). A hole through
  a face, a longer edge or a chamfer beside it therefore keep it. Two exports of
  one unchanged model by the kernel differ by less than 1e-12 mm.
- An edge keeps its name with the same curve and ends, else as the only edge
  between two kept faces. An edge without a length, like the tip of a cone,
  keeps it at the same point of a kept face. A vertex keeps it at the same
  point.
- Everything else gets a number the step doesn't have: they start at a random
  one from 2^31 on, above every position, drawn again while they would meet
  one the step has.
- Bodies pair by the most kept faces, then, for one that is damaged in either
  file, by their place among the others when both files list bodies of the same
  names, then by a part name only one of each file has. A body keeps its `BodyId`, and with it its name and part number, also
  when the face it was known by is gone (`BodyNames::seed`). So a body that was
  damaged in the old file is itself again in the repaired one. When several
  bodies left over have the same part name, as those of one part do, or none,
  nothing tells which is which, and they are new bodies.
- A pick whose name is gone is repaired by its neighbors or its place with a
  warning and `Looks right`, else it asks for `Pick again` (`naming.md`).

| Change in the new file | What happens |
|---|---|
| None, or its faces in another order | everything kept |
| A hole through a face | the face is kept, the hole is new |
| A wall 2 mm further out | its face and edges ask or warn, the rest is kept |
| A face split in two | two candidates, so it asks or warns |
| A body gone | steps on it ask, the others are kept |
| Another origin | the dialog says so, picks ask |

- `Import::names` refers to an attachment of its own (JSON with runs of body,
  first number and count), since the names of a part with 60,000 of them would
  put 700 KB into the log. A step without it names by position, as before. So
  does one whose new file has every name where its position puts it.
- They are saved because comparing again would make the comparison part of the
  format: a better one in a later version would rename faces in old projects.
- Names saved for a file with other bodies, faces, edges or vertices fail the
  step rather than name the wrong ones.

### A new file for an Assembly

The title menu of an Assembly imported from a file has `Replace file…`. It reads
the new file like Part 2, compares every part and shows:

```
┌ Replace file ──────────────────────────────┐
│ File: gearbox_revB.step (4 MB)             │
│ was gearbox.step                           │
│ 9 parts unchanged, 2 changed, 1 new, 1 gone│
│ 3 placements new, 2 moved, 1 gone          │
│ 1 part you moved or joined stays here.     │
│ No longer in the file, checked to remove   │
│ [x] Spacer, placed 2 times                 │
│ [ ] Cover, used in Winch                   │
│ Has a file of its own, check to take the   │
│ new one                                    │
│ [ ] Plate keeps plate_v2.step              │
│                    [ Cancel ] [ Accept ]   │
└────────────────────────────────────────────┘
```

- Accept waits until every part is compared. It writes one entry of the undo
  history of this Assembly, with the new parts, the new placements and what
  goes, so one Undo brings all of the old file back.
- Parts and nested Assemblies pair by product name, `nth` and scale
  (`model_io::step_import::replace::Plan`). A paired part takes the new file as
  its own `Replace file…` would, also one whose file was replaced alone. A
  renamed part is one gone and one new.
- Parts damaged in the old file or in the new one don't keep the others from
  taking it. The dialog names both kinds. A file that leaves every part without
  a shape is refused.
- A part the user gave a file that names it differently keeps that file. The
  dialog lists it, "Plate keeps plate_v2.step", with a box to take the new file
  instead, off by default. When that part can't be compared, the box can be
  unchecked again.
- Each Assembly is compared with the file it has itself, so a nested one whose
  file was replaced alone gets nothing twice.
- Placements pair within one Assembly of the file and one part: first those in
  the same place, then those of the same occurrence name in the order of the
  files. So a screw taken out of the middle of a row leaves the others alone. The
  place of one before is where the file put it when it came in
  (`FileOrigin::placement`), also when a broken placement reads as the origin now.
- An instance the file places elsewhere goes there. One the user moved or joined
  stays (`FileOrigin::placement` against `Instance::placement`).
- A new part gets a Part in the folder of the Assembly, a new placement a
  grounded instance. One the user removed does not come back, also when it was
  the last of its part.
- What is gone is listed. It is checked for removal when nothing uses it, else
  the line says why: another document places it ("used in Winch"), its Part or
  Assembly was changed ("changed here"), or an instance was moved or joined
  ("moved or joined here"). What stays keeps the old file and its instances no
  longer belong to a file. What an Assembly places stays while that Assembly
  stays, also when another one placing it goes, unless you check it yourself
  after that.
- A nested Assembly can take a new file alone: it uses the assembly of its name in
  it, also when it was replaced alone before, and "It has no assembly named
  "Leg"." when there is none.
- When the project changes while the dialog is open, it plans again.

### On the web

The project's worker reads and compares (`Replica::compare`). The page sends it
what changed in the project, the imports and the new file, once for all parts of
an Assembly. Without a worker the page does it itself.

Debug driver: `msg replacefile:<path>`, `msg replacefile:drop` and
`msg replacepart:<n>` for a step, `msg replaceassembly:<path>` and
`msg stepimport:gone=<n>` for an Assembly (`docs/debug-driver.md`).

## Part 5: STEP export in the browser

- The Export dialog offers STEP in the browser as on the desktop, so the note "STEP export needs the desktop app." goes away.
- Export downloads `<document>.step` and the notice reads "Downloading
  Untitled 1.step", as for STL and 3MF. The file is the one the desktop
  writes (`occara::step::write`): the same product names, assembly
  structure and millimeters.
- A worker of its own writes the file, like STL and 3MF, so the page stays
  usable, with the notice and `Stop` of `export.md` ("While an export
  runs"). Like STL and 3MF it refuses a model still building.
- Nothing new is stored.
- The file ends in `.step`, as on the desktop.
- STEP options are left out, on the desktop too.

## Part 6: STL files

An STL file holds triangles and neither a unit nor names. It comes in as a
solid, so later steps cut, join and measure it like any other body.

### Dialog

Once read, a dialog asks for the unit, on the project page and in an open
document:

```
┌ Import plate.stl ──────────────────────────┐
│ Unit  [ mm | cm | m | in ]                 │
│ Size 80 x 40 x 12 mm                       │
│ 54 faces. Round areas stay many small flat │
│ ones.                                      │
│ Makes one Part with 1 body.                │
│                    [ Cancel ] [ Import ]   │
└────────────────────────────────────────────┘
```

- It opens on `mm`, and the size follows the unit pressed.
- The step keeps the unit (`FileFormat::Stl`), and its dialog shows "Unit:
  Inches" below the file. The unit can't be changed later.
- `Replace file…` takes an STL file in place of an STL file in the same unit.
  An STL file in place of a STEP file counts as `mm`. An imported Assembly
  takes no STL file: "Pick a STEP file, an STL file holds no assembly."
- In an open Part the last line says "Adds 1 body to this Part."
- What the file holds tells an STL file from a STEP file, not its name.
- Debug driver: `msg stepimport:unit=mm`, `cm`, `m` or `in` presses a unit.

### Reading

`modeling-module/src/operation/import/stl.rs` reads text and binary files, and
`stl/mesh.rs` and `stl/faces.rs` find the bodies and faces:

- Everything is found in the numbers of the file and only the result is scaled,
  so a file holds the same bodies and faces in every unit.
- How far the numbers round is two steps of a 32 bit number in a binary file, and
  in text two steps of its last digit, or of a 32 bit number where the text holds
  only such numbers. A part far from the origin has fewer digits for its details.
- Corners at the same place become one. Where that leaves gaps, a corner
  becomes the nearest one before it in the file that is no farther than the
  numbers round, or 1e-5 of the size of the mesh where that is more.
- Every edge must join two triangles. Else the file is refused, "The mesh is
  not closed, so it is no solid: 3 of its edges do not join two triangles.
  Repair it in the program it comes from."
- The triangles at an edge must face the same side of the surface. Else: "The
  mesh is no solid: at 3 of its edges the triangles face different ways. Repair
  it in the program it comes from."
- Where bodies meet, more than two triangles lie at an edge. Those that the rest
  of the mesh connects join. Of the others, those join that bound the same body
  going around the edge. So bodies that touch or overlap each stay one of their
  own.
- A surface that runs along the same edge twice is refused where the kernel has no
  solid for it, for example a ring whose ends share an edge: "The mesh is no
  solid: it touches itself along an edge. Leave a gap there or join the parts,
  then export it again."
- Each closed surface is a body or a cavity. One that lies in a body, with a wall
  all around it, is a cavity of that body. One that lies in a cavity is a body
  again, also when it fills the cavity. The triangles of each are turned to fit,
  so it doesn't matter which way they face. A file can't tell a cavity from a body
  wholly inside a solid one for sure, so such a body comes in as a cavity.
- One that lies in a body and touches it stays a body, unless it faces the other
  way and only an edge or a corner of it touches.
- Where a file holds each triangle once per side, the body comes in once.
- A closed surface on average thinner than the numbers round is left out: crumbs,
  and two sheets on each other. The dialog says "Surfaces too thin for a body are
  left out." When nothing else is left: "The mesh is thinner than its numbers are
  exact, so it is no solid. Export it closer to the origin or with more digits."
- A number too large for a binary file makes the file unreadable.
- Triangles of one plane become one face, and corners on a straight edge
  between two faces go, so a flat side is one face to sketch on. Round areas
  stay a flat face per triangle or strip, since nothing in the file says
  what they were. A face so narrow that fewer than three corners would stay keeps
  all of them.
- At most 20,000 triangles, since every one may become a face and later steps
  slow down with them: a ball of 19,320 triangles reads in 0.3 s and a hole
  through it takes 1.9 s (debug build).
- The names of faces work as in Part 2, and the reading is a function of the
  file alone, so faces keep their names on every platform.

## Out of scope

- Finding by how much a file with another origin moved.
- Colors of single faces, IGES and other formats.
- Round faces from the triangles of an STL file.
